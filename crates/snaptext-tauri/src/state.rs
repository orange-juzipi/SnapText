#[cfg(not(test))]
use std::collections::HashMap;
#[cfg(not(test))]
use std::sync::atomic::AtomicBool;
#[cfg(all(not(test), target_os = "windows"))]
use std::sync::atomic::AtomicU64;
#[cfg(not(test))]
use std::time::Instant;
use std::{
    path::PathBuf,
    sync::{Mutex, RwLock},
};

#[cfg(not(test))]
use snaptext_core::hotkey::HotkeyAction;
use snaptext_core::{
    Result, config::AppConfig, history::HistoryStore, screenshot::Screencap,
    selection::SelectionWatcher, translate::TranslatorRegistry,
};

use crate::events::PinnedResultPayload;
#[cfg(target_os = "macos")]
use crate::voice_input::VoiceInputSession;
use crate::{
    ScreenshotPayload,
    model::{DesktopOcr, desktop_ocr},
    translator_registry_for_config,
};

pub struct AppState {
    /// 跨窗口朗读所有权和网络取消控制。
    pub(crate) speech_playback: crate::speech::SpeechPlayback,
    pub(crate) config_path: Option<PathBuf>,
    pub(crate) resource_dir: Option<PathBuf>,
    pub(crate) config: RwLock<AppConfig>,
    pub(crate) history: Mutex<HistoryStore>,
    /// 当前平台使用的 OCR 客户端，在配置更新时整体替换。
    pub(crate) ocr: RwLock<DesktopOcr>,
    pub(crate) screencap: Screencap,
    pub(crate) selection: SelectionWatcher,
    pub(crate) pending_overlay: Mutex<Option<OverlaySession>>,
    #[cfg(target_os = "macos")]
    pub(crate) voice_input: Mutex<Option<VoiceInputSession>>,
    pub(crate) translator: RwLock<TranslatorRegistry>,
    /// Latest translated result used to hydrate a result window created after the translation.
    pub(crate) result_snapshot: Mutex<Option<PinnedResultPayload>>,
    #[cfg(test)]
    pub(crate) fake_translated_text: Mutex<Option<String>>,
    #[cfg(not(test))]
    pub(crate) hotkey_routes: RwLock<HashMap<u32, HotkeyAction>>,
    #[cfg(not(test))]
    pub(crate) selection_hotkey_busy: AtomicBool,
    #[cfg(not(test))]
    pub(crate) last_selection_hotkey_at: Mutex<Option<Instant>>,
    #[cfg(not(test))]
    pub(crate) result_window_pinned: AtomicBool,
    /// Tracks whether the main window's Dock/taskbar entry is hidden while the app stays resident.
    #[cfg(not(test))]
    pub(crate) main_window_desktop_hidden: AtomicBool,
    /// Identifies the latest Windows foreground pulse so an older timer cannot clear a newer one.
    #[cfg(all(not(test), target_os = "windows"))]
    pub(crate) main_window_foreground_generation: AtomicU64,
}

#[derive(Debug, Clone)]
pub(crate) struct OverlaySession {
    /// Screenshot and unique identity assigned when the capture was created.
    pub(crate) screenshot: ScreenshotPayload,
    /// Whether completing or dismissing this overlay should reveal the main window.
    pub(crate) restore_main_window: bool,
}

impl AppState {
    #[allow(dead_code)]
    pub fn new(config: AppConfig, history: HistoryStore) -> Result<Self> {
        Self::with_config_path(config, history, None)
    }

    #[allow(dead_code)]
    pub fn with_resource_dir(
        config: AppConfig,
        history: HistoryStore,
        resource_dir: Option<PathBuf>,
    ) -> Result<Self> {
        Self::build(config, history, None, resource_dir)
    }

    #[allow(dead_code)]
    pub fn with_config_path(
        config: AppConfig,
        history: HistoryStore,
        config_path: Option<PathBuf>,
    ) -> Result<Self> {
        Self::build(config, history, config_path, None)
    }

    fn build(
        config: AppConfig,
        history: HistoryStore,
        config_path: Option<PathBuf>,
        resource_dir: Option<PathBuf>,
    ) -> Result<Self> {
        let config = config.normalized_for_save();
        config.validate()?;
        let ocr = desktop_ocr(&config, resource_dir.as_deref())?;
        let translator = translator_registry_for_config(&config)?;
        Ok(Self {
            speech_playback: crate::speech::SpeechPlayback::default(),
            config_path,
            resource_dir,
            config: RwLock::new(config),
            history: Mutex::new(history),
            ocr: RwLock::new(ocr),
            screencap: Screencap::new()?,
            selection: SelectionWatcher::new()?,
            pending_overlay: Mutex::new(None),
            #[cfg(target_os = "macos")]
            voice_input: Mutex::new(None),
            translator: RwLock::new(translator),
            result_snapshot: Mutex::new(None),
            #[cfg(test)]
            fake_translated_text: Mutex::new(None),
            #[cfg(not(test))]
            hotkey_routes: RwLock::new(HashMap::new()),
            #[cfg(not(test))]
            selection_hotkey_busy: AtomicBool::new(false),
            #[cfg(not(test))]
            last_selection_hotkey_at: Mutex::new(None),
            #[cfg(not(test))]
            result_window_pinned: AtomicBool::new(false),
            #[cfg(not(test))]
            main_window_desktop_hidden: AtomicBool::new(false),
            #[cfg(all(not(test), target_os = "windows"))]
            main_window_foreground_generation: AtomicU64::new(0),
        })
    }
}
