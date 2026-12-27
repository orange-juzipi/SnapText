//! Windows、Linux 的默认 OCR 以及 macOS 可选的云端重试，与翻译服务的选择独立。
use std::{io::Write, time::Duration};

use bytes::Bytes;
use image::{DynamicImage, codecs::png::PngEncoder};
use reqwest::{Client, Method};
use serde::Deserialize;
use uuid::Uuid;

use super::{BBox, OcrTextResult, TextLine};
use crate::{
    Error, Result,
    cloud_auth::{CloudDeviceIdentity, join_cloud_url},
    config::SnapTextCloudConfig,
    translate::ensure_snaptext_cloud_registered,
};

/// 云端 OCR 客户端，可在并发识别之间复用连接池。
#[derive(Clone)]
pub struct CloudOcrEngine {
    /// 与桌面其他云服务共用的地址及设备身份配置。
    config: SnapTextCloudConfig,
    /// 设置上传和接收超时的 HTTP 客户端。
    client: Client,
}

#[derive(Deserialize)]
struct CloudOcrResponse {
    /// 服务端按阅读顺序返回的页。
    pages: Vec<CloudPage>,
}

#[derive(Deserialize)]
struct CloudPage {
    /// 完整原文，保留服务端排版。
    text: String,
    /// 可供前端校对的识别行。
    lines: Vec<CloudLine>,
}

#[derive(Deserialize)]
struct CloudLine {
    /// 这一行的原文。
    text: String,
    /// 服务返回的像素多边形，某些模型不提供位置。
    bbox: Option<Vec<[f32; 2]>>,
    /// 模型提供的识别可信度。
    confidence: Option<f32>,
}

impl CloudOcrEngine {
    /// 使用应用内置的云地址，无需模型目录或厂商密钥。
    pub fn new(config: SnapTextCloudConfig) -> Result<Self> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(180))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| Error::Ocr("无法初始化云端 OCR 连接".into()))?;
        Ok(Self { config, client })
    }

    /// 上传调用方已裁剪、预处理的图像，并保留服务端的阅读顺序。
    pub async fn recognize(&self, image: DynamicImage) -> Result<OcrTextResult> {
        let (width, height) = (image.width(), image.height());
        let (content_type, body) = tokio::task::spawn_blocking(move || encode_upload(image))
            .await
            .map_err(|_| Error::Ocr("无法准备识别图片".into()))??;
        let endpoint = join_cloud_url(&self.config.endpoint, "v1/ocr")?;
        let identity = CloudDeviceIdentity::load_or_create(&self.config)?;
        ensure_snaptext_cloud_registered(&self.config, &self.client, &identity, false)
            .await
            .map_err(|e| Error::Ocr(format!("云端 OCR 设备注册失败：{e}")))?;
        let mut auth = identity.request_auth(&endpoint);
        let mut registered_again = false;
        loop {
            let response = auth
                .signed_request(&self.client, Method::POST, &body)?
                .header("content-type", &content_type)
                .body(body.clone())
                .send()
                .await
                .map_err(|e| {
                    if e.is_timeout() {
                        Error::Ocr("云端 OCR 请求超时，请重试".into())
                    } else {
                        Error::Ocr("无法连接云端 OCR，请检查网络连接".into())
                    }
                })?;
            let time = auth.observe_response(&response);
            let status = response.status();
            if status.is_success() {
                let result: CloudOcrResponse = response
                    .json()
                    .await
                    .map_err(|_| Error::Ocr("云端 OCR 返回了无效的识别结果".into()))?;
                return result.into_text_result(width, height);
            }
            // 网关超时经常返回 HTML，直接使用状态码提示用户。
            if status == reqwest::StatusCode::GATEWAY_TIMEOUT {
                return Err(Error::Ocr(
                    "云端 OCR 网关超时（HTTP 504），请稍后重试".into(),
                ));
            }
            if status == reqwest::StatusCode::PAYLOAD_TOO_LARGE {
                return Err(Error::Ocr("识别图片过大，请缩小选区后重试".into()));
            }
            let error: serde_json::Value = response.json().await.unwrap_or_default();
            let code = error.pointer("/error/code").and_then(|v| v.as_str());
            if auth
                .retry_expired_signature(code, time)
                .map_err(Error::Ocr)?
            {
                continue;
            }
            match code {
                Some("device_not_registered") if !registered_again => {
                    registered_again = true;
                    ensure_snaptext_cloud_registered(&self.config, &self.client, &identity, true)
                        .await
                        .map_err(|e| Error::Ocr(format!("云端 OCR 设备注册失败：{e}")))?;
                }
                Some("ocr_provider_disabled" | "ocr_provider_unavailable") => {
                    return Err(Error::Ocr("云端 OCR 服务暂不可用".into()));
                }
                Some("ocr_quota_exceeded") => {
                    return Err(Error::Ocr("云端 OCR 额度已用完，请稍后重试".into()));
                }
                Some("ocr_rate_limited") => {
                    return Err(Error::Ocr("云端 OCR 请求频繁，请稍后重试".into()));
                }
                Some("ocr_file_too_large") => {
                    return Err(Error::Ocr("识别图片过大，请缩小选区后重试".into()));
                }
                _ => {
                    let message = error
                        .pointer("/error/message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("服务请求失败");
                    return Err(Error::Ocr(format!("云端 OCR（HTTP {status}）：{message}")));
                }
            }
        }
    }
}

