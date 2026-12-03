#[cfg(target_os = "macos")]
pub(crate) use snaptext_core::ocr::OcrEngine as DesktopOcr;
#[cfg(not(target_os = "macos"))]
pub(crate) use snaptext_core::ocr::cloud::CloudOcrEngine as DesktopOcr;
#[cfg(any(target_os = "macos", test))]
use std::path::PathBuf;

#[cfg(any(target_os = "macos", test))]
use snaptext_core::config::ModelDir;
use snaptext_core::{Result, config::AppConfig};

/// macOS 系统识别和可选 Paddle 引擎使用原有模型目录。
#[cfg(target_os = "macos")]
pub(crate) fn desktop_ocr(
    config: &AppConfig,
    resources: Option<&std::path::Path>,
) -> Result<DesktopOcr> {
    DesktopOcr::new(resolve_model_dir(config, resources))
}

/// Windows 与 Linux 直接连接云端，翻译来源和旧模型目录均不参与引擎选择。
#[cfg(not(target_os = "macos"))]
pub(crate) fn desktop_ocr(
    config: &AppConfig,
    _resources: Option<&std::path::Path>,
) -> Result<DesktopOcr> {
    let mut translator = config.translator.clone();
    crate::apply_snaptext_cloud_runtime_override(&mut translator)?;
    DesktopOcr::new(translator.snaptext_cloud)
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
