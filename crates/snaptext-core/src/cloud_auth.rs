#[cfg(test)]
use std::cell::RefCell;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, engine::general_purpose};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::{Origin, Url};
use uuid::Uuid;

use crate::{
    Error, Result,
    config::{SnapTextCloudConfig, app_data_dir},
};

const AUTH_CONTEXT: &str = "SNAPTEXT-AUTH-V1";
const DEVICE_ID_PREFIX: &str = "snaptext-desktop";
const IDENTITY_FILE: &str = "cloud-device.yaml";
const CLOUD_TIME_TTL: Duration = Duration::from_secs(60 * 60);

/// 按来源复用已由成功请求验证的时间，避免每次翻译都先收到一次 401。
static CLOUD_TIMES: LazyLock<Mutex<HashMap<Origin, CloudTime>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// 用单调时钟推算云端当前时间，系统时间调整不会叠加到校时结果上。
#[derive(Clone, Copy)]
pub(crate) struct CloudTime {
    /// 云端响应的 HTTP Date。
    server_time: SystemTime,
    /// 收到响应头的本机时刻。
    received_at: Instant,
}

impl CloudTime {
    /// 长耗时请求可能最后才返回，保留同源服务最近一次通过认证的时间样本。
    fn remember(self, origin: Origin) {
        let Ok(mut times) = CLOUD_TIMES.lock() else {
            return;
        };
        times.retain(|_, clock| clock.received_at.elapsed() < CLOUD_TIME_TTL);
        if times
            .get(&origin)
            .is_none_or(|clock| clock.received_at < self.received_at)
        {
            times.insert(origin, self);
        }
    }
}

/// 每个逻辑请求独立校时，重试成功后才与同源请求共享。
pub(crate) struct CloudRequestAuth<'a> {
    /// 用于每次发送时重新签名的设备身份。
    identity: &'a CloudDeviceIdentity,
    /// 签名路径以及用于隔离时间缓存的服务地址。
    endpoint: &'a Url,
    /// 本次请求在时间戳被拒后获得的唯一一次校时结果。
    correction: Option<CloudTime>,
}

#[derive(Debug, Clone)]
pub struct CloudDeviceIdentity {
    /// 云端登记的设备标识。
    device_id: String,
    /// 仅保存在本机的签名密钥。
    signing_key: SigningKey,
}

#[derive(Debug, Clone)]
pub struct SignedCloudRequest {
    /// 参与签名的 Unix 毫秒时间戳。
    pub timestamp_ms: String,
    /// 每次发送独立生成的随机数。
    pub nonce: String,
    /// 原始请求正文的摘要。
    pub body_sha256: String,
    /// 规范化请求的 Base64 签名。
    pub signature: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredCloudDeviceIdentity {
    /// 写入本地文件的设备标识。
    device_id: String,
    /// Base64 编码的设备私钥。
    private_key: String,
}

impl CloudRequestAuth<'_> {
    /// 优先使用当前请求得到的时间，其次使用一小时内验证过的同源时间。
    fn signing_time(&self) -> SystemTime {
        let clock = self.correction.or_else(|| {
            CLOUD_TIMES
                .lock()
                .ok()?
                .get(&self.endpoint.origin())
                .copied()
        });
        if let Some(clock) = clock {
            let elapsed = clock.received_at.elapsed();
            if elapsed < CLOUD_TIME_TTL {
                return clock.server_time + elapsed;
            }
        }
        SystemTime::now()
    }

    /// 对实际传输的原始字节签名，供 JSON 和 multipart 请求共用。
    pub(crate) fn signed_request(
        &self,
        client: &reqwest::Client,
        method: reqwest::Method,
        body: &[u8],
    ) -> Result<reqwest::RequestBuilder> {
        // 平台信息可能需要运行外部命令，先获取它再生成时间戳。
        let system_version = crate::translate::system_version();
        let signed = self.sign(method.as_str(), body)?;
        Ok(client
            .request(method, self.endpoint.clone())
            .header("x-snaptext-device", self.identity.device_id())
            .header("x-snaptext-timestamp", signed.timestamp_ms)
            .header("x-snaptext-nonce", signed.nonce)
            .header("x-snaptext-body-sha256", signed.body_sha256)
            .header("x-snaptext-signature", signed.signature)
            .header("x-snaptext-version", env!("CARGO_PKG_VERSION"))
            .header("x-snaptext-platform", std::env::consts::OS)
            .header("x-snaptext-system-version", system_version))
    }

