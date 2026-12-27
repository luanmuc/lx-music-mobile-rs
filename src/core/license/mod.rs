//! 对应原 `src/core/license/index.ts`：离线授权胶水层（设备码、落库、吊销清单、门禁判定）。
//! 与原版一致：不建服务器、离线验签、绑定设备、可选过期、可撤销。

pub mod codec;
pub mod pubkey;
pub mod verify;

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::plugins::storage::{Storage, StorageProvider};

use self::codec::{bytes_to_hex, derive_device_code, format_device_code, normalize_device_code};
use self::pubkey::{LICENSE_PUBLIC_KEY_HEX, REVOKE_LIST_URL};
use self::verify::{
    is_revoked_by, now_ms, now_sec, parse_license_text as parse_license_text_pure, parse_revoke_list,
    should_apply_revoke, LicensePayload, RevokeList,
};

pub use self::codec::{is_license_code_text, normalize_license_scan_text};

const LICENSE_KEY: &str = "@license_v1";
const REVOKE_KEY: &str = "@license_revoked_v1";
const INSTALL_ID_KEY: &str = "@license_install_id";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LicenseRecord {
    pub text: String,
    pub payload: LicensePayload,
    #[serde(rename = "activatedAt")]
    pub activated_at: i64,
}

#[derive(Debug, Clone)]
pub struct LicenseStatus {
    pub activated: bool,
    pub device_code: String,
    pub payload: Option<LicensePayload>,
    pub revoked: bool,
    pub revoke_seq: i64,
    pub revoke_updated_at: i64,
}

#[derive(Debug, Clone)]
struct RevokeCache {
    list: Option<RevokeList>,
    checked_at: i64,
}

/// 平台设备标识来源：原版由 `utils.getAndroidId()` 与 `utils.getAppSignatureSha256()` 提供。
pub trait DeviceIdentityProvider: Send + Sync {
    fn android_id(&self) -> Result<String, String>;
    fn app_signature_sha256(&self) -> Result<String, String>;
}

#[derive(Default, Clone)]
pub struct EmptyDeviceIdentity;

impl DeviceIdentityProvider for EmptyDeviceIdentity {
    fn android_id(&self) -> Result<String, String> {
        Ok(String::new())
    }
    fn app_signature_sha256(&self) -> Result<String, String> {
        Ok(String::new())
    }
}

#[derive(Clone)]
pub struct StaticDeviceIdentity {
    pub android_id: String,
    pub signature_sha256: String,
}

impl DeviceIdentityProvider for StaticDeviceIdentity {
    fn android_id(&self) -> Result<String, String> {
        Ok(self.android_id.clone())
    }
    fn app_signature_sha256(&self) -> Result<String, String> {
        Ok(self.signature_sha256.clone())
    }
}

pub struct LicenseService {
    storage: Storage,
    identity: Arc<dyn DeviceIdentityProvider>,
    public_key_hex: String,
    device_cache: Mutex<Option<String>>,
    record_cache: Mutex<Option<Option<LicenseRecord>>>,
    revoke_cache: Mutex<Option<RevokeCache>>,
}

fn random_install_id() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::getrandom(&mut bytes).is_err() {
        // 与原版无随机源时的兜底同精神：时间 + 简单混合足够避免设备码被随手推算。
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0);
        let mut state = nanos ^ 0x9e37_79b9_7f4a_7c15;
        for b in &mut bytes {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *b = (state & 0xff) as u8;
        }
    }
    bytes_to_hex(&bytes)
}

impl LicenseService {
    pub fn new(storage: Storage, identity: Arc<dyn DeviceIdentityProvider>) -> Self {
        Self::with_public_key(storage, identity, LICENSE_PUBLIC_KEY_HEX)
    }

    pub fn from_backend(backend: Arc<dyn StorageProvider>, identity: Arc<dyn DeviceIdentityProvider>) -> Self {
        Self::new(Storage::from_arc(backend), identity)
    }

    pub fn with_public_key(
        storage: Storage,
        identity: Arc<dyn DeviceIdentityProvider>,
        public_key_hex: impl Into<String>,
    ) -> Self {
        Self {
            storage,
            identity,
            public_key_hex: public_key_hex.into(),
            device_cache: Mutex::new(None),
            record_cache: Mutex::new(None),
            revoke_cache: Mutex::new(None),
        }
    }

