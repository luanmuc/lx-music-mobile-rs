//! 对应原 `src/core/license/codec.ts`：设备码 Crockford Base32 与 base64url 编解码。
//! 与原版逐字节一致，不引入第三方 base64/base32 实现以避免口径差异。

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const B64U: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub const DEVICE_CODE_LEN: usize = 16;
const DEVICE_DATA_LEN: usize = 15;

fn crockford_index(ch: u8) -> Option<usize> {
    CROCKFORD.iter().position(|&b| b == ch)
}

pub fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn hex_to_bytes(hex: &str) -> Result<Vec<u8>, String> {
    let clean = hex.trim().to_ascii_lowercase();
    if clean.len() % 2 != 0 {
        return Err("hex length must be even".to_string());
    }
    let bytes = clean.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for i in (0..bytes.len()).step_by(2) {
        let pair = std::str::from_utf8(&bytes[i..i + 2]).map_err(|_| "invalid hex string".to_string())?;
        let byte = u8::from_str_radix(pair, 16).map_err(|_| "invalid hex string".to_string())?;
        out.push(byte);
    }
    Ok(out)
}

pub fn utf8_to_bytes(text: &str) -> Vec<u8> {
    text.as_bytes().to_vec()
}

pub fn bytes_to_utf8(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

pub fn base32_encode(bytes: &[u8]) -> String {
    let mut bits: u32 = 0;
    let mut value: u32 = 0;
    let mut out = String::new();
    for &byte in bytes {
        value = (value << 8) | (byte as u32);
        bits += 8;
        while bits >= 5 {
            let idx = ((value >> (bits - 5)) & 31) as usize;
            out.push(CROCKFORD[idx] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        let idx = ((value << (5 - bits)) & 31) as usize;
        out.push(CROCKFORD[idx] as char);
    }
    out
}

fn remove_and_replace_device_chars(text: &str) -> String {
    let upper = text.to_ascii_uppercase();
    let mut out = String::new();
    for ch in upper.chars() {
        if ch.is_ascii_uppercase() || ch.is_ascii_digit() {
            let mapped = match ch {
                'O' => '0',
                'I' | 'L' => '1',
                'U' => 'V',
                other => other,
            };
            out.push(mapped);
        }
    }
    out
}

pub fn base32_decode(text: &str) -> Result<Vec<u8>, String> {
    let clean = remove_and_replace_device_chars(text);
    let mut bits: u32 = 0;
    let mut value: u32 = 0;
    let mut out = Vec::new();
    for byte in clean.bytes() {
        let idx = crockford_index(byte).ok_or_else(|| "invalid base32 char".to_string())? as u32;
        value = (value << 5) | idx;
        bits += 5;
        if bits >= 8 {
            out.push(((value >> (bits - 8)) & 0xff) as u8);
            bits -= 8;
        }
    }
    Ok(out)
}

pub fn base64_url_encode(bytes: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        let b1 = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
        let b2 = if i + 2 < bytes.len() { bytes[i + 2] } else { 0 };
        out.push(B64U[(b0 >> 2) as usize] as char);
        out.push(B64U[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if i + 1 < bytes.len() {
            out.push(B64U[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        }
        if i + 2 < bytes.len() {
            out.push(B64U[(b2 & 0x3f) as usize] as char);
        }
        i += 3;
    }
    out
}

pub fn base64_url_decode(text: &str) -> Result<Vec<u8>, String> {
    let cleaned = text.trim().trim_end_matches('=').replace('+', "-").replace('/', "_");
    let mut out = Vec::new();
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for ch in cleaned.bytes() {
        let idx = B64U.iter().position(|&b| b == ch).ok_or_else(|| "invalid base64url char".to_string())? as u32;
        buffer = (buffer << 6) | idx;
        bits += 6;
        if bits >= 8 {
            out.push(((buffer >> (bits - 8)) & 0xff) as u8);
            bits -= 8;
        }
    }
    Ok(out)
}

pub fn derive_device_code(digest: &[u8]) -> String {
    let encoded = base32_encode(digest);
    let raw: String = encoded.chars().take(DEVICE_DATA_LEN).collect();
    let sum: usize = raw.bytes().filter_map(crockford_index).sum();
    let mut code = raw;
    code.push(CROCKFORD[sum % 32] as char);
    format_device_code(&code)
}

pub fn format_device_code(code: &str) -> String {
    let clean = normalize_device_code(code);
    let chars: Vec<char> = clean.chars().collect();
    let mut groups = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let end = (i + 4).min(chars.len());
        groups.push(chars[i..end].iter().collect::<String>());
        i += 4;
    }
    groups.join("-")
}

pub fn normalize_device_code(code: &str) -> String {
    remove_and_replace_device_chars(code)
}

pub fn normalize_license_scan_text(raw: &str) -> String {
    raw.chars().filter(|c| !c.is_whitespace()).collect()
}

fn is_b64url_or_dash(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn is_license_code_text(raw: &str) -> bool {
    let text = normalize_license_scan_text(raw);
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3 && parts[0] == "LXLIC1" && is_b64url_or_dash(parts[1]) && is_b64url_or_dash(parts[2])
}

pub fn is_valid_device_code(code: &str) -> bool {
    let clean = normalize_device_code(code);
    if clean.len() != DEVICE_CODE_LEN {
        return false;
    }
    let bytes = clean.as_bytes();
    let mut sum = 0usize;
    for &b in &bytes[..DEVICE_DATA_LEN] {
        match crockford_index(b) {
            Some(idx) => sum += idx,
            None => return false,
        }
    }
    bytes[DEVICE_DATA_LEN] == CROCKFORD[sum % 32]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base32_and_device_code_round_trip() {
        let data = b"hello world";
        let enc = base32_encode(data);
        assert_eq!(enc, "D1JPRV3F41VPYWKCCG");
        let dec = base32_decode(&enc).unwrap();
        assert_eq!(dec, data);

        let digest = [0x12u8; 32];
        let code = derive_device_code(&digest);
        assert_eq!(code.len(), 19); // 16 数据字符 + 3 个 '-'
        assert!(is_valid_device_code(&code));
        assert_eq!(normalize_device_code(&code.to_lowercase()), code.replace('-', ""));
        // O/I/L/U 归一化
        assert_eq!(normalize_device_code("o i-l_u"), "011V");
    }

    #[test]
    fn base64url_round_trip_and_license_precheck() {
        for len in 0..40 {
            let data: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            let enc = base64_url_encode(&data);
            assert_eq!(base64_url_decode(&enc).unwrap(), data);
        }
        assert!(is_license_code_text("LXLIC1.abc_DEF-123.xyz"));
        assert!(!is_license_code_text("LXLIC1.abc.def.ghi"));
        assert!(!is_license_code_text("LXLIC2.abc.def"));
        assert_eq!(normalize_license_scan_text(" LXL\nIC1.abc . def "), "LXLIC1.abc.def");
    }
}