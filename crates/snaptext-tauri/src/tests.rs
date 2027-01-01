use super::*;
use std::io::Cursor;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{ImageFormat, RgbaImage};
use model::resolve_model_dir;
use payload::{
    ImagePreprocessOptions, image_payload_base64_segment, max_base64_payload_chars,
    preprocess_image,
};
use snaptext_core::config::{CloseBehavior, ModelDir, TranslatorProvider};
use tray::{TRAY_HIDE, TRAY_QUIT, TRAY_SHOW, TrayAction, tray_action_for_id};

/// Verifies that unknown system-settings sections are rejected before any process launch.
#[test]
fn open_system_settings_rejects_unknown_section() {
    let err = open_system_settings_inner("unknown").expect_err("unknown settings section");
    assert!(
        err.to_string()
            .contains("unsupported system settings section")
    );
}

#[tokio::test]
async fn translate_selection_rejects_empty_text() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");

    let err = translate_selection_inner(&state, "   ".to_owned())
        .await
        .expect_err("empty error");

    assert!(err.to_string().contains("selected text cannot be empty"));
}

#[tokio::test]
async fn translate_text_rejects_empty_text() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");

    let err = translate_text_inner(&state, "   ".to_owned(), None, None)
        .await
        .expect_err("empty text");

    assert!(err.to_string().contains("selected text cannot be empty"));
}

#[tokio::test]
async fn translate_text_rejects_oversized_text_before_provider_call() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");

    let err = translate_text_inner(
        &state,
        "a".repeat(snaptext_core::translate::MAX_TRANSLATE_TEXT_CHARS + 1),
        None,
        None,
    )
    .await
    .expect_err("oversized text");

    assert!(err.to_string().contains("translation text is too long"));
}

#[tokio::test]
async fn translate_text_writes_text_history_source() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");
    set_fake_translated_text(&state, "bonjour");

    let record = translate_text_inner(&state, " hello ".to_owned(), None, None)
        .await
        .expect("translated text record");

    assert_eq!(record.source, HistorySource::Text);
    assert_eq!(record.source_text, "hello");
    assert_eq!(record.translated_text, "bonjour");
    assert_eq!(
        state
            .history
            .lock()
            .expect("history lock")
            .recent(1)
            .expect("recent history")
            .first()
            .expect("history record")
            .source,
        HistorySource::Text
    );
}

#[tokio::test]
async fn translate_text_auto_target_resolves_chinese_input_to_english() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");
    set_fake_translated_text(&state, "hello");

    let record = translate_text_inner(&state, " 你好 ".to_owned(), Some("auto".to_owned()), None)
        .await
        .expect("translated text record");

    assert_eq!(record.target_lang, "en");
}

#[tokio::test]
async fn translate_text_auto_target_resolves_english_input_to_chinese() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");
    set_fake_translated_text(&state, "你好");

    let record = translate_text_inner(&state, " hello ".to_owned(), Some("auto".to_owned()), None)
        .await
        .expect("translated text record");

    assert_eq!(record.target_lang, "zh_cn");
}

#[test]
fn normalize_selection_text_for_translation_removes_control_edges() {
    let text = normalize_selection_text_for_translation("\0 hello\r\nworld \t".to_owned())
        .expect("normalized text");

    assert_eq!(text, "hello\nworld");
    assert!(!text.contains('\0'));
}

#[test]
fn normalize_selection_text_for_translation_rejects_empty_text() {
    let err =
        normalize_selection_text_for_translation("\0\r\n\t ".to_owned()).expect_err("empty text");

    assert!(err.to_string().contains("selected text cannot be empty"));
}

#[test]
fn normalize_selection_text_for_translation_rejects_garbled_text() {
    let err = normalize_selection_text_for_translation(
        "??? API ???????????? AI ???????? OpenAI ?? � ???? base URL ?????".to_owned(),
    )
    .expect_err("garbled selection");

    assert!(
        err.to_string()
            .contains("selected text could not be decoded correctly")
    );
}

#[tokio::test]
async fn translate_selection_reports_provider_errors() {
    let mut config = AppConfig::default();
    config.translator.provider = TranslatorProvider::DeepL;
    let state = AppState::new(config, HistoryStore::in_memory().expect("history store"))
        .expect("app state");

    let err = translate_selection_inner(&state, "hello".to_owned())
        .await
        .expect_err("missing API key");

    assert!(err.to_string().contains("API key is required"));
}

#[tokio::test]
async fn translate_selection_rejects_oversized_text_before_provider_call() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");

    let err = translate_selection_inner(
        &state,
        "a".repeat(snaptext_core::translate::MAX_TRANSLATE_TEXT_CHARS + 1),
    )
    .await
    .expect_err("oversized selection text");

    assert!(err.to_string().contains("translation text is too long"));
}

