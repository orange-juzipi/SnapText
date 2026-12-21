//! macOS 本机识别。Vision 的模型运行时可能在一次调用后持续出错，
//! 此时只在新的本机进程中重试一次，避免重新截图或触发翻译、历史记录等副作用。

use std::{
    io::{Cursor, Read},
    process::Stdio,
    sync::Arc,
    time::Duration,
};

use image::{DynamicImage, ImageFormat, ImageReader};
use objc2::{
    class, msg_send,
    rc::{Allocated, Retained, autoreleasepool},
    runtime::AnyObject,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSString};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

use super::{BBox, TextLine, deduplicate_text_lines, sort_text_lines_for_reading};
use crate::{Error, Result, ocr::MAX_IMAGE_PIXELS};

const VN_REQUEST_TEXT_RECOGNITION_LEVEL_ACCURATE: isize = 0;
const WORKER_ARG: &str = "--snaptext-vision-worker";
/// 首次使用时系统可能要编译识别模型，给冷启动留出时间。
const WORKER_TIMEOUT: Duration = Duration::from_secs(60);
/// 重新编码后的 PNG 可能大于导入文件，按 16 位 RGBA 和扫描行、压缩开销预留空间。
const MAX_WORKER_PNG_BYTES: u64 = MAX_IMAGE_PIXELS * 10;

/// 保留错误域和编号，让主进程和子进程使用相同的取消及无效图片判定。
type WorkerReply = std::result::Result<Vec<TextLine>, VisionError>;

#[link(name = "Vision", kind = "framework")]
unsafe extern "C" {}

/// 只保留诊断需要的错误域和错误码，不传递系统错误中可能包含的图片信息。
#[derive(Debug, thiserror::Error, serde::Serialize, serde::Deserialize)]
enum VisionError {
    #[error("无法初始化 macOS Vision 文字识别")]
    Initialization,
    #[error("macOS Vision 文字识别失败（{domain}，错误码 {code}）")]
    Request {
        /// 系统识别组件的 NSError 错误域。
        domain: String,
        /// 该错误域中的错误编号。
        code: isize,
    },
}

impl VisionError {
    /// VNErrorRequestCancelled、VNErrorInvalidFormat 与 VNErrorInvalidImage 不能触发云端重试。
    fn is_cancelled_or_invalid(&self) -> bool {
        matches!(self, Self::Request { domain, code: 1 | 2 | 13 } if domain == "com.apple.Vision")
    }
}

/// 首次识别成功时直接释放图片，只有重试需要把编码后的数据交回异步线程。
enum VisionOutcome {
    /// 正常识别结果，允许图片中没有文字。
    Complete(Vec<TextLine>),
    /// 与首次识别完全相同的 PNG。
    Retry(Vec<u8>),
}

/// 将编码和同步的 Vision 调用移出异步执行线程，失败时复用同一份选区。
pub(super) async fn recognize_text(
    image: Arc<DynamicImage>,
    worker_enabled: bool,
) -> Result<Vec<TextLine>> {
    let outcome = tokio::task::spawn_blocking(move || {
        let (width, height) = (image.width(), image.height());
        let mut png = Vec::new();
        image.write_to(&mut Cursor::new(&mut png), ImageFormat::Png)?;
        drop(image);
        let data = NSData::from_vec(png);
        let result = recognize_png(&data, width, height);
        handle_vision_result(result, &data, worker_enabled)
    })
    .await
    .map_err(|_| Error::Ocr("本机文字识别任务异常退出".into()))??;

    match outcome {
        VisionOutcome::Complete(lines) => Ok(lines),
        VisionOutcome::Retry(png) => timeout(WORKER_TIMEOUT, retry_in_worker(&png))
            .await
            .map_err(|_| Error::Ocr("本机文字识别重试超时，请稍后再试".into()))?,
    }
}

/// 实机 E5RT 失败对应 CRImageReaderError 1。其他错误域中的同一编号可能表示取消。
fn handle_vision_result(
    result: WorkerReply,
    data: &NSData,
    worker_enabled: bool,
) -> Result<VisionOutcome> {
    match result {
        Ok(lines) => Ok(VisionOutcome::Complete(lines)),
        Err(VisionError::Request { domain, code: 1 })
            if worker_enabled && domain == "TextRecognition.CRImageReaderError" =>
        {
            tracing::warn!(%domain, code = 1, "在独立进程中重试 macOS Vision 识别");
            Ok(VisionOutcome::Retry(data.to_vec()))
        }
        Err(err) if err.is_cancelled_or_invalid() => Err(Error::Image(err.to_string())),
        Err(err) => Err(Error::Ocr(err.to_string())),
    }
}