    fn get_install_id(&self) -> Result<String, String> {
        let existing = self.storage.get_data::<String>(INSTALL_ID_KEY);
        if let Some(id) = existing {
            if id.len() >= 16 {
                return Ok(id);
            }
        }
        let id = random_install_id();
        self.storage
            .save_data(INSTALL_ID_KEY, &Value::String(id.clone()))
            .map_err(|e| e.to_string())?;
        Ok(id)
    }

    /// 设备码：ANDROID_ID + APK 签名证书 SHA-256 + 本机首次安装随机号 → sha256 → Base32(16)。
    pub fn get_device_code(&self) -> Result<String, String> {
        if let Some(code) = self.device_cache.lock().unwrap().clone() {
            return Ok(code);
        }
        let android_id = match self.identity.android_id() {
            Ok(v) => v,
            Err(err) => {
                log::warn!("license: 读取设备标识失败: {err}");
                String::new()
            }
        };
        let sig_sha = match self.identity.app_signature_sha256() {
            Ok(v) => v,
            Err(err) => {
                log::warn!("license: 读取设备标识失败: {err}");
                String::new()
            }
        };
        let install_id = self.get_install_id()?;
        let material = format!("lx-license-v1|{android_id}|{sig_sha}|{install_id}");
        let mut hasher = sha2::Sha256::new();
        use sha2::Digest;
        hasher.update(material.as_bytes());
        let digest = hasher.finalize();
        let code = derive_device_code(&digest);
        *self.device_cache.lock().unwrap() = Some(code.clone());
        Ok(code)
    }

    fn read_revoke_cache(&self) -> RevokeCache {
        if let Some(cache) = self.revoke_cache.lock().unwrap().clone() {
            return cache;
        }
        let cache = match self.storage.get_data_raw(REVOKE_KEY) {
            Some(Value::Object(obj)) => {
                let list = obj
                    .get("list")
                    .cloned()
                    .and_then(|v| serde_json::from_value::<RevokeList>(v).ok());
                let checked_at = obj.get("checkedAt").and_then(Value::as_i64).unwrap_or(0);
                RevokeCache { list, checked_at }
            }
            _ => RevokeCache { list: None, checked_at: 0 },
        };
        *self.revoke_cache.lock().unwrap() = Some(cache.clone());
        cache
    }

    fn load_record(&self) -> Result<Option<LicenseRecord>, String> {
        if let Some(cached) = self.record_cache.lock().unwrap().clone() {
            return Ok(cached);
        }
        let raw = self.storage.get_data_raw(LICENSE_KEY);
        let Some(Value::Object(obj)) = raw else {
            *self.record_cache.lock().unwrap() = Some(None);
            return Ok(None);
        };
        let Some(text) = obj.get("text").and_then(Value::as_str).map(|s| s.to_string()) else {
            *self.record_cache.lock().unwrap() = Some(None);
            return Ok(None);
        };
        if text.is_empty() {
            *self.record_cache.lock().unwrap() = Some(None);
            return Ok(None);
        }
        let device_code = self.get_device_code()?;
        match parse_license_text_pure(&text, &device_code, &self.public_key_hex) {
            Ok(payload) => {
                let activated_at = obj.get("activatedAt").and_then(Value::as_i64).unwrap_or(0);
                let record = LicenseRecord { text, payload, activated_at };
                *self.record_cache.lock().unwrap() = Some(Some(record.clone()));
                Ok(Some(record))
            }
            Err(err) => {
                log::warn!("license: 本地授权码已失效: {err}");
                *self.record_cache.lock().unwrap() = Some(None);
                Ok(None)
            }
        }
    }