#[tokio::test]
async fn translate_current_selection_reports_missing_selection() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");

    let err = translate_optional_selection_inner(&state, None)
        .await
        .expect_err("missing selection");

    assert!(err.to_string().contains("no selected text is available"));
}

#[test]
fn selection_text_payload_normalizes_selected_text() {
    let payload = selection_text_payload_from_optional(Some(SelectionEvent {
        text: "\0 hello \r\n world \t".to_owned(),
        app_bundle_id: Some("com.example.editor".to_owned()),
    }))
    .expect("selection payload");

    assert_eq!(payload.text, "hello\nworld");
    assert_eq!(payload.app_bundle_id.as_deref(), Some("com.example.editor"));
}

/// 两套系统授权界面都要明确指出应在哪一步选择 SnapText。
#[test]
fn selection_permission_guidance_matches_the_system_picker() {
    let per_app = events::selection_permission_message(true);
    assert!(per_app.contains("系统与 App 保护覆盖"));
    assert!(per_app.contains("文字所在的应用"));
    assert!(events::selection_permission_message(false).contains("辅助功能"));
}

/// 缺少权限与没有选中文字应提供不同的操作提示。
#[test]
fn selection_failure_message_separates_permission_and_empty_selection() {
    let permission_message = selection_failure_message(&Error::Selection(
        "Accessibility permission is required before reading selected text".to_owned(),
    ));
    assert!(permission_message.contains("系统设置"));
    assert!(permission_message.contains("SnapText"));
    assert!(!permission_message.contains("未读取到选中文本"));

    let empty_message = selection_failure_message(&Error::Selection(
        "no selected text is available".to_owned(),
    ));
    assert!(empty_message.contains("请先选中文本"));
    assert!(!empty_message.contains("系统设置"));
}

#[tokio::test]
async fn retranslate_result_text_rejects_empty_source_text() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");

    let err =
        retranslate_result_text_inner(&state, HistorySource::Selection, "   ".to_owned(), None)
            .await
            .expect_err("empty source text");

    assert!(
        err.to_string()
            .contains("source text for retranslating cannot be empty")
    );
}

#[tokio::test]
async fn retranslate_result_text_rejects_oversized_source_text_before_provider_call() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");

    let err = retranslate_result_text_inner(
        &state,
        HistorySource::Selection,
        "a".repeat(snaptext_core::translate::MAX_TRANSLATE_TEXT_CHARS + 1),
        None,
    )
    .await
    .expect_err("oversized source text");

    assert!(err.to_string().contains("translation text is too long"));
}

/// 原生截图和截图窗口都遵循自动翻译设置，临时选择不会改动下次截图的默认值。
#[test]
fn screenshot_mode_follows_config_unless_overridden() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");
    for enabled in [false, true] {
        state.config.write().expect("config").ui.auto_translate = enabled;
        assert_eq!(
            should_translate_screenshot(&state, Some(!enabled)),
            !enabled
        );
        assert_eq!(should_translate_screenshot(&state, None), enabled);
    }
}

#[test]
fn update_config_persists_and_rebuilds_state() {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let config_path = tempdir.path().join("config.yaml");
    let mut config = AppConfig::default();
    config.target_lang.0 = "ja".to_owned();
    let state = AppState::with_config_path(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
        Some(config_path.clone()),
    )
    .expect("app state");

    let updated = update_config_inner(&state, config.clone()).expect("updated config");
    let loaded = AppConfig::load_or_default(Some(config_path)).expect("loaded config");

    assert_eq!(updated.target_lang.0, "ja");
    assert_eq!(loaded.target_lang.0, "ja");
    assert_eq!(get_config_inner(&state).expect("state config"), config);
}

/// Verifies that changing the close policy is persisted and applied to runtime state.
#[test]
fn update_config_persists_close_behavior() {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let config_path = tempdir.path().join("config.yaml");
    let mut config = AppConfig::default();
    config.ui.close_behavior = CloseBehavior::Hide;
    let state = AppState::with_config_path(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
        Some(config_path.clone()),
    )
    .expect("app state");

    let updated = update_config_inner(&state, config).expect("updated config");
    let loaded = AppConfig::load_or_default(Some(config_path)).expect("loaded config");

    assert_eq!(updated.ui.close_behavior, CloseBehavior::Hide);
    assert_eq!(loaded.ui.close_behavior, CloseBehavior::Hide);
    assert_eq!(
        get_config_inner(&state)
            .expect("state config")
            .ui
            .close_behavior,
        CloseBehavior::Hide
    );
}

