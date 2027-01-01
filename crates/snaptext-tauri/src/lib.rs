use image::DynamicImage;
use snaptext_core::{
    Error, Result,
    config::{AppConfig, Lang},
    history::{HistoryRecord, HistorySource, HistoryStore, NewHistoryRecord},
    ocr::TextLine,
    pipeline::{TranslationResult, first_translated_text},
    selection::{SelectionEvent, looks_like_garbled_selection, normalize_selection_text},
    translate::{DictionaryEntry, TranslateRequest, TranslatorRegistry, resolve_auto_target_lang},
};
#[cfg(target_os = "macos")]
use std::process::Command;
use std::time::Duration;
use tauri::Manager;
use tauri::{AppHandle, Emitter, State};
#[cfg(not(test))]
use tauri_plugin_global_shortcut::ShortcutState;

mod events;
mod hotkey_policy;
#[cfg(not(test))]
mod hotkeys;
#[cfg_attr(test, allow(dead_code))]
mod library;
mod model;
mod payload;
mod screenshots;
mod speech;
mod state;
mod tray;
mod voice_input;
mod window;
#[cfg(not(target_os = "macos"))]
use events::emit_overlay_screenshot;
use events::{
    OverlayTranslationPayload, PinnedResultPayload, SelectionTextPayload, emit_overlay_ocr,
    emit_result_translation, emit_result_window_state, emit_selection_record,
    history_record_to_translation_result, overlay_translation_event, parse_history_source,
    remember_result_snapshot,
};
#[cfg(target_os = "macos")]
use events::{emit_overlay_ocr_failed, emit_overlay_ocr_started};
#[cfg(not(test))]
use events::{emit_selection_failure, emit_selection_text};
#[cfg(test)]
use events::{result_window_state_targets, selection_failure_message};
#[cfg(not(test))]
use hotkeys::{
    configured_hotkey_routes, configured_hotkeys, handle_global_hotkey, hotkey_action_for_event_id,
    refresh_global_hotkeys,
};
pub use payload::ScreenshotPayload;
use payload::{
    ImagePreprocessOptions, base64_image_to_dynamic_image, crop_image, png_payload_to_image,
    preprocess_image, validate_decoded_image_dimensions,
};
#[cfg(all(test, target_os = "macos"))]
use screenshots::mac_screenshot_selection_error;
#[cfg(target_os = "macos")]
use screenshots::screenshot_full_inner;
#[cfg(not(target_os = "macos"))]
use screenshots::screenshot_full_inner_at;
use screenshots::screenshot_region_inner;
#[cfg(target_os = "macos")]
use screenshots::{capture_macos_interactive_screenshot, payload_to_full_region};
pub use snaptext_core::ocr::OcrTextResult;
use state::{AppState, OverlaySession};
#[cfg(not(test))]
use tray::setup_tray;
#[cfg(not(test))]
use window::setup_main_window_close_behavior;
#[cfg(not(test))]
use window::show_main_window;
#[cfg(not(target_os = "macos"))]
use window::show_overlay_window;
use window::{
    clear_main_window_foreground_pulse, hide_main_window, hide_overlay_window, hide_result_window,
    main_window_is_visible, restore_main_window_if_needed, show_result_window,
};

const MAIN_WINDOW_LABEL: &str = "main";
/// Label used by the independent result WebViewWindow.
pub(crate) const RESULT_WINDOW_LABEL: &str = "result";
#[cfg(not(target_os = "macos"))]
const OVERLAY_WINDOW_LABEL: &str = "overlay";
const MAIN_WINDOW_HIDE_SETTLE_MS: u64 = 160;
#[cfg(all(debug_assertions, not(test)))]
const SNAPTEXT_CLOUD_ENV_VAR: &str = "SNAPTEXT_CLOUD_ENV";
#[cfg(all(debug_assertions, not(test)))]
const SNAPTEXT_CLOUD_LOCAL_ENDPOINT: &str = "http://127.0.0.1:8080";

pub(crate) fn translator_registry_for_config(config: &AppConfig) -> Result<TranslatorRegistry> {
    let mut translator = config.translator.clone();
    apply_snaptext_cloud_runtime_override(&mut translator)?;
    Ok(TranslatorRegistry::new(translator))
}

#[cfg(all(debug_assertions, not(test)))]
fn apply_snaptext_cloud_runtime_override(
    translator: &mut snaptext_core::config::TranslatorConfig,
) -> Result<()> {
    let Ok(value) = std::env::var(SNAPTEXT_CLOUD_ENV_VAR) else {
        return Ok(());
    };
    let env = value.trim();
    if env.is_empty() || env.eq_ignore_ascii_case("production") || env.eq_ignore_ascii_case("prod")
    {
        return Ok(());
    }
    if !env.eq_ignore_ascii_case("local") {
        return Err(Error::Config(format!(
            "{SNAPTEXT_CLOUD_ENV_VAR} must be local or production"
        )));
    }

    // 仅在开发运行时覆盖 translator，不写入配置文件，也不暴露到设置页。
    translator.snaptext_cloud.endpoint = SNAPTEXT_CLOUD_LOCAL_ENDPOINT
        .parse()
        .map_err(|err| Error::Config(format!("invalid local SnapText Cloud endpoint: {err}")))?;
    tracing::warn!(
        endpoint = SNAPTEXT_CLOUD_LOCAL_ENDPOINT,
        "using local SnapText Cloud runtime override"
    );
    Ok(())
}

#[cfg(not(all(debug_assertions, not(test))))]
fn apply_snaptext_cloud_runtime_override(
    _translator: &mut snaptext_core::config::TranslatorConfig,
) -> Result<()> {
    Ok(())
}

