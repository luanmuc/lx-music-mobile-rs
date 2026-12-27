//! 对应原 `src/utils/musicSdk/mg/utils/mrc.js`：咪咕 MRC 歌词解密。

const DELTA: i64 = 2_654_435_769;
const MIN_LENGTH: usize = 32;
const KEY_ARR: [i64; 9] = [
    27303562373562475,
    18014862372307051,
    22799692160172081,
    34058940340699235,
    30962724186095721,
    27303523720101991,
    27303523720101998,
    31244139033526382,
    28992395054481524,
];

fn to_long_hex(s: &str) -> Option<i64> {
    u64::from_str_radix(s, 16).ok().map(|v| v as i64)
}

fn to_bigint_array(data: &str) -> Option<Vec<i64>> {
    let units: Vec<u16> = data.encode_utf16().collect();
    let length = units.len() / 16;
    let mut out = Vec::with_capacity(length);
    for i in 0..length {
        let chunk = String::from_utf16_lossy(&units[i * 16..i * 16 + 16]);
        out.push(to_long_hex(&chunk)?);
    }
    Some(out)
}

fn tea_decrypt(data: &mut [i64]) {
    let length = data.len() as i64;
    if length < 1 {
        return;
    }
    let mut j2 = data[0];
    let mut j3 = (6i64.wrapping_add(52 / length)).wrapping_mul(DELTA);
    loop {
        let j4 = j3;
        if j4 == 0 {
            break;
        }
        let j5 = 3 & (j4 >> 2);
        let mut j6 = length;
        loop {
            j6 -= 1;
            if j6 > 0 {
                let j7 = data[(j6 - 1) as usize];
                let i = j6 as usize;
                let key_idx = ((3 & j6) ^ j5) as usize;
                let part1 = (j2 ^ j4).wrapping_add(j7 ^ KEY_ARR[key_idx]);
                let part2 = ((j7 >> 5) ^ j2.wrapping_shl(2))
                    .wrapping_add((j2 >> 3) ^ j7.wrapping_shl(4));
                j2 = data[i].wrapping_sub(part1 ^ part2);
                data[i] = j2;
            } else {
                break;
            }
        }
        let j8 = data[(length - 1) as usize];
        let key_idx = ((j6 & 3) ^ j5) as usize;
        let part1 = (KEY_ARR[key_idx] ^ j8).wrapping_add(j2 ^ j4);
        let part2 = ((j8 >> 5) ^ j2.wrapping_shl(2)).wrapping_add((j2 >> 3) ^ j8.wrapping_shl(4));
        j2 = data[0].wrapping_sub(part1 ^ part2);
        data[0] = j2;
        j3 = j4.wrapping_sub(DELTA);
    }
}

fn long_arr_to_string(data: &[i64]) -> String {
    let mut units = Vec::with_capacity(data.len() * 4);
    for &value in data {
        let bytes = value.to_le_bytes();
        for pair in bytes.chunks_exact(2) {
            units.push(u16::from_le_bytes([pair[0], pair[1]]));
        }
    }
    String::from_utf16_lossy(&units)
}

/// 对应原版 `decrypt(data)`；长度不足 32 时原样返回。
pub fn decrypt(data: &str) -> String {
    if data.encode_utf16().count() < MIN_LENGTH {
        return data.to_string();
    }
    let Some(mut arr) = to_bigint_array(data) else {
        return data.to_string();
    };
    tea_decrypt(&mut arr);
    long_arr_to_string(&arr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mrc_matches_node_golden_vectors() {
        // 由原版 mrc.js 对任意十六进制串运行 decrypt 生成，核对 64 位环绕与 UTF-16LE 输出。
        let one = decrypt("0123456789abcdef0123456789abcdef");
        assert_eq!(
            one.encode_utf16().collect::<Vec<_>>(),
            vec![54388, 3551, 61185, 38723, 50194, 44439, 7673, 40913]
        );
        let two = decrypt("0123456789abcdef0123456789abcdef0123456789abcdef");
        assert_eq!(
            two.encode_utf16().collect::<Vec<_>>(),
            vec![44099, 38686, 10747, 63007, 18745, 47794, 1869, 24501, 35361, 23880, 33074, 19996]
        );
        assert_eq!(decrypt("short"), "short");
    }
}