/// 验证切换服务立即更新桌面翻译路由，并能在重新加载配置后保持选择。
#[test]
fn index_translate_is_applied_to_runtime_and_restored_after_restart() {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let config_path = tempdir.path().join("config.yaml");
    let state = AppState::with_config_path(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
        Some(config_path.clone()),
    )
    .expect("app state");
    let mut config = get_config_inner(&state).expect("default config");
    assert_eq!(
        config.translator.provider,
        TranslatorProvider::SnapTextCloud
    );
    config.translator.provider = TranslatorProvider::IndexTranslate;
    let updated = update_config_inner(&state, config).expect("update config");
    assert_eq!(
        updated.translator.provider,
        TranslatorProvider::IndexTranslate
    );
    assert_eq!(
        state.translator.read().expect("translator").provider(),
        &TranslatorProvider::IndexTranslate
    );

    let yaml = std::fs::read_to_string(&config_path).expect("saved config");
    assert!(yaml.contains("provider: index_translate"));
    let restored = AppConfig::load_or_default(Some(config_path)).expect("restored config");
    let registry = translator_registry_for_config(&restored).expect("restored registry");
    assert_eq!(registry.provider(), &TranslatorProvider::IndexTranslate);

    let mut config = restored;
    config.translator.provider = TranslatorProvider::SnapTextCloud;
    update_config_inner(&state, config).expect("switch back to cloud");
    assert_eq!(
        state.translator.read().expect("translator").provider(),
        &TranslatorProvider::SnapTextCloud
    );
}

#[test]
fn app_state_migrates_removed_translator_providers() {
    let mut config = AppConfig::default();
    config.translator.provider = TranslatorProvider::LocalHttp;
    let state = AppState::new(config, HistoryStore::in_memory().expect("history store"))
        .expect("app state");

    assert_eq!(
        get_config_inner(&state)
            .expect("state config")
            .translator
            .provider,
        TranslatorProvider::SnapTextCloud
    );
}

#[test]
fn update_config_normalizes_saved_and_runtime_values() {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let config_path = tempdir.path().join("config.yaml");
    let mut config = AppConfig::default();
    config.target_lang.0 = " ja ".to_owned();
    config.hotkeys.screenshot = " CmdOrCtrl+Shift+T ".to_owned();
    config.hotkeys.selection = " Alt+F8 ".to_owned();
    config.translator.openai_compatible.api_key = Some(" sk-test ".to_owned());
    config.translator.openai_compatible.model = " gpt-test ".to_owned();
    config.translator.deepl.api_key = Some("   ".to_owned());
    config.ocr.model_dir = ModelDir::Custom(std::path::PathBuf::from(" ./models "));
    let state = AppState::with_config_path(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
        Some(config_path.clone()),
    )
    .expect("app state");

    let updated = update_config_inner(&state, config).expect("updated config");
    let loaded = AppConfig::load_or_default(Some(config_path)).expect("loaded config");

    assert_eq!(updated.target_lang.0, "ja");
    assert_eq!(updated.hotkeys.selection, "Alt+F8");
    assert_eq!(
        updated.translator.openai_compatible.api_key.as_deref(),
        Some("sk-test")
    );
    assert_eq!(updated.translator.openai_compatible.model, "gpt-test");
    assert_eq!(updated.translator.deepl.api_key, None);
    assert_eq!(
        updated.ocr.model_dir,
        ModelDir::Custom(std::path::PathBuf::from("./models"))
    );
    assert_eq!(loaded, updated);
    assert_eq!(get_config_inner(&state).expect("state config"), updated);
}

#[test]
fn update_config_rejects_duplicate_hotkeys_without_replacing_state() {
    let tempdir = tempfile::tempdir().expect("tempdir");
    let config_path = tempdir.path().join("config.yaml");
    let original = AppConfig::default();
    let mut invalid = original.clone();
    invalid.hotkeys.selection = invalid.hotkeys.screenshot.clone();
    let state = AppState::with_config_path(
        original.clone(),
        HistoryStore::in_memory().expect("history store"),
        Some(config_path.clone()),
    )
    .expect("app state");

    let err = update_config_inner(&state, invalid).expect_err("duplicate hotkeys");

    assert!(
        err.to_string()
            .contains("screenshot and selection hotkeys must be different")
    );
    assert_eq!(get_config_inner(&state).expect("state config"), original);
    assert!(!config_path.exists());
}

#[test]
fn bundled_model_dir_defaults_to_development_models_path() {
    let config = AppConfig::default();

    assert_eq!(
        resolve_model_dir(&config, None),
        std::path::Path::new("models")
    );
}

