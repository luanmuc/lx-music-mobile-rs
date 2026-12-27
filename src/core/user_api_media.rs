//! 对应原 `src/core/init/userApi/mediaBody.ts`：QuickJS/原生桥二进制媒体 base64 信封编码。

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};

pub const MEDIA_ENVELOPE_VERSION: u32 = 2;
pub const MEDIA_CHUNK_BYTES: usize = 256 * 1024;

/// 超过 `chunk_bytes` 时按定长切片逐片 base64；返回 v2 信封对象。
pub fn encode_media_body(bytes: &[u8], chunk_bytes: usize) -> Result<Value, String> {
    if chunk_bytes == 0 {
        return Err("chunkBytes must be a positive number".to_string());
    }
    let byte_length = bytes.len();
    if byte_length == 0 {
        return Ok(json!({
            "__lxMedia": MEDIA_ENVELOPE_VERSION,
            "encoding": "base64",
            "byteLength": 0
        }));
    }
    if byte_length <= chunk_bytes {
        return Ok(json!({
            "__lxMedia": MEDIA_ENVELOPE_VERSION,
            "encoding": "base64",
            "byteLength": byte_length,
            "body": STANDARD.encode(bytes)
        }));
    }
    let mut chunks: Vec<String> = Vec::new();
    let mut offset = 0usize;
    while offset < byte_length {
        let end = (offset + chunk_bytes).min(byte_length);
        chunks.push(STANDARD.encode(&bytes[offset..end]));
        offset += chunk_bytes;
    }
    Ok(json!({
        "__lxMedia": MEDIA_ENVELOPE_VERSION,
        "encoding": "base64",
        "byteLength": byte_length,
        "chunkBytes": chunk_bytes,
        "chunks": chunks
    }))
}

/// 校验/解码信封回原始字节（供测试与宿主侧使用）。
pub fn decode_media_body(envelope: &Value) -> Result<Vec<u8>, String> {
    if envelope.get("__lxMedia").and_then(Value::as_u64) != Some(MEDIA_ENVELOPE_VERSION as u64) {
        return Err("invalid media envelope".to_string());
    }
    if envelope.get("encoding").and_then(Value::as_str) != Some("base64") {
        return Err("unsupported media encoding".to_string());
    }
    let expected = envelope
        .get("byteLength")
        .and_then(Value::as_u64)
        .ok_or_else(|| "missing byteLength".to_string())? as usize;
    let encoded: Vec<String> = if let Some(body) = envelope.get("body").and_then(Value::as_str) {
        vec![body.to_string()]
    } else if let Some(chunks) = envelope.get("chunks").and_then(Value::as_array) {
        chunks
            .iter()
            .map(|c| {
                c.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| "invalid chunk".to_string())
            })
            .collect::<Result<Vec<_>, _>>()?
    } else if expected == 0 {
        Vec::new()
    } else {
        return Err("missing media body".to_string());
    };
    let mut out = Vec::with_capacity(expected);
    for part in encoded {
        let bytes = STANDARD
            .decode(part.as_bytes())
            .map_err(|e| format!("invalid base64: {e}"))?;
        out.extend_from_slice(&bytes);
    }
    if out.len() != expected {
        return Err(format!("byteLength mismatch: {} != {}", out.len(), expected));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_small_empty_and_chunked_bodies() {
        let empty = encode_media_body(&[], MEDIA_CHUNK_BYTES).unwrap();
        assert_eq!(empty, json!({"__lxMedia": 2, "encoding": "base64", "byteLength": 0}));
        assert!(decode_media_body(&empty).unwrap().is_empty());

        let small = encode_media_body(b"hello", MEDIA_CHUNK_BYTES).unwrap();
        assert_eq!(small["byteLength"], json!(5));
        assert_eq!(small["body"], json!("aGVsbG8="));
        assert!(small.get("chunks").is_none());
        assert_eq!(decode_media_body(&small).unwrap(), b"hello");

        let data: Vec<u8> = (0..10).collect();
        let chunked = encode_media_body(&data, 4).unwrap();
        assert_eq!(chunked["byteLength"], json!(10));
        assert_eq!(chunked["chunkBytes"], json!(4));
        assert_eq!(chunked["chunks"].as_array().unwrap().len(), 3);
        assert!(chunked.get("body").is_none());
        assert_eq!(decode_media_body(&chunked).unwrap(), data);

        assert!(encode_media_body(b"x", 0).is_err());
    }
}