/// 通过匿名管道传递 PNG 和识别行。超时或取消时销毁子进程，图片不写入临时文件。
async fn retry_in_worker(png: &[u8]) -> Result<Vec<TextLine>> {
    let executable =
        std::env::current_exe().map_err(|_| Error::Ocr("无法定位本机文字识别进程".into()))?;
    let mut child = Command::new(executable)
        .arg(WORKER_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| Error::Ocr("无法启动本机文字识别进程".into()))?;

    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| Error::Ocr("无法打开识别管道".into()))?;
    input
        .write_all(png)
        .await
        .map_err(|_| Error::Ocr("无法传递识别图片".into()))?;
    drop(input);
    let output = child
        .wait_with_output()
        .await
        .map_err(|_| Error::Ocr("无法读取本机文字识别结果".into()))?;
    if !output.status.success() {
        return Err(Error::Ocr("本机文字识别进程异常退出，请重试".into()));
    }
    decode_worker_reply(&output.stdout)
}

/// 恢复子进程返回的错误类别，防止取消或无效图片在跨进程后被当成识别故障。
fn decode_worker_reply(bytes: &[u8]) -> Result<Vec<TextLine>> {
    let result: WorkerReply = serde_json::from_slice(bytes)
        .map_err(|_| Error::Ocr("本机文字识别进程返回了无效结果".into()))?;
    result.map_err(|error| {
        if error.is_cancelled_or_invalid() {
            return Error::Image(error.to_string());
        }
        tracing::warn!(%error, "独立进程中的 Vision 识别仍然失败");
        Error::Ocr("macOS 文字识别服务重试后仍不可用，请完全退出 SnapText 后重新打开".into())
    })
}

/// 在桌面应用初始化前分流单次识别请求。子进程直接调用 Vision，绝不递归启动自身。
pub fn run_vision_worker_if_requested() -> Result<bool> {
    if std::env::args_os()
        .nth(1)
        .is_none_or(|arg| arg != WORKER_ARG)
    {
        return Ok(false);
    }

    let result = recognize_worker_input(std::io::stdin().lock())?;
    serde_json::to_writer(std::io::stdout().lock(), &result)
        .map_err(|_| Error::Ocr("无法返回本机文字识别结果".into()))?;
    Ok(true)
}

/// 从同一份 PNG 读取真实尺寸，避免另传宽高导致文字框位置偏移。
fn recognize_worker_input(input: impl Read) -> Result<WorkerReply> {
    let mut png = Vec::new();
    input.take(MAX_WORKER_PNG_BYTES + 1).read_to_end(&mut png)?;
    if png.len() as u64 > MAX_WORKER_PNG_BYTES {
        return Err(Error::Ocr("识别图片过大".into()));
    }
    let (width, height) =
        ImageReader::with_format(Cursor::new(&png), ImageFormat::Png).into_dimensions()?;
    if u64::from(width) * u64::from(height) > MAX_IMAGE_PIXELS {
        return Err(Error::Ocr("识别图片像素过多".into()));
    }
    Ok(recognize_png(&NSData::from_vec(png), width, height))
}

/// 在一次自动释放池内创建并释放请求、处理器和所有候选文字。
fn recognize_png(
    data: &NSData,
    width: u32,
    height: u32,
) -> std::result::Result<Vec<TextLine>, VisionError> {
    autoreleasepool(|_| {
        // Vision 的 new 和 init 方法返回拥有所有权的对象，交由 Retained 在所有退出路径上释放。
        let request: Option<Retained<AnyObject>> =
            unsafe { msg_send![class!(VNRecognizeTextRequest), new] };
        let request = request.ok_or(VisionError::Initialization)?;
        configure_text_request(&request);

        let options = NSDictionary::<NSString, AnyObject>::new();
        let handler: Allocated<AnyObject> =
            unsafe { msg_send![class!(VNImageRequestHandler), alloc] };
        let handler: Option<Retained<AnyObject>> =
            unsafe { msg_send![handler, initWithData: data, options: &*options] };
        let handler = handler.ok_or(VisionError::Initialization)?;
        let requests = NSArray::from_slice(&[&*request]);
        // performRequests:error: 同步返回，objc2 按 BOOL 结果接收并管理 NSError。
        let performed: std::result::Result<(), Retained<NSError>> =
            unsafe { msg_send![&handler, performRequests: &*requests, error: _] };
        performed.map_err(|error| VisionError::Request {
            domain: error.domain().to_string(),
            code: error.code(),
        })?;
        Ok(collect_text_lines(&request, width, height))
    })
}