#[test]
fn bundled_model_dir_uses_packaged_resource_dir_when_available() {
    let config = AppConfig::default();
    let resource_dir = std::path::Path::new("/tmp/snaptext-resources");

    assert_eq!(
        resolve_model_dir(&config, Some(resource_dir)),
        resource_dir.join("models")
    );
}

#[tokio::test]
async fn translate_image_base64_rejects_invalid_image_data() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");

    let err = translate_image_base64_inner(&state, "not-image".to_owned())
        .await
        .expect_err("invalid image");

    assert!(err.to_string().contains("image failed"));
}

#[tokio::test]
async fn translate_screenshot_region_rejects_empty_region_before_ocr() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");

    let err = translate_screenshot_region_inner(
        &state,
        snaptext_core::ocr::BBox {
            x: 0,
            y: 0,
            width: 0,
            height: 10,
        },
    )
    .await
    .expect_err("empty region");

    assert!(err.to_string().contains("capture region cannot be empty"));
}

#[test]
fn tray_action_ids_map_to_expected_actions() {
    assert_eq!(tray_action_for_id(TRAY_SHOW), Some(TrayAction::Show));
    assert_eq!(tray_action_for_id(TRAY_HIDE), Some(TrayAction::Hide));
    assert_eq!(tray_action_for_id(TRAY_QUIT), Some(TrayAction::Quit));
    assert_eq!(tray_action_for_id("unknown"), None);
}

#[test]
fn parse_history_source_maps_supported_values() {
    assert_eq!(
        parse_history_source("text").expect("text source"),
        HistorySource::Text
    );
    assert_eq!(
        parse_history_source("selection").expect("selection source"),
        HistorySource::Selection
    );
    assert_eq!(
        parse_history_source("screenshot").expect("screenshot source"),
        HistorySource::Screenshot
    );
    assert_eq!(
        parse_history_source("image").expect("image source"),
        HistorySource::Image
    );
}

#[test]
fn parse_history_source_trims_command_boundary_input() {
    assert_eq!(
        parse_history_source(" \nselection\t").expect("selection source"),
        HistorySource::Selection
    );
}

#[test]
fn parse_history_source_rejects_unknown_value() {
    let err = parse_history_source("unknown").expect_err("unsupported source");

    assert!(err.to_string().contains("unsupported history source"));
}

/// 历史结果转换应保留原文、来源和目标语言。
#[test]
fn history_record_to_translation_result_preserves_snapshot_fields() {
    let record = HistoryRecord {
        id: 42,
        created_at: 1_789_000_000,
        source: HistorySource::Screenshot,
        source_text: String::from("hello\nworld"),
        target_lang: String::from("ja"),
        translated_text: String::from("konnichiwa\nsekai"),
        dictionary_entries: Vec::new(),
        text_lines: Vec::new(),
    };

    let result = history_record_to_translation_result(&record);

    assert_eq!(result.source, HistorySource::Screenshot);
    assert_eq!(result.source_text, "hello\nworld");
    assert_eq!(result.target_lang, "ja");
    assert_eq!(result.translated_text, "konnichiwa\nsekai");
    assert!(result.text_lines.is_empty());
}

#[test]
fn overlay_translation_payload_preserves_result_and_region() {
    let result = TranslationResult {
        source: HistorySource::Screenshot,
        source_text: String::from("hello"),
        translated_text: String::from("bonjour"),
        target_lang: String::from("fr"),
        text_lines: Vec::new(),
        dictionary_entries: Vec::new(),
    };
    let region = snaptext_core::ocr::BBox {
        x: 10,
        y: 20,
        width: 200,
        height: 80,
    };

    let payload = OverlayTranslationPayload {
        result: result.clone(),
        region,
    };

    assert_eq!(payload.result, result);
    assert_eq!(payload.region, region);
}

#[test]
fn result_window_state_targets_include_main_window_only() {
    assert_eq!(result_window_state_targets(), [MAIN_WINDOW_LABEL]);
}

/// Verifies screenshot pixels, metadata, and distinct asynchronous session identities.
#[test]
fn screenshot_payload_encodes_png_metadata() {
    let image = RgbaImage::new(2, 3);

    let payload = ScreenshotPayload::from_image(image).expect("screenshot payload");

    assert_eq!(payload.meta.width, 2);
    assert_eq!(payload.meta.height, 3);
    assert!(!payload.base64_png.is_empty());
    let next = ScreenshotPayload::from_image(RgbaImage::new(2, 3)).expect("next screenshot");
    assert_ne!(payload.session_id, next.session_id);
}