#[cfg(not(test))]
pub fn run_tauri(config: AppConfig, history: HistoryStore) -> Result<()> {
    let hotkeys = configured_hotkeys(&config);
    let hotkey_routes = configured_hotkey_routes(&config)?;

    let app = tauri::Builder::default()
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_shortcuts(hotkeys.iter().map(|(_, shortcut)| shortcut.as_str()))
                .map_err(|err| Error::Config(err.to_string()))?
                .with_handler(move |app, shortcut, event| {
                    let action = app
                        .try_state::<AppState>()
                        .and_then(|state| hotkey_action_for_event_id(state.inner(), event.id));
                    let Some(action) = action else {
                        tracing::warn!(
                            shortcut = %shortcut,
                            id = event.id,
                            "global hotkey event did not match current config"
                        );
                        return;
                    };

                    let shortcut_pressed = event.state == ShortcutState::Pressed;
                    if !hotkey_policy::should_dispatch_hotkey(
                        action,
                        shortcut_pressed,
                        cfg!(target_os = "windows"),
                    ) {
                        return;
                    }

                    handle_global_hotkey(app.clone(), action);
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![
            speech::claim_speech,
            speech::cancel_speech,
            speech::acknowledge_speech,
            speech::get_speech_capabilities,
            speech::get_speech_quota,
            speech::start_local_speech,
            speech::start_cloud_speech,
            get_history,
            search_history,
            library::search_history_page,
            library::export_history,
            library::search_favorites,
            library::set_favorite,
            library::get_favorite_states,
            library::search_vocabulary,
            library::add_vocabulary,
            library::update_vocabulary,
            library::delete_vocabulary,
            library::get_vocabulary_states,
            delete_history,
            clear_history,
            get_config,
            get_cloud_health,
            get_result_snapshot,
            publish_result_snapshot,
            get_overlay_screenshot,
            clear_overlay_screenshot,
            screenshot_full,
            screenshot_region,
            start_screenshot_overlay,
            update_config,
            open_system_settings,
            translate_image_base64,
            translate_screenshot_base64,
            translate_screenshot_region,
            ocr_image_region,
            ocr_screenshot_region,
            ocr_overlay_selection,
            translate_overlay_selection,
            close_overlay,
            pin_result_window,
            unpin_result_window,
            voice_input_supported,
            start_voice_input,
            stop_voice_input,
            translate_current_selection,
            translate_text,
            translate_selection,
            retranslate_result_text
        ])
        .on_window_event(|window, event| {
            if matches!(
                event,
                tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
            ) && let Some(state) = window.app_handle().try_state::<AppState>()
            {
                speech::stop_for_window(window.app_handle(), state.inner(), Some(window.label()));
            }
        })
        .setup(|app| {
            let resource_dir = app.handle().path().resource_dir().ok();
            let app_state = AppState::with_resource_dir(config, history, resource_dir.clone())?;
            *app_state
                .hotkey_routes
                .write()
                .map_err(|err| Error::Config(err.to_string()))? = hotkey_routes;
            app.manage(app_state);
            setup_tray(app.handle())?;
            setup_main_window_close_behavior(app.handle())?;

            let state = app.state::<AppState>();
            let config = state
                .inner()
                .config
                .read()
                .map_err(|err| Error::Config(err.to_string()))?;
            tracing::info!(
                target_lang = %config.target_lang.0,
                "SnapText desktop shell initialized"
            );
            Ok(())
        })
        .build(tauri::generate_context!())
        .map_err(|err| snaptext_core::Error::Config(err.to_string()))?;

    app.run(handle_run_event);
    Ok(())
}

#[cfg(test)]
fn refresh_global_hotkeys(
    _app: &AppHandle,
    _config: &AppConfig,
    _previous_config: Option<&AppConfig>,
) -> Result<()> {
    Ok(())
}

#[cfg(all(not(test), target_os = "macos"))]
fn handle_run_event(app: &AppHandle, event: tauri::RunEvent) {
    if let tauri::RunEvent::Reopen {
        has_visible_windows: false,
        ..
    } = event
    {
        // macOS sends this when the user clicks the Dock icon while the app is
        // still running but has no visible windows.
        if let Err(err) = show_main_window(app) {
            tracing::warn!(error = %err, "failed to show main window on app reopen");
        }
    }
}

#[cfg(all(not(test), not(target_os = "macos")))]
fn handle_run_event(_app: &AppHandle, _event: tauri::RunEvent) {}

#[cfg(test)]
pub fn run_tauri(config: AppConfig, history: HistoryStore) -> Result<()> {
    let _ = AppState::new(config, history)?;
    Ok(())
}

#[tauri::command]
#[allow(dead_code)]
fn get_history(state: State<'_, AppState>, limit: Option<usize>) -> Result<Vec<HistoryRecord>> {
    let history = state
        .history
        .lock()
        .map_err(|err| Error::History(err.to_string()))?;
    history.recent(limit.unwrap_or(50))
}

/// Searches local history by source/translation text and optional source kind.
#[tauri::command]
#[allow(dead_code)]
fn search_history(
    state: State<'_, AppState>,
    query: Option<String>,
    source: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
    limit: Option<usize>,
) -> Result<Vec<HistoryRecord>> {
    let source = source.as_deref().map(parse_history_source).transpose()?;
    let history = state
        .history
        .lock()
        .map_err(|err| Error::History(err.to_string()))?;
    history.search_with_dates(
        query.as_deref(),
        source.as_ref(),
        from,
        to,
        limit.unwrap_or(50),
    )
}

/// Deletes one local history record without touching other records.
#[tauri::command]
#[allow(dead_code)]
fn delete_history(state: State<'_, AppState>, id: i64) -> Result<()> {
    let history = state
        .history
        .lock()
        .map_err(|err| Error::History(err.to_string()))?;
    history.delete(id)
}

#[tauri::command]
#[allow(dead_code)]
fn clear_history(state: State<'_, AppState>) -> Result<()> {
    let history = state
        .history
        .lock()
        .map_err(|err| Error::History(err.to_string()))?;
    history.clear()
}

#[derive(Debug, serde::Serialize)]
struct VoiceInputResult {
    /// 停止听写时原生识别器确认的最新文本。
    text: String,
}

#[tauri::command]
#[allow(dead_code)]
fn voice_input_supported() -> bool {
    cfg!(target_os = "macos")
}

/// 由工作台为新录音指定会话标识，旧调用方可省略。
#[tauri::command]
#[allow(dead_code)]
fn start_voice_input(
    app: AppHandle,
    state: State<'_, AppState>,
    locale: String,
    session_id: Option<String>,
) -> Result<()> {
    speech::stop_for_window(&app, state.inner(), None);
    voice_input::start_voice_input(state.inner(), app, locale, session_id.unwrap_or_default())
}

/// 关闭指定的听写会话并取回最终转写。
#[tauri::command]
#[allow(dead_code)]
async fn stop_voice_input(
    state: State<'_, AppState>,
    session_id: Option<String>,
) -> Result<VoiceInputResult> {
    let text = voice_input::stop_voice_input(state.inner(), session_id.as_deref()).await?;
    Ok(VoiceInputResult { text })
}

#[tauri::command]
#[allow(dead_code)]
fn get_config(state: State<'_, AppState>) -> Result<AppConfig> {
    get_config_inner(state.inner())
}

/// 查询云翻译公开健康状态，供桌面端设置页展示当前可用性。
#[tauri::command]
#[allow(dead_code)]
async fn get_cloud_health(state: State<'_, AppState>) -> Result<serde_json::Value> {
    let config = get_config_inner(state.inner())?;
    let mut translator = config.translator;
    // Health checks must use the same local-development endpoint as translation and speech.
    apply_snaptext_cloud_runtime_override(&mut translator)?;
    let endpoint = translator
        .snaptext_cloud
        .endpoint
        .join("v1/health")
        .map_err(|err| Error::Config(err.to_string()))?;
    reqwest::Client::new()
        .get(endpoint)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .map_err(|err| Error::Translate(format!("云服务健康检查失败：{err}")))?
        .error_for_status()
        .map_err(|err| Error::Translate(format!("云服务健康检查失败：{err}")))?
        .json()
        .await
        .map_err(|err| Error::Translate(format!("云服务健康响应无效：{err}")))
}

#[tauri::command]
#[allow(dead_code)]
/// Persists validated configuration and refreshes dependent runtime services.
fn update_config(
    app: AppHandle,
    state: State<'_, AppState>,
    config: AppConfig,
) -> Result<AppConfig> {
    let previous_config = get_config_inner(state.inner())?;
    let candidate = config.normalized_for_save();
    candidate.validate()?;
    refresh_global_hotkeys(&app, &candidate, Some(&previous_config))?;
    match update_config_inner(state.inner(), candidate) {
        Ok(config) => {
            if !config.speech.enabled || config.speech != previous_config.speech {
                speech::stop_for_window(&app, state.inner(), None);
            }
            // 固钉窗口和截图窗口可能被反复隐藏和复用，只发送变更通知，由各窗口读取已保存的配置。
            if let Err(err) = app.emit("snaptext://config-changed", ()) {
                tracing::warn!(error = %err, "failed to notify windows about configuration change");
            }
            Ok(config)
        }
        Err(err) => {
            // Runtime config rebuilds can fail after shortcuts are installed;
            // put the previous shortcut set back before returning the error.
            if let Err(restore_err) = refresh_global_hotkeys(&app, &previous_config, None) {
                tracing::error!(
                    error = %restore_err,
                    "failed to restore shortcuts after configuration update failure"
                );
            }
            Err(err)
        }
    }
}

/// Opens the requested macOS privacy pane without attempting to infer its grant state.
#[tauri::command]
#[allow(dead_code)]
fn open_system_settings(section: String) -> Result<()> {
    open_system_settings_inner(&section)
}

#[cfg(target_os = "macos")]
/// Opens a supported macOS privacy pane using the system `open` command.
fn open_system_settings_inner(section: &str) -> Result<()> {
    let pane = match section {
        "screen_recording" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
        }
        "accessibility" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
        }
        "microphone" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
        }
        _ => {
            return Err(Error::Config(
                "unsupported system settings section".to_owned(),
            ));
        }
    };
    Command::new("open")
        .arg(pane)
        .status()
        .map_err(|err| Error::Config(format!("failed to open system settings: {err}")))?
        .success()
        .then_some(())
        .ok_or_else(|| Error::Config("system settings could not be opened".to_owned()))
}

