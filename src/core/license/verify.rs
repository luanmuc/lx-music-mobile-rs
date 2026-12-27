//! 对应原 `src/core/license/verify.ts` 的纯逻辑层（ed25519 验签/签发、授权码与吊销清单解析）。

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use super::codec::{
    base64_url_decode, base64_url_encode, bytes_to_utf8, derive_device_code, format_device_code,
    hex_to_bytes, normalize_device_code, utf8_to_bytes,
};
use super::pubkey::{LICENSE_PREFIX, REVOKE_PREFIX};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LicensePayload {
    #[serde(default)]
    pub v: i64,
    pub dev: String,
    #[serde(default)]
    pub exp: i64,
    #[serde(default)]
    pub seq: i64,
    pub id: String,
    #[serde(default)]
    pub iat: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl LicensePayload {
    fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value.as_object().ok_or_else(|| "授权码缺少必要字段".to_string())?;
        let dev = obj.get("dev").and_then(Value::as_str).ok_or_else(|| "授权码缺少必要字段".to_string())?;
        let id = obj.get("id").and_then(Value::as_str).ok_or_else(|| "授权码缺少必要字段".to_string())?;

        let number = |key: &str| -> i64 {
            match obj.get(key) {
                Some(Value::Number(n)) => n
                    .as_i64()
                    .or_else(|| n.as_f64().map(|f| f as i64))
                    .unwrap_or(0),
                _ => 0,
            }
        };
        let mut extra = Map::new();
        for (key, val) in obj {
            if !matches!(key.as_str(), "v" | "dev" | "exp" | "seq" | "id" | "iat" | "note") {
                extra.insert(key.clone(), val.clone());
            }
        }
        Ok(Self {
            v: number("v"),
            dev: dev.to_string(),
            exp: number("exp"),
            seq: number("seq"),
            id: id.to_string(),
            iat: number("iat"),
            note: obj.get("note").and_then(Value::as_str).map(|s| s.to_string()),
            extra,
        })
    }

    pub fn exp_secs(&self) -> i64 {
        self.exp
    }

    pub fn is_expired_at(&self, now_sec: i64) -> bool {
        self.exp > 0 && self.exp < now_sec
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RevokeList {
    #[serde(default)]
    pub v: i64,
    pub seq: i64,
    #[serde(rename = "updatedAt", default)]
    pub updated_at: String,
    #[serde(default)]
    pub devices: Vec<String>,
    #[serde(default)]
    pub licenses: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl RevokeList {
    fn from_json(value: &Value) -> Result<Self, String> {
        let obj = value.as_object().ok_or_else(|| "吊销清单字段不完整".to_string())?;
        let seq = match obj.get("seq") {
            Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).ok_or_else(|| "吊销清单字段不完整".to_string())?,
            _ => return Err("吊销清单字段不完整".to_string()),
        };
        let devices_val = obj.get("devices").and_then(Value::as_array).ok_or_else(|| "吊销清单字段不完整".to_string())?;
        let licenses_val = obj.get("licenses").and_then(Value::as_array).ok_or_else(|| "吊销清单字段不完整".to_string())?;
        let mut devices = Vec::with_capacity(devices_val.len());
        for v in devices_val {
            match v.as_str() {
                Some(s) => devices.push(s.to_string()),
                None => return Err("吊销清单字段不完整".to_string()),
            }
        }
        let mut licenses = Vec::with_capacity(licenses_val.len());
        for v in licenses_val {
            match v.as_str() {
                Some(s) => licenses.push(s.to_string()),
                None => return Err("吊销清单字段不完整".to_string()),
            }
        }
        let v = obj.get("v").and_then(Value::as_i64).unwrap_or(0);
        let updated_at = obj.get("updatedAt").and_then(Value::as_str).unwrap_or("").to_string();
        let mut extra = Map::new();
        for (key, val) in obj {
            if !matches!(key.as_str(), "v" | "seq" | "updatedAt" | "devices" | "licenses") {
                extra.insert(key.clone(), val.clone());
            }
        }
        Ok(Self { v, seq, updated_at, devices, licenses, extra })
    }
}

pub fn now_sec() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// 对应原 `verifySignedBlob`：成功返回 payload 段（base64url 文本），失败返回原版中文错误。
pub fn verify_signed_blob(prefix: &str, text: &str, public_key_hex: &str) -> Result<String, String> {
    let cleaned: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let parts: Vec<&str> = cleaned.split('.').collect();
    if parts.len() != 3 {
        return Err("格式不对（应为三段，用 . 分隔），可能复制不全".to_string());
    }
    if parts[0] != prefix {
        return Err(format!("前缀不符（应为 {prefix}）"));
    }
    let payload_part = parts[1];
    let sig_part = parts[2];

    let verify_result: Result<(), String> = (|| {
        let sig_bytes = base64_url_decode(sig_part).map_err(|e| format!("验签异常：{e}"))?;
        if sig_bytes.len() != 64 {
            return Err("签名长度不对".to_string());
        }
        let key_bytes = hex_to_bytes(public_key_hex).map_err(|e| format!("验签异常：{e}"))?;
        let key_arr: [u8; 32] = key_bytes
            .try_into()
            .map_err(|_| "验签异常：invalid public key length".to_string())?;
        let verifying_key = VerifyingKey::from_bytes(&key_arr).map_err(|e| format!("验签异常：{e}"))?;
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| "验签异常：invalid signature length".to_string())?;
        let signature = Signature::from_bytes(&sig_arr);
        if verifying_key.verify(payload_part.as_bytes(), &signature).is_err() {
            return Err("验签失败：内容被改过，或不是本软件密钥签发的".to_string());
        }
        Ok(())
    })();

    verify_result.map(|_| payload_part.to_string())
}

pub fn parse_license_text_at(
    text: &str,
    device_code: &str,
    public_key_hex: &str,
    now_sec_value: i64,
) -> Result<LicensePayload, String> {
    let payload_part = verify_signed_blob(LICENSE_PREFIX, text, public_key_hex)?;
    let bytes = base64_url_decode(&payload_part).map_err(|_| "授权码内容无法解析".to_string())?;
    let raw = bytes_to_utf8(&bytes);
    let value: Value = serde_json::from_str(&raw).map_err(|_| "授权码内容无法解析".to_string())?;
    let payload = LicensePayload::from_json(&value)?;

    if normalize_device_code(&payload.dev) != normalize_device_code(device_code) {
        return Err(format!(
            "授权码不是发给这台设备的（码内 {}，本机 {device_code}）",
            format_device_code(&payload.dev)
        ));
    }
    if payload.exp > 0 && payload.exp < now_sec_value {
        return Err("授权码已过期".to_string());
    }
    Ok(payload)
}

pub fn parse_license_text(text: &str, device_code: &str, public_key_hex: &str) -> Result<LicensePayload, String> {
    parse_license_text_at(text, device_code, public_key_hex, now_sec())
}

pub fn parse_revoke_list(text: &str, public_key_hex: &str) -> Result<RevokeList, String> {
    let payload_part = verify_signed_blob(REVOKE_PREFIX, text, public_key_hex)?;
    let bytes = base64_url_decode(&payload_part).map_err(|_| "吊销清单无法解析".to_string())?;
    let raw = bytes_to_utf8(&bytes);
    let value: Value = serde_json::from_str(&raw).map_err(|_| "吊销清单无法解析".to_string())?;
    RevokeList::from_json(&value)
}

/// seq 回滚保护：远端序号必须 >= 本地，否则视为回放攻击/脏数据，忽略。
pub fn should_apply_revoke(local_seq: i64, remote_seq: i64) -> bool {
    remote_seq >= local_seq
}

pub fn is_revoked_by(list: Option<&RevokeList>, payload: Option<&LicensePayload>) -> bool {
    let (Some(list), Some(payload)) = (list, payload) else { return false };
    let dev = normalize_device_code(&payload.dev);
    list.devices.iter().any(|item| normalize_device_code(item) == dev)
        || list.licenses.iter().any(|id| id == &payload.id)
}

/// 由设备指纹原料派生设备码：App 与工具/测试共用，保证口径一致。
pub fn derive_device_code_from_material(material: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(material.as_bytes());
    let digest = hasher.finalize();
    derive_device_code(&digest)
}

fn signing_key_from_hex(private_key_hex: &str) -> Result<SigningKey, String> {
    let bytes = hex_to_bytes(private_key_hex)?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| "invalid private key length".to_string())?;
    Ok(SigningKey::from_bytes(&arr))
}