/// Rejects obsolete overlay requests and keeps their completion from clearing a newer capture.
#[test]
fn overlay_session_rejects_stale_ocr_and_close_requests() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history store"),
    )
    .expect("app state");
    let previous = ScreenshotPayload::from_image(RgbaImage::new(2, 3)).expect("old screenshot");
    let current = ScreenshotPayload::from_image(RgbaImage::new(2, 3)).expect("new screenshot");
    *state.pending_overlay.lock().expect("overlay lock") = Some(OverlaySession {
        screenshot: current.clone(),
        restore_main_window: true,
    });

    assert!(overlay_session_for_request(&state, Some(&previous.session_id)).is_err());
    assert!(!overlay_session_is_current(&state, &previous.session_id).expect("old ownership"));
    assert_eq!(
        finish_overlay_session(&state, Some(&previous.session_id)).expect("stale close"),
        None
    );
    assert_eq!(
        overlay_session_for_request(&state, Some(&current.session_id))
            .expect("current session")
            .screenshot,
        current
    );
    assert_eq!(
        finish_overlay_session(&state, Some(&current.session_id)).expect("current close"),
        Some(true)
    );
    assert!(!overlay_session_is_current(&state, &current.session_id).expect("closed ownership"));
    assert!(overlay_session_for_request(&state, None).is_err());
}

/// Verifies that the image profile applies grayscale, contrast, rotation, scaling, and sharpening together.
#[test]
fn image_preprocess_applies_bounded_transformations() {
    let image = image::DynamicImage::ImageRgba8(RgbaImage::from_pixel(
        4,
        2,
        image::Rgba([80, 120, 160, 255]),
    ));
    let options = ImagePreprocessOptions {
        scale: 2.0,
        grayscale: true,
        contrast: 1.2,
        sharpen: true,
        rotation: 90,
    };

    let processed = preprocess_image(image, Some(&options)).expect("processed image");

    assert_eq!((processed.width(), processed.height()), (4, 8));
    let rgb = processed.to_rgb8();
    let pixel = rgb.get_pixel(0, 0);
    assert_eq!(pixel[0], pixel[1]);
    assert_eq!(pixel[1], pixel[2]);
}

/// Verifies that unsafe preprocessing values are rejected before image allocation.
#[test]
fn image_preprocess_rejects_invalid_options() {
    let image = image::DynamicImage::ImageRgba8(RgbaImage::new(2, 2));
    let invalid_scale = ImagePreprocessOptions {
        scale: 0.1,
        ..ImagePreprocessOptions::default()
    };
    let invalid_rotation = ImagePreprocessOptions {
        rotation: 45,
        ..ImagePreprocessOptions::default()
    };

    assert!(
        preprocess_image(image.clone(), Some(&invalid_scale))
            .expect_err("invalid scale")
            .to_string()
            .contains("scale must be between")
    );
    assert!(
        preprocess_image(image, Some(&invalid_rotation))
            .expect_err("invalid rotation")
            .to_string()
            .contains("rotation must be 0, 90, 180, or 270")
    );
}

#[test]
fn image_payload_base64_segment_accepts_raw_or_data_url_payloads() {
    assert_eq!(
        image_payload_base64_segment("  aGVsbG8=  ").expect("raw payload"),
        "aGVsbG8="
    );
    assert_eq!(
        image_payload_base64_segment("data:image/png;base64, aGVsbG8= ").expect("data URL"),
        "aGVsbG8="
    );
    assert_eq!(
        image_payload_base64_segment("data:image/jpeg;charset=utf-8;base64, aGVsbG8= ")
            .expect("jpeg data URL"),
        "aGVsbG8="
    );
    assert_eq!(
        image_payload_base64_segment("data:image/webp;BASE64,aGVsbG8=").expect("webp data URL"),
        "aGVsbG8="
    );
}

#[test]
fn image_payload_base64_segment_rejects_invalid_data_urls() {
    let missing_payload =
        image_payload_base64_segment("data:image/png;base64").expect_err("missing payload");
    let not_base64 =
        image_payload_base64_segment("data:image/png,abc").expect_err("missing base64 marker");
    let unsupported_media_type = image_payload_base64_segment("data:text/plain;base64,abc")
        .expect_err("unsupported media type");
    let missing_media_type =
        image_payload_base64_segment("data:;base64,abc").expect_err("missing media type");

    assert!(
        missing_payload
            .to_string()
            .contains("image data URL is missing base64 payload")
    );
    assert!(
        not_base64
            .to_string()
            .contains("image data URL must be base64 encoded")
    );
    assert!(
        unsupported_media_type
            .to_string()
            .contains("media type `text/plain` is not supported")
    );
    assert!(
        missing_media_type
            .to_string()
            .contains("media type `` is not supported")
    );
}

