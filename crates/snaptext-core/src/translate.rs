use async_trait::async_trait;
use reqwest::{Client, StatusCode, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::process::Command;
use std::time::Duration;

use crate::{
    Error, Result,
    cloud_auth::{
        CloudDeviceIdentity, cloud_register_endpoint, cloud_translate_endpoint,
        is_registered_locally, mark_registered_locally,
    },
    config::{
        DeepLConfig, GoogleConfig, Lang, LocalHttpConfig, OpenAiCompatibleConfig,
        SnapTextCloudConfig, TranslatorConfig, TranslatorProvider,
    },
};

pub const MAX_TRANSLATE_TEXTS: usize = 8;
pub const MAX_TRANSLATE_TEXT_CHARS: usize = 12_000;
pub const MAX_TRANSLATE_TOTAL_CHARS: usize = 24_000;
pub const AUTO_TARGET_LANG: &str = "auto";
pub const ENGLISH_TARGET_LANG: &str = "en";
pub const CHINESE_TARGET_LANG: &str = "zh_cn";
/// Matches the cloud Google Web adapter's per-request Unicode character limit.
pub const MAX_GOOGLE_WEB_TEXT_CHARS: usize = 1_000;
const INDEX_TRANSLATE_ENDPOINT: &str = "https://index-translate.bilibili.com/v1/chat/completions";
const INDEX_TRANSLATE_MODEL: &str = "Index-Translate-35B-A3B";
const INDEX_TRANSLATE_USER_AGENT: &str = "Index-Translate-Client/1.0";
const INDEX_TRANSLATE_TIMEOUT: Duration = Duration::from_secs(30);
const GOOGLE_WEB_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";
const GOOGLE_WEB_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranslateRequest {
    pub texts: Vec<String>,
    pub source: Option<Lang>,
    pub target: Lang,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TranslateResponse {
    pub translated_texts: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dictionary_entries: Vec<DictionaryEntry>,
    pub provider: TranslatorProvider,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DictionaryEntry {
    pub headword: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phonetic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_url: Option<String>,
    pub part_of_speech: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub translations: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub definitions: Vec<String>,
    pub source: String,
}

// Keep the desktop client aligned with the cloud API surface it consumes.
#[derive(Debug, Deserialize)]
struct SnapTextCloudTranslateResponse {
    translated_text: String,
    #[serde(default)]
    dictionary_entries: Vec<DictionaryEntry>,
}

#[derive(Debug, Deserialize)]
struct SnapTextCloudErrorResponse {
    /// 云端标准错误详情。
    error: Option<SnapTextCloudErrorBody>,
}

#[derive(Debug, Deserialize)]
struct SnapTextCloudErrorBody {
    /// 用于区分签名过期、设备注销和业务错误的稳定错误码。
    code: Option<String>,
    /// 服务端返回的错误说明。
    message: Option<String>,
}

#[async_trait]
pub trait Translator: Send + Sync {
    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse>;
}

#[derive(Debug, Clone)]
pub struct TranslatorRegistry {
    config: TranslatorConfig,
    client: Client,
}

impl TranslatorRegistry {
    /// Bounds connection and response waits so an unavailable provider cannot leave the UI busy forever.
    pub fn new(config: TranslatorConfig) -> Self {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(120))
            .build()
            .expect("translation HTTP client initialization failed");
        Self::with_client(config, client)
    }

    pub fn with_client(config: TranslatorConfig, client: Client) -> Self {
        Self { config, client }
    }

    pub fn provider(&self) -> &TranslatorProvider {
        &self.config.provider
    }

    /// Dispatches to the selected provider without falling back to another service.
    pub async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse> {
        match self.config.provider {
            TranslatorProvider::SnapTextCloud => {
                SnapTextCloudTranslator::new(
                    self.config.snaptext_cloud.clone(),
                    self.client.clone(),
                )
                .translate(req)
                .await
            }
            TranslatorProvider::OpenAiCompatible => {
                OpenAiCompatibleTranslator::new(
                    self.config.openai_compatible.clone(),
                    self.client.clone(),
                )
                .translate(req)
                .await
            }
            TranslatorProvider::DeepL => {
                DeepLTranslator::new(self.config.deepl.clone(), self.client.clone())
                    .translate(req)
                    .await
            }
            TranslatorProvider::Google => {
                GoogleTranslator::new(self.config.google.clone(), self.client.clone())
                    .translate(req)
                    .await
            }
            TranslatorProvider::GoogleWeb => GoogleWebTranslator::new()?.translate(req).await,
            TranslatorProvider::IndexTranslate => {
                IndexTranslateTranslator::new()?.translate(req).await
            }
            TranslatorProvider::LocalHttp => {
                LocalHttpTranslator::new(self.config.local_http.clone(), self.client.clone())
                    .translate(req)
                    .await
            }
        }
    }
}

#[async_trait]
impl Translator for TranslatorRegistry {
    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse> {
        self.translate(req).await
    }
}

#[derive(Debug, Clone)]
pub struct SnapTextCloudTranslator {
    config: SnapTextCloudConfig,
    client: Client,
}

impl SnapTextCloudTranslator {
    pub fn new(config: SnapTextCloudConfig, client: Client) -> Self {
        Self { config, client }
    }
}

#[derive(Debug, Clone)]
pub struct OpenAiCompatibleTranslator {
    config: OpenAiCompatibleConfig,
    client: Client,
}

impl OpenAiCompatibleTranslator {
    pub fn new(config: OpenAiCompatibleConfig, client: Client) -> Self {
        Self { config, client }
    }
}

#[derive(Debug, Clone)]
pub struct DeepLTranslator {
    config: DeepLConfig,
    client: Client,
}

impl DeepLTranslator {
    pub fn new(config: DeepLConfig, client: Client) -> Self {
        Self { config, client }
    }
}

#[derive(Debug, Clone)]
pub struct GoogleTranslator {
    config: GoogleConfig,
    client: Client,
}

impl GoogleTranslator {
    pub fn new(config: GoogleConfig, client: Client) -> Self {
        Self { config, client }
    }
}

/// Experimental keyless translation using this device's own network connection.
#[derive(Debug, Clone)]
pub struct GoogleWebTranslator {
    /// Fixed public endpoint; a private field allows deterministic local HTTP tests.
    endpoint: Url,
    /// Native HTTP client, independent of browser CORS and SnapText Cloud routing.
    client: Client,
}

impl GoogleWebTranslator {
    /// Creates a direct client with no retries or redirects, without reading cloud credentials.
    pub fn new() -> Result<Self> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(20))
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(google_web_request_error)?;
        Ok(Self {
            endpoint: Url::parse(GOOGLE_WEB_ENDPOINT).expect("valid Google Web endpoint"),
            client,
        })
    }
}

/// 将文本直接发送到 B 站的免密钥翻译服务。
struct IndexTranslateTranslator {
    /// 生产环境使用固定 HTTPS 地址，测试可替换为回环地址。
    endpoint: Url,
    /// 独立客户端，避免重试、重定向或携带 SnapText Cloud 凭据。
    client: Client,
}

impl IndexTranslateTranslator {
    /// 使用独立的直连客户端，保证每条请求的等待时间有上限。
    fn new() -> Result<Self> {
        Ok(Self {
            endpoint: Url::parse(INDEX_TRANSLATE_ENDPOINT).expect("valid Index-Translate endpoint"),
            client: Self::client(INDEX_TRANSLATE_TIMEOUT)?,
        })
    }

    /// 构建直连客户端，测试可用较短超时覆盖网络等待失败。
    fn client(timeout: Duration) -> Result<Client> {
        Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(timeout)
            .retry(reqwest::retry::never())
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(INDEX_TRANSLATE_USER_AGENT)
            .build()
            .map_err(index_translate_request_error)
    }
}

#[derive(Debug, Clone)]
pub struct LocalHttpTranslator {
    config: LocalHttpConfig,
    client: Client,
}

impl LocalHttpTranslator {
    pub fn new(config: LocalHttpConfig, client: Client) -> Self {
        Self { config, client }
    }
}

#[async_trait]
impl Translator for SnapTextCloudTranslator {
    /// 按输入顺序逐条翻译，各条请求独立处理认证错误。
    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse> {
        validate_translate_request(&req)?;
        if !self.config.enabled {
            return Err(Error::Translate(
                "SnapText Cloud provider is disabled".to_owned(),
            ));
        }

        let endpoint = snaptext_cloud_translate_endpoint(&self.config)?;
        let identity = CloudDeviceIdentity::load_or_create(&self.config)?;
        ensure_snaptext_cloud_registered(&self.config, &self.client, &identity, false).await?;
        let mut translated_texts = Vec::with_capacity(req.texts.len());
        let mut dictionary_entries = Vec::new();
        // The cloud API is intentionally single-text; keep the desktop batch contract by
        // issuing ordered per-item requests and returning the same number of translations.
        for text in &req.texts {
            let mut payload = snaptext_cloud_payload(&req, text, identity.device_id());
            payload["privacy_sensitive"] = json!(self.config.privacy_sensitive);
            let body =
                serde_json::to_vec(&payload).map_err(|err| Error::Translate(err.to_string()))?;
            let response = send_signed_snaptext_cloud_translate(
                &self.config,
                &self.client,
                &endpoint,
                &identity,
                body,
            )
            .await?;
            translated_texts.push(response.translated_text);
            dictionary_entries.extend(response.dictionary_entries);
        }
        validate_translate_response_texts(&translated_texts, req.texts.len())?;

        Ok(TranslateResponse {
            translated_texts,
            dictionary_entries,
            provider: TranslatorProvider::SnapTextCloud,
        })
    }
}

#[async_trait]
impl Translator for OpenAiCompatibleTranslator {
    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse> {
        validate_translate_request(&req)?;
        let api_key = required_key(self.config.api_key.as_deref(), "OpenAI compatible")?;
        let endpoint = openai_chat_endpoint(&self.config)?;
        let payload = openai_payload(&self.config, &req);

        let value = self
            .client
            .post(endpoint)
            .bearer_auth(api_key)
            .json(&payload)
            .send()
            .await?
            .error_for_status_json::<Value>()
            .await?;

        let content = value
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                Error::Translate("OpenAI response missing message content".to_owned())
            })?;
        let translated_texts = parse_openai_content(content)?;
        validate_translate_response_texts(&translated_texts, req.texts.len())?;

        Ok(TranslateResponse {
            translated_texts,
            dictionary_entries: Vec::new(),
            provider: TranslatorProvider::OpenAiCompatible,
        })
    }
}

