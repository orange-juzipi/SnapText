#[cfg(any(target_os = "macos", test))]
use image::DynamicImage;
#[cfg(target_os = "macos")]
pub(crate) use snaptext_core::ocr::OcrEngine as DesktopOcr;
#[cfg(any(target_os = "macos", test))]
use snaptext_core::{
    Error,
    config::ModelDir,
    ocr::{OcrTextResult, TextLine, aggregate_text},
};
use snaptext_core::{Result, config::AppConfig, ocr::cloud::CloudOcrEngine};
#[cfg(any(target_os = "macos", test))]
use std::{
    path::PathBuf,
    sync::{Arc, RwLock},
};

#[cfg(not(target_os = "macos"))]
pub(crate) type DesktopOcr = CloudOcrEngine;

/// macOS 系统识别和可选 Paddle 引擎使用原有模型目录。
#[cfg(target_os = "macos")]
pub(crate) fn desktop_ocr(
    config: &AppConfig,
    resources: Option<&std::path::Path>,
) -> Result<DesktopOcr> {
    Ok(DesktopOcr::new(resolve_model_dir(config, resources))?.with_vision_worker())
}

/// Windows 与 Linux 直接连接云端，翻译来源和旧模型目录均不参与引擎选择。
#[cfg(not(target_os = "macos"))]
pub(crate) fn desktop_ocr(
    config: &AppConfig,
    _resources: Option<&std::path::Path>,
) -> Result<DesktopOcr> {
    cloud_ocr(config)
}

/// 复用桌面端的云服务配置和调试地址，用户选择的翻译源不影响识别。
fn cloud_ocr(config: &AppConfig) -> Result<CloudOcrEngine> {
    let mut translator = config.translator.clone();
    crate::apply_snaptext_cloud_runtime_override(&mut translator)?;
    CloudOcrEngine::new(translator.snaptext_cloud)
}

/// 只有用户允许且本机重试仍失败时才建立云端连接。
#[cfg(target_os = "macos")]
pub(crate) async fn recognize_macos(
    ocr: &DesktopOcr,
    config: &RwLock<AppConfig>,
    image: DynamicImage,
) -> Result<OcrTextResult> {
    recognize_local_first(
        config,
        image,
        |region| ocr.run(region),
        async |client, region| client.recognize(region).await,
    )
    .await
}

/// 共享已校验、裁剪和预处理的选区。仅当开始识别和请求云端时都允许上传才重试。
#[cfg(any(target_os = "macos", test))]
async fn recognize_local_first(
    config: &RwLock<AppConfig>,
    image: DynamicImage,
    local: impl AsyncFnOnce(Arc<DynamicImage>) -> Result<Vec<TextLine>>,
    cloud: impl AsyncFnOnce(CloudOcrEngine, DynamicImage) -> Result<OcrTextResult>,
) -> Result<OcrTextResult> {
    let image = Arc::new(image);
    let retry = config
        .read()
        .map_err(|err| Error::Config(err.to_string()))?
        .ocr
        .cloud_fallback
        .then(|| Arc::clone(&image));
    let local_result = local(image).await.and_then(|text_lines| {
        let source_text = aggregate_text(&text_lines);
        if source_text.trim().is_empty() {
            return Err(Error::Ocr(
                "OCR did not detect any translatable text".into(),
            ));
        }
        Ok(OcrTextResult {
            source_text,
            text_lines,
        })
    });
    let (Some(region), Err(Error::Ocr(_))) = (retry, &local_result) else {
        return local_result;
    };

    // Vision 的冷启动可能需要数十秒。发起请求前再次检查授权，网络等待期间释放读锁。
    let client = {
        let current = config
            .read()
            .map_err(|err| Error::Config(err.to_string()))?;
        if !current.ocr.cloud_fallback {
            return local_result;
        }
        cloud_ocr(&current)?
    };
    cloud(client, Arc::unwrap_or_clone(region))
        .await
        .map_err(|err| {
            let reason = match err {
                Error::Ocr(message) => message,
                other => other.to_string(),
            };
            Error::Ocr(format!("本机未能识别文字，云端重试失败（{reason}）"))
        })
}