#[test]
fn base64_image_loader_accepts_plan_image_formats() {
    for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
        let image =
            DynamicImage::ImageRgba8(RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255])));
        let mut bytes = Vec::new();
        image
            .write_to(&mut Cursor::new(&mut bytes), format)
            .expect("encode image");
        let payload = STANDARD.encode(bytes);

        let decoded = base64_image_to_dynamic_image(&payload).expect("decode image");

        assert_eq!(decoded.width(), 3);
        assert_eq!(decoded.height(), 2);
    }
}

/// 右半边为白色的横向像素按 EXIF 顺时针旋转后，白色必须落在竖图底部。
#[test]
fn jpeg_orientation_matches_preview_before_cropping() {
    use image::{ImageEncoder, Rgb, RgbImage, codecs::jpeg::JpegEncoder};

    let pixels = RgbImage::from_fn(32, 16, |x, _| Rgb([if x < 16 { 0 } else { 255 }; 3]));
    let mut bytes = Vec::new();
    let mut encoder = JpegEncoder::new(&mut bytes);
    // 小端 TIFF，唯一的 IFD 项是方向标签 0x0112，值 6 表示顺时针旋转 90 度。
    let exif = b"II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    encoder.set_exif_metadata(exif.to_vec()).expect("set EXIF");
    encoder.encode_image(&pixels).expect("encode JPEG");
    let payload = format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes));
    let image = base64_image_to_dynamic_image(&payload).expect("decode portrait");
    assert_eq!((image.width(), image.height()), (16, 32));
    let bottom = crop_image(
        &image,
        snaptext_core::ocr::BBox {
            x: 0,
            y: 24,
            width: 16,
            height: 8,
        },
    )
    .expect("crop bottom of portrait");
    assert_eq!((bottom.width(), bottom.height()), (16, 8));
    assert!(bottom.to_luma8().pixels().all(|pixel| pixel[0] > 240));
}

#[test]
fn base64_image_loader_rejects_non_plan_image_formats() {
    let payload = STANDARD.encode(b"GIF89a\x01\x00\x01\x00\x00\x00\x00");

    let err = base64_image_to_dynamic_image(&payload).expect_err("unsupported image format");

    assert!(err.to_string().contains("unsupported image format"));
    assert!(err.to_string().contains("PNG, JPEG, or WebP"));
}

#[test]
fn base64_image_loader_accepts_data_url_payload() {
    let image =
        DynamicImage::ImageRgba8(RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255])));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("encode image");
    let payload = format!("data:image/png;base64,{}", STANDARD.encode(bytes));

    let decoded = base64_image_to_dynamic_image(&payload).expect("decode data URL image");

    assert_eq!(decoded.width(), 3);
    assert_eq!(decoded.height(), 2);
}

#[test]
fn base64_image_loader_rejects_empty_payload() {
    let err = base64_image_to_dynamic_image("   ").expect_err("empty payload");

    assert!(err.to_string().contains("image payload cannot be empty"));
}

#[test]
fn base64_image_loader_rejects_oversized_payload_bytes() {
    let payload = "A".repeat(max_base64_payload_chars() + 1);

    let err = base64_image_to_dynamic_image(&payload).expect_err("oversized payload");

    assert!(err.to_string().contains("image payload is too large"));
}

#[test]
fn decoded_image_dimension_validation_rejects_oversized_images() {
    let image = DynamicImage::new_rgba8(6000, 5000);

    let err = validate_decoded_image_dimensions(&image).expect_err("oversized image");

    assert!(err.to_string().contains("image is too large"));
    assert!(err.to_string().contains("6000x5000"));
}

#[test]
fn crop_image_rejects_empty_or_out_of_bounds_regions() {
    let image = DynamicImage::ImageRgba8(RgbaImage::new(10, 10));

    let empty = crop_image(
        &image,
        snaptext_core::ocr::BBox {
            x: 0,
            y: 0,
            width: 0,
            height: 1,
        },
    )
    .expect_err("empty region");
    assert!(empty.to_string().contains("capture region cannot be empty"));

    let outside = crop_image(
        &image,
        snaptext_core::ocr::BBox {
            x: 20,
            y: 0,
            width: 1,
            height: 1,
        },
    )
    .expect_err("outside region");
    assert!(outside.to_string().contains("outside the screenshot"));
}

#[cfg(target_os = "macos")]
#[test]
fn mac_screenshot_selection_error_includes_status_or_stderr() {
    assert_eq!(
        mac_screenshot_selection_error(Some(1), b""),
        "screenshot selection produced no image; status=1"
    );
    assert_eq!(
        mac_screenshot_selection_error(Some(1), b"permission denied\n"),
        "screenshot selection failed: permission denied"
    );
}