/// 在签名前固定 multipart 边界和完整正文，避免编码器再次生成不同的上传字节。
fn encode_upload(image: DynamicImage) -> Result<(String, Bytes)> {
    let boundary = format!("snaptext-{}", Uuid::new_v4().simple());
    let mut body = Vec::new();
    write!(
        body,
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"region.png\"\r\nContent-Type: image/png\r\n\r\n"
    )?;
    image.write_with_encoder(PngEncoder::new(&mut body))?;
    write!(body, "\r\n--{boundary}--\r\n")?;
    Ok((
        format!("multipart/form-data; boundary={boundary}"),
        body.into(),
    ))
}

impl CloudOcrResponse {
    /// 保留完整页文本，即使服务端没有返回逐行坐标。
    fn into_text_result(self, width: u32, height: u32) -> Result<OcrTextResult> {
        let mut texts = Vec::new();
        let mut text_lines = Vec::new();
        for page in self.pages {
            if !page.text.trim().is_empty() {
                texts.push(page.text);
            } else {
                texts.extend(
                    page.lines
                        .iter()
                        .filter(|l| !l.text.trim().is_empty())
                        .map(|l| l.text.clone()),
                );
            }
            for line in page.lines {
                if line.text.trim().is_empty() {
                    continue;
                }
                text_lines.push(TextLine {
                    text: line.text,
                    bbox: pixel_bounds(line.bbox.as_deref().unwrap_or_default(), width, height),
                    // 缺少置信度的行交给既有的人工校对提示。
                    confidence: line.confidence.unwrap_or_default().clamp(0.0, 1.0),
                });
            }
        }
        let source_text = texts.join("\n");
        if source_text.trim().is_empty() {
            return Err(Error::Ocr("未识别到文字".into()));
        }
        Ok(OcrTextResult {
            source_text,
            text_lines,
        })
    }
}

/// 将多边形限制在上传图片内，未提供坐标时用零面积表示。
fn pixel_bounds(points: &[[f32; 2]], width: u32, height: u32) -> BBox {
    if points.is_empty() {
        return BBox {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
    }
    let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
    for &[x, y] in points {
        left = left.min(x.floor() as u32);
        top = top.min(y.floor() as u32);
        right = right.max(x.ceil() as u32);
        bottom = bottom.max(y.ceil() as u32);
    }
    BBox {
        x: left,
        y: top,
        width: right.min(width).saturating_sub(left),
        height: bottom.min(height).saturating_sub(top),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 页文本与行坐标相互独立，空结果沿用 OCR 错误。
    #[test]
    fn cloud_ocr_keeps_text_without_geometry_and_reports_empty_pages() {
        let response: CloudOcrResponse = serde_json::from_str(
            r#"{"pages":[
            {"text":"第一行\n第二行","lines":[]},
            {"text":"","lines":[{"text":"第三行"}]}
        ]}"#,
        )
        .unwrap();
        let result = response.into_text_result(10, 10).unwrap();
        assert_eq!(result.source_text, "第一行\n第二行\n第三行");
        assert_eq!(result.text_lines[0].bbox.width, 0);
        assert!(
            CloudOcrResponse { pages: vec![] }
                .into_text_result(10, 10)
                .is_err()
        );
    }
}