#[cfg(not(target_os = "macos"))]
/// Reports that privacy-pane deep links are unavailable on non-macOS platforms.
fn open_system_settings_inner(section: &str) -> Result<()> {
    // Keep input validation consistent across platforms before reporting platform support.
    match section {
        "screen_recording" | "accessibility" | "microphone" => Err(Error::Config(
            "system settings links are only available on macOS".to_owned(),
        )),
        _ => Err(Error::Config(
            "unsupported system settings section".to_owned(),
        )),
    }
}

/// Returns the latest translation so a newly opened result window can hydrate immediately.
#[tauri::command]
#[allow(dead_code)]
fn get_result_snapshot(state: State<'_, AppState>) -> Result<Option<PinnedResultPayload>> {
    state
        .result_snapshot
        .lock()
        .map(|snapshot| snapshot.clone())
        .map_err(|err| Error::Config(err.to_string()))
}

#[tauri::command]
#[allow(dead_code)]
/// Captures the monitor currently containing the cursor on platforms with virtual desktops.
async fn screenshot_full(app: AppHandle, state: State<'_, AppState>) -> Result<ScreenshotPayload> {
    #[cfg(not(target_os = "macos"))]
    {
        let cursor = app
            .cursor_position()
            .map_err(|err| Error::Screenshot(format!("failed to read cursor position: {err}")))?;
        let point = (cursor.x.round() as i32, cursor.y.round() as i32);
        return screenshot_full_inner_at(state.inner(), Some(point)).await;
    }
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        screenshot_full_inner(state.inner()).await
    }
}

#[tauri::command]
#[allow(dead_code)]
async fn screenshot_region(
    state: State<'_, AppState>,
    bbox: snaptext_core::ocr::BBox,
) -> Result<ScreenshotPayload> {
    screenshot_region_inner(state.inner(), bbox).await
}

#[tauri::command]
#[allow(dead_code)]
/// 启动一次截图并将可选的识别模式绑定到本次选区。
async fn start_screenshot_overlay(
    app: AppHandle,
    state: State<'_, AppState>,
    translate_after_ocr: Option<bool>,
) -> Result<ScreenshotPayload> {
    start_screenshot_overlay_with_restore(&app, state.inner(), false, translate_after_ocr).await
}

/// 全局快捷键每次都跟随当前的自动翻译设置。
#[cfg(not(test))]
pub(crate) async fn start_screenshot_overlay_from_hotkey_inner(
    app: &AppHandle,
    state: &AppState,
) -> Result<ScreenshotPayload> {
    start_screenshot_overlay_with_restore(app, state, true, None).await
}

/// 将截图入口的单次选项交给平台截图实现。
async fn start_screenshot_overlay_with_restore(
    app: &AppHandle,
    state: &AppState,
    force_restore_main_window: bool,
    mode_override: Option<bool>,
) -> Result<ScreenshotPayload> {
    #[cfg(target_os = "macos")]
    {
        return start_native_screenshot_selection_inner(
            app,
            state,
            force_restore_main_window,
            mode_override,
        )
        .await;
    }

    #[cfg(not(target_os = "macos"))]
    {
        start_webview_screenshot_overlay_inner(app, state, force_restore_main_window, mode_override)
            .await
    }
}

/// 截图窗口的单次选择优先。没有指定时读取当前偏好，读取失败仍可返回识别文字。
fn should_translate_screenshot(state: &AppState, selected_mode: Option<bool>) -> bool {
    selected_mode.unwrap_or_else(|| {
        state
            .config
            .read()
            .is_ok_and(|config| config.ui.auto_translate)
    })
}

