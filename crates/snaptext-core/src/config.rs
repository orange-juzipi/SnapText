use std::{fs, path::PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use url::Url;

use crate::cloud_auth::normalize_cloud_device_id;
use crate::{Error, Result};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub struct AppConfig {
    pub target_lang: Lang,
    pub ui: UiConfig,
    pub hotkeys: HotkeyConfig,
    pub translator: TranslatorConfig,
    pub ocr: OcrConfig,
    #[serde(default)]
    pub speech: SpeechConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct UiConfig {
    /// Visual theme used by the application window.
    pub theme: Theme,
    /// Language used by the application interface.
    #[serde(default = "default_ui_language")]
    pub language: UiLanguage,
    /// Docking mode used by the independent result window.
    pub result_panel_dock: ResultPanelDock,
    /// Whether typing text should trigger the debounced translation request.
    #[serde(default = "default_auto_translate")]
    pub auto_translate: bool,
    /// Action taken when the native main-window close button is pressed.
    #[serde(default = "default_close_behavior")]
    pub close_behavior: CloseBehavior,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UiLanguage {
    ZhCn,
    En,
}

fn default_ui_language() -> UiLanguage {
    UiLanguage::ZhCn
}

/// Returns the backwards-compatible default for automatic text translation.
fn default_auto_translate() -> bool {
    true
}

/// Returns the default behavior for the native close button.
fn default_close_behavior() -> CloseBehavior {
    CloseBehavior::Hide
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ResultPanelDock {
    Cursor,
    Fixed,
}

/// Defines whether closing the main window exits the process or leaves it in the tray.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CloseBehavior {
    /// Exit the whole application when the main window is closed.
    Exit,
    /// Hide the main window while keeping the application and tray available.
    Hide,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HotkeyConfig {
    pub screenshot: String,
    pub selection: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct OcrConfig {
    /// 本地 Paddle 识别模型所在的目录。
    pub model_dir: ModelDir,
    /// 本地模型的 GPU 使用偏好。
    pub use_gpu: bool,
    /// macOS 本机识别失败时，是否允许将本次识别区域发送到 SnapText Cloud。
    #[serde(default)]
    pub cloud_fallback: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelDir {
    Bundled(String),
    Custom(PathBuf),
}

impl Serialize for ModelDir {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            ModelDir::Bundled(value) => serializer.serialize_str(value),
            ModelDir::Custom(path) => serializer.serialize_str(&path.to_string_lossy()),
        }
    }
}

impl<'de> Deserialize<'de> for ModelDir {
    fn deserialize<D>(deserializer: D) -> std::result::Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        if value.trim().is_empty() || value == "bundled" {
            Ok(ModelDir::Bundled("bundled".to_owned()))
        } else {
            // Any non-bundled string is treated as a concrete filesystem model directory.
            Ok(ModelDir::Custom(PathBuf::from(value)))
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct Lang(pub String);

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct TranslatorConfig {
    pub provider: TranslatorProvider,
    #[serde(default)]
    pub snaptext_cloud: SnapTextCloudConfig,
    pub openai_compatible: OpenAiCompatibleConfig,
    pub deepl: DeepLConfig,
    pub google: GoogleConfig,
    pub local_http: LocalHttpConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TranslatorProvider {
    #[serde(rename = "snaptext_cloud", alias = "snap_text_cloud")]
    SnapTextCloud,
    #[serde(rename = "openai_compatible", alias = "open_ai_compatible")]
    OpenAiCompatible,
    DeepL,
    Google,
    /// Experimental keyless Google Web requests sent directly from this device.
    #[serde(alias = "google-web")]
    GoogleWeb,
    /// B 站提供的免密钥实验性翻译服务，由桌面端直连。
    IndexTranslate,
    LocalHttp,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SnapTextCloudConfig {
    /// 云翻译隐私模式，启用后请求不会进入服务端翻译缓存。
    #[serde(default)]
    pub privacy_sensitive: bool,
    pub endpoint: Url,
    pub device_id: String,
    pub enabled: bool,
}

impl Default for SnapTextCloudConfig {
    fn default() -> Self {
        Self {
            privacy_sensitive: false,
            endpoint: default_snaptext_cloud_endpoint(),
            device_id: default_snaptext_cloud_device_id(),
            enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OpenAiCompatibleConfig {
    pub base_url: Url,
    pub api_key: Option<String>,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DeepLConfig {
    pub api_key: Option<String>,
    pub base_url: Url,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GoogleConfig {
    pub api_key: Option<String>,
    pub base_url: Url,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LocalHttpConfig {
    pub endpoint: Url,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub struct SpeechConfig {
    /// 是否允许任何朗读。
    pub enabled: bool,
    /// 朗读来源；旧配置默认保留系统朗读。
    #[serde(default)]
    pub engine: SpeechEngine,
    /// 按语言记忆云端音色，不保存厂商密钥。
    #[serde(default = "default_cloud_voices")]
    pub cloud_voice_by_lang: std::collections::BTreeMap<String, String>,
    /// 用户自定义 OpenAI-compatible 语音服务配置。
    #[serde(default)]
    pub local_ai: LocalSpeechConfig,
    #[serde(default = "default_english_accent")]
    /// 英文默认口音。
    pub english_accent: EnglishAccent,
    #[serde(default = "default_english_accents")]
    /// 展示的英美发音按钮。
    pub english_accents: Vec<EnglishAccent>,
    /// 系统语速或云端合成参考语速。
    pub rate: f32,
    /// 本地播放音量。
    pub volume: f32,
}

/// 桌面端直接调用用户配置的 OpenAI-compatible TTS 服务。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub struct LocalSpeechConfig {
    /// 完整的 `/v1/audio/speech` HTTP(S) 地址。
    pub endpoint: String,
    /// 可选的本地服务 Bearer token。
    pub api_key: Option<String>,
    /// TTS 模型标识。
    pub model: String,
    /// 服务端音色标识。
    pub voice: String,
    /// OpenAI-compatible 音频响应格式。
    pub response_format: SpeechAudioFormat,
}

impl Default for LocalSpeechConfig {
    /// 旧版和未配置本地语音的用户默认使用空配置。
    fn default() -> Self {
        Self {
            endpoint: String::new(),
            api_key: None,
            model: String::new(),
            voice: String::new(),
            response_format: SpeechAudioFormat::Wav,
        }
    }
}

/// 可被桌面端 WebView 原生解码的本地 TTS 输出格式。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SpeechAudioFormat {
    /// WAV 音频。
    Wav,
    /// MPEG Layer III 音频。
    Mp3,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EnglishAccent {
    American,
    British,
}

/// 可独立于翻译来源选择的朗读引擎。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpeechEngine {
    /// 保留设备系统朗读。
    #[default]
    System,
    /// 通过 SnapText Cloud 合成语音。
    SnaptextCloud,
    /// 通过本地配置的 OpenAI-compatible TTS 服务合成语音。
    #[serde(rename = "local_openai_compatible")]
    LocalOpenAiCompatible,
}
/// 为旧版配置补齐中英文预置音色。
fn default_cloud_voices() -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([("zh_cn".into(), "冰糖".into()), ("en".into(), "Mia".into())])
}
impl Default for SpeechConfig {
    /// 默认保留原系统朗读行为并附带可编辑的自定义 AI 空配置。
    fn default() -> Self {
        Self {
            enabled: true,
            engine: SpeechEngine::System,
            cloud_voice_by_lang: default_cloud_voices(),
            local_ai: LocalSpeechConfig::default(),
            english_accent: EnglishAccent::American,
            english_accents: default_english_accents(),
            rate: 1.0,
            volume: 1.0,
        }
    }
}

fn default_english_accent() -> EnglishAccent {
    EnglishAccent::American
}

fn default_english_accents() -> Vec<EnglishAccent> {
    vec![EnglishAccent::American, EnglishAccent::British]
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            target_lang: Lang("auto".to_owned()),
            ui: UiConfig {
                theme: Theme::System,
                language: UiLanguage::ZhCn,
                result_panel_dock: ResultPanelDock::Cursor,
                auto_translate: true,
                close_behavior: CloseBehavior::Hide,
            },
            hotkeys: HotkeyConfig {
                screenshot: "Alt+W".to_owned(),
                selection: "Alt+E".to_owned(),
            },
            translator: TranslatorConfig {
                provider: TranslatorProvider::SnapTextCloud,
                snaptext_cloud: SnapTextCloudConfig {
                    privacy_sensitive: false,
                    endpoint: default_snaptext_cloud_endpoint(),
                    device_id: default_snaptext_cloud_device_id(),
                    enabled: true,
                },
                openai_compatible: OpenAiCompatibleConfig {
                    base_url: Url::parse("https://api.openai.com/v1").expect("valid default URL"),
                    api_key: None,
                    model: "gpt-4o-mini".to_owned(),
                },
                deepl: DeepLConfig {
                    api_key: None,
                    base_url: Url::parse("https://api-free.deepl.com/v2")
                        .expect("valid default URL"),
                },
                google: GoogleConfig {
                    api_key: None,
                    base_url: Url::parse(
                        "https://translation.googleapis.com/language/translate/v2",
                    )
                    .expect("valid default URL"),
                },
                local_http: LocalHttpConfig {
                    endpoint: Url::parse("http://127.0.0.1:8080/translate")
                        .expect("valid default URL"),
                },
            },
            ocr: OcrConfig {
                model_dir: ModelDir::Bundled("bundled".to_owned()),
                use_gpu: false,
                cloud_fallback: false,
            },
            speech: SpeechConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn load_or_default(path: Option<PathBuf>) -> Result<Self> {
        let path = path.unwrap_or_else(default_config_path);
        if !path.exists() {
            return Ok(Self::default());
        }

        let content = fs::read_to_string(path)?;
        let config: Self = serde_yaml::from_str(&content)?;
        let config = config.normalized_for_save();
        config.validate()?;
        Ok(config)
    }

    pub fn save(&self, path: Option<PathBuf>) -> Result<PathBuf> {
        let normalized = self.clone().normalized_for_save();
        normalized.validate()?;
        let path = path.unwrap_or_else(default_config_path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }

        let content = serde_yaml::to_string(&normalized)?;
        fs::write(&path, content)?;
        Ok(path)
    }

    pub fn validate(&self) -> Result<()> {
        ensure_supported_target_lang(&self.target_lang)?;
        validate_hotkey("screenshot", &self.hotkeys.screenshot)?;
        validate_hotkey("selection", &self.hotkeys.selection)?;
        validate_hotkey_conflicts(&self.hotkeys)?;
        validate_translator_config(&self.translator)?;
        validate_model_dir(&self.ocr.model_dir)?;
        validate_speech_config(&self.speech)?;
        Ok(())
    }

    pub fn normalized_for_save(mut self) -> Self {
        self.target_lang.0 = self.target_lang.0.trim().to_owned();
        self.hotkeys.screenshot = normalize_hotkey_for_save(&self.hotkeys.screenshot);
        self.hotkeys.selection = normalize_hotkey_for_save(&self.hotkeys.selection);
        self.translator.provider = normalize_translator_provider(self.translator.provider);
        // 官方源地址不作为用户配置保存；本地调试由桌面进程运行时覆盖。
        self.translator.snaptext_cloud.endpoint = snaptext_cloud_production_endpoint();
        self.translator.snaptext_cloud.device_id =
            normalize_device_id(self.translator.snaptext_cloud.device_id);
        self.translator.openai_compatible.model =
            self.translator.openai_compatible.model.trim().to_owned();
        trim_optional_secret(&mut self.translator.openai_compatible.api_key);
        trim_optional_secret(&mut self.translator.deepl.api_key);
        trim_optional_secret(&mut self.translator.google.api_key);
        self.ocr.model_dir = normalize_model_dir(self.ocr.model_dir);
        self.speech = normalize_speech_config(self.speech);
        self
    }
}

pub fn app_config_dir() -> PathBuf {
    project_dirs()
        .map(|dirs| dirs.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".snaptext"))
}

pub fn app_data_dir() -> PathBuf {
    project_dirs()
        .map(|dirs| dirs.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".snaptext"))
}

pub fn default_config_path() -> PathBuf {
    app_config_dir().join("config.yaml")
}

pub fn default_history_path() -> PathBuf {
    app_data_dir().join("history.sqlite3")
}

fn project_dirs() -> Option<ProjectDirs> {
    ProjectDirs::from("com", "SnapText", "SnapText")
}

pub fn ensure_supported_target_lang(lang: &Lang) -> Result<()> {
    if lang.0.trim().is_empty() {
        return Err(Error::Config("target language cannot be empty".to_owned()));
    }

    Ok(())
}

fn validate_hotkey(name: &str, value: &str) -> Result<()> {
    let value = value.trim();
    if value.is_empty() {
        return Err(Error::Config(format!("{name} hotkey cannot be empty")));
    }

    let parts = value.split('+').map(str::trim).collect::<Vec<_>>();
    if parts.iter().any(|part| part.is_empty()) {
        return Err(Error::Config(format!(
            "{name} hotkey contains an empty key segment"
        )));
    }
    if parts.len() < 2 {
        return Err(Error::Config(format!(
            "{name} hotkey must include at least one modifier and one key"
        )));
    }

    let (modifiers, key) = parts.split_at(parts.len() - 1);
    let key = key[0];
    if is_hotkey_modifier(key) {
        return Err(Error::Config(format!(
            "{name} hotkey must end with a non-modifier key"
        )));
    }
    if !is_supported_hotkey_key(key) {
        return Err(Error::Config(format!(
            "{name} hotkey key `{key}` is not supported"
        )));
    }

    let mut normalized_modifiers = Vec::new();
    for modifier in modifiers {
        let Some(normalized) = normalize_hotkey_modifier(modifier) else {
            return Err(Error::Config(format!(
                "{name} hotkey modifier `{modifier}` is not supported"
            )));
        };
        if normalized_modifiers.contains(&normalized) {
            return Err(Error::Config(format!(
                "{name} hotkey modifier `{modifier}` is duplicated"
            )));
        }
        normalized_modifiers.push(normalized);
    }

    Ok(())
}

fn validate_hotkey_conflicts(config: &HotkeyConfig) -> Result<()> {
    // Compare canonical accelerator forms so modifier order and parser aliases
    // cannot silently make one route overwrite the other.
    if canonical_hotkey_signature(&config.screenshot)
        == canonical_hotkey_signature(&config.selection)
    {
        return Err(Error::Config(
            "screenshot and selection hotkeys must be different".to_owned(),
        ));
    }

    Ok(())
}

/// Converts accepted modifier aliases into names understood by the runtime parser.
fn normalize_hotkey_for_save(value: &str) -> String {
    let mut parts = value.split('+').map(str::trim).collect::<Vec<_>>();
    let Some(key) = parts.pop() else {
        return value.trim().to_owned();
    };
    let mut normalized = parts
        .into_iter()
        .map(|modifier| match modifier.to_ascii_lowercase().as_str() {
            "cmdorctrl" | "cmdorcontrol" | "commandorctrl" | "commandorcontrol" => "CmdOrCtrl",
            "super" | "meta" | "cmd" | "command" => "Super",
            "ctrl" | "control" => "Ctrl",
            "shift" => "Shift",
            "alt" | "option" => "Alt",
            _ => modifier,
        })
        .collect::<Vec<_>>();
    normalized.push(key);
    normalized.join("+")
}

fn normalize_hotkey_modifier(value: &str) -> Option<&'static str> {
    match value.to_ascii_lowercase().as_str() {
        "cmdorctrl" | "cmdorcontrol" | "commandorctrl" | "commandorcontrol" => {
            #[cfg(target_os = "macos")]
            {
                Some("super")
            }
            #[cfg(not(target_os = "macos"))]
            {
                Some("ctrl")
            }
        }
        "super" | "meta" | "cmd" | "command" => Some("super"),
        "ctrl" | "control" => Some("ctrl"),
        "shift" => Some("shift"),
        "alt" | "option" => Some("alt"),
        _ => None,
    }
}

fn is_hotkey_modifier(value: &str) -> bool {
    normalize_hotkey_modifier(value).is_some()
}

fn is_supported_hotkey_key(value: &str) -> bool {
    let key = value.trim();
    if key.chars().count() == 1 {
        return key
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ",./;'[]\\`=-".contains(ch));
    }

    matches!(
        key.to_ascii_lowercase().as_str(),
        "space"
            | "enter"
            | "return"
            | "tab"
            | "escape"
            | "esc"
            | "backspace"
            | "delete"
            | "insert"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
            | "up"
            | "down"
            | "left"
            | "right"
            | "f1"
            | "f2"
            | "f3"
            | "f4"
            | "f5"
            | "f6"
            | "f7"
            | "f8"
            | "f9"
            | "f10"
            | "f11"
            | "f12"
    )
}

/// Produces the platform-aware canonical form used to detect duplicate hotkeys.
fn canonical_hotkey_signature(value: &str) -> String {
    let mut parts = value.split('+').map(str::trim).collect::<Vec<_>>();
    let Some(key) = parts.pop() else {
        return value.trim().to_ascii_lowercase();
    };

    let mut modifiers = parts
        .into_iter()
        .map(|modifier| normalize_hotkey_modifier(modifier).unwrap_or(modifier))
        .collect::<Vec<_>>();
    modifiers.sort_unstable();

    let key = key.to_ascii_lowercase();
    let key = match key.as_str() {
        "esc" => "escape",
        "return" => "enter",
        "arrowdown" => "down",
        "arrowleft" => "left",
        "arrowright" => "right",
        "arrowup" => "up",
        "backquote" => "`",
        "backslash" => "\\",
        "bracketleft" => "[",
        "bracketright" => "]",
        "comma" => ",",
        "equal" => "=",
        "minus" => "-",
        "period" => ".",
        "quote" => "'",
        "semicolon" => ";",
        "slash" => "/",
        value => value,
    };
    modifiers.push(key);
    modifiers.join("+")
}

/// Validates only the selected provider's configurable connection settings.
fn validate_translator_config(config: &TranslatorConfig) -> Result<()> {
    match config.provider {
        TranslatorProvider::SnapTextCloud => {
            validate_snaptext_cloud_config(&config.snaptext_cloud)?
        }
        TranslatorProvider::DeepL => validate_deepl_config(&config.deepl)?,
        TranslatorProvider::Google => validate_google_config(&config.google)?,
        // 直连服务使用固定公网地址，无需验证用户凭据。
        TranslatorProvider::GoogleWeb | TranslatorProvider::IndexTranslate => {}
        // These providers are kept only so older config files can deserialize.
        // UI and runtime normalization migrate them to SnapText Cloud.
        TranslatorProvider::OpenAiCompatible | TranslatorProvider::LocalHttp => {}
    }
    Ok(())
}

fn validate_snaptext_cloud_config(config: &SnapTextCloudConfig) -> Result<()> {
    ensure_http_url("SnapText Cloud endpoint", &config.endpoint)?;
    if config.device_id.trim().is_empty() {
        return Err(Error::Config(
            "SnapText Cloud device ID cannot be empty".to_owned(),
        ));
    }
    Ok(())
}

fn validate_deepl_config(config: &DeepLConfig) -> Result<()> {
    ensure_http_url("DeepL base URL", &config.base_url)
}

fn validate_google_config(config: &GoogleConfig) -> Result<()> {
    ensure_http_url("Google base URL", &config.base_url)
}

fn validate_model_dir(model_dir: &ModelDir) -> Result<()> {
    match model_dir {
        ModelDir::Bundled(value) => {
            if value.trim().is_empty() {
                return Err(Error::Config(
                    "bundled model directory marker cannot be empty".to_owned(),
                ));
            }
        }
        ModelDir::Custom(path) => {
            if path.as_os_str().is_empty() {
                return Err(Error::Config(
                    "custom model directory cannot be empty".to_owned(),
                ));
            }
        }
    }

    Ok(())
}

fn validate_speech_config(config: &SpeechConfig) -> Result<()> {
    if !(0.1..=3.0).contains(&config.rate) {
        return Err(Error::Config(
            "speech rate must be between 0.1 and 3.0".to_owned(),
        ));
    }
    if !(0.0..=1.0).contains(&config.volume) {
        return Err(Error::Config(
            "speech volume must be between 0.0 and 1.0".to_owned(),
        ));
    }
    Ok(())
}

fn trim_optional_secret(value: &mut Option<String>) {
    *value = value
        .take()
        .map(|secret| secret.trim().to_owned())
        .filter(|secret| !secret.is_empty());
}

fn normalize_model_dir(model_dir: ModelDir) -> ModelDir {
    match model_dir {
        ModelDir::Bundled(value) => {
            let value = value.trim();
            if value.is_empty() {
                ModelDir::Bundled("bundled".to_owned())
            } else {
                ModelDir::Bundled(value.to_owned())
            }
        }
        ModelDir::Custom(path) => {
            let path = PathBuf::from(path.to_string_lossy().trim().to_owned());
            if path.as_os_str().is_empty() {
                ModelDir::Bundled("bundled".to_owned())
            } else {
                ModelDir::Custom(path)
            }
        }
    }
}

/// 清理语音设置文本并限制可持久化的语速和音量范围。
fn normalize_speech_config(mut config: SpeechConfig) -> SpeechConfig {
    let mut english_accents = Vec::new();
    for accent in config.english_accents {
        if !english_accents.contains(&accent) {
            english_accents.push(accent);
        }
    }
    config.english_accents = english_accents;
    config.local_ai.endpoint = config.local_ai.endpoint.trim().to_owned();
    config.local_ai.model = config.local_ai.model.trim().to_owned();
    config.local_ai.voice = config.local_ai.voice.trim().to_owned();
    trim_optional_secret(&mut config.local_ai.api_key);
    config.rate = config.rate.clamp(0.1, 3.0);
    config.volume = config.volume.clamp(0.0, 1.0);
    config
}

fn normalize_translator_provider(provider: TranslatorProvider) -> TranslatorProvider {
    match provider {
        TranslatorProvider::OpenAiCompatible | TranslatorProvider::LocalHttp => {
            TranslatorProvider::SnapTextCloud
        }
        provider => provider,
    }
}

pub fn snaptext_cloud_production_endpoint() -> Url {
    Url::parse("https://snaptext.uuidcx.com").expect("valid default URL")
}

fn default_snaptext_cloud_endpoint() -> Url {
    snaptext_cloud_production_endpoint()
}

pub fn default_snaptext_cloud_device_id() -> String {
    normalize_cloud_device_id(String::new())
}

fn normalize_device_id(device_id: String) -> String {
    normalize_cloud_device_id(device_id)
}

fn ensure_http_url(label: &str, url: &Url) -> Result<()> {
    match url.scheme() {
        "http" | "https" => Ok(()),
        scheme => Err(Error::Config(format!(
            "{label} must use http or https, got {scheme}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 旧配置缺少云端字段时默认系统朗读，并保留用户原有偏好。
    #[test]
    fn legacy_speech_settings_default_to_system() {
        let config: SpeechConfig = serde_yaml::from_str("enabled: true\nrate: 1.5\nvolume: 0.8\nenglish_accent: british\nenglish_accents: [british]\n").expect("legacy speech");
        assert_eq!(config.engine, SpeechEngine::System);
        assert_eq!(
            config.cloud_voice_by_lang.get("zh_cn").map(String::as_str),
            Some("冰糖")
        );
        assert_eq!(
            config.cloud_voice_by_lang.get("en").map(String::as_str),
            Some("Mia")
        );
        assert_eq!(config.rate, 1.5);
        assert_eq!(config.english_accent, EnglishAccent::British);
        let saved = serde_yaml::to_string(&config).expect("serialize");
        assert_eq!(
            serde_yaml::from_str::<SpeechConfig>(&saved).expect("roundtrip"),
            config
        );
    }

    #[test]
    fn default_config_has_plan_hotkeys() {
        let config = AppConfig::default();

        assert_eq!(config.hotkeys.screenshot, "Alt+W");
        assert_eq!(config.hotkeys.selection, "Alt+E");
        assert_eq!(config.target_lang, Lang("auto".to_owned()));
        assert_eq!(config.ui.language, UiLanguage::ZhCn);
        assert!(config.ui.auto_translate);
        assert_eq!(config.ui.close_behavior, CloseBehavior::Hide);
        assert_eq!(config.speech.english_accent, EnglishAccent::American);
        assert_eq!(
            config.speech.english_accents,
            vec![EnglishAccent::American, EnglishAccent::British]
        );
        assert_eq!(
            config.translator.snaptext_cloud.endpoint,
            snaptext_cloud_production_endpoint()
        );
    }

    #[test]
    fn config_round_trips_yaml() {
        let config = AppConfig::default();
        let yaml = serde_yaml::to_string(&config).expect("serialize config");
        let decoded: AppConfig = serde_yaml::from_str(&yaml).expect("deserialize config");

        assert_eq!(decoded, config);
    }

    #[test]
    fn normalized_for_save_trims_user_input_boundaries() {
        let mut config = AppConfig::default();
        config.target_lang.0 = " fr ".to_owned();
        config.hotkeys.screenshot = " CmdOrCtrl+Shift+T ".to_owned();
        config.hotkeys.selection = " Alt+F8 ".to_owned();
        config.translator.openai_compatible.model = " gpt-test ".to_owned();
        config.translator.openai_compatible.api_key = Some(" sk-test ".to_owned());
        config.translator.deepl.api_key = Some(" \n ".to_owned());
        config.translator.google.api_key = Some(" google-key ".to_owned());
        config.ocr.model_dir = ModelDir::Custom(PathBuf::from(" ./models "));
        config.speech.rate = 4.0;
        config.speech.volume = -1.0;
        config.speech.english_accents = vec![
            EnglishAccent::American,
            EnglishAccent::American,
            EnglishAccent::British,
        ];

        let normalized = config.normalized_for_save();

        assert_eq!(normalized.target_lang, Lang("fr".to_owned()));
        assert_eq!(normalized.hotkeys.screenshot, "CmdOrCtrl+Shift+T");
        assert_eq!(normalized.hotkeys.selection, "Alt+F8");
        assert_eq!(normalized.translator.openai_compatible.model, "gpt-test");
        assert_eq!(
            normalized.translator.openai_compatible.api_key.as_deref(),
            Some("sk-test")
        );
        assert_eq!(normalized.translator.deepl.api_key, None);
        assert_eq!(
            normalized.translator.google.api_key.as_deref(),
            Some("google-key")
        );
        assert_eq!(
            normalized.ocr.model_dir,
            ModelDir::Custom(PathBuf::from("./models"))
        );
        assert_eq!(
            normalized.speech.english_accents,
            vec![EnglishAccent::American, EnglishAccent::British]
        );
        assert_eq!(normalized.speech.rate, 3.0);
        assert_eq!(normalized.speech.volume, 0.0);
    }

    /// Normalizes accepted aliases to modifier names supported by the global shortcut parser.
    #[test]
    fn normalized_for_save_canonicalizes_hotkey_modifier_aliases() {
        let mut config = AppConfig::default();
        config.hotkeys.screenshot = " Meta+Option+T ".to_owned();
        config.hotkeys.selection = " CommandOrControl+Shift+Y ".to_owned();

        let normalized = config.normalized_for_save();

        assert_eq!(normalized.hotkeys.screenshot, "Super+Alt+T");
        assert_eq!(normalized.hotkeys.selection, "CmdOrCtrl+Shift+Y");
        normalized.validate().expect("normalized hotkeys");
    }

    /// 旧配置与新安装均保持本地识别，显式开启云端重试后可以跨重启保留。
    #[test]
    fn cloud_ocr_fallback_requires_explicit_opt_in() {
        let legacy: OcrConfig = serde_yaml::from_str("model_dir: bundled\nuse_gpu: false\n")
            .expect("legacy OCR config");
        let mut config = AppConfig::default();
        assert!(!legacy.cloud_fallback);
        assert!(!config.ocr.cloud_fallback);

        let dir = tempfile::tempdir().expect("config directory");
        let path = Some(dir.path().join("config.yaml"));
        for enabled in [true, false] {
            config.ocr.cloud_fallback = enabled;
            config.save(path.clone()).expect("save OCR preference");
            let loaded = AppConfig::load_or_default(path.clone()).expect("load OCR preference");
            assert_eq!(loaded.ocr.cloud_fallback, enabled);
        }
    }

    #[test]
    fn load_and_save_use_normalized_config_values() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let config_path = tempdir.path().join("config.yaml");
        let yaml = r#"
target_lang: " fr "
ui:
  theme: system
  result_panel_dock: cursor
hotkeys:
  screenshot: " CmdOrCtrl+Shift+T "
  selection: " Alt+F8 "
translator:
  provider: openai_compatible
  openai_compatible:
    base_url: https://api.openai.com/v1
    api_key: " sk-test "
    model: " gpt-test "
  deepl:
    api_key: "   "
    base_url: https://api-free.deepl.com/v2
  google:
    api_key: " google-key "
    base_url: https://translation.googleapis.com/language/translate/v2
  local_http:
    endpoint: http://127.0.0.1:8080/translate
ocr:
  model_dir: " ./models "
  use_gpu: false
speech:
  enabled: true
  english_accent: british
  english_accents:
    - american
  rate: 1.5
  volume: 0.8
"#;
        std::fs::write(&config_path, yaml).expect("write config");

        let loaded = AppConfig::load_or_default(Some(config_path.clone())).expect("load config");

        assert_eq!(loaded.target_lang, Lang("fr".to_owned()));
        assert_eq!(
            loaded.translator.provider,
            TranslatorProvider::SnapTextCloud
        );
        assert_eq!(loaded.hotkeys.screenshot, "CmdOrCtrl+Shift+T");
        assert_eq!(loaded.hotkeys.selection, "Alt+F8");
        assert_eq!(loaded.translator.openai_compatible.model, "gpt-test");
        assert_eq!(
            loaded.translator.openai_compatible.api_key.as_deref(),
            Some("sk-test")
        );
        assert_eq!(loaded.translator.deepl.api_key, None);
        assert_eq!(
            loaded.ocr.model_dir,
            ModelDir::Custom(PathBuf::from("./models"))
        );
        assert_eq!(loaded.speech.english_accent, EnglishAccent::British);
        assert_eq!(loaded.speech.english_accents, vec![EnglishAccent::American]);
        assert_eq!(loaded.speech.rate, 1.5);
        assert_eq!(loaded.speech.volume, 0.8);

        loaded.save(Some(config_path.clone())).expect("save config");
        let saved = std::fs::read_to_string(config_path).expect("saved config");

        assert!(saved.contains("target_lang: fr"));
        assert!(saved.contains("provider: snaptext_cloud"));
        assert!(saved.contains("screenshot: CmdOrCtrl+Shift+T"));
        assert!(saved.contains("selection: Alt+F8"));
        assert!(saved.contains("close_behavior: hide"));
        assert!(saved.contains("api_key: sk-test"));
        assert!(saved.contains("model: gpt-test"));
        assert!(saved.contains("english_accent: british"));
        assert!(saved.contains("english_accents:"));
        assert!(saved.contains("- american"));
        assert!(!saved.contains("\" fr \""));
        assert!(!saved.contains("\" sk-test \""));
    }

    #[test]
    fn legacy_config_without_speech_uses_default_speech_config() {
        let yaml = r#"
target_lang: en
ui:
  theme: system
  result_panel_dock: cursor
hotkeys:
  screenshot: CmdOrCtrl+Shift+T
  selection: CmdOrCtrl+Shift+D
translator:
  provider: snaptext_cloud
  openai_compatible:
    base_url: https://api.openai.com/v1
    api_key:
    model: gpt-4o-mini
  deepl:
    api_key:
    base_url: https://api-free.deepl.com/v2
  google:
    api_key:
    base_url: https://translation.googleapis.com/language/translate/v2
  local_http:
    endpoint: http://127.0.0.1:8080/translate
ocr:
  model_dir: bundled
  use_gpu: false
"#;

        let config: AppConfig = serde_yaml::from_str(yaml).expect("legacy config");

        assert_eq!(config.speech, SpeechConfig::default());
        assert!(config.ui.auto_translate);
        assert_eq!(config.ui.close_behavior, CloseBehavior::Hide);
    }

    /// Verifies that the close policy keeps a stable YAML representation for persisted settings.
    #[test]
    fn close_behavior_round_trips_exit_and_hide_values() {
        for (behavior, expected) in [
            (CloseBehavior::Exit, "exit\n"),
            (CloseBehavior::Hide, "hide\n"),
        ] {
            let yaml = serde_yaml::to_string(&behavior).expect("serialize close behavior");
            assert_eq!(yaml, expected);
            let decoded: CloseBehavior =
                serde_yaml::from_str(&yaml).expect("deserialize close behavior");
            assert_eq!(decoded, behavior);
        }
    }

    #[test]
    fn custom_model_dir_round_trips_from_string_path() {
        let yaml = r#"
target_lang: en
ui:
  theme: system
  result_panel_dock: cursor
hotkeys:
  screenshot: CmdOrCtrl+Shift+T
  selection: CmdOrCtrl+Shift+D
translator:
  provider: openai_compatible
  openai_compatible:
    base_url: https://api.openai.com/v1
    api_key:
    model: gpt-4o-mini
  deepl:
    api_key:
    base_url: https://api-free.deepl.com/v2
  google:
    api_key:
    base_url: https://translation.googleapis.com/language/translate/v2
  local_http:
    endpoint: http://127.0.0.1:8080/translate
ocr:
  model_dir: /opt/snaptext/models
  use_gpu: false
"#;

        let config: AppConfig = serde_yaml::from_str(yaml).expect("custom model config");

        assert_eq!(
            config.ocr.model_dir,
            ModelDir::Custom(PathBuf::from("/opt/snaptext/models"))
        );
    }

    #[test]
    fn provider_accepts_legacy_open_ai_compatible_name() {
        let provider: TranslatorProvider =
            serde_yaml::from_str("open_ai_compatible").expect("legacy provider name");

        assert_eq!(provider, TranslatorProvider::OpenAiCompatible);
        assert_eq!(
            serde_yaml::to_string(&provider).expect("serialize provider"),
            "openai_compatible\n"
        );
    }

    #[test]
    fn provider_uses_snaptext_cloud_name_without_extra_word_boundary() {
        let provider: TranslatorProvider =
            serde_yaml::from_str("snaptext_cloud").expect("frontend provider name");
        let legacy_provider: TranslatorProvider =
            serde_yaml::from_str("snap_text_cloud").expect("legacy provider name");

        assert_eq!(provider, TranslatorProvider::SnapTextCloud);
        assert_eq!(legacy_provider, TranslatorProvider::SnapTextCloud);
        assert_eq!(
            serde_yaml::to_string(&provider).expect("serialize provider"),
            "snaptext_cloud\n"
        );
    }

    /// Keeps the keyless provider selectable without changing cloud defaults or adding config fields.
    #[test]
    fn google_web_provider_round_trips_without_additional_configuration() {
        for name in ["google_web", "google-web"] {
            let provider: TranslatorProvider = serde_yaml::from_str(name).expect("Google Web name");
            assert_eq!(provider, TranslatorProvider::GoogleWeb);
            assert_eq!(
                serde_yaml::to_string(&provider).expect("serialize provider"),
                "google_web\n"
            );
        }
        let mut config = AppConfig::default();
        assert_eq!(
            config.translator.provider,
            TranslatorProvider::SnapTextCloud
        );
        config.translator.provider = TranslatorProvider::GoogleWeb;
        assert!(config.translator.google.api_key.is_none());
        let normalized = config.normalized_for_save();
        normalized.validate().expect("Google Web needs no API key");
        assert_eq!(
            normalized.translator.provider,
            TranslatorProvider::GoogleWeb
        );
        let saved = serde_yaml::to_string(&normalized).expect("serialize configuration");
        assert!(!saved.contains("google_web:"));
        let restored: AppConfig = serde_yaml::from_str(&saved).expect("restore configuration");
        assert_eq!(restored.translator.provider, TranslatorProvider::GoogleWeb);
    }

    #[test]
    fn normalized_config_migrates_removed_translator_providers() {
        let mut openai_config = AppConfig::default();
        openai_config.translator.provider = TranslatorProvider::OpenAiCompatible;
        let mut local_config = AppConfig::default();
        local_config.translator.provider = TranslatorProvider::LocalHttp;

        assert_eq!(
            openai_config.normalized_for_save().translator.provider,
            TranslatorProvider::SnapTextCloud
        );
        assert_eq!(
            local_config.normalized_for_save().translator.provider,
            TranslatorProvider::SnapTextCloud
        );
    }

    #[test]
    fn validate_rejects_empty_hotkey() {
        let mut config = AppConfig::default();
        config.hotkeys.selection = "   ".to_owned();

        let err = config.validate().expect_err("empty selection hotkey");

        assert!(err.to_string().contains("selection hotkey cannot be empty"));
    }

    #[test]
    fn validate_accepts_supported_hotkey_shapes() {
        let mut config = AppConfig::default();
        config.hotkeys.screenshot = "CmdOrCtrl+Shift+T".to_owned();
        config.hotkeys.selection = "Alt+F8".to_owned();

        config.validate().expect("supported hotkeys");
    }

    #[test]
    fn validate_rejects_hotkey_without_modifier() {
        let mut config = AppConfig::default();
        config.hotkeys.selection = "F8".to_owned();

        let err = config.validate().expect_err("missing modifier");

        assert!(
            err.to_string()
                .contains("selection hotkey must include at least one modifier and one key")
        );
    }

    #[test]
    fn validate_rejects_unknown_hotkey_modifier() {
        let mut config = AppConfig::default();
        config.hotkeys.selection = "Hyper+T".to_owned();

        let err = config.validate().expect_err("unknown modifier");

        assert!(
            err.to_string()
                .contains("selection hotkey modifier `Hyper` is not supported")
        );
    }

    #[test]
    fn validate_rejects_empty_hotkey_segment() {
        let mut config = AppConfig::default();
        config.hotkeys.selection = "CmdOrCtrl++T".to_owned();

        let err = config.validate().expect_err("empty segment");

        assert!(
            err.to_string()
                .contains("selection hotkey contains an empty key segment")
        );
    }

    #[test]
    fn validate_rejects_duplicate_hotkey_modifier() {
        let mut config = AppConfig::default();
        config.hotkeys.selection = "Ctrl+Control+T".to_owned();

        let err = config.validate().expect_err("duplicate modifier");

        assert!(
            err.to_string()
                .contains("selection hotkey modifier `Control` is duplicated")
        );
    }

    #[test]
    fn validate_rejects_hotkey_ending_with_modifier() {
        let mut config = AppConfig::default();
        config.hotkeys.selection = "CmdOrCtrl+Shift".to_owned();

        let err = config.validate().expect_err("missing key");

        assert!(
            err.to_string()
                .contains("selection hotkey must end with a non-modifier key")
        );
    }

    #[test]
    fn validate_rejects_duplicate_hotkeys() {
        let mut config = AppConfig::default();
        config.hotkeys.selection = "  alt+w  ".to_owned();

        let err = config.validate().expect_err("duplicate hotkey");

        assert!(
            err.to_string()
                .contains("screenshot and selection hotkeys must be different")
        );
    }

    /// Rejects shortcuts whose modifier order differs but whose key combination is identical.
    #[test]
    fn validate_rejects_hotkeys_with_reordered_modifiers() {
        let mut config = AppConfig::default();
        config.hotkeys.screenshot = "Ctrl+Shift+T".to_owned();
        config.hotkeys.selection = "Shift+Ctrl+T".to_owned();

        let err = config.validate().expect_err("reordered duplicate hotkey");

        assert!(
            err.to_string()
                .contains("screenshot and selection hotkeys must be different")
        );
    }

    /// Rejects the platform-specific `CmdOrCtrl` alias when it resolves to the same shortcut.
    #[test]
    fn validate_rejects_platform_equivalent_hotkey_aliases() {
        let mut config = AppConfig::default();
        config.hotkeys.screenshot = "CmdOrCtrl+T".to_owned();
        #[cfg(target_os = "macos")]
        {
            config.hotkeys.selection = "Cmd+T".to_owned();
        }
        #[cfg(not(target_os = "macos"))]
        {
            config.hotkeys.selection = "Ctrl+T".to_owned();
        }

        let err = config
            .validate()
            .expect_err("platform-equivalent duplicate hotkey");

        assert!(
            err.to_string()
                .contains("screenshot and selection hotkeys must be different")
        );
    }

    /// Accepts the punctuation keys the settings shortcut recorder can produce.
    #[test]
    fn validate_accepts_shortcut_recorder_punctuation_keys() {
        for key in ["/", ";", ",", "-", "[", "]", "`", "\\", "=", ".", "'"] {
            let mut config = AppConfig::default();
            config.hotkeys.screenshot = format!("Ctrl+Shift+{key}");

            config.validate().expect("supported punctuation hotkey");
        }
    }

    #[test]
    fn validate_ignores_removed_provider_fields_when_not_selected() {
        let mut config = AppConfig::default();
        config.translator.openai_compatible.model = " ".to_owned();
        config.translator.local_http.endpoint =
            Url::parse("file:///tmp/translate").expect("valid file url");

        config
            .validate()
            .expect("removed provider fields are inert");
    }
}