#[async_trait]
impl Translator for DeepLTranslator {
    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse> {
        validate_translate_request(&req)?;
        let api_key = required_key(self.config.api_key.as_deref(), "DeepL")?;
        let endpoint = deepl_translate_endpoint(&self.config)?;
        let payload = deepl_payload(&req);

        let value = self
            .client
            .post(endpoint)
            .header("Authorization", format!("DeepL-Auth-Key {api_key}"))
            .json(&payload)
            .send()
            .await?
            .error_for_status_json::<Value>()
            .await?;
        let translated_texts = value
            .get("translations")
            .and_then(Value::as_array)
            .ok_or_else(|| Error::Translate("DeepL response missing translations".to_owned()))?
            .iter()
            .map(|item| {
                item.get("text")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| Error::Translate("DeepL translation missing text".to_owned()))
            })
            .collect::<Result<Vec<_>>>()?;
        validate_translate_response_texts(&translated_texts, req.texts.len())?;

        Ok(TranslateResponse {
            translated_texts,
            dictionary_entries: Vec::new(),
            provider: TranslatorProvider::DeepL,
        })
    }
}

#[async_trait]
impl Translator for GoogleTranslator {
    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse> {
        validate_translate_request(&req)?;
        let api_key = required_key(self.config.api_key.as_deref(), "Google Translate")?;
        let payload = google_payload(&req, api_key);

        let value = self
            .client
            .post(self.config.base_url.clone())
            .json(&payload)
            .send()
            .await?
            .error_for_status_json::<Value>()
            .await?;
        let translated_texts = value
            .pointer("/data/translations")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                Error::Translate("Google response missing data.translations".to_owned())
            })?
            .iter()
            .map(|item| {
                item.get("translatedText")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| {
                        Error::Translate("Google translation missing translatedText".to_owned())
                    })
            })
            .collect::<Result<Vec<_>>>()?;
        validate_translate_response_texts(&translated_texts, req.texts.len())?;

        Ok(TranslateResponse {
            translated_texts,
            dictionary_entries: Vec::new(),
            provider: TranslatorProvider::Google,
        })
    }
}

#[async_trait]
impl Translator for GoogleWebTranslator {
    /// Translates ordered inputs once each; rejects oversized text before sending any requests.
    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse> {
        validate_translate_request(&req)?;
        for text in &req.texts {
            let count = text.chars().count();
            if count > MAX_GOOGLE_WEB_TEXT_CHARS {
                return Err(Error::Translate(format!(
                    "Google Web Translate text is too long: {count} characters; maximum is {MAX_GOOGLE_WEB_TEXT_CHARS}"
                )));
            }
        }
        let source = req
            .source
            .as_ref()
            .map(|source| google_web_language_code(&source.0))
            .filter(|source| !source.is_empty())
            .unwrap_or_else(|| "auto".to_owned());
        let target = google_web_language_code(&req.target.0);
        let mut translated_texts = Vec::with_capacity(req.texts.len());
        // The web endpoint accepts one text. Keep input ordering and stop immediately on failure.
        for text in &req.texts {
            let response = self
                .client
                .get(google_web_url(&self.endpoint, text, &source, &target))
                .timeout(Duration::from_secs(20))
                .header(reqwest::header::USER_AGENT, GOOGLE_WEB_USER_AGENT)
                .header(reqwest::header::ACCEPT, "application/json, text/plain, */*")
                .header(reqwest::header::ACCEPT_LANGUAGE, "en-US,en;q=0.9")
                .send()
                .await
                .map_err(google_web_request_error)?;
            let status = response.status();
            if status == StatusCode::TOO_MANY_REQUESTS {
                return Err(Error::Translate(
                    "Google Web Translate rate limited this device (HTTP 429); try again later"
                        .to_owned(),
                ));
            }
            if !status.is_success() {
                return Err(Error::Translate(format!(
                    "Google Web Translate request failed with HTTP {status}"
                )));
            }
            let value: Value = response.json().await.map_err(google_web_request_error)?;
            translated_texts.push(parse_google_web_translate_text(&value)?);
        }
        validate_translate_response_texts(&translated_texts, req.texts.len())?;
        Ok(TranslateResponse {
            translated_texts,
            dictionary_entries: Vec::new(),
            provider: TranslatorProvider::GoogleWeb,
        })
    }
}

#[async_trait]
impl Translator for IndexTranslateTranslator {
    /// 按顺序翻译每条原文，任一请求失败时不返回部分结果。
    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse> {
        validate_translate_request(&req)?;
        let mut translated_texts = Vec::with_capacity(req.texts.len());
        for text in &req.texts {
            let response = self
                .client
                .post(self.endpoint.clone())
                .json(&index_translate_payload(&req, text))
                .send()
                .await
                .map_err(index_translate_request_error)?;
            let status = response.status();
            if status == StatusCode::TOO_MANY_REQUESTS {
                return Err(Error::Translate(
                    "Index-Translate was rate limited (HTTP 429). Try again later.".to_owned(),
                ));
            }
            if !status.is_success() {
                // 错误正文可能回显原文，只保留 HTTP 状态。
                return Err(Error::Translate(format!(
                    "Index-Translate is unavailable (HTTP {}). Try again later or switch translation services.",
                    status.as_u16(),
                )));
            }
            let value: Value = response
                .json()
                .await
                .map_err(index_translate_request_error)?;
            translated_texts.push(parse_index_translate_text(&value)?);
        }
        Ok(TranslateResponse {
            translated_texts,
            dictionary_entries: Vec::new(),
            provider: TranslatorProvider::IndexTranslate,
        })
    }
}

#[async_trait]
impl Translator for LocalHttpTranslator {
    async fn translate(&self, req: TranslateRequest) -> Result<TranslateResponse> {
        validate_translate_request(&req)?;
        let value = self
            .client
            .post(self.config.endpoint.clone())
            .json(&req)
            .send()
            .await?
            .error_for_status_json::<Value>()
            .await?;
        let translated_texts = parse_local_http_response(value)?;
        validate_translate_response_texts(&translated_texts, req.texts.len())?;

        Ok(TranslateResponse {
            translated_texts,
            dictionary_entries: Vec::new(),
            provider: TranslatorProvider::LocalHttp,
        })
    }
}

pub fn validate_translate_request(req: &TranslateRequest) -> Result<()> {
    if req.texts.is_empty() {
        return Err(Error::Translate(
            "translation request must contain at least one text".to_owned(),
        ));
    }
    if req.texts.len() > MAX_TRANSLATE_TEXTS {
        return Err(Error::Translate(format!(
            "translation request contains {} texts; maximum is {}",
            req.texts.len(),
            MAX_TRANSLATE_TEXTS
        )));
    }
    if req.texts.iter().any(|text| text.trim().is_empty()) {
        return Err(Error::Translate(
            "translation request cannot contain empty text".to_owned(),
        ));
    }
    let mut total_chars = 0usize;
    for text in &req.texts {
        let char_count = text.chars().count();
        if char_count > MAX_TRANSLATE_TEXT_CHARS {
            return Err(Error::Translate(format!(
                "translation text is too long: {char_count} characters; maximum is {MAX_TRANSLATE_TEXT_CHARS}"
            )));
        }
        total_chars += char_count;
    }
    if total_chars > MAX_TRANSLATE_TOTAL_CHARS {
        return Err(Error::Translate(format!(
            "translation request is too long: {total_chars} characters; maximum is {MAX_TRANSLATE_TOTAL_CHARS}"
        )));
    }
    if req.target.0.trim().is_empty() {
        return Err(Error::Translate(
            "target language cannot be empty".to_owned(),
        ));
    }
    Ok(())
}

pub fn validate_translate_response_texts(
    translated_texts: &[String],
    expected_count: usize,
) -> Result<()> {
    if translated_texts.len() != expected_count {
        return Err(Error::Translate(format!(
            "translator returned {} texts for {expected_count} input texts",
            translated_texts.len()
        )));
    }
    if translated_texts.iter().any(|text| text.trim().is_empty()) {
        return Err(Error::Translate(
            "translator returned empty text".to_owned(),
        ));
    }

    Ok(())
}

/// 与工作台采用相同的中英自动目标规则，保留用户明确指定的目标语言。
pub fn resolve_auto_target_lang(text: &str, target: Lang) -> Lang {
    if !is_auto_lang(&target) {
        return target;
    }

    // 自动目标语言只在中英之间切换，保持规则简单且可预测。
    if contains_chinese(text) {
        Lang(ENGLISH_TARGET_LANG.to_owned())
    } else {
        Lang(CHINESE_TARGET_LANG.to_owned())
    }
}

pub fn is_auto_lang(lang: &Lang) -> bool {
    lang.0.trim().eq_ignore_ascii_case(AUTO_TARGET_LANG)
}

fn required_key<'a>(key: Option<&'a str>, provider: &str) -> Result<&'a str> {
    key.filter(|value| !value.trim().is_empty())
        .ok_or_else(|| Error::Translate(format!("{provider} API key is required")))
}

fn openai_chat_endpoint(config: &OpenAiCompatibleConfig) -> Result<Url> {
    join_url(&config.base_url, "chat/completions")
}

fn deepl_translate_endpoint(config: &DeepLConfig) -> Result<Url> {
    join_url(&config.base_url, "translate")
}

fn snaptext_cloud_translate_endpoint(config: &SnapTextCloudConfig) -> Result<Url> {
    cloud_translate_endpoint(config)
}

