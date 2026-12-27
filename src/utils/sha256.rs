//! 对应原 `src/utils/sha256.ts`：在线更新音源的完整性校验。
//! 对同一份 UTF-8 文本（含 emoji 等非 ASCII）与原版 encodeUtf8 逐字节一致。

use sha2::{Digest, Sha256};

pub fn utf8_byte_length(input: &str) -> usize {
    input.as_bytes().len()
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_utf8_like_node() {
        assert_eq!(sha256_hex("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(utf8_byte_length("中文"), 6);
        assert_eq!(utf8_byte_length("😀"), 4);
        // Node: crypto.createHash('sha256').update('中文😀').digest('hex')
        assert_eq!(sha256_hex("中文😀"), "e973a1c1b41c5c9f4fbac31fcc311536dfffd003bfb914580455170a599953fa");
    }
}