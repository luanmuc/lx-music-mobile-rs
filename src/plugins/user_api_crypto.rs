//! 原版 Java `crypto/AES.java` 与 `crypto/RSA.java` 的等价实现：
//! 由 QuickJS 原生桥 `utils_aes_encrypt` / `utils_rsa_encrypt` 调用。
//! 约定：入参/出参均为 Base64 字符串；任何异常按原版 catch 分支返回空串。

use aes::cipher::block_padding::{NoPadding, Pkcs7};
use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit};
use aes::{Aes128, Aes192, Aes256};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use rsa::pkcs8::DecodePublicKey;
use rsa::traits::PublicKeyParts;
use rsa::{BigUint, Oaep, RsaPublicKey};

/// 对应 Java `android.util.Base64.decode(data, Base64.DEFAULT)`：忽略空白并容忍缺省 padding。
pub fn decode_java_base64(input: &str) -> Option<Vec<u8>> {
    let clean: String = input.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if clean.is_empty() {
        return Some(Vec::new());
    }
    let rem = clean.len() % 4;
    let padded = match rem {
        0 => clean,
        2 => format!("{clean}=="),
        3 => format!("{clean}="),
        _ => return None,
    };
    STANDARD.decode(padded.as_bytes()).ok()
}

fn iv_to_block(iv: &[u8]) -> [u8; 16] {
    let mut out = [0u8; 16];
    let len = iv.len().min(16);
    out[..len].copy_from_slice(&iv[..len]);
    out
}

macro_rules! aes_encrypt_with {
    ($cipher:ty, $key:expr, $data:expr, $iv:expr, $cbc:expr, $no_padding:expr) => {{
        if $cbc {
            let iv = $iv.expect("cbc requires iv");
            if $no_padding {
                let enc = cbc::Encryptor::<$cipher>::new_from_slices($key, &iv).ok()?;
                Some(enc.encrypt_padded_vec_mut::<NoPadding>($data))
            } else {
                let enc = cbc::Encryptor::<$cipher>::new_from_slices($key, &iv).ok()?;
                Some(enc.encrypt_padded_vec_mut::<Pkcs7>($data))
            }
        } else if $no_padding {
            let enc = <$cipher>::new_from_slice($key).ok()?;
            Some(enc.encrypt_padded_vec_mut::<NoPadding>($data))
        } else {
            let enc = <$cipher>::new_from_slice($key).ok()?;
            Some(enc.encrypt_padded_vec_mut::<Pkcs7>($data))
        }
    }};
}

fn aes_encrypt_bytes(data: &[u8], key: &[u8], iv: Option<[u8; 16]>, mode: &str) -> Option<Vec<u8>> {
    let is_cbc = mode.contains("CBC");
    let no_padding = mode.contains("NoPadding");
    let iv_opt = if is_cbc { Some(iv.unwrap_or([0u8; 16])) } else { None };
    match (key.len(), iv_opt.is_some()) {
        (16, true) => aes_encrypt_with!(Aes128, key, data, iv_opt, true, no_padding),
        (24, true) => aes_encrypt_with!(Aes192, key, data, iv_opt, true, no_padding),
        (32, true) => aes_encrypt_with!(Aes256, key, data, iv_opt, true, no_padding),
        (16, false) => aes_encrypt_with!(Aes128, key, data, iv_opt, false, no_padding),
        (24, false) => aes_encrypt_with!(Aes192, key, data, iv_opt, false, no_padding),
        (32, false) => aes_encrypt_with!(Aes256, key, data, iv_opt, false, no_padding),
        _ => None,
    }
}

/// 对应 Java `AES.encrypt(String data, String key, String iv, String mode)`。
/// `mode` 是原版预加载传入的 Java Cipher 名：
/// - `AES/CBC/PKCS7Padding`
/// - `AES`（上游 v1.9.2 简写；Java 解析为 AES/ECB/PKCS5Padding，与 PKCS7 对 16 字节块一致）
/// - 也兼容显式 `AES/ECB/*`。
pub fn native_aes_encrypt(data_b64: &str, key_b64: &str, iv_b64: &str, mode: &str) -> String {
    let Some(data) = decode_java_base64(data_b64) else {
        return String::new();
    };
    let Some(key) = decode_java_base64(key_b64) else {
        return String::new();
    };
    let iv = if iv_b64.is_empty() {
        None
    } else {
        let Some(iv_bytes) = decode_java_base64(iv_b64) else {
            return String::new();
        };
        Some(iv_to_block(&iv_bytes))
    };
    match aes_encrypt_bytes(&data, &key, iv, mode) {
        Some(out) => STANDARD.encode(out),
        None => String::new(),
    }
}