/// 由系统截图工具框选，识别前后分别校验当前开关。
#[cfg(target_os = "macos")]
async fn start_native_screenshot_selection_inner(
    app: &AppHandle,
    state: &AppState,
    force_restore_main_window: bool,
    mode_override: Option<bool>,
) -> Result<ScreenshotPayload> {
    let restore_main_window = force_restore_main_window || main_window_is_visible(app);
    hide_overlay_window(app)?;
    hide_main_window(app)?;
    tokio::time::sleep(Duration::from_millis(MAIN_WINDOW_HIDE_SETTLE_MS)).await;

    let capture = capture_macos_interactive_screenshot();
    restore_main_window_if_needed(app, restore_main_window)?;

    let (payload, image) = capture?;
    let should_translate = should_translate_screenshot(state, mode_override);
    emit_overlay_ocr_started(
        app,
        &payload.session_id,
        payload_to_full_region(&payload),
        mode_override,
    );
    match ocr_dynamic_image_inner(state, image).await {
        Ok(result) => emit_overlay_ocr(
            app,
            &payload.session_id,
            result,
            payload_to_full_region(&payload),
            should_translate && should_translate_screenshot(state, mode_override),
            mode_override,
        ),
        Err(err) => {
            emit_overlay_ocr_failed(
                app,
                &payload.session_id,
                payload_to_full_region(&payload),
                &err,
            );
            // 识别错误已按会话发送，避免旧命令的拒绝在新工作区重复报错。
        }
    }
    Ok(payload)
}

/// Windows 和 Linux 每次创建新截图时重置选区窗口的单次模式。
#[cfg(not(target_os = "macos"))]
async fn start_webview_screenshot_overlay_inner(
    app: &AppHandle,
    state: &AppState,
    force_restore_main_window: bool,
    mode_override: Option<bool>,
) -> Result<ScreenshotPayload> {
    let restore_main_window = force_restore_main_window || main_window_is_visible(app);
    let cursor = app
        .cursor_position()
        .map_err(|err| Error::Screenshot(format!("failed to read cursor position: {err}")))?;
    let capture_point = (cursor.x.round() as i32, cursor.y.round() as i32);
    hide_main_window(app)?;
    // 等待主窗口从合成器里消失，避免 overlay 背景截图把 SnapText 自己截进去。
    tokio::time::sleep(Duration::from_millis(MAIN_WINDOW_HIDE_SETTLE_MS)).await;
    let mut payload = match screenshot_full_inner_at(state, Some(capture_point)).await {
        Ok(payload) => payload,
        Err(err) => {
            restore_main_window_if_needed(app, restore_main_window)?;
            return Err(err);
        }
    };

    payload.translate_after_ocr = mode_override;
    {
        let mut pending = state
            .pending_overlay
            .lock()
            .map_err(|err| Error::Config(err.to_string()))?;
        *pending = Some(OverlaySession {
            screenshot: payload.clone(),
            restore_main_window,
        });
    }

    if let Err(err) = show_overlay_window(app, capture_point) {
        if let Ok(mut pending) = state.pending_overlay.lock() {
            *pending = None;
        }
        if let Err(restore_err) = restore_main_window_if_needed(app, restore_main_window) {
            return Err(Error::Config(format!(
                "failed to show screenshot overlay: {err}; failed to restore main window: {restore_err}"
            )));
        }
        return Err(err);
    }
    // The overlay WebView is reused after being hidden, so explicitly replace its previous image.
    emit_overlay_screenshot(app, &payload);
    Ok(payload)
}

#[tauri::command]
#[allow(dead_code)]
fn get_overlay_screenshot(state: State<'_, AppState>) -> Result<Option<ScreenshotPayload>> {
    let pending = state
        .pending_overlay
        .lock()
        .map_err(|err| Error::Config(err.to_string()))?;
    Ok(pending.as_ref().map(|session| session.screenshot.clone()))
}

#[tauri::command]
#[allow(dead_code)]
fn clear_overlay_screenshot(state: State<'_, AppState>) -> Result<()> {
    let mut pending = state
        .pending_overlay
        .lock()
        .map_err(|err| Error::Config(err.to_string()))?;
    *pending = None;
    Ok(())
}

#[tauri::command]
#[allow(dead_code)]
/// Translates selected text and stores it for the independent result window.
async fn translate_selection(
    app: AppHandle,
    state: State<'_, AppState>,
    text: String,
) -> Result<HistoryRecord> {
    let record = translate_selection_inner(state.inner(), text).await?;
    // Direct selection commands do not emit an event, so keep the result window snapshot current.
    remember_result_snapshot(&app, PinnedResultPayload::from(&record));
    Ok(record)
}

/// 保留旧入口的历史记录格式，受控翻译在确认前还没有数据库编号。
#[derive(serde::Serialize)]
#[serde(untagged)]
enum TextTranslationResponse {
    Pending(TranslationResult),
    Saved(HistoryRecord),
}

/// 翻译文字并保留来源和 OCR 元信息，受控请求由前端确认后再保存和发布。
#[tauri::command]
#[allow(dead_code, clippy::too_many_arguments)]
async fn translate_text(
    app: AppHandle,
    state: State<'_, AppState>,
    source_text: String,
    target_lang: Option<String>,
    source_lang: Option<String>,
    source: Option<String>,
    text_lines: Option<Vec<TextLine>>,
    request_id: Option<String>,
) -> Result<TextTranslationResponse> {
    let source = parse_history_source(source.as_deref().unwrap_or("text"))?;
    // 旧划词入口直接接收系统文本。工作台中的划词在采集时已经清理，随后可能经过校对。
    let source_text = if source == HistorySource::Selection && request_id.is_none() {
        normalize_selection_text_for_translation(source_text)?
    } else {
        source_text
    };
    let result = prepare_text_translation(
        state.inner(),
        source_text,
        source,
        target_lang,
        source_lang,
        text_lines.unwrap_or_default(),
    )
    .await?;
    if let Some(record) =
        save_uncontrolled_translation(state.inner(), &result, request_id.as_deref())?
    {
        remember_result_snapshot(&app, PinnedResultPayload::from(&record));
        return Ok(TextTranslationResponse::Saved(record));
    }
    Ok(TextTranslationResponse::Pending(result))
}

/// 只有无请求编号的旧入口需要立即保存，异步工作区请求等前端校验后再写入。
fn save_uncontrolled_translation(
    state: &AppState,
    result: &TranslationResult,
    request_id: Option<&str>,
) -> Result<Option<HistoryRecord>> {
    if request_id.is_some() {
        return Ok(None);
    }
    save_translation(state, result, None).map(Some)
}