/// 与云端 OCR 和语音共用设备注册，避免创建重复设备身份。
pub(crate) async fn ensure_snaptext_cloud_registered(
    config: &SnapTextCloudConfig,
    client: &Client,
    identity: &CloudDeviceIdentity,
    force: bool,
) -> Result<()> {
    if !force && is_registered_locally(&config.endpoint, identity.device_id()) {
        return Ok(());
    }

    let endpoint = cloud_register_endpoint(config)?;
    let payload = json!({
        "device_id": identity.device_id(),
        "public_key": identity.public_key_base64(),
        "client_version": env!("CARGO_PKG_VERSION"),
        "platform": std::env::consts::OS,
        "system_version": system_version(),
    });
    let response = client.post(endpoint).json(&payload).send().await?;
    let status = response.status();
    let body = response.text().await?;
    if status == StatusCode::CONFLICT {
        mark_registered_locally(&config.endpoint, identity.device_id())?;
        return Ok(());
    }
    if !status.is_success() {
        return Err(http_status_error(status, body));
    }
    mark_registered_locally(&config.endpoint, identity.device_id())
}

/// 校时、重新注册和网络重试各有独立上限，每次发送都重新签名。
async fn send_signed_snaptext_cloud_translate(
    config: &SnapTextCloudConfig,
    client: &Client,
    endpoint: &Url,
    identity: &CloudDeviceIdentity,
    body: Vec<u8>,
) -> Result<SnapTextCloudTranslateResponse> {
    let mut auth = identity.request_auth(endpoint);
    let mut registered_again = false;
    let mut retried_connection = false;
    loop {
        let response = auth
            .signed_request(client, reqwest::Method::POST, &body)?
            .header("content-type", "application/json")
            .body(body.clone())
            .send()
            .await;
        let response = match response {
            Ok(response) => response,
            Err(error) if !retried_connection && (error.is_timeout() || error.is_connect()) => {
                retried_connection = true;
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let time = auth.observe_response(&response);
        let status = response.status();
        let text = response.text().await?;
        if status.is_success() {
            return serde_json::from_str(&text).map_err(|err| Error::Translate(err.to_string()));
        }
        let error = parse_snaptext_cloud_error(status, &text);
        let code = error.code.as_deref();
        if auth
            .retry_expired_signature(code, time)
            .map_err(Error::Translate)?
        {
            continue;
        }
        if code == Some("device_not_registered") && !registered_again {
            registered_again = true;
            ensure_snaptext_cloud_registered(config, client, identity, true).await?;
            continue;
        }
        return Err(snaptext_cloud_error(error));
    }
}

fn parse_snaptext_cloud_error(status: StatusCode, body: &str) -> SnapTextCloudErrorBody {
    serde_json::from_str::<SnapTextCloudErrorResponse>(body)
        .ok()
        .and_then(|value| value.error)
        .unwrap_or_else(|| SnapTextCloudErrorBody {
            code: None,
            message: Some(format!("HTTP {status}: {body}")),
        })
}

/// 返回签名云请求使用的平台版本元数据。
pub(crate) fn system_version() -> String {
    let version = platform_system_version().unwrap_or_else(|| std::env::consts::OS.to_owned());
    format!("{} {}", std::env::consts::OS, version.trim())
        .trim()
        .to_owned()
}

fn platform_system_version() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        return command_output("sw_vers", &["-productVersion"]);
    }
    #[cfg(target_os = "windows")]
    {
        return command_output("cmd", &["/C", "ver"]);
    }
    #[cfg(target_os = "linux")]
    {
        return linux_pretty_version().or_else(|| command_output("uname", &["-sr"]));
    }
    #[allow(unreachable_code)]
    command_output("uname", &["-sr"])
}

fn command_output(command: &str, args: &[&str]) -> Option<String> {
    // System version is non-sensitive operational metadata; failures fall back to OS name.
    let output = Command::new(command).args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!value.is_empty()).then_some(value)
}

#[cfg(target_os = "linux")]
fn linux_pretty_version() -> Option<String> {
    let content = std::fs::read_to_string("/etc/os-release").ok()?;
    content.lines().find_map(|line| {
        let value = line.strip_prefix("PRETTY_NAME=")?;
        Some(value.trim_matches('"').to_owned())
    })
}

fn snaptext_cloud_error(error: SnapTextCloudErrorBody) -> Error {
    Error::Translate(error.message.unwrap_or_else(|| {
        error
            .code
            .unwrap_or_else(|| "SnapText Cloud request failed".to_owned())
    }))
}

fn snaptext_cloud_payload(req: &TranslateRequest, text: &str, device_id: &str) -> Value {
    let source_lang = snaptext_cloud_source_lang(req, text);
    json!({
        "text": text,
        "source_lang": source_lang,
        "target_lang": req.target.0,
        "scene": "text",
        "mode": "balanced",
        "client_version": env!("CARGO_PKG_VERSION"),
        "device_id": device_id,
    })
}

fn snaptext_cloud_source_lang(req: &TranslateRequest, text: &str) -> String {
    if let Some(source) = req.source.as_ref() {
        return source.0.clone();
    }

    // 官方源的自动识别对单字中文不稳定；明显含中文且目标非中文时显式声明源语言。
    if target_is_not_chinese(&req.target) && contains_chinese(text) {
        return "zh_cn".to_owned();
    }

    "auto".to_owned()
}

fn target_is_not_chinese(target: &Lang) -> bool {
    let value = target.0.trim().to_ascii_lowercase();
    value != "zh" && value != "zh_cn" && value != "zh-cn" && value != "zh_tw" && value != "zh-tw"
}

/// 先识别日语假名、韩文字母，避免共享汉字误导目标语言和云端源语言。
fn contains_chinese(text: &str) -> bool {
    let mut has_han = false;
    for ch in text.chars() {
        match ch {
            '\u{3040}'..='\u{30ff}'
            | '\u{1100}'..='\u{11ff}'
            | '\u{3130}'..='\u{318f}'
            | '\u{ac00}'..='\u{d7af}' => return false,
            '\u{3400}'..='\u{9fff}' => has_han = true,
            _ => {}
        }
    }
    has_han
}

/// 构造官方单条纯文本翻译提示，避免模型回显 JSON 请求结构。
fn index_translate_payload(req: &TranslateRequest, text: &str) -> Value {
    let target = index_translate_language(&resolve_auto_target_lang(text, req.target.clone()).0);
    let source = req
        .source
        .as_ref()
        .filter(|lang| !lang.0.trim().is_empty() && !is_auto_lang(lang))
        .map(|lang| index_translate_language(&lang.0))
        .unwrap_or_default();
    let prompt = format!(
        "请将以下{source}文本翻译为{target}，直接输出翻译结果，不要进行任何解释。\n\n{text}"
    );

    json!({
        "model": INDEX_TRANSLATE_MODEL,
        "messages": [{ "role": "user", "content": prompt }],
        "temperature": 0,
        "max_tokens": 4096,
        "stream": false,
        "chat_template_kwargs": { "enable_thinking": false },
    })
}

/// 使用官方提示中的语言名，其余语言沿用应用提供的语言代码。
fn index_translate_language(code: &str) -> String {
    let normalized = code.trim().to_ascii_lowercase().replace('_', "-");
    match normalized.as_str() {
        "zh" | "zh-cn" | "zh-hans" | "zh-sg" => "简体中文".to_owned(),
        "zh-tw" | "zh-hant" | "zh-hk" | "zh-mo" => "繁體中文".to_owned(),
        "en" => "英语".to_owned(),
        "ja" => "日语".to_owned(),
        "ko" => "韩语".to_owned(),
        "fr" => "法语".to_owned(),
        "de" => "德语".to_owned(),
        "es" => "西班牙语".to_owned(),
        _ => normalized,
    }
}

/// 只接受正常结束的纯译文，保留段落内部换行。
fn parse_index_translate_text(value: &Value) -> Result<String> {
    match value
        .pointer("/choices/0/finish_reason")
        .and_then(Value::as_str)
    {
        Some("stop") => {}
        Some("length") => {
            return Err(Error::Translate(
                "Index-Translate truncated the translation. Shorten the text and try again."
                    .to_owned(),
            ));
        }
        _ => {
            return Err(Error::Translate(
                "Index-Translate did not complete the translation. Try again or switch translation services."
                    .to_owned(),
            ));
        }
    }
    value
        .pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| {
            Error::Translate(
                "Index-Translate returned no translation. Try again or switch translation services."
                    .to_owned(),
            )
        })
}

/// 将网络错误转换成固定文案，避免将原文或上游正文带入界面与日志。
fn index_translate_request_error(error: reqwest::Error) -> Error {
    let message = if error.is_timeout() {
        "Index-Translate timed out. Try again or shorten the text."
    } else if error.is_connect() {
        "Could not connect to Index-Translate. Check your network and try again."
    } else if error.is_decode() {
        "Index-Translate returned an invalid response. Try again later or switch translation services."
    } else {
        "The Index-Translate request failed. Try again or switch translation services."
    };
    Error::Translate(message.to_owned())
}

fn openai_payload(config: &OpenAiCompatibleConfig, req: &TranslateRequest) -> Value {
    let source = req
        .source
        .as_ref()
        .map(|lang| lang.0.as_str())
        .unwrap_or("auto");

    json!({
        "model": config.model,
        "messages": [
            {
                "role": "system",
                "content": "Translate each input item into the target language. Return only a JSON array of translated strings in the same order."
            },
            {
                "role": "user",
                "content": json!({
                    "source": source,
                    "target": req.target.0,
                    "texts": req.texts,
                }).to_string()
            }
        ],
        "temperature": 0
    })
}

/// Converts app language identifiers into DeepL's source and target language codes.
fn deepl_language_code(language: &str, is_source: bool) -> String {
    let normalized = language.trim().replace('_', "-").to_ascii_uppercase();
    match normalized.as_str() {
        "ZH" | "ZH-CN" | "ZH-SG" | "ZH-HANS" if is_source => "ZH".to_owned(),
        "ZH-TW" | "ZH-HK" | "ZH-MO" | "ZH-HANT" if is_source => "ZH".to_owned(),
        "ZH" | "ZH-CN" | "ZH-SG" | "ZH-HANS" => "ZH-HANS".to_owned(),
        "ZH-TW" | "ZH-HK" | "ZH-MO" | "ZH-HANT" => "ZH-HANT".to_owned(),
        "NO" => "NB".to_owned(),
        _ => normalized,
    }
}