    pub fn activate_license(&self, text: &str) -> Result<(), String> {
        let device_code = self.get_device_code()?;
        let payload = parse_license_text_pure(text, &device_code, &self.public_key_hex)
            .map_err(|e| if e.is_empty() { "授权码无效".to_string() } else { e })?;
        if payload.id.is_empty() {
            return Err("授权码无效".to_string());
        }
        let revoke_cache = self.read_revoke_cache();
        if is_revoked_by(revoke_cache.list.as_ref(), Some(&payload)) {
            return Err("这个授权码/这台设备已被发布者吊销".to_string());
        }
        let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let record = LicenseRecord { text: cleaned, payload: payload.clone(), activated_at: now_ms() };
        self.storage
            .save_data(LICENSE_KEY, &serde_json::to_value(&record).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        *self.record_cache.lock().unwrap() = Some(Some(record));
        log::info!(
            "license: 激活成功 id={} exp={}",
            payload.id,
            if payload.exp == 0 { "永久".to_string() } else { payload.exp.to_string() }
        );
        Ok(())
    }

    pub fn deactivate_license(&self) -> Result<(), String> {
        self.storage.remove_data(LICENSE_KEY).map_err(|e| e.to_string())?;
        *self.record_cache.lock().unwrap() = Some(None);
        Ok(())
    }

    /// 校验并应用吊销清单正文（纯逻辑部分，便于测试与注入 HTTP 客户端）。
    pub fn apply_revocation_text(&self, body: &str, now_ms_value: i64) -> Result<bool, String> {
        let list = parse_revoke_list(body, &self.public_key_hex)?;
        let revoke_cache = self.read_revoke_cache();
        let local_seq = revoke_cache.list.as_ref().map(|l| l.seq).unwrap_or(-1);
        if !should_apply_revoke(local_seq, list.seq) {
            log::warn!("license: 吊销清单 seq 回滚（本地 {local_seq} > 远端 {}），忽略", list.seq);
            return Ok(false);
        }
        let same_seq_and_existing = list.seq == local_seq && revoke_cache.list.is_some();
        let next_list = if same_seq_and_existing {
            revoke_cache.list.clone().unwrap()
        } else {
            list.clone()
        };
        let next = RevokeCache { list: Some(next_list), checked_at: now_ms_value };
        let value = json!({
            "list": next.list,
            "checkedAt": next.checked_at,
        });
        self.storage.save_data(REVOKE_KEY, &value).map_err(|e| e.to_string())?;
        *self.revoke_cache.lock().unwrap() = Some(next);
        if same_seq_and_existing {
            log::info!("license: 吊销清单已校验（seq 未变）seq={}", list.seq);
        } else {
            log::info!(
                "license: 吊销清单已更新 seq={} 设备{} 授权{}",
                list.seq,
                list.devices.len(),
                list.licenses.len()
            );
        }
        Ok(true)
    }

    /// 注入 HTTP 抓取的吊销清单刷新；网络/验签失败保持本地缓存不动（离线不误伤）。
    pub fn refresh_revocation_with<F>(&self, fetch: F) -> bool
    where
        F: FnOnce() -> Result<String, String>,
    {
        let body = match fetch() {
            Ok(body) => body,
            Err(err) => {
                log::warn!("license: 吊销清单拉取失败（沿用本地缓存）: {err}");
                return false;
            }
        };
        let body = body.trim();
        if body.is_empty() {
            log::warn!("license: 吊销清单拉取失败（沿用本地缓存）: empty body");
            return false;
        }
        match self.apply_revocation_text(body, now_ms()) {
            Ok(v) => v,
            Err(err) => {
                log::warn!("license: 吊销清单拉取失败（沿用本地缓存）: {err}");
                false
            }
        }
    }

    pub fn get_license_status(&self) -> Result<LicenseStatus, String> {
        let device_code = self.get_device_code()?;
        let record = self.load_record()?;
        let revoke_cache = self.read_revoke_cache();
        let revoked = is_revoked_by(revoke_cache.list.as_ref(), record.as_ref().map(|r| &r.payload));
        let expired = record
            .as_ref()
            .map(|r| r.payload.is_expired_at(now_sec()))
            .unwrap_or(false);
        Ok(LicenseStatus {
            activated: record.is_some() && !revoked && !expired,
            device_code,
            payload: record.map(|r| r.payload),
            revoked,
            revoke_seq: revoke_cache.list.as_ref().map(|l| l.seq).unwrap_or(-1),
            revoke_updated_at: revoke_cache.checked_at,
        })
    }

    /// 门禁判定：已激活 + 未被吊销 + 未过期；任何异常按未授权处理。
    pub fn is_unlocked(&self) -> bool {
        let record = match self.load_record() {
            Ok(Some(r)) => r,
            Ok(None) => return false,
            Err(err) => {
                log::error!("license: 门禁判定异常（按未授权处理）: {err}");
                return false;
            }
        };
        let revoke_cache = self.read_revoke_cache();
        if is_revoked_by(revoke_cache.list.as_ref(), Some(&record.payload)) {
            log::warn!("license: 授权已被吊销，锁定音源");
            return false;
        }
        if record.payload.is_expired_at(now_sec()) {
            log::warn!("license: 授权已过期，锁定音源");
            return false;
        }
        true
    }

    pub fn revoke_list_url(&self) -> &'static str {
        REVOKE_LIST_URL
    }
}