/// 让原生和工作区翻译共用同一份词典及 OCR 行数据。
fn save_translation(
    state: &AppState,
    result: &TranslationResult,
    request_id: Option<&str>,
) -> Result<HistoryRecord> {
    state
        .history
        .lock()
        .map_err(|err| Error::History(err.to_string()))?
        .insert_translation(
            result.clone().into_history_record(),
            &result.dictionary_entries,
            &result.text_lines,
            request_id,
        )
}

/// 确认工作区当前结果并更新固钉窗口。旧调用只同步已有记录的快照。
#[tauri::command]
#[allow(dead_code)]
fn publish_result_snapshot(
    app: AppHandle,
    state: State<'_, AppState>,
    snapshot: TranslationResult,
    request_id: Option<String>,
    save_only: Option<bool>,
) -> Result<()> {
    confirm_workspace_result(
        state.inner(),
        &snapshot,
        request_id.as_deref(),
        save_only.unwrap_or_default(),
        |payload| remember_result_snapshot(&app, payload),
    )
}

/// 固钉窗口跟随当前已确认译文。写入失败时保留该译文，保存重试只操作历史数据库。
fn confirm_workspace_result(
    state: &AppState,
    snapshot: &TranslationResult,
    request_id: Option<&str>,
    save_only: bool,
    publish: impl FnOnce(PinnedResultPayload),
) -> Result<()> {
    if !save_only {
        publish(PinnedResultPayload::from(snapshot));
    }
    if let Some(id) = request_id {
        save_translation(state, snapshot, Some(id))?;
    }
    Ok(())
}