/// 从安装包资源或开发者指定目录找到本地识别模型。
#[cfg(any(target_os = "macos", test))]
pub(crate) fn resolve_model_dir(
    config: &AppConfig,
    resource_dir: Option<&std::path::Path>,
) -> PathBuf {
    match &config.ocr.model_dir {
        ModelDir::Bundled(_) => resource_dir
            .map(|dir| dir.join("models"))
            .unwrap_or_else(|| PathBuf::from("models")),
        ModelDir::Custom(path) => path.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snaptext_core::ocr::BBox;

    /// 模拟用户独立设置 OCR 授权，并使用其他翻译源。
    fn preferences(enabled: bool) -> RwLock<AppConfig> {
        let mut config = AppConfig::default();
        config.ocr.cloud_fallback = enabled;
        config.translator.snaptext_cloud.enabled = false;
        RwLock::new(config)
    }

    /// 构造本地识别行，覆盖正常文字和只有空白的结果。
    fn line(text: &str) -> TextLine {
        TextLine {
            text: text.into(),
            bbox: BBox {
                x: 1,
                y: 2,
                width: 8,
                height: 4,
            },
            confidence: 0.7,
        }
    }

    /// 任何意外上传尝试都应立即暴露，测试期间不访问真实云服务。
    async fn no_upload(_: CloudOcrEngine, _: DynamicImage) -> Result<OcrTextResult> {
        panic!("当前图片不应交给云端识别")
    }

    /// 即使置信度较低，只要本机读到了文字就保留本机结果。
    #[tokio::test]
    async fn local_success_skips_cloud() {
        let lines = vec![line("本机结果")];
        let result = recognize_local_first(
            &preferences(true),
            DynamicImage::new_rgb8(12, 6),
            async |_| Ok(lines.clone()),
            no_upload,
        )
        .await
        .expect("local recognition");
        assert_eq!(result.source_text, "本机结果");
        assert_eq!(result.text_lines, lines);
    }

    /// 未授权、临时授权和中途撤销授权都不允许上传当前图片。
    #[tokio::test]
    async fn cloud_requires_permission_before_and_after_local_ocr() {
        for (before, after) in [(false, false), (false, true), (true, false)] {
            let config = preferences(before);
            let result = recognize_local_first(
                &config,
                DynamicImage::new_rgb8(12, 6),
                async |_| {
                    config
                        .write()
                        .expect("update preferences")
                        .ocr
                        .cloud_fallback = after;
                    Err(Error::Ocr("Vision failed".into()))
                },
                no_upload,
            )
            .await;
            assert!(matches!(result, Err(Error::Ocr(message)) if message == "Vision failed"));
        }
    }

    /// 识别报错、空列表或只有空白都只重试最终选区，保留云端排版和文字框。
    #[tokio::test]
    async fn cloud_retries_the_same_region_on_local_failure_or_empty_text() {
        let mut original = image::RgbImage::new(40, 24);
        original.put_pixel(5, 7, image::Rgb([40, 90, 150]));
        let crop = crate::crop_image(
            &DynamicImage::ImageRgb8(original),
            BBox {
                x: 5,
                y: 7,
                width: 12,
                height: 6,
            },
        )
        .expect("cropped input");
        for outcome in [
            Err(Error::Ocr("Vision failed".into())),
            Ok(vec![]),
            Ok(vec![line("  ")]),
        ] {
            let result = recognize_local_first(
                &preferences(true),
                crop.clone(),
                async |image| {
                    assert_eq!(*image, crop);
                    outcome
                },
                async |_, image| {
                    assert_eq!(image, crop);
                    Ok(OcrTextResult {
                        source_text: "完整\n原文".into(),
                        text_lines: vec![line("原文")],
                    })
                },
            )
            .await
            .expect("cloud result");
            assert_eq!(result.source_text, "完整\n原文");
            assert_eq!(result.text_lines, vec![line("原文")]);
        }
    }

    /// 截图取消及输入错误不进入远端识别，即使已启用重试。
    #[tokio::test]
    async fn non_ocr_errors_skip_cloud() {
        for error in [
            Error::Screenshot("cancelled".into()),
            Error::Image("invalid".into()),
        ] {
            let expected = error.to_string();
            let result = recognize_local_first(
                &preferences(true),
                DynamicImage::new_rgb8(12, 6),
                async |_| Err(error),
                no_upload,
            )
            .await;
            assert_eq!(result.expect_err("input error").to_string(), expected);
        }
    }

    /// 两端都失败时保留用户可处理的云端原因。
    #[tokio::test]
    async fn cloud_error_explains_failed_retry() {
        let result = recognize_local_first(
            &preferences(true),
            DynamicImage::new_rgb8(12, 6),
            async |_| Ok(vec![]),
            async |_, _| Err(Error::Ocr("额度不足".into())),
        )
        .await;
        assert!(
            matches!(result, Err(Error::Ocr(message)) if message.contains("本机") && message.contains("额度不足"))
        );
    }
}