pub fn build_license_text(payload: &LicensePayload, private_key_hex: &str) -> Result<String, String> {
    let json = serde_json::to_string(payload).map_err(|e| e.to_string())?;
    let payload_part = base64_url_encode(&utf8_to_bytes(&json));
    let signing_key = signing_key_from_hex(private_key_hex)?;
    let sig = signing_key.sign(&utf8_to_bytes(&payload_part));
    Ok(format!("{LICENSE_PREFIX}.{payload_part}.{}", base64_url_encode(&sig.to_bytes())))
}

pub fn build_revoke_text(list: &RevokeList, private_key_hex: &str) -> Result<String, String> {
    let json = serde_json::to_string(list).map_err(|e| e.to_string())?;
    let payload_part = base64_url_encode(&utf8_to_bytes(&json));
    let signing_key = signing_key_from_hex(private_key_hex)?;
    let sig = signing_key.sign(&utf8_to_bytes(&payload_part));
    Ok(format!("{REVOKE_PREFIX}.{payload_part}.{}", base64_url_encode(&sig.to_bytes())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_verify_and_parse() {
        let secret = [7u8; 32];
        let signing_key = SigningKey::from_bytes(&secret);
        let pubkey = hex::encode(signing_key.verifying_key().to_bytes());
        let device = derive_device_code_from_material("lx-license-v1|android|sig|install");
        let payload = LicensePayload {
            v: 1,
            dev: device.replace('-', ""),
            exp: 0,
            seq: 1,
            id: "lic-1".to_string(),
            iat: 1_700_000_000,
            note: Some("test".to_string()),
            extra: Map::new(),
        };
        let text = build_license_text(&payload, &hex::encode(secret)).unwrap();
        assert!(text.starts_with("LXLIC1."));
        let parsed = parse_license_text(&text, &device, &pubkey).unwrap();
        assert_eq!(parsed.id, "lic-1");
        assert_eq!(parsed.dev, payload.dev);
        assert_eq!(parsed.note.as_deref(), Some("test"));
        // 篡改
        let mut bad = text.clone();
        bad.push('x');
        assert!(parse_license_text(&bad, &device, &pubkey).is_err());
        // 设备不匹配
        let err = parse_license_text(&text, "AAAA-BBBB-CCCC-DDDD", &pubkey).unwrap_err();
        assert!(err.contains("授权码不是发给这台设备的"));
    }

    #[test]
    fn revoke_list_parse_and_check() {
        let secret = [9u8; 32];
        let signing_key = SigningKey::from_bytes(&secret);
        let pubkey = hex::encode(signing_key.verifying_key().to_bytes());
        let list = RevokeList {
            v: 1,
            seq: 3,
            updated_at: "2026-01-01".to_string(),
            devices: vec!["abcd-efgh-jkmn-pqrs".to_string()],
            licenses: vec!["lic-2".to_string()],
            extra: Map::new(),
        };
        let text = build_revoke_text(&list, &hex::encode(secret)).unwrap();
        let parsed = parse_revoke_list(&text, &pubkey).unwrap();
        assert_eq!(parsed.seq, 3);
        let payload = LicensePayload {
            v: 1,
            dev: "ABCDEFGHJK MNPQRS".replace(' ', ""),
            exp: 0,
            seq: 1,
            id: "lic-2".to_string(),
            iat: 0,
            note: None,
            extra: Map::new(),
        };
        assert!(is_revoked_by(Some(&parsed), Some(&payload)));
        assert!(should_apply_revoke(3, 3));
        assert!(!should_apply_revoke(4, 3));
    }
}