#[tauri::command]
#[allow(dead_code)]
async fn translate_current_selection(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<HistoryRecord> {
    let record = translate_current_selection_inner(state.inner()).await?;
    emit_selection_record(&app, &record);
    Ok(record)
}

#[tauri::command]
#[allow(dead_code)]
async fn retranslate_result_text(
    app: AppHandle,
    state: State<'_, AppState>,
    source: String,
    source_text: String,
    target_lang: Option<String>,
) -> Result<HistoryRecord> {
    let source = parse_history_source(&source)?;
    let record =
        retranslate_result_text_inner(state.inner(), source, source_text, target_lang).await?;
    match record.source {
        HistorySource::Text | HistorySource::Selection => emit_selection_record(&app, &record),
        HistorySource::Screenshot | HistorySource::Image => {
            emit_result_translation(&app, &history_record_to_translation_result(&record))
        }
    }
    Ok(record)
}

/// 使用本次请求的语言翻译图片，受控请求不自动广播迟到结果。
#[tauri::command]
#[allow(dead_code, clippy::too_many_arguments)]
async fn translate_image_base64(
    app: AppHandle,
    state: State<'_, AppState>,
    base64_png: String,
    bbox: Option<snaptext_core::ocr::BBox>,
    preprocess_options: Option<ImagePreprocessOptions>,
    target_lang: Option<String>,
    source_lang: Option<String>,
    request_id: Option<String>,
) -> Result<TranslationResult> {
    let result = prepare_base64_image_translation(
        state.inner(),
        base64_png,
        HistorySource::Image,
        bbox,
        preprocess_options,
        target_lang,
        source_lang,
    )
    .await?;
    if save_uncontrolled_translation(state.inner(), &result, request_id.as_deref())?.is_some() {
        emit_result_translation(&app, &result);
    }
    Ok(result)
}

#[tauri::command]
#[allow(dead_code)]
async fn translate_screenshot_base64(
    app: AppHandle,
    state: State<'_, AppState>,
    base64_png: String,
) -> Result<TranslationResult> {
    let result = translate_screenshot_base64_inner(state.inner(), base64_png).await?;
    emit_result_translation(&app, &result);
    Ok(result)
}

#[tauri::command]
#[allow(dead_code)]
async fn translate_screenshot_region(
    app: AppHandle,
    state: State<'_, AppState>,
    bbox: snaptext_core::ocr::BBox,
) -> Result<TranslationResult> {
    let result = translate_screenshot_region_inner(state.inner(), bbox).await?;
    emit_result_translation(&app, &result);
    Ok(result)
}

#[tauri::command]
#[allow(dead_code)]
async fn ocr_image_region(
    state: State<'_, AppState>,
    base64_png: String,
    bbox: snaptext_core::ocr::BBox,
    preprocess_options: Option<ImagePreprocessOptions>,
) -> Result<OcrTextResult> {
    ocr_image_region_with_options_inner(state.inner(), base64_png, bbox, preprocess_options).await
}

#[tauri::command]
#[allow(dead_code)]
async fn ocr_screenshot_region(
    state: State<'_, AppState>,
    bbox: snaptext_core::ocr::BBox,
) -> Result<OcrTextResult> {
    ocr_screenshot_region_inner(state.inner(), bbox).await
}

/// 识别当前截图会话的选区，发出结果时再次核对截图会话和翻译偏好。
#[tauri::command]
#[allow(dead_code)]
async fn ocr_overlay_selection(
    app: AppHandle,
    state: State<'_, AppState>,
    bbox: snaptext_core::ocr::BBox,
    translate_after_ocr: Option<bool>,
    session_id: Option<String>,
) -> Result<OcrTextResult> {
    let session = overlay_session_for_request(state.inner(), session_id.as_deref())?;
    hide_overlay_window(&app)?;
    restore_main_window_if_needed(&app, session.restore_main_window)?;

    let mode = translate_after_ocr.or(session.screenshot.translate_after_ocr);
    let should_translate = should_translate_screenshot(state.inner(), mode);
    let result = ocr_overlay_selection_inner(state.inner(), &session.screenshot, bbox).await?;
    if overlay_session_is_current(state.inner(), &session.screenshot.session_id)? {
        emit_overlay_ocr(
            &app,
            &session.screenshot.session_id,
            result.clone(),
            bbox,
            should_translate && should_translate_screenshot(state.inner(), mode),
            mode,
        );
    }
    Ok(result)
}

#[tauri::command]
#[allow(dead_code)]
async fn translate_overlay_selection(
    app: AppHandle,
    state: State<'_, AppState>,
    bbox: snaptext_core::ocr::BBox,
) -> Result<TranslationResult> {
    let result = translate_overlay_selection_inner(state.inner(), bbox).await?;
    let event = OverlayTranslationPayload {
        result: result.clone(),
        region: bbox,
    };
    if let Err(err) = app.emit_to(
        MAIN_WINDOW_LABEL,
        overlay_translation_event(),
        event.clone(),
    ) {
        tracing::warn!(error = %err, "failed to emit overlay translation result");
    }
    emit_result_translation(&app, &result);
    Ok(result)
}

/// Closes the requesting overlay without clearing a newer screenshot that replaced it.
#[tauri::command]
#[allow(dead_code)]
fn close_overlay(
    app: AppHandle,
    state: State<'_, AppState>,
    session_id: Option<String>,
) -> Result<()> {
    let Some(restore_main_window) = finish_overlay_session(state.inner(), session_id.as_deref())?
    else {
        return Ok(());
    };
    hide_overlay_window(&app)?;
    restore_main_window_if_needed(&app, restore_main_window)
}

#[tauri::command]
#[allow(dead_code)]
fn pin_result_window(app: AppHandle, snapshot: Option<PinnedResultPayload>) -> Result<()> {
    if let Some(snapshot) = snapshot {
        // The caller owns the current editing state; prefer it over a stale native snapshot.
        remember_result_snapshot(&app, snapshot);
    }
    let dock = app
        .try_state::<AppState>()
        .and_then(|state| {
            state
                .config
                .read()
                .ok()
                .map(|config| config.ui.result_panel_dock.clone())
        })
        .unwrap_or(snaptext_core::config::ResultPanelDock::Cursor);
    show_result_window(&app, dock)?;
    #[cfg(not(test))]
    if let Some(state) = app.try_state::<AppState>() {
        state
            .result_window_pinned
            .store(true, std::sync::atomic::Ordering::Release);
    }
    emit_result_window_state(&app, true)?;
    if let Some(snapshot) = app.try_state::<AppState>().and_then(|state| {
        state
            .result_snapshot
            .lock()
            .ok()
            .and_then(|snapshot| snapshot.clone())
    }) {
        remember_result_snapshot(&app, snapshot);
    }
    Ok(())
}

#[tauri::command]
#[allow(dead_code)]
fn unpin_result_window(app: AppHandle) -> Result<()> {
    #[cfg(not(test))]
    if let Some(state) = app.try_state::<AppState>() {
        state
            .result_window_pinned
            .store(false, std::sync::atomic::Ordering::Release);
    }
    clear_main_window_foreground_pulse(&app)?;
    hide_result_window(&app)?;
    emit_result_window_state(&app, false)?;
    Ok(())
}

/// 为原生单元测试保留普通文本调用入口及空 OCR 元信息。
#[cfg(test)]
async fn translate_text_inner(
    state: &AppState,
    text: String,
    target_lang: Option<String>,
    source_lang: Option<String>,
) -> Result<HistoryRecord> {
    translate_text_with_source_inner(
        state,
        text,
        HistorySource::Text,
        target_lang,
        source_lang,
        Vec::new(),
    )
    .await
}

/// 将划词原文交给统一翻译入口并保存划词来源。
async fn translate_selection_inner(state: &AppState, text: String) -> Result<HistoryRecord> {
    let text = normalize_selection_text_for_translation(text)?;

    translate_text_with_source_inner(
        state,
        text,
        HistorySource::Selection,
        None,
        None,
        Vec::new(),
    )
    .await
}

/// 按实际来源保存文字翻译，并将 OCR 与词典元信息一起持久化。
async fn translate_text_with_source_inner(
    state: &AppState,
    text: String,
    source: HistorySource,
    target_lang: Option<String>,
    source_lang: Option<String>,
    text_lines: Vec<TextLine>,
) -> Result<HistoryRecord> {
    // 兼容旧的非工作台文本调用约定。
    let text = if source == HistorySource::Text {
        text.trim().to_owned()
    } else {
        text
    };
    let result =
        prepare_text_translation(state, text, source, target_lang, source_lang, text_lines).await?;
    save_translation(state, &result, None)
}

/// 只计算翻译结果，允许工作区丢弃已经取消或被新原文替代的请求。
async fn prepare_text_translation(
    state: &AppState,
    text: String,
    source: HistorySource,
    target_lang: Option<String>,
    source_lang: Option<String>,
    text_lines: Vec<TextLine>,
) -> Result<TranslationResult> {
    // 工作台的原文用于收藏和行定位，只检查空白，不重排用户已经校对过的内容。
    if text.trim().is_empty() {
        return Err(Error::Translate("selected text cannot be empty".to_owned()));
    }

    let translator = {
        state
            .translator
            .read()
            .map_err(|err| Error::Translate(err.to_string()))?
            .clone()
    };
    let target_lang = target_lang
        .map(|value| Lang(value.trim().to_owned()))
        .filter(|value| !value.0.is_empty())
        .unwrap_or_else(|| {
            state
                .config
                .read()
                .map(|config| config.target_lang.clone())
                .unwrap_or_else(|_| Lang("en".to_owned()))
        });
    let target_lang = resolve_auto_target_lang(&text, target_lang);
    ensure_supported_target_lang_for_translation(&target_lang)?;
    let source_lang = source_lang
        .map(|value| Lang(value.trim().to_owned()))
        .filter(|value| !value.0.is_empty() && value.0 != "auto");
    let request = TranslateRequest {
        texts: vec![text.clone()],
        source: source_lang,
        target: target_lang.clone(),
    };
    let translation = translate_first_for_history(state, translator, request).await?;

    Ok(TranslationResult {
        source,
        source_text: text,
        target_lang: target_lang.0,
        translated_text: translation.translated_text,
        dictionary_entries: translation.dictionary_entries,
        text_lines,
    })
}

fn ensure_supported_target_lang_for_translation(target_lang: &Lang) -> Result<()> {
    if target_lang.0.trim().is_empty() {
        return Err(Error::Config("target language cannot be empty".to_owned()));
    }
    Ok(())
}

struct HistoryTranslation {
    /// 翻译服务返回的首条完整译文。
    translated_text: String,
    /// 与译文一起返回的词典释义。
    dictionary_entries: Vec<DictionaryEntry>,
}

async fn translate_first_for_history(
    _state: &AppState,
    translator: TranslatorRegistry,
    request: TranslateRequest,
) -> Result<HistoryTranslation> {
    #[cfg(test)]
    if let Some(translated_text) = take_fake_translated_text(_state) {
        snaptext_core::translate::validate_translate_request(&request)?;
        return Ok(HistoryTranslation {
            translated_text,
            dictionary_entries: Vec::new(),
        });
    }

    let translation = translator.translate(request).await?;
    let translated_text = first_translated_text(&translation.translated_texts)?;
    Ok(HistoryTranslation {
        translated_text,
        dictionary_entries: translation.dictionary_entries,
    })
}

fn normalize_selection_text_for_translation(text: String) -> Result<String> {
    let text = normalize_selection_text(text);
    if text.is_empty() {
        return Err(Error::Translate("selected text cannot be empty".to_owned()));
    }
    if looks_like_garbled_selection(&text) {
        return Err(Error::Selection(
            "selected text could not be decoded correctly".to_owned(),
        ));
    }

    Ok(text)
}

/// 重新翻译原文，并在新历史记录中保留来源与词典结果。
async fn retranslate_result_text_inner(
    state: &AppState,
    source: HistorySource,
    source_text: String,
    target_lang: Option<String>,
) -> Result<HistoryRecord> {
    if source_text.trim().is_empty() {
        return Err(Error::Translate(
            "source text for retranslating cannot be empty".to_owned(),
        ));
    }

    let translator = {
        state
            .translator
            .read()
            .map_err(|err| Error::Translate(err.to_string()))?
            .clone()
    };
    let target_lang = target_lang
        .map(|value| Lang(value.trim().to_owned()))
        .filter(|value| !value.0.is_empty())
        .unwrap_or_else(|| {
            state
                .config
                .read()
                .map(|config| config.target_lang.clone())
                .unwrap_or_else(|_| Lang("en".to_owned()))
        });
    let target_lang = resolve_auto_target_lang(&source_text, target_lang);
    ensure_supported_target_lang_for_translation(&target_lang)?;
    let translation = translator
        .translate(TranslateRequest {
            texts: vec![source_text.clone()],
            source: None,
            target: target_lang.clone(),
        })
        .await?;
    let translated_text = first_translated_text(&translation.translated_texts)?;

    state
        .history
        .lock()
        .map_err(|err| Error::History(err.to_string()))?
        .insert_with_metadata(
            NewHistoryRecord {
                source,
                source_text,
                target_lang: target_lang.0,
                translated_text,
            },
            &translation.dictionary_entries,
            &[],
        )
}

async fn translate_current_selection_inner(state: &AppState) -> Result<HistoryRecord> {
    translate_optional_selection_inner(state, state.selection.current_selection().await?).await
}

/// 划词快捷键触发一次针对目标应用的授权检查和选区读取。
#[cfg(not(test))]
async fn current_selection_text_inner(state: &AppState) -> Result<SelectionTextPayload> {
    selection_text_payload_from_optional(state.selection.current_selection_with_prompt().await?)
}

fn selection_text_payload_from_optional(
    selection: Option<SelectionEvent>,
) -> Result<SelectionTextPayload> {
    let selection =
        selection.ok_or_else(|| Error::Selection("no selected text is available".to_owned()))?;
    let text = normalize_selection_text_for_translation(selection.text)?;
    Ok(SelectionTextPayload {
        text,
        app_bundle_id: selection.app_bundle_id,
    })
}

async fn translate_optional_selection_inner(
    state: &AppState,
    selection: Option<SelectionEvent>,
) -> Result<HistoryRecord> {
    let selection =
        selection.ok_or_else(|| Error::Selection("no selected text is available".to_owned()))?;
    translate_selection_inner(state, selection.text).await
}

/// Keeps the original image translation helper available to callers without crop options.
#[allow(dead_code)]
async fn translate_image_base64_inner(
    state: &AppState,
    base64_png: String,
) -> Result<TranslationResult> {
    translate_base64_image_inner(state, base64_png, HistorySource::Image, None, None).await
}

async fn translate_screenshot_base64_inner(
    state: &AppState,
    base64_png: String,
) -> Result<TranslationResult> {
    translate_base64_image_inner(state, base64_png, HistorySource::Screenshot, None, None).await
}

async fn translate_screenshot_region_inner(
    state: &AppState,
    bbox: snaptext_core::ocr::BBox,
) -> Result<TranslationResult> {
    let image = state.screencap.capture_region(bbox).await?;
    translate_dynamic_image_inner(
        state,
        DynamicImage::ImageRgba8(image),
        HistorySource::Screenshot,
    )
    .await
}

async fn translate_overlay_selection_inner(
    state: &AppState,
    bbox: snaptext_core::ocr::BBox,
) -> Result<TranslationResult> {
    let pending = {
        state
            .pending_overlay
            .lock()
            .map_err(|err| Error::Config(err.to_string()))?
            .clone()
    };
    let Some(session) = pending else {
        return Err(Error::Image(
            "no active screenshot overlay is available".to_owned(),
        ));
    };

    let image = png_payload_to_image(&session.screenshot.base64_png)?;
    let cropped = crop_image(&image, bbox)?;
    translate_dynamic_image_inner(state, cropped, HistorySource::Screenshot).await
}

/// Resolves the exact screenshot requested by a WebView before starting asynchronous work.
fn overlay_session_for_request(
    state: &AppState,
    session_id: Option<&str>,
) -> Result<OverlaySession> {
    let pending = state
        .pending_overlay
        .lock()
        .map_err(|err| Error::Config(err.to_string()))?;
    let session = pending
        .as_ref()
        .ok_or_else(|| Error::Image("no active screenshot overlay is available".to_owned()))?;
    if session_id.is_some_and(|id| id != session.screenshot.session_id) {
        return Err(Error::Image(
            "screenshot overlay session was replaced".to_owned(),
        ));
    }
    Ok(session.clone())
}

/// Checks ownership again after OCR so an older result cannot overwrite a newer capture.
fn overlay_session_is_current(state: &AppState, session_id: &str) -> Result<bool> {
    let pending = state
        .pending_overlay
        .lock()
        .map_err(|err| Error::Config(err.to_string()))?;
    Ok(pending
        .as_ref()
        .is_some_and(|session| session.screenshot.session_id == session_id))
}

/// Removes only the matching session and returns its main-window restoration policy.
fn finish_overlay_session(state: &AppState, session_id: Option<&str>) -> Result<Option<bool>> {
    let mut pending = state
        .pending_overlay
        .lock()
        .map_err(|err| Error::Config(err.to_string()))?;
    if let Some(expected) = session_id
        && !pending
            .as_ref()
            .is_some_and(|session| session.screenshot.session_id == expected)
    {
        return Ok(None);
    }
    Ok(Some(
        pending
            .take()
            .is_some_and(|session| session.restore_main_window),
    ))
}

/// Runs OCR against the captured snapshot rather than reading a potentially replaced session.
async fn ocr_overlay_selection_inner(
    state: &AppState,
    screenshot: &ScreenshotPayload,
    bbox: snaptext_core::ocr::BBox,
) -> Result<OcrTextResult> {
    let image = png_payload_to_image(&screenshot.base64_png)?;
    let cropped = crop_image(&image, bbox)?;
    ocr_dynamic_image_inner(state, cropped).await
}

/// Keeps the original image OCR helper available for native unit tests and callers without options.
#[allow(dead_code)]
async fn ocr_image_region_inner(
    state: &AppState,
    base64_png: String,
    bbox: snaptext_core::ocr::BBox,
) -> Result<OcrTextResult> {
    ocr_image_region_with_options_inner(state, base64_png, bbox, None).await
}

/// Runs OCR on an imported image region after applying an optional preprocessing profile.
async fn ocr_image_region_with_options_inner(
    state: &AppState,
    base64_png: String,
    bbox: snaptext_core::ocr::BBox,
    preprocess_options: Option<ImagePreprocessOptions>,
) -> Result<OcrTextResult> {
    let image = base64_image_to_dynamic_image(&base64_png)?;
    let cropped = crop_image(&image, bbox)?;
    let processed = preprocess_image(cropped, preprocess_options.as_ref())?;
    ocr_dynamic_image_inner(state, processed).await
}

async fn ocr_screenshot_region_inner(
    state: &AppState,
    bbox: snaptext_core::ocr::BBox,
) -> Result<OcrTextResult> {
    let image = state.screencap.capture_region(bbox).await?;
    ocr_dynamic_image_inner(state, DynamicImage::ImageRgba8(image)).await
}

/// 为未显式选择语言的原生图片入口保留配置默认值。
async fn translate_base64_image_inner(
    state: &AppState,
    base64_png: String,
    source: HistorySource,
    bbox: Option<snaptext_core::ocr::BBox>,
    preprocess_options: Option<ImagePreprocessOptions>,
) -> Result<TranslationResult> {
    let result = prepare_base64_image_translation(
        state,
        base64_png,
        source,
        bbox,
        preprocess_options,
        None,
        None,
    )
    .await?;
    save_translation(state, &result, None)?;
    Ok(result)
}

/// 解码图片后按请求语言执行 OCR 和翻译，由调用方决定保存时机。
async fn prepare_base64_image_translation(
    state: &AppState,
    base64_png: String,
    source: HistorySource,
    bbox: Option<snaptext_core::ocr::BBox>,
    preprocess_options: Option<ImagePreprocessOptions>,
    target_lang: Option<String>,
    source_lang: Option<String>,
) -> Result<TranslationResult> {
    let image = base64_image_to_dynamic_image(&base64_png)?;
    let image = if let Some(bbox) = bbox {
        crop_image(&image, bbox)?
    } else {
        image
    };
    let image = preprocess_image(image, preprocess_options.as_ref())?;
    prepare_image_translation(state, image, source, target_lang, source_lang).await
}

/// 为系统截图入口沿用配置中的语言设置。
async fn translate_dynamic_image_inner(
    state: &AppState,
    image: DynamicImage,
    source: HistorySource,
) -> Result<TranslationResult> {
    let result = prepare_image_translation(state, image, source, None, None).await?;
    save_translation(state, &result, None)?;
    Ok(result)
}

/// 统一使用显式语言或配置默认值翻译 OCR 原文。
async fn prepare_image_translation(
    state: &AppState,
    image: DynamicImage,
    source: HistorySource,
    target_lang: Option<String>,
    source_lang: Option<String>,
) -> Result<TranslationResult> {
    let target = {
        state
            .config
            .read()
            .map_err(|err| Error::Config(err.to_string()))?
            .target_lang
            .clone()
    };
    let translator = {
        state
            .translator
            .read()
            .map_err(|err| Error::Translate(err.to_string()))?
            .clone()
    };

    if matches!(source, HistorySource::Selection | HistorySource::Text) {
        return Err(Error::Image(
            "text sources cannot be translated from image data".to_owned(),
        ));
    }

    let ocr_result = ocr_dynamic_image_inner(state, image).await?;
    let request =
        image_translate_request(&ocr_result.source_text, target, target_lang, source_lang);
    let target = request.target.clone();
    let translation = translate_first_for_history(state, translator, request).await?;
    Ok(TranslationResult {
        source,
        source_text: ocr_result.source_text,
        translated_text: translation.translated_text,
        target_lang: target.0,
        text_lines: ocr_result.text_lines,
        dictionary_entries: translation.dictionary_entries,
    })
}

/// 显式语言优先于配置；自动源语言保持为空交给服务端识别。
fn image_translate_request(
    text: &str,
    default_target: Lang,
    target_lang: Option<String>,
    source_lang: Option<String>,
) -> TranslateRequest {
    let target = target_lang
        .map(|value| Lang(value.trim().to_owned()))
        .filter(|value| !value.0.is_empty())
        .unwrap_or(default_target);
    let source = source_lang
        .map(|value| Lang(value.trim().to_owned()))
        .filter(|value| !value.0.is_empty() && !value.0.eq_ignore_ascii_case("auto"));
    TranslateRequest {
        texts: vec![text.to_owned()],
        source,
        target: resolve_auto_target_lang(text, target),
    }
}

/// 校验最终选区后交给平台识别引擎，网络请求期间释放状态读锁。
async fn ocr_dynamic_image_inner(state: &AppState, image: DynamicImage) -> Result<OcrTextResult> {
    validate_decoded_image_dimensions(&image)?;
    let ocr = state
        .ocr
        .read()
        .map_err(|err| Error::Ocr(err.to_string()))?
        .clone();
    #[cfg(not(target_os = "macos"))]
    {
        ocr.recognize(image).await
    }
    #[cfg(target_os = "macos")]
    {
        model::recognize_macos(&ocr, &state.config, image).await
    }
}

#[cfg(test)]
fn set_fake_translated_text(state: &AppState, value: impl Into<String>) {
    *state
        .fake_translated_text
        .lock()
        .expect("fake translator lock") = Some(value.into());
}

#[cfg(test)]
fn take_fake_translated_text(state: &AppState) -> Option<String> {
    state
        .fake_translated_text
        .lock()
        .expect("fake translator lock")
        .take()
}

fn get_config_inner(state: &AppState) -> Result<AppConfig> {
    state
        .config
        .read()
        .map(|config| config.clone())
        .map_err(|err| Error::Config(err.to_string()))
}

/// Validates and prepares dependent services before replacing persisted runtime configuration.
fn update_config_inner(state: &AppState, config: AppConfig) -> Result<AppConfig> {
    let config = config.normalized_for_save();
    config.validate()?;
    let next_translator = translator_registry_for_config(&config)?;
    let next_ocr = model::desktop_ocr(&config, state.resource_dir.as_deref())?;

    let mut current = state
        .config
        .write()
        .map_err(|err| Error::Config(err.to_string()))?;
    let mut translator = state
        .translator
        .write()
        .map_err(|err| Error::Translate(err.to_string()))?;
    let mut ocr = state
        .ocr
        .write()
        .map_err(|err| Error::Ocr(err.to_string()))?;

    config.save(state.config_path.clone())?;
    *current = config.clone();
    *translator = next_translator;
    *ocr = next_ocr;

    Ok(config)
}

#[cfg(test)]
mod tests;