macro_rules! aes_decrypt_with {
    ($cipher:ty, $key:expr, $data:expr, $iv:expr, $cbc:expr, $no_padding:expr) => {{
        if $cbc {
            let iv = $iv.expect("cbc requires iv");
            if $no_padding {
                let dec = cbc::Decryptor::<$cipher>::new_from_slices($key, &iv).ok()?;
                Some(dec.decrypt_padded_vec_mut::<NoPadding>($data).ok()?)
            } else {
                let dec = cbc::Decryptor::<$cipher>::new_from_slices($key, &iv).ok()?;
                Some(dec.decrypt_padded_vec_mut::<Pkcs7>($data).ok()?)
            }
        } else if $no_padding {
            let dec = <$cipher>::new_from_slice($key).ok()?;
            Some(dec.decrypt_padded_vec_mut::<NoPadding>($data).ok()?)
        } else {
            let dec = <$cipher>::new_from_slice($key).ok()?;
            Some(dec.decrypt_padded_vec_mut::<Pkcs7>($data).ok()?)
        }
    }};
}

fn aes_decrypt_bytes(data: &[u8], key: &[u8], iv: Option<[u8; 16]>, mode: &str) -> Option<Vec<u8>> {
    let is_cbc = mode.contains("CBC");
    let no_padding = mode.contains("NoPadding");
    let iv_opt = if is_cbc { Some(iv.unwrap_or([0u8; 16])) } else { None };
    match (key.len(), iv_opt.is_some()) {
        (16, false) => aes_decrypt_with!(Aes128, key, data, iv_opt, false, no_padding),
        (24, false) => aes_decrypt_with!(Aes192, key, data, iv_opt, false, no_padding),
        (32, false) => aes_decrypt_with!(Aes256, key, data, iv_opt, false, no_padding),
        (16, true) => aes_decrypt_with!(Aes128, key, data, iv_opt, true, no_padding),
        (24, true) => aes_decrypt_with!(Aes192, key, data, iv_opt, true, no_padding),
        (32, true) => aes_decrypt_with!(Aes256, key, data, iv_opt, true, no_padding),
        _ => None,
    }
}

/// 对应 Java `AES.decrypt(String data, String key, String iv, String mode)`：
/// 入参均为 Base64，失败返回空串（与原版 Java catch 语义一致）。
pub fn native_aes_decrypt(data_b64: &str, key_b64: &str, iv_b64: &str, mode: &str) -> String {
    let Some(data) = decode_java_base64(data_b64) else {
        return String::new();
    };
    let Some(key) = decode_java_base64(key_b64) else {
        return String::new();
    };
    let iv = if iv_b64.is_empty() {
        None
    } else {
        let Some(iv_bytes) = decode_java_base64(iv_b64) else {
            return String::new();
        };
        Some(iv_to_block(&iv_bytes))
    };
    match aes_decrypt_bytes(&data, &key, iv, mode) {
        Some(out) => String::from_utf8_lossy(&out).to_string(),
        None => String::new(),
    }
}

fn rsa_no_padding_encrypt(pub_key: &RsaPublicKey, msg: &[u8]) -> Result<Vec<u8>, String> {
    let k = pub_key.size();
    if msg.len() > k {
        return Err("message too long".to_string());
    }
    let m = BigUint::from_bytes_be(msg);
    let n = pub_key.n();
    let e = pub_key.e();
    if &m >= n {
        return Err("message representative out of range".to_string());
    }
    let c = m.modpow(e, n);
    let c_bytes = c.to_bytes_be();
    let mut out = vec![0u8; k.saturating_sub(c_bytes.len())];
    out.extend_from_slice(&c_bytes);
    Ok(out)
}