/// 截图和划词走通用文字入口时，实际来源与 OCR 信息必须写入数据库。
#[tokio::test]
async fn translated_text_preserves_source_and_ocr_metadata_in_history() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history"),
    )
    .expect("state");
    let lines = vec![TextLine {
        text: "hello".into(),
        bbox: snaptext_core::ocr::BBox {
            x: 1,
            y: 2,
            width: 30,
            height: 10,
        },
        confidence: 0.6,
    }];
    for source in [HistorySource::Screenshot, HistorySource::Selection] {
        set_fake_translated_text(&state, "bonjour");
        let result = translate_text_with_source_inner(
            &state,
            "hello".into(),
            source.clone(),
            Some("fr".into()),
            None,
            lines.clone(),
        )
        .await
        .expect("translation");
        assert_eq!(result.source, source);
        assert_eq!(result.text_lines, lines);
        let restored = state
            .history
            .lock()
            .expect("history lock")
            .recent(1)
            .expect("history read");
        assert_eq!(restored[0].source, source);
        assert_eq!(restored[0].text_lines, lines);
        assert_eq!(
            history_record_to_translation_result(&restored[0]).text_lines,
            lines
        );
    }
}

/// 图片翻译必须使用本次明确选择的语言，而不是配置中的默认目标。
#[test]
fn image_translation_honors_explicit_languages() {
    let request = image_translate_request(
        "hello",
        Lang("auto".into()),
        Some("fr".into()),
        Some("en".into()),
    );
    assert_eq!(request.target, Lang("fr".into()));
    assert_eq!(request.source, Some(Lang("en".into())));
    let automatic =
        image_translate_request("hello", Lang("auto".into()), None, Some("auto".into()));
    assert_eq!(automatic.target, Lang("zh_cn".into()));
    assert!(automatic.source.is_none());
}

/// 取消和过期的响应无历史副作用，工作区确认后才保存，且重复确认只写一次。
#[tokio::test]
async fn controlled_translations_wait_for_workspace_confirmation() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history"),
    )
    .expect("state");
    set_fake_translated_text(&state, "苹果");
    let cancelled = prepare_text_translation(
        &state,
        "apple".into(),
        HistorySource::Text,
        Some("zh_cn".into()),
        None,
        Vec::new(),
    )
    .await
    .expect("pending translation");
    assert!(
        save_uncontrolled_translation(&state, &cancelled, Some("cancelled"))
            .unwrap()
            .is_none()
    );
    let image = TranslationResult {
        source: HistorySource::Image,
        source_text: "banana".into(),
        translated_text: "香蕉".into(),
        target_lang: "zh_cn".into(),
        dictionary_entries: Vec::new(),
        text_lines: vec![TextLine {
            text: "banana".into(),
            bbox: snaptext_core::ocr::BBox {
                x: 1,
                y: 2,
                width: 45,
                height: 12,
            },
            confidence: 0.8,
        }],
    };
    assert!(
        save_uncontrolled_translation(&state, &image, Some("accepted"))
            .unwrap()
            .is_none()
    );
    assert!(state.history.lock().unwrap().recent(10).unwrap().is_empty());
    let first = save_translation(&state, &image, Some("accepted")).unwrap();
    let retry = save_translation(&state, &image, Some("accepted")).unwrap();
    assert_eq!(first, retry);
    assert_eq!(first.text_lines, image.text_lines);
    assert_eq!(
        state.history.lock().unwrap().recent(10).unwrap(),
        vec![first]
    );
    let immediate = save_uncontrolled_translation(&state, &cancelled, None)
        .unwrap()
        .expect("legacy request");
    assert_eq!(immediate.source_text, "apple");
    assert_eq!(state.history.lock().unwrap().recent(10).unwrap().len(), 2);
}

/// 新版的待确认响应不携带虚构历史编号，旧版固钉窗口快照可省略 OCR 行。
#[test]
fn pending_translations_and_legacy_snapshots_are_compatible() {
    let legacy = serde_json::json!({
        "source": "text", "source_text": "hello", "translated_text": "你好", "target_lang": "zh_cn"
    });
    let result: TranslationResult = serde_json::from_value(legacy).expect("legacy snapshot");
    assert!(result.text_lines.is_empty());
    let pending =
        serde_json::to_value(TextTranslationResponse::Pending(result)).expect("pending response");
    assert!(pending.get("id").is_none());
    assert_eq!(pending["translated_text"], "你好");
    assert_eq!(pending["text_lines"], serde_json::json!([]));
}