    /// 每次发送都使用当前时间和新 nonce，正文与参与签名的字节保持一致。
    fn sign(&self, method: &str, body: &[u8]) -> Result<SignedCloudRequest> {
        let timestamp_ms = self
            .signing_time()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        self.identity.sign_json_request_with_parts(
            method,
            self.endpoint,
            body,
            timestamp_ms.to_string(),
            random_nonce()?,
        )
    }

    /// 在消费正文之前提取同源 401 的时间，或在重试通过认证后缓存校时结果。
    pub(crate) fn observe_response(&self, response: &reqwest::Response) -> Option<CloudTime> {
        let origin = self.endpoint.origin();
        if response.url().origin() != origin {
            return None;
        }
        if response.status().is_success()
            && let Some(clock) = self.correction
        {
            clock.remember(origin);
            return None;
        }
        if response.status() != reqwest::StatusCode::UNAUTHORIZED {
            return None;
        }
        let date = response
            .headers()
            .get(reqwest::header::DATE)?
            .to_str()
            .ok()?;
        Some(CloudTime {
            server_time: httpdate::parse_http_date(date).ok()?,
            received_at: Instant::now(),
        })
    }

    /// 仅在云端明确拒绝签名时间戳时校时一次，避免重复提交已处理的请求。
    pub(crate) fn retry_expired_signature(
        &mut self,
        code: Option<&str>,
        time: Option<CloudTime>,
    ) -> std::result::Result<bool, String> {
        if code != Some("signature_expired") {
            return Ok(false);
        }
        if self.correction.is_none() && time.is_some() {
            self.correction = time;
            return Ok(true);
        }
        Err("请求时间与云端不一致。请在系统设置中开启自动设置日期与时间后重试。".into())
    }
}

impl CloudDeviceIdentity {
    /// 读取默认位置的设备身份，首次使用时生成并保存。
    pub fn load_or_create(config: &SnapTextCloudConfig) -> Result<Self> {
        Self::load_or_create_at(config, default_identity_path())
    }

    /// 在指定位置读取或创建设备身份，串行处理并发的首次访问。
    pub fn load_or_create_at(config: &SnapTextCloudConfig, path: PathBuf) -> Result<Self> {
        // 首次同时识别、翻译或朗读时，确保所有调用读到同一把设备密钥。
        static IDENTITY_LOCK: Mutex<()> = Mutex::new(());
        let _guard = IDENTITY_LOCK
            .lock()
            .map_err(|_| Error::Config("无法读取设备身份".into()))?;
        if path.exists() {
            return Self::load(path);
        }

        let identity = Self::generate(config.device_id.clone())?;
        identity.save(path)?;
        Ok(identity)
    }

    /// 返回注册与签名共用的设备标识。
    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    /// 导出注册所需的设备公钥。
    pub fn public_key_base64(&self) -> String {
        general_purpose::STANDARD.encode(self.signing_key.verifying_key().to_bytes())
    }

    /// 为一次云操作创建签名状态，重试沿用相同的设备与目标地址。
    pub(crate) fn request_auth<'a>(&'a self, endpoint: &'a Url) -> CloudRequestAuth<'a> {
        CloudRequestAuth {
            identity: self,
            endpoint,
            correction: None,
        }
    }

    /// 按当前服务的时间签署单条 JSON 请求。
    pub fn sign_json_request(
        &self,
        method: &str,
        url: &Url,
        body: &[u8],
    ) -> Result<SignedCloudRequest> {
        self.request_auth(url).sign(method, body)
    }

    /// 按服务端协议拼接规范请求并签名。
    fn sign_json_request_with_parts(
        &self,
        method: &str,
        url: &Url,
        body: &[u8],
        timestamp_ms: String,
        nonce: String,
    ) -> Result<SignedCloudRequest> {
        let body_sha256 = hex::encode(Sha256::digest(body));
        let canonical = format!(
            "{AUTH_CONTEXT}\n{}\n{}\n{}\n{}\n{}\n{}",
            method.to_ascii_uppercase(),
            path_and_query(url),
            self.device_id,
            timestamp_ms,
            nonce,
            body_sha256
        );
        let signature = self.signing_key.sign(canonical.as_bytes());
        Ok(SignedCloudRequest {
            timestamp_ms,
            nonce,
            body_sha256,
            signature: general_purpose::STANDARD.encode(signature.to_bytes()),
        })
    }