/// Converts Chinese app identifiers into the codes accepted by Google Translate v2.
fn google_language_code(language: &str) -> String {
    let normalized = language.trim().replace('_', "-");
    match normalized.to_ascii_lowercase().as_str() {
        "zh-cn" | "zh-sg" | "zh-hans" => "zh-CN".to_owned(),
        "zh-tw" | "zh-hk" | "zh-mo" | "zh-hant" => "zh-TW".to_owned(),
        _ => normalized,
    }
}

/// Serializes a DeepL request with provider-specific language codes and automatic detection.
fn deepl_payload(req: &TranslateRequest) -> Value {
    let mut payload = json!({
        "text": req.texts,
        "target_lang": deepl_language_code(&req.target.0, false),
    });
    if let Some(source) = req.source.as_ref()
        && !source.0.trim().eq_ignore_ascii_case("auto")
    {
        payload["source_lang"] = Value::String(deepl_language_code(&source.0, true));
    }
    payload
}

/// Serializes a Google request while preserving Simplified versus Traditional Chinese.
fn google_payload(req: &TranslateRequest, api_key: &str) -> Value {
    let mut payload = json!({
        "q": req.texts,
        "target": google_language_code(&req.target.0),
        "format": "text",
        "key": api_key,
    });
    if let Some(source) = req.source.as_ref()
        && !source.0.trim().eq_ignore_ascii_case("auto")
    {
        payload["source"] = Value::String(google_language_code(&source.0));
    }
    payload
}

/// Maps the same language aliases as the cloud Google Web adapter, including automatic detection.
fn google_web_language_code(language: &str) -> String {
    let normalized = google_language_code(language);
    match normalized.to_ascii_lowercase().as_str() {
        "zh" => "zh-CN".to_owned(),
        "en-us" | "en-gb" => "en".to_owned(),
        "jp" => "ja".to_owned(),
        "pt-br" => "pt".to_owned(),
        "auto" => "auto".to_owned(),
        _ => normalized,
    }
}

/// Encodes text as one query value and requests the cloud adapter's translation/dictionary format.
fn google_web_url(endpoint: &Url, text: &str, source: &str, target: &str) -> Url {
    let mut url = endpoint.clone();
    url.query_pairs_mut()
        .clear()
        .append_pair("client", "gtx")
        .append_pair("sl", source)
        .append_pair("tl", target)
        .append_pair("dt", "t")
        .append_pair("dt", "bd")
        .append_pair("strip", "1")
        .append_pair("nonced", "1")
        .append_pair("q", text);
    url
}

/// Concatenates every translated segment without losing whitespace or accepting partial malformed output.
fn parse_google_web_translate_text(value: &Value) -> Result<String> {
    let chunks = value.get(0).and_then(Value::as_array).ok_or_else(|| {
        Error::Translate("Google Web Translate response missing translation chunks".to_owned())
    })?;
    let mut translated = String::new();
    for chunk in chunks {
        let text = chunk
            .as_array()
            .and_then(|chunk| chunk.first())
            .and_then(Value::as_str)
            .ok_or_else(|| {
                Error::Translate(
                    "Google Web Translate response contains an invalid translation chunk"
                        .to_owned(),
                )
            })?;
        translated.push_str(text);
    }
    if translated.trim().is_empty() {
        return Err(Error::Translate(
            "Google Web Translate response missing translated text".to_owned(),
        ));
    }
    Ok(translated)
}

/// Avoids including the request URL or response body, either of which can contain private source text.
fn google_web_request_error(error: reqwest::Error) -> Error {
    let message = if error.is_timeout() {
        "Google Web Translate request timed out"
    } else if error.is_decode() {
        "Google Web Translate returned invalid JSON"
    } else if error.is_connect() {
        "Google Web Translate could not connect; check this device's network"
    } else {
        "Google Web Translate request failed"
    };
    Error::Translate(message.to_owned())
}

fn join_url(base: &Url, path: &str) -> Result<Url> {
    let mut url = base.clone();
    let mut base_path = url.path().trim_end_matches('/').to_owned();
    if !path.is_empty() {
        base_path.push('/');
        base_path.push_str(path.trim_start_matches('/'));
    }
    url.set_path(&base_path);
    Ok(url)
}

fn parse_openai_content(content: &str) -> Result<Vec<String>> {
    if let Ok(texts) = serde_json::from_str::<Vec<String>>(content) {
        return Ok(texts);
    }

    // Some OpenAI-compatible services return a plain string. Keep that usable
    // for single-item translations while still preferring structured JSON.
    Ok(vec![content.trim().to_owned()])
}

fn parse_local_http_response(value: Value) -> Result<Vec<String>> {
    if let Some(texts) = value.get("translated_texts").and_then(Value::as_array) {
        return texts
            .iter()
            .map(|item| {
                item.as_str().map(str::to_owned).ok_or_else(|| {
                    Error::Translate("local_http translated_texts must be strings".to_owned())
                })
            })
            .collect::<Result<Vec<_>>>();
    }

    if let Some(text) = value.get("translated_text").and_then(Value::as_str) {
        return Ok(vec![text.to_owned()]);
    }

    Err(Error::Translate(
        "local_http response must include translated_texts or translated_text".to_owned(),
    ))
}

trait JsonStatusExt {
    async fn error_for_status_json<T>(self) -> Result<T>
    where
        T: serde::de::DeserializeOwned;
}

impl JsonStatusExt for reqwest::Response {
    async fn error_for_status_json<T>(self) -> Result<T>
    where
        T: serde::de::DeserializeOwned,
    {
        let status = self.status();
        let text = self.text().await?;
        if !status.is_success() {
            return Err(http_status_error(status, text));
        }

        serde_json::from_str(&text).map_err(|err| Error::Translate(err.to_string()))
    }
}