/// 开始、失败、成功事件都应携带同一个截图会话，失败必须保留错误详情。
#[test]
fn overlay_ocr_events_serialize_their_session_context() {
    let region = snaptext_core::ocr::BBox {
        x: 1,
        y: 2,
        width: 30,
        height: 40,
    };
    let started = events::OverlayOcrStatusPayload {
        mode_override: None,
        session_id: "capture-1".into(),
        region,
        message: None,
    };
    let started_json = serde_json::to_value(&started).expect("started JSON");
    assert_eq!(started_json["session_id"], "capture-1");
    assert_eq!(started_json["region"]["width"], 30);
    assert!(started_json.get("message").is_none());
    let failed = events::OverlayOcrStatusPayload {
        message: Some("OCR did not detect any text".into()),
        ..started.clone()
    };
    let failed_json = serde_json::to_value(&failed).expect("failure JSON");
    assert_eq!(failed_json["session_id"], "capture-1");
    assert_eq!(failed_json["message"], "OCR did not detect any text");
    let completed = events::OverlayOcrPayload {
        session_id: started.session_id,
        result: OcrTextResult {
            source_text: "recognized".into(),
            text_lines: Vec::new(),
        },
        region,
        translate_after_ocr: true,
        mode_override: Some(true),
    };
    let completed_json = serde_json::to_value(&completed).expect("result JSON");
    assert_eq!(completed_json["session_id"], "capture-1");
    assert_eq!(completed_json["mode_override"], true);
    assert_eq!(completed_json["result"]["source_text"], "recognized");
    let mut missing_session = completed_json;
    missing_session
        .as_object_mut()
        .expect("object")
        .remove("session_id");
    assert!(serde_json::from_value::<events::OverlayOcrPayload>(missing_session).is_err());
}

/// 图片和文本入口的自动语言必须优先识别日语假名及韩文字母。
#[test]
fn mixed_script_targets_match_the_workspace() {
    for (text, expected) in [
        ("日本語です", "zh_cn"),
        ("韓國 한국어", "zh_cn"),
        ("你好", "en"),
        ("hello", "zh_cn"),
    ] {
        let request = image_translate_request(text, Lang("auto".into()), None, None);
        assert_eq!(request.target.0, expected);
        assert_eq!(
            resolve_auto_target_lang(text, Lang("auto".into())),
            request.target
        );
    }
}

/// OCR 原文的缩进和连续空行应完整地到达历史与固钉窗口。
#[tokio::test]
async fn ocr_translation_preserves_layout_and_pinned_lines() {
    let state = AppState::new(AppConfig::default(), HistoryStore::in_memory().unwrap()).unwrap();
    let original = "  A\n    B\n\n\nC\n";
    let lines = vec![TextLine {
        text: "  A".into(),
        bbox: snaptext_core::ocr::BBox {
            x: 1,
            y: 2,
            width: 45,
            height: 12,
        },
        confidence: 0.8,
    }];
    for source in [
        HistorySource::Image,
        HistorySource::Screenshot,
        HistorySource::Selection,
        HistorySource::Text,
    ] {
        set_fake_translated_text(&state, "译文");
        let result =
            prepare_text_translation(&state, original.into(), source, None, None, lines.clone())
                .await
                .unwrap();
        assert_eq!(result.source_text, original);
        assert_eq!(PinnedResultPayload::from(&result).text_lines, lines);
        let record = save_translation(&state, &result, None).unwrap();
        assert_eq!(record.source_text, original);
        assert_eq!(PinnedResultPayload::from(&record).text_lines, lines);
    }
}

/// 重试旧请求可以补写历史，但固钉窗口始终停留在最新一次确认的译文。
#[test]
fn retrying_an_older_history_write_never_replaces_the_pinned_result() {
    let state = AppState::new(
        AppConfig::default(),
        HistoryStore::in_memory().expect("history"),
    )
    .expect("state");
    let previous = TranslationResult {
        source: HistorySource::Screenshot,
        source_text: "old".into(),
        translated_text: "旧".into(),
        target_lang: "zh_cn".into(),
        dictionary_entries: Vec::new(),
        text_lines: Vec::new(),
    };
    let current = TranslationResult {
        source_text: "new".into(),
        translated_text: "新".into(),
        ..previous.clone()
    };
    let mut published = Vec::new();
    let mut publish = |result: PinnedResultPayload| published.push(result.source_text);
    confirm_workspace_result(&state, &current, Some("current"), false, &mut publish).unwrap();
    for _ in 0..2 {
        confirm_workspace_result(&state, &previous, Some("previous"), true, &mut publish).unwrap();
    }
    assert_eq!(published, ["new"]);
    let history = state.history.lock().unwrap().recent(10).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(
        history
            .iter()
            .filter(|row| row.source_text == "old")
            .count(),
        1
    );
}