    fn generate(config_device_id: String) -> Result<Self> {
        let mut private_key = [0_u8; 32];
        getrandom::fill(&mut private_key)
            .map_err(|err| Error::Config(format!("failed to generate cloud device key: {err}")))?;
        Ok(Self {
            device_id: normalize_cloud_device_id(config_device_id),
            signing_key: SigningKey::from_bytes(&private_key),
        })
    }

    fn load(path: PathBuf) -> Result<Self> {
        let content = fs::read_to_string(path)?;
        let stored: StoredCloudDeviceIdentity = serde_yaml::from_str(&content)?;
        let private_key = decode_private_key(&stored.private_key)?;
        Ok(Self {
            device_id: normalize_cloud_device_id(stored.device_id),
            signing_key: SigningKey::from_bytes(&private_key),
        })
    }

    fn save(&self, path: PathBuf) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let stored = StoredCloudDeviceIdentity {
            device_id: self.device_id.clone(),
            private_key: general_purpose::STANDARD.encode(self.signing_key.to_bytes()),
        };
        let content = serde_yaml::to_string(&stored)?;
        write_secret_file(&path, content.as_bytes())
    }
}

pub fn registered_marker_path(endpoint: &Url, device_id: &str) -> PathBuf {
    let digest = Sha256::digest(endpoint.origin().ascii_serialization().as_bytes());
    let filename = format!(
        "cloud-device-registered-{device_id}-{}.marker",
        hex::encode(&digest[..8])
    );
    #[cfg(test)]
    if let Some(path) = test_identity_path().and_then(|path| path.parent().map(Path::to_path_buf)) {
        return path.join(filename);
    }
    app_data_dir().join(filename)
}

pub fn is_registered_locally(endpoint: &Url, device_id: &str) -> bool {
    registered_marker_path(endpoint, device_id).exists()
}

pub fn mark_registered_locally(endpoint: &Url, device_id: &str) -> Result<()> {
    let path = registered_marker_path(endpoint, device_id);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, b"registered\n")?;
    Ok(())
}

pub fn default_identity_path() -> PathBuf {
    #[cfg(test)]
    if let Some(path) = test_identity_path() {
        return path;
    }
    app_data_dir().join(IDENTITY_FILE)
}

pub fn normalize_cloud_device_id(value: String) -> String {
    let value = value.trim();
    if is_valid_cloud_device_id(value) {
        return value.to_owned();
    }
    format!("{DEVICE_ID_PREFIX}-{}", Uuid::new_v4())
}

pub fn cloud_register_endpoint(config: &SnapTextCloudConfig) -> Result<Url> {
    join_cloud_url(&config.endpoint, "v1/auth/devices")
}

pub fn cloud_translate_endpoint(config: &SnapTextCloudConfig) -> Result<Url> {
    join_cloud_url(&config.endpoint, "v1/translate")
}

/// 为独立云能力组合路径并保留部署前缀。
pub(crate) fn join_cloud_url(base: &Url, path: &str) -> Result<Url> {
    let mut url = base.clone();
    let mut base_path = url.path().trim_end_matches('/').to_owned();
    if !path.is_empty() {
        base_path.push('/');
        base_path.push_str(path.trim_start_matches('/'));
    }
    url.set_path(&base_path);
    Ok(url)
}

fn decode_private_key(value: &str) -> Result<[u8; 32]> {
    let bytes = general_purpose::STANDARD
        .decode(value.trim())
        .map_err(|err| Error::Config(format!("cloud device private key is invalid: {err}")))?;
    bytes
        .try_into()
        .map_err(|_| Error::Config("cloud device private key must decode to 32 bytes".to_owned()))
}

fn is_valid_cloud_device_id(value: &str) -> bool {
    (8..=128).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn path_and_query(url: &Url) -> String {
    match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    }
}

fn random_nonce() -> Result<String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|err| Error::Translate(format!("failed to generate request nonce: {err}")))?;
    Ok(general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

#[cfg(unix)]
fn write_secret_file(path: &Path, content: &[u8]) -> Result<()> {
    use std::{fs::OpenOptions, os::unix::fs::OpenOptionsExt};

    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true).mode(0o600);
    std::io::Write::write_all(&mut options.open(path)?, content)?;
    Ok(())
}