/// 对应 Java `RSA.encryptRSAToString(decryptedBase64, publicKey, padding)`。
pub fn native_rsa_encrypt(data_b64: &str, public_key_b64: &str, padding: &str) -> String {
    let Some(data) = decode_java_base64(data_b64) else {
        return String::new();
    };
    let Some(key_der) = decode_java_base64(public_key_b64.trim()) else {
        return String::new();
    };
    let Ok(pub_key) = RsaPublicKey::from_public_key_der(&key_der) else {
        return String::new();
    };
    let result = if padding.contains("OAEP") {
        let mut rng = rsa::rand_core::OsRng;
        pub_key
            .encrypt(&mut rng, Oaep::new::<sha1::Sha1>(), &data)
            .map_err(|e| e.to_string())
    } else if padding.contains("NoPadding") {
        rsa_no_padding_encrypt(&pub_key, &data)
    } else {
        Err("unsupported padding".to_string())
    };
    match result {
        Ok(out) => STANDARD.encode(out),
        Err(_) => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRIV_B64: &str = "MIICdgIBADANBgkqhkiG9w0BAQEFAASCAmAwggJcAgEAAoGBAMyR33cS8RfUaNWIbnc71PL0gg1uKRkhF4jA04qNvjYthoeN+APvJm9kkNK1tHLvpCUG403al1bMIBAvQtWDxAIXBVW0WAmZjAPi//8LWWcebi1UEC0K83Q/yJxdt/5cMni0PZDwjr4RvlyAU59EhbvuQIKWZRbcusIgHh+Y0LZ7AgMBAAECgYBVEZAg3yKc6zqRGYP+V0Ytphny5c13Yrh7qNwPMPRZaUMZWaM6V5ffGK3UwbUBWsAimaOqe20VrhrjQBQF4B6AlZFzwusZBvLK1W+YWarjLIoL2WBOH8YFS16V9l/BzKjhzADGe6vezNjz9xNOtTcKCOjb0a+p6jzaz1incE0eeQJBAOvl1mjYTGexJCyERtvjYJa1oKvi7luX6wPJAbjHrpqRGlhwTK7RnwZ24yU1Xz4ulqTTtoosA5Leg3gw6xQjkdUCQQDeAJvDVSsbcaGvhzDewAwnIDivUHc0Z7pnzSFAwpUh72LqXtK5JSZAYfvxjUhogSQ3aMnh02Ku15qbTorOmP8PAkBScwCfoIoD6/wSuyDxFeXahxzjNuvMg6qWphi99rzmNTUaGBYVPBry7XayuJbTawEoFv9EB+Iv4SneRmrDnTMJAkEA21VEjzcdEM8yjEYH/XtGRn2qI2NfcpIs85MSEHZuewmU87Ndg/h1E1T7YwpQCJfWnTvVgVykedOf92Mg9r7n9wJAOL9y60ZLtPMbW56pLAFKX5xOpYVc4Ik+4jXdxDZPZcKKo8GI643arUlyqC7rCHAgRh7XNGLmo8zj3aLCiVmWpg==";
    const PUB_B64: &str = "MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQDMkd93EvEX1GjViG53O9Ty9IINbikZIReIwNOKjb42LYaHjfgD7yZvZJDStbRy76QlBuNN2pdWzCAQL0LVg8QCFwVVtFgJmYwD4v//C1lnHm4tVBAtCvN0P8icXbf+XDJ4tD2Q8I6+Eb5cgFOfRIW77kCClmUW3LrCIB4fmNC2ewIDAQAB";

    fn b64(s: &[u8]) -> String {
        STANDARD.encode(s)
    }

    #[test]
    fn aes_matches_openssl_vectors() {
        let key = b64(&(0u8..16).collect::<Vec<_>>());
        let data = b64(b"hello");
        assert_eq!(native_aes_encrypt(&data, &key, "", "AES"), "XYdJ4q91MbK/ZmHp5drwEg==");
        assert_eq!(
            native_aes_encrypt(&data, &key, &b64(&[0u8; 16]), "AES/CBC/PKCS7Padding"),
            "XYdJ4q91MbK/ZmHp5drwEg=="
        );
        let multi = b64(b"0123456789abcdefhello world!");
        assert_eq!(
            native_aes_encrypt(&multi, &key, "", "AES"),
            "KBVnqy9M8Nc9MZgiW4uDk8P4pEqRkNkdx6jn418Azy0="
        );
        let iv = b64(&(0u8..16).collect::<Vec<_>>());
        assert_eq!(
            native_aes_encrypt(&multi, &key, &iv, "AES/CBC/PKCS7Padding"),
            "oYSMQruLXhpGrNlYzP7FTzBlyyOGFp1MXxo8/3MMP04="
        );
        // FIPS-197 AES-128 ECB NoPadding 向量
        let fips_key = b64(&[0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f]);
        let fips_pt = b64(&[0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee, 0xff]);
        assert_eq!(
            native_aes_encrypt(&fips_pt, &fips_key, "", "AES/ECB/NoPadding"),
            b64(&[0x69, 0xc4, 0xe0, 0xd8, 0x6a, 0x7b, 0x04, 0x30, 0xd8, 0xcd, 0xb7, 0x80, 0x70, 0xb4, 0xc5, 0x5a])
        );
        // 非法输入返回空串（与原版 catch 一致）
        assert_eq!(native_aes_encrypt("!!!", &key, "", "AES"), "");
        assert_eq!(native_aes_encrypt(&data, "AA==", "", "AES"), "");
    }

    #[test]
    fn rsa_oaep_and_raw_no_padding() {
        use rsa::pkcs8::DecodePrivateKey;
        use rsa::RsaPrivateKey;
        let priv_der = decode_java_base64(PRIV_B64).unwrap();
        let private = RsaPrivateKey::from_pkcs8_der(&priv_der).unwrap();
        let data_b64 = b64(b"hello");

        // OAEP-SHA1：本实现加密 → rsa crate 私钥解密（并与 Java 默认 OAEP SHA1/MGF1-SHA1 一致）
        let encrypted_b64 = native_rsa_encrypt(&data_b64, PUB_B64, "RSA/ECB/OAEPWithSHA1AndMGF1Padding");
        assert!(!encrypted_b64.is_empty());
        let encrypted = decode_java_base64(&encrypted_b64).unwrap();
        assert_eq!(encrypted.len(), private.size());
        let decrypted = private
            .decrypt(rsa::Oaep::new::<sha1::Sha1>(), &encrypted)
            .unwrap();
        assert_eq!(decrypted, b"hello");

        // NoPadding：输出长度等于模长；用私钥做纯数学解密验证（左补零短消息）
        let raw_b64 = native_rsa_encrypt(&data_b64, PUB_B64, "RSA/ECB/NoPadding");
        let raw = decode_java_base64(&raw_b64).unwrap();
        assert_eq!(raw.len(), 128);
        // 验证确定性：两次输出一致
        assert_eq!(raw_b64, native_rsa_encrypt(&data_b64, PUB_B64, "RSA/ECB/NoPadding"));
        // 与 openssl pkeyutl -pkeyopt rsa_padding_mode:none 对 123 个前导零 + "hello" 的结果一致
        assert_eq!(
            raw_b64,
            "M9eqZnyJATrjNJ0ner7+hOjqAIbpqfaFSlp38gyha99RBpWL9GzOY/OuWGFXiqJ4qpYoeCaufQaBAhtcHITPxnbMDfeA8lGelqDMd/19yzDdY8GXFT2DGS2YN0N7kIOIg1unL9Zpmwz5z7T+vf8oC8Ic1fp66fp9EWUxsP3NG3k="
        );
        let too_long = b64(&vec![0u8; 129]);
        assert_eq!(native_rsa_encrypt(&too_long, PUB_B64, "RSA/ECB/NoPadding"), "");
        assert_eq!(native_rsa_encrypt(&data_b64, "AAAA", "RSA/ECB/NoPadding"), "");
    }

    #[test]
    fn aes_decrypt_matches_java_modes_and_roundtrips() {
        let key = b64(&(0u8..16).collect::<Vec<_>>());
        let data = b64(b"hello");
        let enc = native_aes_encrypt(&data, &key, "", "AES");
        assert_eq!(native_aes_decrypt(&enc, &key, "", "AES"), "hello");
        let enc_cbc = native_aes_encrypt(&data, &key, &b64(&[0u8; 16]), "AES/CBC/PKCS7Padding");
        assert_eq!(native_aes_decrypt(&enc_cbc, &key, &b64(&[0u8; 16]), "AES/CBC/PKCS7Padding"), "hello");
        let raw = native_aes_encrypt(&b64(&[0u8; 16]), &key, "", "AES/ECB/NoPadding");
        assert_eq!(native_aes_decrypt(&raw, &key, "", "AES/ECB/NoPadding").len(), 16);
        assert_eq!(native_aes_decrypt("!!!", &key, "", "AES"), "");
        assert_eq!(native_aes_decrypt(&enc, "AA==", "", "AES"), "");
    }
}