fn http_status_error(status: StatusCode, body: String) -> Error {
    if let Ok(value) = serde_json::from_str::<Value>(&body)
        && let Some(message) = value.pointer("/error/message").and_then(Value::as_str)
    {
        if message.contains("localhost:11434") {
            return Error::Translate(
                "local SnapText Cloud debug service is unavailable".to_owned(),
            );
        }
        return Error::Translate(format!("provider failed with HTTP {status}: {message}"));
    }

    Error::Translate(format!("HTTP {status}: {body}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use std::{
        collections::HashMap,
        io::{Read, Write},
        net::{TcpListener, TcpStream},
        sync::mpsc::{self, Receiver},
        thread::{self, JoinHandle},
        time::Duration,
    };

    #[derive(Debug)]
    struct RecordedRequest {
        /// HTTP verb captured by the local test server.
        method: String,
        /// Request path and encoded query captured without accessing the public network.
        path: String,
        /// Case-normalized headers used to assert credentials are not sent.
        headers: HashMap<String, String>,
        /// Request payload, empty for Google Web GET requests.
        body: String,
        /// 原始二进制请求体，用于校验 multipart 签名及实际上传图像。
        raw_body: Vec<u8>,
    }

    struct MockServer {
        /// 回环服务地址，端口由系统分配。
        url: Url,
        /// 按发送顺序捕获的请求。
        requests: Receiver<RecordedRequest>,
        /// 响应全部发出后退出的服务线程。
        handle: JoinHandle<()>,
    }

    impl MockServer {
        fn spawn(response_body: &'static str) -> Self {
            Self::spawn_sequence(vec![response_body])
        }

        /// Serves successful responses in input order for existing provider integration tests.
        fn spawn_sequence(response_bodies: Vec<&'static str>) -> Self {
            Self::spawn_responses(
                response_bodies
                    .into_iter()
                    .map(|body| (200, body))
                    .collect(),
            )
        }

        /// Serves deterministic status/body pairs to exercise provider failures without Google access.
        fn spawn_responses(responses: Vec<(u16, &'static str)>) -> Self {
            Self::spawn_with_dates(
                responses
                    .into_iter()
                    .map(|(status, body)| (status, body, None))
                    .collect(),
            )
        }

        /// 为指定响应添加 HTTP Date，模拟云服务与本机的时间差。
        fn spawn_with_dates(responses: Vec<(u16, &'static str, Option<&'static str>)>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
            let url = Url::parse(&format!("http://{}", listener.local_addr().expect("addr")))
                .expect("mock server URL");
            let (requests_tx, requests_rx) = mpsc::channel();

            let handle = thread::spawn(move || {
                for (status, response_body, date) in responses {
                    let (mut stream, _) = listener.accept().expect("accept request");
                    let request = read_http_request(&mut stream).expect("read request");
                    requests_tx.send(request).expect("record request");

                    // Keep the response intentionally small and deterministic so provider tests
                    // exercise reqwest's JSON/status handling without depending on the network.
                    let date_header = date
                        .map(|value| format!("date: {value}\r\n"))
                        .unwrap_or_default();
                    write!(
                        stream,
                        "HTTP/1.1 {status} Mock\r\n{date_header}content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        response_body.len(),
                        response_body
                    )
                    .expect("write mock response");
                }
            });

            Self {
                url,
                requests: requests_rx,
                handle,
            }
        }

        fn endpoint(&self, path: &str) -> Url {
            self.url.join(path).expect("mock endpoint")
        }

        fn take_request(self) -> RecordedRequest {
            let request = self
                .requests
                .recv_timeout(Duration::from_secs(5))
                .expect("mock request");
            self.handle.join().expect("mock server thread");
            request
        }
    }

    /// 捕获单条请求并保持连接打开，直到超时的客户端关闭连接。
    fn stalled_index_translate_server() -> MockServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind stalled server");
        let url = Url::parse(&format!("http://{}", listener.local_addr().expect("addr")))
            .expect("stalled server URL");
        let (requests_tx, requests) = mpsc::channel();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept request");
            let request = read_http_request(&mut stream).expect("read request");
            requests_tx.send(request).expect("record request");
            let mut byte = [0];
            let _ = stream.read(&mut byte);
        });
        MockServer {
            url,
            requests,
            handle,
        }
    }

    fn read_http_request(stream: &mut TcpStream) -> std::io::Result<RecordedRequest> {
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut bytes = Vec::new();
        let mut chunk = [0_u8; 4096];
        let header_end = loop {
            let read = stream.read(&mut chunk)?;
            if read == 0 {
                break None;
            }
            bytes.extend_from_slice(&chunk[..read]);
            if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                break Some(index + 4);
            }
        }
        .expect("mock request headers");

        let header_text = String::from_utf8_lossy(&bytes[..header_end]);
        let mut lines = header_text.split("\r\n");
        let request_line = lines.next().expect("request line");
        let mut request_parts = request_line.split_whitespace();
        let method = request_parts.next().expect("method").to_owned();
        let path = request_parts.next().expect("path").to_owned();

        let mut headers = HashMap::new();
        for line in lines.filter(|line| !line.is_empty()) {
            if let Some((name, value)) = line.split_once(':') {
                headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
            }
        }

        let content_length = headers
            .get("content-length")
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(0);
        while bytes.len() < header_end + content_length {
            let read = stream.read(&mut chunk)?;
            if read == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..read]);
        }

        let body =
            String::from_utf8_lossy(&bytes[header_end..header_end + content_length]).to_string();
        Ok(RecordedRequest {
            method,
            path,
            headers,
            body,
            raw_body: bytes[header_end..header_end + content_length].to_vec(),
        })
    }

    #[tokio::test]
    async fn registry_uses_configured_provider() {
        let mut config = AppConfig::default().translator;
        config.provider = TranslatorProvider::LocalHttp;
        let registry = TranslatorRegistry::new(config);

        let err = registry
            .translate(TranslateRequest {
                texts: vec!["hello".to_owned()],
                source: None,
                target: Lang("zh".to_owned()),
            })
            .await
            .expect_err("local server is unavailable");

        assert_eq!(registry.provider(), &TranslatorProvider::LocalHttp);
        assert!(err.to_string().contains("translation failed"));
    }

    #[test]
    fn deepl_payload_uses_expected_shape() {
        let payload = deepl_payload(&sample_request());

        assert_eq!(payload["text"], json!(["Hello"]));
        assert_eq!(payload["source_lang"], "EN");
        assert_eq!(payload["target_lang"], "FR");
    }

    #[test]
    fn google_payload_uses_expected_shape() {
        let payload = google_payload(&sample_request(), "key-123");

        assert_eq!(payload["q"], json!(["Hello"]));
        assert_eq!(payload["source"], "en");
        assert_eq!(payload["target"], "fr");
        assert_eq!(payload["format"], "text");
        assert_eq!(payload["key"], "key-123");
    }

    /// Exercises the direct provider's actual HTTP request, segment joining, and sequential batches.
    #[tokio::test]
    async fn google_web_translates_directly_without_cloud_or_api_credentials() {
        let server = MockServer::spawn_sequence(vec![
            r#"[[["你好 ","Hello "],["世界！","world!"]],null,"en"]"#,
            r#"[[["第二段","Second"]],null,"en"]"#,
        ]);
        let mut translator = GoogleWebTranslator::new().expect("direct client");
        translator.endpoint = server.endpoint("translate_a/single");
        let original = "Hello & world!\n含中文 + ? #";
        let response = translator
            .translate(TranslateRequest {
                texts: vec![original.to_owned(), "Second".to_owned()],
                source: None,
                target: Lang("zh_cn".to_owned()),
            })
            .await
            .expect("direct translation");
        assert_eq!(response.provider, TranslatorProvider::GoogleWeb);
        assert_eq!(response.translated_texts, ["你好 世界！", "第二段"]);
        assert!(response.dictionary_entries.is_empty());
        for text in [original, "Second"] {
            let request = server
                .requests
                .recv_timeout(Duration::from_secs(5))
                .expect("direct request");
            assert_eq!(request.method, "GET");
            assert!(request.body.is_empty());
            let url = server.url.join(&request.path).expect("query URL");
            assert_eq!(url.path(), "/translate_a/single");
            let pairs: Vec<_> = url.query_pairs().collect();
            for (name, value) in [
                ("client", "gtx"),
                ("sl", "auto"),
                ("tl", "zh-CN"),
                ("q", text),
            ] {
                assert!(
                    pairs
                        .iter()
                        .any(|(key, actual)| key == name && actual == value)
                );
            }
            assert_eq!(pairs.iter().filter(|(key, _)| key == "q").count(), 1);
            assert!(request.headers.contains_key("user-agent"));
            assert!(
                !request
                    .headers
                    .keys()
                    .any(|name| name == "authorization" || name.starts_with("x-snaptext-"))
            );
            assert!(
                !pairs
                    .iter()
                    .any(|(key, _)| key == "key" || key == "device_id")
            );
        }
        server.handle.join().expect("server completed");
    }

    /// Keeps web language aliases aligned with the cloud adapter, including both Chinese scripts.
    #[test]
    fn google_web_maps_language_aliases() {
        for (language, expected) in [
            ("zh", "zh-CN"),
            ("zh_cn", "zh-CN"),
            ("zh-Hans", "zh-CN"),
            ("zh_tw", "zh-TW"),
            ("zh-Hant", "zh-TW"),
            ("en_US", "en"),
            ("en-gb", "en"),
            ("jp", "ja"),
            ("pt-br", "pt"),
            ("auto", "auto"),
        ] {
            assert_eq!(google_web_language_code(language), expected);
        }
    }

    /// Rejects malformed or empty translations rather than returning incomplete output as success.
    #[test]
    fn google_web_rejects_empty_and_malformed_segments() {
        for value in [
            json!(null),
            json!({"error": "failure"}),
            json!([]),
            json!([[]]),
            json!([[["  "]]]),
            json!([[["valid"], [null]]]),
        ] {
            assert!(
                parse_google_web_translate_text(&value).is_err(),
                "accepted {value}"
            );
        }
        assert_eq!(
            parse_google_web_translate_text(&json!([[["first\n"], ["second"]]])).expect("segments"),
            "first\nsecond"
        );
    }

    /// An oversized batch must fail before sending even its first otherwise valid text.
    #[tokio::test]
    async fn google_web_validates_all_input_before_http() {
        let mut translator = GoogleWebTranslator::new().expect("direct client");
        // A dropped listener provides a local unused port; a connection attempt would have a different error.
        let listener = TcpListener::bind("127.0.0.1:0").expect("reserve local port");
        translator.endpoint = Url::parse(&format!(
            "http://{}",
            listener.local_addr().expect("address")
        ))
        .expect("URL");
        drop(listener);
        let error = translator
            .translate(TranslateRequest {
                texts: vec![
                    "short".to_owned(),
                    "文".repeat(MAX_GOOGLE_WEB_TEXT_CHARS + 1),
                ],
                source: None,
                target: Lang("en".to_owned()),
            })
            .await
            .expect_err("oversized text")
            .to_string();
        assert!(error.contains("1001 characters"));
        assert!(error.contains("maximum is 1000"));
    }

    /// Counts Unicode characters rather than UTF-8 bytes and sends explicit traditional Chinese source.
    #[tokio::test]
    async fn google_web_accepts_unicode_limit_and_explicit_source() {
        let server = MockServer::spawn(r#"[[["translated"]]]"#);
        let mut translator = GoogleWebTranslator::new().expect("direct client");
        translator.endpoint = server.endpoint("translate_a/single");
        let original = "文".repeat(MAX_GOOGLE_WEB_TEXT_CHARS);
        translator
            .translate(TranslateRequest {
                texts: vec![original.clone()],
                source: Some(Lang("zh_tw".to_owned())),
                target: Lang("en_US".to_owned()),
            })
            .await
            .expect("Unicode limit");
        let request = server.take_request();
        let url = Url::parse(&format!("http://localhost{}", request.path)).expect("request URL");
        let query: HashMap<_, _> = url.query_pairs().collect();
        assert_eq!(query.get("sl").map(|value| value.as_ref()), Some("zh-TW"));
        assert_eq!(query.get("tl").map(|value| value.as_ref()), Some("en"));
        assert_eq!(
            query.get("q").map(|value| value.as_ref()),
            Some(original.as_str())
        );
    }

    /// HTTP and decoding failures stop the batch immediately and never include private request text.
    #[tokio::test]
    async fn google_web_reports_failures_without_retrying_or_leaking_input() {
        for (status, body, expected) in [
            (429, "PRIVATE_BODY", "HTTP 429"),
            (403, "PRIVATE_BODY", "HTTP 403"),
            (302, "PRIVATE_BODY", "HTTP 302"),
            (200, "PRIVATE_BODY", "invalid JSON"),
            (200, r#"[[[null]]]"#, "invalid translation chunk"),
        ] {
            let server = MockServer::spawn_responses(vec![(status, body)]);
            let mut translator = GoogleWebTranslator::new().expect("direct client");
            translator.endpoint = server.endpoint("translate_a/single");
            let error = translator
                .translate(TranslateRequest {
                    texts: vec!["PRIVATE_SOURCE".to_owned(), "must not be sent".to_owned()],
                    source: None,
                    target: Lang("zh_cn".to_owned()),
                })
                .await
                .expect_err("provider error")
                .to_string();
            assert!(error.contains(expected), "unexpected error: {error}");
            assert!(
                !error.contains("PRIVATE") && !error.contains("http://") && !error.contains("?q=")
            );
            let request = server.take_request();
            assert!(request.path.contains("PRIVATE_SOURCE"));
        }
    }

    /// Connection failures are sanitized because reqwest normally includes the source text query URL.
    #[tokio::test]
    async fn google_web_connection_error_excludes_the_query_url() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("reserve local port");
        let mut translator = GoogleWebTranslator::new().expect("direct client");
        translator.endpoint = Url::parse(&format!(
            "http://{}",
            listener.local_addr().expect("address")
        ))
        .expect("URL");
        drop(listener);
        let error = translator
            .translate(TranslateRequest {
                texts: vec!["PRIVATE_SOURCE".to_owned()],
                source: None,
                target: Lang("en".to_owned()),
            })
            .await
            .expect_err("unavailable server")
            .to_string();
        assert!(error.contains("could not connect"));
        assert!(!error.contains("PRIVATE_SOURCE") && !error.contains("http://"));
    }

    /// Ensures language choices emitted by the UI work for both external translation APIs.
    #[test]
    fn provider_payloads_map_app_chinese_and_norwegian_language_codes() {
        for (language, deepl_target, google_code) in [
            ("zh_cn", "ZH-HANS", "zh-CN"),
            ("zh_tw", "ZH-HANT", "zh-TW"),
            ("zh-Hans", "ZH-HANS", "zh-CN"),
            ("zh-Hant", "ZH-HANT", "zh-TW"),
        ] {
            let request = TranslateRequest {
                texts: vec!["Hello".to_owned()],
                source: Some(Lang(language.to_owned())),
                target: Lang(language.to_owned()),
            };
            let deepl = deepl_payload(&request);
            assert_eq!(deepl["source_lang"], "ZH");
            assert_eq!(deepl["target_lang"], deepl_target);
            let google = google_payload(&request, "test-key");
            assert_eq!(google["source"], google_code);
            assert_eq!(google["target"], google_code);
        }
        assert_eq!(deepl_language_code("no", false), "NB");
        assert_eq!(deepl_language_code("no", true), "NB");
    }

    /// Keeps automatic source detection enabled instead of sending an invalid AUTO language.
    #[test]
    fn provider_payloads_omit_automatic_source_language() {
        let request = TranslateRequest {
            texts: vec!["Hello".to_owned()],
            source: Some(Lang("auto".to_owned())),
            target: resolve_auto_target_lang("Hello", Lang("auto".to_owned())),
        };
        let deepl = deepl_payload(&request);
        assert!(deepl.get("source_lang").is_none());
        assert_eq!(deepl["target_lang"], "ZH-HANS");
        let google = google_payload(&request, "test-key");
        assert!(google.get("source").is_none());
        assert_eq!(google["target"], "zh-CN");
    }

    #[test]
    fn snaptext_cloud_payload_marks_chinese_source_for_non_chinese_target() {
        let req = TranslateRequest {
            texts: vec!["鸡".to_owned()],
            source: None,
            target: Lang("en".to_owned()),
        };

        let payload = snaptext_cloud_payload(&req, "鸡", "test-device");

        assert_eq!(payload["source_lang"], "zh_cn");
        assert_eq!(payload["target_lang"], "en");
    }

    #[test]
    fn snaptext_cloud_payload_keeps_auto_source_for_chinese_target() {
        let req = TranslateRequest {
            texts: vec!["鸡".to_owned()],
            source: None,
            target: Lang("zh_cn".to_owned()),
        };

        let payload = snaptext_cloud_payload(&req, "鸡", "test-device");

        assert_eq!(payload["source_lang"], "auto");
        assert_eq!(payload["target_lang"], "zh_cn");
    }

    /// 校时和设备重新注册可以连续发生，所有重试都应上传同一份 PNG。
    #[tokio::test]
    async fn cloud_ocr_sends_signed_region_without_translation_or_local_models() {
        use crate::ocr::{BBox, cloud::CloudOcrEngine};
        use sha2::{Digest, Sha256};
        let dir = tempfile::tempdir().expect("test identity directory");
        crate::cloud_auth::set_test_identity_path(dir.path().join("cloud-device.yaml"));
        let server = MockServer::spawn_with_dates(vec![
            (201, "{}", None),
            (401, EXPIRED_SIGNATURE, Some(CLOUD_DATE)),
            (401, r#"{"error":{"code":"device_not_registered"}}"#, None),
            (201, "{}", None),
            (
                200,
                r#"{"pages":[{"text":"识别结果","lines":[{"text":"识别结果","confidence":0.9,"bbox":[[-2.5,1.2],[15.2,9.0]]}]}]}"#,
                None,
            ),
            (429, r#"{"error":{"code":"ocr_quota_exceeded"}}"#, None),
        ]);
        let config = SnapTextCloudConfig {
            endpoint: server.endpoint("/prefix/"),
            enabled: false,
            ..Default::default()
        };
        let engine = CloudOcrEngine::new(config).expect("cloud OCR");
        let image = image::DynamicImage::new_rgb8(12, 6);
        let result = engine.recognize(image.clone()).await.expect("OCR result");
        assert_eq!(result.source_text, "识别结果");
        assert_eq!(
            result.text_lines[0].bbox,
            BBox {
                x: 0,
                y: 1,
                width: 12,
                height: 5
            }
        );
        assert_eq!(result.text_lines[0].confidence, 0.9);
        assert!(
            matches!(engine.recognize(image).await, Err(Error::Ocr(message)) if message.contains("额度"))
        );

        let captured = server.requests.iter().collect::<Vec<_>>();
        server.handle.join().expect("mock server finished");
        assert_eq!(
            captured
                .iter()
                .map(|req| req.path.as_str())
                .collect::<Vec<_>>(),
            [
                "/prefix/v1/auth/devices",
                "/prefix/v1/ocr",
                "/prefix/v1/ocr",
                "/prefix/v1/auth/devices",
                "/prefix/v1/ocr",
                "/prefix/v1/ocr"
            ]
        );
        let upload = &captured[1];
        for retry in [&captured[2], &captured[4]] {
            assert_eq!(upload.raw_body, retry.raw_body);
            assert_ne!(
                upload.headers["x-snaptext-nonce"],
                retry.headers["x-snaptext-nonce"]
            );
            assert_cloud_time(retry);
        }
        assert_eq!(
            upload.headers["x-snaptext-body-sha256"],
            hex::encode(Sha256::digest(&upload.raw_body))
        );
        let boundary = upload.headers["content-type"]
            .strip_prefix("multipart/form-data; boundary=")
            .expect("boundary");
        let prefix = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"region.png\"\r\nContent-Type: image/png\r\n\r\n"
        );
        let png = upload
            .raw_body
            .strip_prefix(prefix.as_bytes())
            .expect("file part")
            .strip_suffix(format!("\r\n--{boundary}--\r\n").as_bytes())
            .expect("closing boundary");
        let image = image::load_from_memory(png).expect("valid PNG");
        assert_eq!((image.width(), image.height()), (12, 6));
    }

    #[tokio::test]
    async fn snaptext_cloud_registers_device_and_sends_signed_translation() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        crate::cloud_auth::set_test_identity_path(tempdir.path().join("cloud-device.yaml"));
        let server = MockServer::spawn_sequence(vec![
            r#"{"device_id":"test-device","registered":true}"#,
            r#"{"translated_text":"Bonjour"}"#,
        ]);
        let config = SnapTextCloudConfig {
            privacy_sensitive: false,
            endpoint: server.url.clone(),
            device_id: "test-device".to_owned(),
            enabled: true,
        };

        let translator = SnapTextCloudTranslator::new(config, Client::new());
        let response = translator
            .translate(sample_request())
            .await
            .expect("snaptext cloud translation");
        let register_request = server
            .requests
            .recv_timeout(Duration::from_secs(5))
            .expect("register request");
        let translate_request = server.take_request();
        let register_body: Value =
            serde_json::from_str(&register_request.body).expect("register JSON");
        let translate_body: Value =
            serde_json::from_str(&translate_request.body).expect("translate JSON");

        assert_eq!(response.translated_texts, ["Bonjour"]);
        assert_eq!(response.provider, TranslatorProvider::SnapTextCloud);
        assert_eq!(register_request.method, "POST");
        assert_eq!(register_request.path, "/v1/auth/devices");
        assert_eq!(register_body["device_id"], "test-device");
        assert!(
            register_body["public_key"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
        );
        assert!(
            register_body["system_version"]
                .as_str()
                .is_some_and(|value| !value.is_empty())
        );
        assert_eq!(translate_request.method, "POST");
        assert_eq!(translate_request.path, "/v1/translate");
        assert_eq!(translate_body["device_id"], "test-device");
        assert_eq!(
            translate_request
                .headers
                .get("x-snaptext-device")
                .map(String::as_str),
            Some("test-device")
        );
        assert!(
            translate_request
                .headers
                .contains_key("x-snaptext-timestamp")
        );
        assert!(translate_request.headers.contains_key("x-snaptext-nonce"));
        assert!(
            translate_request
                .headers
                .contains_key("x-snaptext-body-sha256")
        );
        assert!(
            translate_request
                .headers
                .contains_key("x-snaptext-signature")
        );
        assert!(
            translate_request
                .headers
                .get("x-snaptext-system-version")
                .is_some_and(|value| !value.is_empty())
        );
    }

    const EXPIRED_SIGNATURE: &str = r#"{"error":{"code":"signature_expired","message":"request signature timestamp is outside the allowed window"}}"#;
    const CLOUD_DATE: &str = "Sat, 09 Mar 2024 16:00:00 GMT";

    /// 允许从读取日期到签名之间有少量处理延迟，单位必须为毫秒。
    fn assert_cloud_time(request: &RecordedRequest) {
        let timestamp = request.headers["x-snaptext-timestamp"]
            .parse::<u64>()
            .unwrap();
        assert!((1_710_000_000_000..1_710_000_010_000).contains(&timestamp));
    }

    /// 校时后重新签名同一份正文，后续翻译直接复用已验证的云端时间。
    #[tokio::test]
    async fn snaptext_cloud_recovers_from_expired_signature() {
        let dir = tempfile::tempdir().expect("test directory");
        crate::cloud_auth::set_test_identity_path(dir.path().join("cloud-device.yaml"));
        let server = MockServer::spawn_with_dates(vec![
            (201, "{}", None),
            (401, EXPIRED_SIGNATURE, Some(CLOUD_DATE)),
            (200, r#"{"translated_text":"Bonjour"}"#, None),
            (200, r#"{"translated_text":"Bonjour"}"#, None),
        ]);
        let config = SnapTextCloudConfig {
            endpoint: server.url.clone(),
            ..Default::default()
        };
        let translator = SnapTextCloudTranslator::new(config, Client::new());
        for _ in 0..2 {
            let result = translator
                .translate(sample_request())
                .await
                .expect("translation");
            assert_eq!(result.translated_texts, ["Bonjour"]);
        }

        let captured = server.requests.iter().collect::<Vec<_>>();
        server.handle.join().expect("mock server finished");
        assert_eq!(captured[0].path, "/v1/auth/devices");
        let first = &captured[1];
        let retry = &captured[2];
        assert_eq!(first.raw_body, retry.raw_body);
        for header in [
            "x-snaptext-nonce",
            "x-snaptext-signature",
            "x-snaptext-timestamp",
        ] {
            assert_ne!(first.headers[header], retry.headers[header]);
        }
        for request in &captured[2..] {
            assert_eq!(request.path, "/v1/translate");
            assert_cloud_time(request);
        }
    }

    /// 日期缺失、无效或校时仍被拒绝时提示用户，对其他认证错误保留原始提示。
    #[tokio::test]
    async fn snaptext_cloud_limits_clock_retries_to_expired_signatures() {
        let dir = tempfile::tempdir().expect("test directory");
        crate::cloud_auth::set_test_identity_path(dir.path().join("cloud-device.yaml"));
        let server = MockServer::spawn_with_dates(vec![
            (201, "{}", None),
            (401, EXPIRED_SIGNATURE, None),
            (401, EXPIRED_SIGNATURE, Some("invalid date")),
            (401, EXPIRED_SIGNATURE, Some(CLOUD_DATE)),
            (401, EXPIRED_SIGNATURE, Some(CLOUD_DATE)),
            (
                401,
                r#"{"error":{"code":"invalid_signature","message":"invalid"}}"#,
                Some(CLOUD_DATE),
            ),
        ]);
        let config = SnapTextCloudConfig {
            endpoint: server.url.clone(),
            ..Default::default()
        };
        let translator = SnapTextCloudTranslator::new(config, Client::new());
        for _ in 0..3 {
            let err = translator.translate(sample_request()).await.unwrap_err();
            assert!(
                matches!(err, Error::Translate(message) if message.contains("自动设置日期与时间"))
            );
        }
        let err = translator.translate(sample_request()).await.unwrap_err();
        assert!(matches!(err, Error::Translate(message) if message == "invalid"));
        let captured = server.requests.iter().collect::<Vec<_>>();
        server.handle.join().expect("mock server finished");
        assert_cloud_time(&captured[4]);
        assert_ne!(
            captured[4].headers["x-snaptext-timestamp"],
            captured[5].headers["x-snaptext-timestamp"]
        );
    }

    /// 语音的 GET 请求也能独立恢复，校时后按原路径查询额度。
    #[tokio::test]
    async fn speech_quota_retries_expired_signature() {
        let dir = tempfile::tempdir().expect("test directory");
        crate::cloud_auth::set_test_identity_path(dir.path().join("cloud-device.yaml"));
        let server = MockServer::spawn_with_dates(vec![
            (201, "{}", None),
            (401, EXPIRED_SIGNATURE, Some(CLOUD_DATE)),
            (
                200,
                r#"{"speech":{"free_chars_today":30,"used_chars_today":10,"remaining_chars_today":20,"reset_at":"tomorrow"}}"#,
                None,
            ),
        ]);
        let config = SnapTextCloudConfig {
            endpoint: server.url.clone(),
            ..Default::default()
        };
        let quota = crate::speech::quota(&config).await.expect("quota");
        assert_eq!(quota.remaining_chars_today, 20);
        let captured = server.requests.iter().collect::<Vec<_>>();
        server.handle.join().expect("mock server finished");
        assert_eq!(captured[2].method, "GET");
        assert_eq!(captured[2].path, "/v1/quota");
        assert_cloud_time(&captured[2]);
    }

    #[tokio::test]
    async fn snaptext_cloud_response_keeps_dictionary_entries() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        crate::cloud_auth::set_test_identity_path(tempdir.path().join("cloud-device.yaml"));
        let server = MockServer::spawn_sequence(vec![
            r#"{"device_id":"test-device","registered":true}"#,
            r#"{"translated_text":"profound","dictionary_entries":[{"headword":"profound","phonetic":"prəˈfaʊnd","part_of_speech":"形容词","translations":["高深"],"definitions":["深刻","深奥"],"source":"snaptext_cloud"}]}"#,
        ]);
        let config = SnapTextCloudConfig {
            privacy_sensitive: false,
            endpoint: server.url.clone(),
            device_id: "test-device".to_owned(),
            enabled: true,
        };

        let translator = SnapTextCloudTranslator::new(config, Client::new());
        let response = translator
            .translate(sample_request())
            .await
            .expect("snaptext cloud translation");

        assert_eq!(response.translated_texts, ["profound"]);
        assert_eq!(response.dictionary_entries.len(), 1);
        assert_eq!(response.dictionary_entries[0].headword, "profound");
        assert_eq!(
            response.dictionary_entries[0].phonetic.as_deref(),
            Some("prəˈfaʊnd")
        );
        assert_eq!(response.dictionary_entries[0].definitions, ["深刻", "深奥"]);
    }

    /// 验证应用的语言代码在官方纯文本提示中正确区分简繁和自动检测。
    #[test]
    fn index_translate_payload_resolves_languages() {
        let mut req = TranslateRequest {
            texts: vec!["Hello".to_owned()],
            source: Some(Lang("AUTO".to_owned())),
            target: Lang("auto".to_owned()),
        };
        let payload = index_translate_payload(&req, "Hello");
        assert_eq!(
            payload["messages"][0]["content"],
            "请将以下文本翻译为简体中文，直接输出翻译结果，不要进行任何解释。\n\nHello"
        );
        let payload = index_translate_payload(&req, "你好");
        assert!(
            payload["messages"][0]["content"]
                .as_str()
                .expect("prompt")
                .contains("翻译为英语")
        );
        req.source = Some(Lang("en".to_owned()));
        req.target = Lang("zh_tw".to_owned());
        let payload = index_translate_payload(&req, "First line\nSecond line");
        assert!(
            payload["messages"][0]["content"]
                .as_str()
                .expect("prompt")
                .starts_with("请将以下英语文本翻译为繁體中文")
        );
    }

    /// 验证纯译文保留换行，空译文及未正常结束的响应不会进入结果。
    #[test]
    fn index_translate_requires_a_complete_nonempty_translation() {
        let complete = json!({"choices": [{
            "finish_reason": "stop",
            "message": {"content": "  第一行\n第二行  "}
        }]});
        assert_eq!(
            parse_index_translate_text(&complete).expect("complete"),
            "第一行\n第二行"
        );
        for (reason, content, expected_error) in [
            ("stop", json!(null), "no translation"),
            ("stop", json!(" \n "), "no translation"),
            ("length", json!("first half"), "truncated"),
            ("content_filter", json!("partial"), "did not complete"),
        ] {
            let value = json!({"choices": [{
                "finish_reason": reason,
                "message": {"content": content}
            }]});
            let error = parse_index_translate_text(&value).expect_err("invalid response");
            assert!(error.to_string().contains(expected_error));
        }
    }

    /// 使用回环服务验证每条原文只请求一次，无鉴权，并按输入顺序返回译文。
    #[tokio::test]
    #[ignore = "requires loopback listener; run through scripts/verify_translator_providers.py"]
    async fn index_translate_posts_public_api_requests_in_input_order() {
        let server = MockServer::spawn_sequence(vec![
            r#"{"choices":[{"finish_reason":"stop","message":{"content":"第一行\n第二行"}}]}"#,
            r#"{"choices":[{"finish_reason":"stop","message":{"content":"第三行"}}]}"#,
        ]);
        let mut translator = IndexTranslateTranslator::new().expect("direct client");
        assert_eq!(translator.endpoint.as_str(), INDEX_TRANSLATE_ENDPOINT);
        translator.endpoint = server.endpoint("v1/chat/completions");
        let texts = ["First line\nSecond line", "Third line"];
        let response = translator
            .translate(TranslateRequest {
                texts: texts.map(str::to_owned).to_vec(),
                source: None,
                target: Lang("zh_cn".to_owned()),
            })
            .await
            .expect("translation succeeds");
        assert_eq!(response.translated_texts, ["第一行\n第二行", "第三行"]);
        assert_eq!(response.provider, TranslatorProvider::IndexTranslate);
        assert!(response.dictionary_entries.is_empty());

        for text in texts {
            let request = server
                .requests
                .recv_timeout(Duration::from_secs(5))
                .expect("request");
            assert_eq!(request.method, "POST");
            assert_eq!(request.path, "/v1/chat/completions");
            assert_eq!(request.headers["user-agent"], INDEX_TRANSLATE_USER_AGENT);
            assert!(!request.headers.contains_key("authorization"));
            let body: Value = serde_json::from_str(&request.body).expect("request body");
            assert_eq!(body["model"], INDEX_TRANSLATE_MODEL);
            assert_eq!(body["temperature"], 0);
            assert_eq!(body["stream"], false);
            assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
            assert_eq!(body["messages"].as_array().expect("messages").len(), 1);
            assert_eq!(body["messages"][0]["role"], "user");
            assert!(
                body["messages"][0]["content"]
                    .as_str()
                    .expect("content")
                    .ends_with(&format!("\n\n{text}"))
            );
        }
        server.handle.join().expect("mock server thread");
    }

    /// 回环模拟 HTTP 错误和异常译文，确保提示不会暴露原文或响应正文。
    #[tokio::test]
    #[ignore = "requires loopback listener; run through scripts/verify_translator_providers.py"]
    async fn index_translate_reports_failures_without_exposing_text() {
        for (status, body, expected_error) in [
            (429, "PRIVATE_UPSTREAM", "rate limited"),
            (503, "PRIVATE_UPSTREAM", "HTTP 503"),
            (200, "not JSON: PRIVATE_UPSTREAM", "invalid response"),
            (
                200,
                r#"{"choices":[{"finish_reason":"stop","message":{"content":""}}],"debug":"PRIVATE_UPSTREAM"}"#,
                "no translation",
            ),
            (
                200,
                r#"{"choices":[{"finish_reason":"length","message":{"content":"PRIVATE_UPSTREAM"}}]}"#,
                "truncated",
            ),
        ] {
            let server = MockServer::spawn_responses(vec![(status, body)]);
            let mut translator = IndexTranslateTranslator::new().expect("direct client");
            translator.endpoint = server.endpoint("v1/chat/completions");
            let error = translator
                .translate(TranslateRequest {
                    texts: vec!["PRIVATE_INPUT".to_owned(), "must not be sent".to_owned()],
                    ..sample_request()
                })
                .await
                .expect_err("first request fails")
                .to_string();
            assert!(error.contains(expected_error), "unexpected error: {error}");
            assert!(!error.contains("PRIVATE_"));
            let request = server.take_request();
            assert!(request.body.contains("PRIVATE_INPUT"));
            assert!(!request.body.contains("must not be sent"));
        }
    }

    /// 回环服务在接收请求后不响应，验证超时提示与错误清理。
    #[tokio::test]
    #[ignore = "requires loopback listener; run through scripts/verify_translator_providers.py"]
    async fn index_translate_times_out_waiting_for_a_response() {
        let server = stalled_index_translate_server();
        let translator = IndexTranslateTranslator {
            endpoint: server.endpoint("v1/chat/completions"),
            client: IndexTranslateTranslator::client(Duration::from_millis(500))
                .expect("direct client"),
        };
        let error = translator
            .translate(sample_request())
            .await
            .expect_err("request timed out");
        assert!(error.to_string().contains("Index-Translate timed out"));
        assert_eq!(server.take_request().path, "/v1/chat/completions");
    }

    #[test]
    fn openai_payload_uses_chat_completions_shape() {
        let mut config = AppConfig::default().translator.openai_compatible;
        config.model = "test-model".to_owned();
        let payload = openai_payload(&config, &sample_request());
        let user_content = payload["messages"][1]["content"]
            .as_str()
            .expect("user content");
        let user_json: Value = serde_json::from_str(user_content).expect("user JSON");

        assert_eq!(payload["model"], "test-model");
        assert_eq!(payload["messages"][0]["role"], "system");
        assert_eq!(payload["messages"][1]["role"], "user");
        assert_eq!(payload["temperature"], 0);
        assert_eq!(user_json["source"], "en");
        assert_eq!(user_json["target"], "fr");
        assert_eq!(user_json["texts"], json!(["Hello"]));
    }

    #[test]
    fn parses_provider_responses() {
        let openai = parse_openai_content(r#"["Bonjour"]"#).expect("openai content");
        let local = parse_local_http_response(json!({
            "translated_texts": ["Bonjour"]
        }))
        .expect("local response");

        assert_eq!(openai, ["Bonjour"]);
        assert_eq!(local, ["Bonjour"]);
    }

    #[test]
    fn validate_translate_request_rejects_oversized_inputs() {
        let too_many = TranslateRequest {
            texts: vec![String::from("hello"); MAX_TRANSLATE_TEXTS + 1],
            source: None,
            target: Lang("fr".to_owned()),
        };
        let too_long_text = TranslateRequest {
            texts: vec!["a".repeat(MAX_TRANSLATE_TEXT_CHARS + 1)],
            source: None,
            target: Lang("fr".to_owned()),
        };
        let too_long_total = TranslateRequest {
            texts: vec![
                "a".repeat(MAX_TRANSLATE_TEXT_CHARS),
                "b".repeat(MAX_TRANSLATE_TEXT_CHARS),
                "c".to_owned(),
            ],
            source: None,
            target: Lang("fr".to_owned()),
        };

        let too_many_err = validate_translate_request(&too_many).expect_err("too many texts");
        let too_long_text_err =
            validate_translate_request(&too_long_text).expect_err("single text too long");
        let too_long_total_err =
            validate_translate_request(&too_long_total).expect_err("total text too long");

        assert!(too_many_err.to_string().contains("maximum is 8"));
        assert!(
            too_long_text_err
                .to_string()
                .contains("translation text is too long")
        );
        assert!(
            too_long_total_err
                .to_string()
                .contains("translation request is too long")
        );
    }

    #[test]
    fn validate_translate_response_rejects_wrong_count_or_empty_text() {
        let wrong_count =
            validate_translate_response_texts(&["Bonjour".to_owned()], 2).expect_err("wrong count");
        let empty_text =
            validate_translate_response_texts(&[" ".to_owned()], 1).expect_err("empty translation");

        assert!(
            wrong_count
                .to_string()
                .contains("translator returned 1 texts for 2 input texts")
        );
        assert!(
            empty_text
                .to_string()
                .contains("translator returned empty text")
        );
    }

    #[test]
    fn resolve_auto_target_lang_switches_between_english_and_chinese() {
        assert_eq!(
            resolve_auto_target_lang("你好", Lang("auto".to_owned())),
            Lang("en".to_owned())
        );
        assert_eq!(
            resolve_auto_target_lang("hello", Lang("auto".to_owned())),
            Lang("zh_cn".to_owned())
        );
        assert_eq!(
            resolve_auto_target_lang("你好", Lang("ja".to_owned())),
            Lang("ja".to_owned())
        );
    }

    #[tokio::test]
    async fn missing_provider_key_is_rejected_before_http() {
        let config = AppConfig::default().translator.openai_compatible;
        let translator = OpenAiCompatibleTranslator::new(config, Client::new());

        let err = translator
            .translate(TranslateRequest {
                texts: vec!["Hello".to_owned()],
                source: None,
                target: Lang("fr".to_owned()),
            })
            .await
            .expect_err("missing API key");

        assert!(err.to_string().contains("API key is required"));
    }

    #[tokio::test]
    #[ignore = "requires loopback listener; run through scripts/verify_translator_providers.py"]
    async fn openai_provider_translates_through_mock_http_server() {
        let server = MockServer::spawn(r#"{"choices":[{"message":{"content":"[\"Bonjour\"]"}}]}"#);
        let mut config = AppConfig::default().translator.openai_compatible;
        config.base_url = server.endpoint("v1");
        config.api_key = Some("openai-key".to_owned());

        let translator = OpenAiCompatibleTranslator::new(config, Client::new());
        let response = translator
            .translate(sample_request())
            .await
            .expect("openai translation");
        let request = server.take_request();
        let body: Value = serde_json::from_str(&request.body).expect("openai request JSON");
        let user_content = body["messages"][1]["content"]
            .as_str()
            .expect("user content");
        let user_json: Value = serde_json::from_str(user_content).expect("user JSON");

        assert_eq!(response.translated_texts, ["Bonjour"]);
        assert_eq!(response.provider, TranslatorProvider::OpenAiCompatible);
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/v1/chat/completions");
        assert_eq!(
            request.headers.get("authorization").map(String::as_str),
            Some("Bearer openai-key")
        );
        assert_eq!(user_json["texts"], json!(["Hello"]));
        assert_eq!(user_json["target"], "fr");
    }

    #[tokio::test]
    #[ignore = "requires loopback listener; run through scripts/verify_translator_providers.py"]
    async fn deepl_provider_translates_through_mock_http_server() {
        let server = MockServer::spawn(r#"{"translations":[{"text":"Bonjour"}]}"#);
        let mut config = AppConfig::default().translator.deepl;
        config.base_url = server.endpoint("v2");
        config.api_key = Some("deepl-key".to_owned());

        let translator = DeepLTranslator::new(config, Client::new());
        let response = translator
            .translate(sample_request())
            .await
            .expect("deepl translation");
        let request = server.take_request();
        let body: Value = serde_json::from_str(&request.body).expect("deepl request JSON");

        assert_eq!(response.translated_texts, ["Bonjour"]);
        assert_eq!(response.provider, TranslatorProvider::DeepL);
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/v2/translate");
        assert_eq!(
            request.headers.get("authorization").map(String::as_str),
            Some("DeepL-Auth-Key deepl-key")
        );
        assert_eq!(body["text"], json!(["Hello"]));
        assert_eq!(body["source_lang"], "EN");
        assert_eq!(body["target_lang"], "FR");
    }

    #[tokio::test]
    #[ignore = "requires loopback listener; run through scripts/verify_translator_providers.py"]
    async fn google_provider_translates_through_mock_http_server() {
        let server =
            MockServer::spawn(r#"{"data":{"translations":[{"translatedText":"Bonjour"}]}}"#);
        let mut config = AppConfig::default().translator.google;
        config.base_url = server.endpoint("language/translate/v2");
        config.api_key = Some("google-key".to_owned());

        let translator = GoogleTranslator::new(config, Client::new());
        let response = translator
            .translate(sample_request())
            .await
            .expect("google translation");
        let request = server.take_request();
        let body: Value = serde_json::from_str(&request.body).expect("google request JSON");

        assert_eq!(response.translated_texts, ["Bonjour"]);
        assert_eq!(response.provider, TranslatorProvider::Google);
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/language/translate/v2");
        assert_eq!(body["q"], json!(["Hello"]));
        assert_eq!(body["source"], "en");
        assert_eq!(body["target"], "fr");
        assert_eq!(body["key"], "google-key");
    }

    #[tokio::test]
    #[ignore = "requires loopback listener; run through scripts/verify_translator_providers.py"]
    async fn local_http_provider_translates_through_mock_http_server() {
        let server = MockServer::spawn(r#"{"translated_texts":["Bonjour"]}"#);
        let config = LocalHttpConfig {
            endpoint: server.endpoint("translate"),
        };

        let translator = LocalHttpTranslator::new(config, Client::new());
        let response = translator
            .translate(sample_request())
            .await
            .expect("local http translation");
        let request = server.take_request();
        let body: TranslateRequest =
            serde_json::from_str(&request.body).expect("local http request JSON");

        assert_eq!(response.translated_texts, ["Bonjour"]);
        assert_eq!(response.provider, TranslatorProvider::LocalHttp);
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/translate");
        assert_eq!(body, sample_request());
    }

    fn sample_request() -> TranslateRequest {
        TranslateRequest {
            texts: vec!["Hello".to_owned()],
            source: Some(Lang("en".to_owned())),
            target: Lang("fr".to_owned()),
        }
    }
}