#[cfg(not(unix))]
fn write_secret_file(path: &Path, content: &[u8]) -> Result<()> {
    fs::write(path, content)?;
    Ok(())
}

#[cfg(test)]
/// Isolate each current-thread test runtime's device registration from concurrent tests.
pub fn set_test_identity_path(path: PathBuf) {
    TEST_IDENTITY_PATH.with_borrow_mut(|slot| *slot = Some(path));
}

#[cfg(test)]
/// Resolves the current test's temporary identity directory.
fn test_identity_path() -> Option<PathBuf> {
    TEST_IDENTITY_PATH.with_borrow(Clone::clone)
}

#[cfg(test)]
thread_local! {
    static TEST_IDENTITY_PATH: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::{Signature, Verifier, VerifyingKey};

    use super::*;

    /// 并发请求逆序完成时采用较新的校时结果，其他端口仍使用本机时间。
    #[test]
    fn latest_verified_cloud_time_is_scoped_to_origin() {
        let identity = CloudDeviceIdentity::generate("clock-test".into()).expect("identity");
        let endpoint = Url::parse("https://clock.example.com/v1/translate").unwrap();
        let other = Url::parse("https://clock.example.com:8443/v1/translate").unwrap();
        let newer = CloudTime {
            server_time: UNIX_EPOCH + Duration::from_secs(1_710_000_000),
            received_at: Instant::now(),
        };
        let older = CloudTime {
            server_time: UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            received_at: newer.received_at - Duration::from_secs(1),
        };
        newer.remember(endpoint.origin());
        older.remember(endpoint.origin());

        let signed_at = identity.request_auth(&endpoint).signing_time();
        assert!(signed_at.duration_since(newer.server_time).unwrap() < Duration::from_secs(10));
        let local = SystemTime::now();
        assert!(identity.request_auth(&other).signing_time() >= local);
    }

    #[test]
    fn generated_identity_uses_valid_config_device_id() {
        let identity =
            CloudDeviceIdentity::generate("snaptext-client-test".to_owned()).expect("identity");

        assert_eq!(identity.device_id(), "snaptext-client-test");
        assert_eq!(
            general_purpose::STANDARD
                .decode(identity.public_key_base64())
                .expect("public key")
                .len(),
            32
        );
    }

    #[test]
    fn generated_identity_replaces_invalid_config_device_id() {
        let identity = CloudDeviceIdentity::generate("bad/device".to_owned()).expect("identity");

        assert!(identity.device_id().starts_with("snaptext-desktop-"));
    }

    #[test]
    fn signs_cloud_request_using_server_canonical_shape() {
        let identity =
            CloudDeviceIdentity::generate("snaptext-client-test".to_owned()).expect("identity");
        let url = Url::parse("https://example.com/v1/translate?debug=1").expect("url");
        let signed = identity
            .sign_json_request_with_parts(
                "post",
                &url,
                br#"{"text":"hello"}"#,
                "1710000000000".to_owned(),
                "nonce-123456".to_owned(),
            )
            .expect("signed request");

        let canonical = format!(
            "{AUTH_CONTEXT}\nPOST\n/v1/translate?debug=1\nsnaptext-client-test\n1710000000000\nnonce-123456\n{}",
            signed.body_sha256
        );
        let public_key: [u8; 32] = general_purpose::STANDARD
            .decode(identity.public_key_base64())
            .expect("public key")
            .try_into()
            .expect("public key len");
        let signature: [u8; 64] = general_purpose::STANDARD
            .decode(signed.signature)
            .expect("signature")
            .try_into()
            .expect("signature len");
        VerifyingKey::from_bytes(&public_key)
            .expect("verify key")
            .verify(canonical.as_bytes(), &Signature::from_bytes(&signature))
            .expect("valid signature");
    }

    #[test]
    fn identity_round_trips_to_private_file() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        let path = tempdir.path().join("cloud-device.yaml");
        let config = SnapTextCloudConfig {
            privacy_sensitive: false,
            endpoint: Url::parse("http://127.0.0.1:8080").expect("url"),
            device_id: "snaptext-client-test".to_owned(),
            enabled: true,
        };

        let first =
            CloudDeviceIdentity::load_or_create_at(&config, path.clone()).expect("first identity");
        let second =
            CloudDeviceIdentity::load_or_create_at(&config, path).expect("second identity");

        assert_eq!(first.device_id(), second.device_id());
        assert_eq!(first.public_key_base64(), second.public_key_base64());
    }
}