/// 只取每个观察结果的最佳候选，保持原有去重、阅读顺序和像素坐标。
fn collect_text_lines(request: &AnyObject, width: u32, height: u32) -> Vec<TextLine> {
    let results: Option<Retained<NSArray<AnyObject>>> = unsafe { msg_send![request, results] };
    let Some(results) = results else {
        return Vec::new();
    };
    let mut lines = Vec::with_capacity(results.count());
    for observation in results.iter() {
        let candidates: Option<Retained<NSArray<AnyObject>>> =
            unsafe { msg_send![&observation, topCandidates: 1usize] };
        let Some(candidate) = candidates.and_then(|values| values.firstObject()) else {
            continue;
        };
        let text: Option<Retained<NSString>> = unsafe { msg_send![&candidate, string] };
        let Some(text) = text else { continue };
        let text = text.to_string().trim().to_owned();
        if text.is_empty() {
            continue;
        }
        let confidence: f32 = unsafe { msg_send![&candidate, confidence] };
        let rect: CGRect = unsafe { msg_send![&observation, boundingBox] };
        lines.push(TextLine {
            text,
            bbox: bbox_from_vision_rect(rect, width, height),
            confidence,
        });
    }
    deduplicate_text_lines(&mut lines);
    sort_text_lines_for_reading(&mut lines);
    lines
}

/// 首次识别和独立进程重试均使用同一套简体、繁体和英文精确识别设置。
fn configure_text_request(request: &AnyObject) {
    let zh_hans = NSString::from_str("zh-Hans");
    let zh_hant = NSString::from_str("zh-Hant");
    let en_us = NSString::from_str("en-US");
    let languages = NSArray::from_slice(&[&*zh_hans, &*zh_hant, &*en_us]);
    unsafe {
        let _: () =
            msg_send![request, setRecognitionLevel: VN_REQUEST_TEXT_RECOGNITION_LEVEL_ACCURATE];
        let _: () = msg_send![request, setUsesLanguageCorrection: true];
        let _: () = msg_send![request, setRecognitionLanguages: &*languages];
    }
}

/// 将 Vision 左下角原点的归一化矩形转换为图片左上角原点的像素范围。
fn bbox_from_vision_rect(rect: CGRect, image_width: u32, image_height: u32) -> BBox {
    let x = (rect.origin.x * image_width as f64)
        .round()
        .clamp(0.0, image_width as f64) as u32;
    let y_top = ((1.0 - rect.origin.y - rect.size.height) * image_height as f64)
        .round()
        .clamp(0.0, image_height as f64) as u32;
    let width = (rect.size.width * image_width as f64)
        .round()
        .clamp(0.0, image_width.saturating_sub(x) as f64) as u32;
    let height = (rect.size.height * image_height as f64)
        .round()
        .clamp(0.0, image_height.saturating_sub(y_top) as f64) as u32;
    BBox {
        x,
        y: y_top,
        width,
        height,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 模拟实机 E5RT 出错，重试必须使用初次识别时的原始选区字节。
    #[test]
    fn retries_reader_runtime_error_with_the_same_png() {
        let png = NSData::with_bytes(b"original selection");
        let failure = VisionError::Request {
            domain: "TextRecognition.CRImageReaderError".into(),
            code: 1,
        };

        let outcome = handle_vision_result(Err(failure), &png, true).expect("retry");
        assert!(matches!(outcome, VisionOutcome::Retry(bytes) if bytes == png.to_vec()));
    }

    /// 正常空结果、取消、非法图片和未启用子进程的宿主都不能触发重试。
    #[test]
    fn skips_retry_for_empty_results_and_unrelated_errors() {
        let png = NSData::with_bytes(b"selection");
        let empty = handle_vision_result(Ok(Vec::new()), &png, true).expect("blank");
        assert!(matches!(empty, VisionOutcome::Complete(lines) if lines.is_empty()));
        for (domain, code, enabled, skip_cloud) in [
            ("com.apple.Vision", 1, true, true),
            ("com.apple.Vision", 2, true, true),
            ("com.apple.Vision", 13, true, true),
            ("com.apple.Vision", 3, true, false),
            ("TextRecognition.CRImageReaderError", 2, true, false),
            ("TextRecognition.CRImageReaderError", 1, false, false),
        ] {
            let failure = VisionError::Request {
                domain: domain.into(),
                code,
            };
            let reply: WorkerReply = Err(failure);
            let encoded = serde_json::to_vec(&reply).expect("encode worker failure");
            let worker_error = decode_worker_reply(&encoded).expect_err("worker failure");
            assert_eq!(matches!(worker_error, Error::Image(_)), skip_cloud);
            let error = handle_vision_result(reply, &png, enabled)
                .err()
                .expect("must preserve the original error");
            assert!(error.to_string().contains(domain));
            assert!(error.to_string().contains(&code.to_string()));
            assert_eq!(matches!(error, Error::Image(_)), skip_cloud);
        }
    }

    /// 管道意外关闭或传入非 PNG 数据时，在调用系统识别前结束。
    #[test]
    fn worker_rejects_missing_or_invalid_png() {
        assert!(recognize_worker_input(&b""[..]).is_err());
        assert!(recognize_worker_input(&b"not a PNG"[..]).is_err());
    }
}