pub fn format_device_code_for_show(code: &str) -> String {
    format_device_code(&normalize_device_code(code))
}

pub use verify::{parse_license_text, verify_signed_blob};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::storage::MemoryStorage;
    use ed25519_dalek::SigningKey;
    use serde_json::Map;

    fn setup(secret: [u8; 32]) -> (LicenseService, String, String) {
        let backend = Arc::new(MemoryStorage::new());
        let storage = Storage::from_arc(backend);
        storage
            .save_data(INSTALL_ID_KEY, &Value::String("00112233445566778899aabbccddeeff".to_string()))
            .unwrap();
        let signing_key = SigningKey::from_bytes(&secret);
        let public_key_hex = hex::encode(signing_key.verifying_key().to_bytes());
        let identity = Arc::new(StaticDeviceIdentity {
            android_id: "android-1".to_string(),
            signature_sha256: "sig-1".to_string(),
        });
        let service = LicenseService::with_public_key(storage, identity, public_key_hex.clone());
        (service, public_key_hex, hex::encode(secret))
    }

    #[test]
    fn full_license_flow() {
        let (service, _pubkey, secret) = setup([7u8; 32]);
        let device_code = service.get_device_code().unwrap();
        let expected = verify::derive_device_code_from_material(
            "lx-license-v1|android-1|sig-1|00112233445566778899aabbccddeeff",
        );
        assert_eq!(device_code, expected);
        assert!(!service.is_unlocked());

        let payload = LicensePayload {
            v: 1,
            dev: device_code.clone(),
            exp: 0,
            seq: 1,
            id: "lic-1".to_string(),
            iat: 1_700_000_000,
            note: None,
            extra: Map::new(),
        };
        let text = verify::build_license_text(&payload, &secret).unwrap();
        assert!(is_license_code_text(&text));
        service.activate_license(&text).unwrap();
        assert!(service.is_unlocked());
        let status = service.get_license_status().unwrap();
        assert!(status.activated);
        assert_eq!(status.device_code, device_code);
        assert_eq!(status.revoke_seq, -1);

        service.deactivate_license().unwrap();
        assert!(!service.is_unlocked());
    }

    #[test]
    fn revoked_license_is_rejected() {
        let (service, _pubkey, secret) = setup([9u8; 32]);
        let device_code = service.get_device_code().unwrap();
        let payload = LicensePayload {
            v: 1,
            dev: device_code,
            exp: 0,
            seq: 1,
            id: "lic-rev".to_string(),
            iat: 0,
            note: None,
            extra: Map::new(),
        };
        let text = verify::build_license_text(&payload, &secret).unwrap();
        service.activate_license(&text).unwrap();
        assert!(service.is_unlocked());

        let list = RevokeList {
            v: 1,
            seq: 1,
            updated_at: "2026-01-01".to_string(),
            devices: vec![],
            licenses: vec!["lic-rev".to_string()],
            extra: Map::new(),
        };
        let revoke_text = verify::build_revoke_text(&list, &secret).unwrap();
        assert!(service.apply_revocation_text(&revoke_text, 1000).unwrap());
        assert!(!service.is_unlocked());
        assert!(service.activate_license(&text).unwrap_err().contains("吊销"));
        // seq 回滚拒绝
        let older = RevokeList { seq: 0, ..list.clone() };
        let older_text = verify::build_revoke_text(&older, &secret).unwrap();
        assert!(!service.apply_revocation_text(&older_text, 2000).unwrap());
    }
}