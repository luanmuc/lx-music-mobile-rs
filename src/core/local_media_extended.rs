//! 对应原版 `react-native-local-media-metadata`（jaudiotagger）在 mp3/flac/ogg/wav 之外
//! 支持的 **MP4 系列（m4a/mp4/m4b/m4p）、WMA（ASF）与 RealMedia（ra/rm）** 元数据/标签解析。
//!
//! 纯 Rust 实现：MP4 读取并可在原地重写 `moov/udta/meta/ilst`（同时修正 `stco/co64`
//! 分块偏移）；WMA 读取 ASF 文件属性时长、内容描述与扩展内容描述标签，并在原文件头上
//! 重写字段/封面/歌词（数据对象原样保留）；RA/RM 只读 `.RMF/PROP/CONT` 时长与标题/作者。

use std::fs;

#[derive(Debug, Clone, Default)]
pub struct ExtendedAudioInfo {
    pub name: String,
    pub singer: String,
    pub album_name: String,
    pub lyric: String,
    pub pic: Vec<u8>,
    pub pic_mime: String,
    pub duration: Option<u64>,
}


pub fn is_aiff_ext(ext: &str) -> bool {
    matches!(ext, "aif" | "aiff" | "aifc")
}

fn extended80_to_f64(b: &[u8]) -> f64 {
    if b.len() < 10 {
        return 0.0;
    }
    let sign = if b[0] & 0x80 != 0 { -1.0 } else { 1.0 };
    let exp = (((b[0] & 0x7f) as u16) << 8) | b[1] as u16;
    let mantissa = u64::from_be_bytes([b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9]]);
    if exp == 0 && mantissa == 0 {
        return 0.0;
    }
    sign * (mantissa as f64) * 2f64.powi(exp as i32 - 16383 - 63)
}

fn aiff_chunks(bytes: &[u8]) -> Result<Vec<([u8; 4], usize, usize)>, String> {
    if bytes.len() < 12 || &bytes[..4] != b"FORM" || !matches!(&bytes[8..12], b"AIFF" | b"AIFC") {
        return Err("invalid aiff header".to_string());
    }
    let mut out = Vec::new();
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap();
        let size = be_u32(bytes, pos + 4) as usize;
        let data_start = pos + 8;
        if data_start + size > bytes.len() {
            break;
        }
        out.push((id, data_start, size));
        pos = data_start + size + (size & 1);
    }
    Ok(out)
}

/// 解析 AIFF/AIFC 的时长与 NAME/AUTH 文本块（ID3 标签由 local_media_tags 统一解析）。
pub fn read_aiff_info(path: &str) -> Result<ExtendedAudioInfo, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let chunks = aiff_chunks(&bytes)?;
    let mut info = ExtendedAudioInfo::default();
    for (id, start, size) in chunks {
        let payload = &bytes[start..start + size];
        match &id {
            b"COMM" if payload.len() >= 18 => {
                let frames = be_u32(payload, 2) as f64;
                let rate = extended80_to_f64(&payload[8..18]);
                if rate > 0.0 {
                    info.duration = Some((frames / rate).round() as u64);
                }
            }
            b"NAME" => {
                if info.name.is_empty() {
                    info.name = String::from_utf8_lossy(payload).trim_matches('\0').trim().to_string();
                }
            }
            b"AUTH" => {
                if info.singer.is_empty() {
                    info.singer = String::from_utf8_lossy(payload).trim_matches('\0').trim().to_string();
                }
            }
            _ => {}
        }
    }
    if info.duration.is_none() && info.name.is_empty() && info.singer.is_empty() {
        return Err("invalid aiff metadata".to_string());
    }
    Ok(info)
}

pub fn is_dsd_ext(ext: &str) -> bool {
    matches!(ext, "dsf" | "dff")
}


/// DSF 时长：`fmt ` 块采样率（offset 16）、bits、sample count（offset 24），时长 = 样本数 / 采样率。
pub fn read_dsf_info(path: &str) -> Result<ExtendedAudioInfo, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 28 || &bytes[..4] != b"DSD " {
        return Err("invalid dsf header".to_string());
    }
    let header_size = le_u64(&bytes, 4) as usize;
    let mut pos = if header_size >= 28 { header_size } else { 28 };
    let mut info = ExtendedAudioInfo::default();
    while pos + 12 <= bytes.len() {
        let id: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap();
        let size = le_u64(&bytes, pos + 4) as usize;
        if size < 12 || pos + size > bytes.len() {
            break;
        }
        let data_start = pos + 12;
        let data_len = size - 12;
        if &id == b"fmt " && data_len >= 32 {
            let rate = le_u32(&bytes, data_start + 16) as f64;
            let sample_count = le_u64(&bytes, data_start + 24) as f64;
            if rate > 0.0 {
                info.duration = Some((sample_count / rate * 1000.0).round() as u64);
            }
            break;
        }
        pos += size;
    }
    if info.duration.is_none() {
        return Err("invalid dsf metadata".to_string());
    }
    Ok(info)
}

/// DFF（DSDIFF）时长：解析 `PROP/SND` 子块中的 `FS  ` 采样率与 `CHNL` 声道数，结合 `DSD ` 数据长度计算。
pub fn read_dff_info(path: &str) -> Result<ExtendedAudioInfo, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 16 || &bytes[..4] != b"FRM8" || &bytes[12..16] != b"DSD " {
        return Err("invalid dff header".to_string());
    }
    let mut pos = 16usize;
    let mut rate = 0f64;
    let mut channels = 1u64;
    let mut dsd_data_len = 0u64;
    while pos + 12 <= bytes.len() {
        let id: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap();
        let size = be_u64(&bytes, pos + 4);
        if size < 12 || pos + size as usize > bytes.len() {
            break;
        }
        let data_start = pos + 12;
        let data_len = (size - 12) as usize;
        if &id == b"PROP" && data_len >= 4 && &bytes[data_start..data_start + 4] == b"SND " {
            let mut sp = data_start + 4;
            let prop_end = data_start + data_len;
            while sp + 12 <= prop_end {
                let sid: [u8; 4] = bytes[sp..sp + 4].try_into().unwrap();
                let ssize = be_u64(&bytes, sp + 4) as usize;
                if ssize < 12 || sp + ssize > prop_end {
                    break;
                }
                let sd = sp + 12;
                let sl = ssize - 12;
                if &sid == b"FS  " && sl >= 4 {
                    rate = be_u32(&bytes, sd) as f64;
                } else if &sid == b"CHNL" && sl >= 2 {
                    channels = u16::from_be_bytes([bytes[sd], bytes[sd + 1]]) as u64;
                }
                sp += ssize + (ssize & 1);
            }
        } else if &id == b"DSD " {
            dsd_data_len = size - 12;
        }
        pos += size as usize + ((size as usize) & 1);
    }
    if rate <= 0.0 || channels == 0 || dsd_data_len == 0 {
        return Err("invalid dff metadata".to_string());
    }
    let samples = (dsd_data_len / channels).saturating_mul(8);
    let duration = (samples as f64 / rate * 1000.0).round() as u64;
    Ok(ExtendedAudioInfo {
        duration: Some(duration),
        ..Default::default()
    })
}

pub fn is_mp4_ext(ext: &str) -> bool {
    matches!(ext, "m4a" | "mp4" | "m4b" | "m4p")
}

/// 按扩展名读取原版 jaudiotagger 支持的扩展格式元数据；不支持返回 Err。
pub fn read_extended(path: &str, ext: &str) -> Result<ExtendedAudioInfo, String> {
    if is_mp4_ext(ext) {
        read_mp4(path)
    } else if ext == "wma" {
        read_wma(path)
    } else if matches!(ext, "ra" | "rm") {
        read_real_media(path)
    } else {
        Err("unsupported audio format".to_string())
    }
}

pub fn write_extended_metadata(
    path: &str,
    ext: &str,
    name: &str,
    singer: &str,
    album_name: &str,
) -> Result<(), String> {
    if ext == "wma" {
        return write_wma(path, AsfEdit::Metadata { name, singer, album_name });
    }
    if !is_mp4_ext(ext) {
        return Err("unsupported audio format".to_string());
    }
    let mut bytes = fs::read(path).map_err(|e| e.to_string())?;
    let moov = find_top_box(&bytes, b"moov").ok_or("invalid mp4: missing moov")?;
    let mut tree = parse_box_node(&bytes[moov.start..moov.start + moov.size], true)?;
    let ilst = ensure_mp4_ilst(&mut tree)?;
    upsert_mp4_text(ilst, b"\xa9nam", name)?;
    upsert_mp4_text(ilst, b"\xa9ART", singer)?;
    upsert_mp4_text(ilst, b"\xa9alb", album_name)?;
    write_mp4_tree(path, &mut bytes, moov, &mut tree)
}

pub fn write_extended_pic(
    path: &str,
    ext: &str,
    data: &[u8],
    mime: &str,
) -> Result<(), String> {
    if ext == "wma" {
        return write_wma(path, AsfEdit::Pic { data, mime });
    }
    if !is_mp4_ext(ext) {
        return Err("unsupported audio format".to_string());
    }
    let mut bytes = fs::read(path).map_err(|e| e.to_string())?;
    let moov = find_top_box(&bytes, b"moov").ok_or("invalid mp4: missing moov")?;
    let mut tree = parse_box_node(&bytes[moov.start..moov.start + moov.size], true)?;
    let ilst = ensure_mp4_ilst(&mut tree)?;
    if data.is_empty() {
        ilst.children.as_mut().unwrap().retain(|c| &c.name != b"covr");
    } else {
        let data_type: u32 = if mime.contains("png") || data.starts_with(&[0x89, b'P', b'N', b'G']) {
            14
        } else {
            13
        };
        upsert_mp4_item_data(ilst, b"covr", data_type, data)?;
    }
    write_mp4_tree(path, &mut bytes, moov, &mut tree)
}

pub fn write_extended_lyric(path: &str, ext: &str, lyric: &str) -> Result<(), String> {
    if ext == "wma" {
        return write_wma(path, AsfEdit::Lyric(lyric));
    }
    if !is_mp4_ext(ext) {
        return Err("unsupported audio format".to_string());
    }
    let mut bytes = fs::read(path).map_err(|e| e.to_string())?;
    let moov = find_top_box(&bytes, b"moov").ok_or("invalid mp4: missing moov")?;
    let mut tree = parse_box_node(&bytes[moov.start..moov.start + moov.size], true)?;
    let ilst = ensure_mp4_ilst(&mut tree)?;
    if lyric.is_empty() {
        ilst.children.as_mut().unwrap().retain(|c| &c.name != b"\xa9lyr");
    } else {
        upsert_mp4_item_data(ilst, b"\xa9lyr", 1, lyric.as_bytes())?;
    }
    write_mp4_tree(path, &mut bytes, moov, &mut tree)
}

// ---------------------------- MP4 atoms ----------------------------

#[derive(Debug, Clone)]
struct TopBox {
    start: usize,
    size: usize,
    header: usize,
}

fn be_u32(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn be_u64(b: &[u8], off: usize) -> u64 {
    u64::from_be_bytes([
        b[off], b[off + 1], b[off + 2], b[off + 3], b[off + 4], b[off + 5], b[off + 6], b[off + 7],
    ])
}

/// 解析 [start, start+len) 内顺序排列的 MP4 box；返回 (offset, total size, header size, name)。
fn parse_box_headers(data: &[u8], start: usize, end: usize) -> Vec<(usize, usize, usize, [u8; 4])> {
    let mut out = Vec::new();
    let mut pos = start;
    let end = end.min(data.len());
    while pos + 8 <= end {
        let size32 = be_u32(data, pos) as usize;
        let name: [u8; 4] = data[pos + 4..pos + 8].try_into().unwrap();
        let mut header = 8usize;
        let size = if size32 == 1 {
            if pos + 16 > end {
                break;
            }
            header = 16;
            let large = be_u64(data, pos + 8);
            if large > usize::MAX as u64 {
                break;
            }
            large as usize
        } else if size32 == 0 {
            end - pos
        } else {
            size32
        };
        if size < header || pos + size > end {
            break;
        }
        out.push((pos, size, header, name));
        pos += size;
    }
    out
}

fn find_top_box(data: &[u8], target: &[u8; 4]) -> Option<TopBox> {
    parse_box_headers(data, 0, data.len())
        .into_iter()
        .find(|(_, _, _, name)| name == target)
        .map(|(pos, size, header, _)| TopBox { start: pos, size, header })
}

fn decode_utf16_be(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_be_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    char::decode_utf16(units)
        .map(|c| c.unwrap_or('\u{fffd}'))
        .collect::<String>()
        .trim_matches('\0')
        .trim()
        .to_string()
}

fn decode_utf16_le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    char::decode_utf16(units)
        .map(|c| c.unwrap_or('\u{fffd}'))
        .collect::<String>()
        .trim_matches('\0')
        .trim()
        .to_string()
}

fn decode_mp4_data(payload: &[u8]) -> String {
    if payload.len() < 8 {
        return String::new();
    }
    let data_type = be_u32(payload, 0);
    let body = &payload[8..];
    match data_type {
        1 => String::from_utf8_lossy(body).trim_matches('\0').trim().to_string(),
        2 => decode_utf16_be(body),
        _ => String::from_utf8_lossy(body).trim_matches('\0').trim().to_string(),
    }
}

fn mp4_pic_mime(payload: &[u8]) -> String {
    if payload.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png".to_string()
    } else if payload.starts_with(&[0xff, 0xd8]) {
        "image/jpeg".to_string()
    } else if payload.len() >= 12 && &payload[..4] == b"RIFF" && &payload[8..12] == b"WEBP" {
        "image/webp".to_string()
    } else if payload.len() >= 8 && payload[0] == 0 && payload[1] == 0 && payload[2] == 0 {
        "image/png".to_string()
    } else {
        "image/jpeg".to_string()
    }
}

fn read_mp4_ilst(data: &[u8], start: usize, end: usize, info: &mut ExtendedAudioInfo) {
    for (pos, size, header, key) in parse_box_headers(data, start, end) {
        let content_start = pos + header;
        let content_end = pos + size;
        let payload = if &key == b"----" {
            // freeform atom: mean/name/data 子 atom。jaudiotagger LYRICS 可能写成
            // ----:com.apple.iTunes:LYRICS，这里只在 data 存在时读取。
            let mut found = None;
            for (dp, ds, dh, dn) in parse_box_headers(data, content_start, content_end) {
                if &dn == b"data" && dp + dh + 8 <= dp + ds {
                    found = Some(&data[dp + dh..dp + ds]);
                }
            }
            found
        } else {
            let mut found = None;
            for (dp, ds, dh, dn) in parse_box_headers(data, content_start, content_end) {
                if &dn == b"data" && dp + dh + 8 <= dp + ds {
                    found = Some(&data[dp + dh..dp + ds]);
                    break;
                }
            }
            // 某些写入器把 data 直接放在 item 里而不带标准 8 字节 type/locale；
            // 仅当子解析没有 data 时按整段兜底。
            if found.is_none() && content_end > content_start {
                found = Some(&data[content_start..content_end]);
            }
            found
        };
        let Some(payload) = payload else { continue };
        match &key {
            b"\xa9nam" => {
                if info.name.is_empty() {
                    info.name = decode_mp4_data(payload);
                }
            }
            b"\xa9ART" => {
                if info.singer.is_empty() {
                    info.singer = decode_mp4_data(payload);
                }
            }
            b"\xa9alb" => {
                if info.album_name.is_empty() {
                    info.album_name = decode_mp4_data(payload);
                }
            }
            b"\xa9lyr" => {
                if info.lyric.is_empty() {
                    info.lyric = decode_mp4_data(payload);
                }
            }
            b"covr" => {
                if info.pic.is_empty() && payload.len() > 8 {
                    let body = &payload[8..];
                    if !body.is_empty() {
                        info.pic_mime = mp4_pic_mime(body);
                        info.pic = body.to_vec();
                    }
                }
            }
            _ => {}
        }
    }
}

fn walk_mp4_metadata(data: &[u8], start: usize, end: usize, info: &mut ExtendedAudioInfo, duration: &mut Option<u64>) {
    for (pos, size, header, name) in parse_box_headers(data, start, end) {
        let cs = pos + header;
        let ce = pos + size;
        match &name {
            b"mvhd" => {
                if ce >= cs + 20 && *duration == None {
                    let version = data[cs];
                    if version == 1 && ce >= cs + 32 {
                        let timescale = be_u32(data, cs + 20) as u64;
                        let dur = be_u64(data, cs + 24);
                        if timescale > 0 {
                            *duration = Some(((dur as f64) / (timescale as f64)).round() as u64);
                        }
                    } else {
                        let timescale = be_u32(data, cs + 12) as u64;
                        let dur = be_u32(data, cs + 16) as u64;
                        if timescale > 0 {
                            *duration = Some(((dur as f64) / (timescale as f64)).round() as u64);
                        }
                    }
                }
            }
            b"ilst" => read_mp4_ilst(data, cs, ce, info),
            b"meta" => {
                if ce >= cs + 4 {
                    walk_mp4_metadata(data, cs + 4, ce, info, duration);
                }
            }
            b"moov" | b"udta" | b"trak" | b"mdia" | b"minf" | b"stbl" => {
                walk_mp4_metadata(data, cs, ce, info, duration);
            }
            _ => {}
        }
    }
}

fn read_mp4(path: &str) -> Result<ExtendedAudioInfo, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let moov = find_top_box(&bytes, b"moov").ok_or("invalid mp4: missing moov")?;
    let mut info = ExtendedAudioInfo::default();
    let mut duration = None;
    walk_mp4_metadata(&bytes, moov.start + moov.header, moov.start + moov.size, &mut info, &mut duration);
    info.duration = duration;
    if info.name.is_empty() && info.singer.is_empty() && info.album_name.is_empty() && info.duration.is_none() {
        return Err("invalid mp4 metadata".to_string());
    }
    Ok(info)
}

// ---------- MP4 写入：把 moov 解析成可重建的 box 树 ----------

#[derive(Debug, Clone)]
struct Mp4Node {
    name: [u8; 4],
    /// meta 等 full-box 在 children 前的固定前缀（version/flags）。
    prefix: Vec<u8>,
    children: Option<Vec<Mp4Node>>,
    raw: Vec<u8>,
}

fn is_container_name(name: &[u8; 4]) -> bool {
    matches!(
        name,
        b"moov" | b"udta" | b"trak" | b"mdia" | b"minf" | b"stbl" | b"dinf" | b"edts"
    )
}

fn parse_box_node(data: &[u8], parse_children: bool) -> Result<Mp4Node, String> {
    if data.len() < 8 {
        return Err("invalid mp4 box".to_string());
    }
    let size32 = be_u32(data, 0) as usize;
    let name: [u8; 4] = data[4..8].try_into().unwrap();
    let (header, size) = if size32 == 1 {
        if data.len() < 16 {
            return Err("invalid mp4 box".to_string());
        }
        (16usize, be_u64(data, 8) as usize)
    } else if size32 == 0 {
        (8usize, data.len())
    } else {
        (8usize, size32)
    };
    if size < header || size > data.len() {
        return Err("invalid mp4 box size".to_string());
    }
    let payload = &data[header..size];
    if parse_children && is_container_name(&name) {
        let children = parse_box_nodes(payload).ok_or("invalid mp4 child boxes")?;
        return Ok(Mp4Node { name, prefix: Vec::new(), children: Some(children), raw: Vec::new() });
    }
    if parse_children && &name == b"meta" {
        if payload.len() < 4 {
            return Err("invalid meta box".to_string());
        }
        let children = parse_box_nodes(&payload[4..]).ok_or("invalid meta child boxes")?;
        return Ok(Mp4Node { name, prefix: payload[..4].to_vec(), children: Some(children), raw: Vec::new() });
    }
    if parse_children && &name == b"ilst" {
        let items = parse_box_nodes(payload).ok_or("invalid ilst boxes")?;
        return Ok(Mp4Node { name, prefix: Vec::new(), children: Some(items), raw: Vec::new() });
    }
    Ok(Mp4Node { name, prefix: Vec::new(), children: None, raw: payload.to_vec() })
}

fn parse_box_nodes(data: &[u8]) -> Option<Vec<Mp4Node>> {
    let mut out = Vec::new();
   let mut pos = 0usize;
    while pos + 8 <= data.len() {
        let size32 = be_u32(data, pos) as usize;
        let (header, size) = if size32 == 1 {
            if pos + 16 > data.len() { return None; }
            (16usize, be_u64(data, pos + 8) as usize)
        } else if size32 == 0 {
            (8usize, data.len() - pos)
        } else {
            (8usize, size32)
        };
        if size < header || pos + size > data.len() { return None; }
        let name: [u8; 4] = data[pos + 4..pos + 8].try_into().ok()?;
        let payload = &data[pos + header..pos + size];
        // ilst 里的每个 item 是任意 4cc（也可能 `----`），其 payload 是 data 子 atom；
        // 这里统一递归解析为 children，遇到未知结构失败则退回 raw。
        if let Some(children) = parse_ilst_item_or_none(&name, payload) {
            out.push(Mp4Node { name, prefix: Vec::new(), children: Some(children), raw: Vec::new() });
        } else {
            out.push(parse_box_node(&data[pos..pos + size], true).unwrap_or(Mp4Node {
                name,
                prefix: Vec::new(),
                children: None,
                raw: payload.to_vec(),
            }));
        }
        pos += size;
    }
    if pos != data.len() { return None; }
    Some(out)
}

fn parse_ilst_item_or_none(name: &[u8; 4], payload: &[u8]) -> Option<Vec<Mp4Node>> {
    // 仅对已知的 ilst item 名返回 Some；对普通容器由 parse_box_node 处理。
    let known = matches!(
        name,
        b"\xa9nam" | b"\xa9ART" | b"\xa9alb" | b"\xa9lyr" | b"covr" | b"\xa9day" | b"\xa9cmt"
            | b"\xa9gen" | b"\xa9wrt" | b"trkn" | b"disk" | b"aART" | b"cpil" | b"tmpo" | b"----"
    );
    if !known {
        return None;
    }
    let items = parse_box_nodes(payload)?;
    Some(items)
}

fn serialize_mp4_node(node: &Mp4Node) -> Vec<u8> {
    let body = match &node.children {
        Some(children) => {
            let mut v = node.prefix.clone();
            for c in children {
                v.extend_from_slice(&serialize_mp4_node(c));
            }
            v
        }
        None => node.raw.clone(),
    };
    let mut out = Vec::with_capacity(8 + body.len());
    out.extend_from_slice(&((8 + body.len()) as u32).to_be_bytes());
    out.extend_from_slice(&node.name);
    out.extend_from_slice(&body);
    out
}

fn get_or_create_child<'a>(node: &'a mut Mp4Node, name: &[u8; 4]) -> &'a mut Mp4Node {
    if node.children.is_none() {
        let raw = std::mem::take(&mut node.raw);
        if raw.is_empty() {
            node.children = Some(Vec::new());
        } else {
            // 非容器节点意外被要求追加子节点：保留原 payload，避免静默丢失。
            node.children = Some(vec![Mp4Node {
                name: *b"free",
                prefix: Vec::new(),
                children: None,
                raw,
            }]);
        }
    }
    let children = node.children.as_mut().unwrap();
    if let Some(idx) = children.iter().position(|c| &c.name == name) {
        return &mut children[idx];
    }
    children.push(Mp4Node {
        name: *name,
        prefix: if name == b"meta" { vec![0, 0, 0, 0] } else { Vec::new() },
        children: Some(Vec::new()),
        raw: Vec::new(),
    });
    children.last_mut().unwrap()
}

fn ensure_mp4_ilst(moov: &mut Mp4Node) -> Result<&mut Mp4Node, String> {
    let udta = get_or_create_child(moov, b"udta");
    let meta = get_or_create_child(udta, b"meta");
    let has_hdlr = meta.children.as_ref().map(|c| c.iter().any(|n| &n.name == b"hdlr")).unwrap_or(false);
    if !has_hdlr {
        // 标准 meta 需要 mdir handler；没有 hdlr 的 meta 有些播放器不识别 ilst。
        let mut hdlr_payload = Vec::new();
        hdlr_payload.extend_from_slice(&[0, 0, 0, 0]); // version/flags
        hdlr_payload.extend_from_slice(&[0, 0, 0, 0]); // pre_defined
        hdlr_payload.extend_from_slice(b"mdir");
        hdlr_payload.extend_from_slice(&[0u8; 12]); // reserved
        hdlr_payload.push(0); // empty name
        let hdlr = Mp4Node { name: *b"hdlr", prefix: Vec::new(), children: None, raw: hdlr_payload };
        let children = meta.children.as_mut().unwrap();
        children.insert(0, hdlr);
    }
    let ilst = get_or_create_child(meta, b"ilst");
    if ilst.children.is_none() {
        ilst.children = Some(Vec::new());
    }
    Ok(ilst)
}

fn upsert_mp4_item_data(
    ilst: &mut Mp4Node,
    key: &[u8; 4],
    data_type: u32,
    payload: &[u8],
) -> Result<(), String> {
    let children = ilst.children.as_mut().ok_or("invalid ilst")?;
    let item = if let Some(idx) = children.iter().position(|c| &c.name == key) {
        &mut children[idx]
    } else {
        children.push(Mp4Node {
            name: *key,
            prefix: Vec::new(),
            children: Some(Vec::new()),
            raw: Vec::new(),
        });
        children.last_mut().unwrap()
    };
    if item.children.is_none() {
        item.children = Some(Vec::new());
    }
    let item_children = item.children.as_mut().unwrap();
    let mut raw = Vec::with_capacity(8 + payload.len());
    raw.extend_from_slice(&data_type.to_be_bytes());
    raw.extend_from_slice(&0u32.to_be_bytes()); // locale
    raw.extend_from_slice(payload);
    if let Some(data) = item_children.iter_mut().find(|c| &c.name == b"data") {
        data.children = None;
        data.prefix.clear();
        data.raw = raw;
    } else {
        item_children.clear();
        item_children.push(Mp4Node { name: *b"data", prefix: Vec::new(), children: None, raw });
    }
    Ok(())
}

fn upsert_mp4_text(ilst: &mut Mp4Node, key: &[u8; 4], text: &str) -> Result<(), String> {
    if text.is_empty() {
        if let Some(children) = ilst.children.as_mut() {
            children.retain(|c| &c.name != key);
        }
        return Ok(());
    }
    upsert_mp4_item_data(ilst, key, 1, text.as_bytes())
}

fn adjust_chunk_offsets(node: &mut Mp4Node, old_moov_end: u64, delta: i64) {
    if node.children.is_none() {
        if &node.name == b"stco" && node.raw.len() >= 8 {
            let count = be_u32(&node.raw, 4) as usize;
            let mut pos = 8usize;
            for _ in 0..count {
                if pos + 4 > node.raw.len() { break; }
                let val = be_u32(&node.raw, pos) as u64;
                if val >= old_moov_end {
                    let new_val = (val as i64 + delta).max(0) as u64;
                    node.raw[pos..pos + 4].copy_from_slice(&(new_val.min(u32::MAX as u64) as u32).to_be_bytes());
                }
                pos += 4;
            }
        } else if &node.name == b"co64" && node.raw.len() >= 8 {
            let count = be_u32(&node.raw, 4) as usize;
            let mut pos = 8usize;
            for _ in 0..count {
                if pos + 8 > node.raw.len() { break; }
                let val = be_u64(&node.raw, pos);
                if val >= old_moov_end {
                    let new_val = (val as i64 + delta).max(0) as u64;
                    node.raw[pos..pos + 8].copy_from_slice(&new_val.to_be_bytes());
                }
                pos += 8;
            }
        }
        return;
    }
    if let Some(children) = node.children.as_mut() {
        for c in children {
            adjust_chunk_offsets(c, old_moov_end, delta);
        }
    }
}

fn write_mp4_tree(path: &str, bytes: &mut Vec<u8>, moov: TopBox, tree: &mut Mp4Node) -> Result<(), String> {
    let old_len = moov.size as i64;
    let new_len = serialize_mp4_node(tree).len() as i64;
    let delta = new_len - old_len;
    if delta != 0 {
        let old_moov_end = (moov.start + moov.size) as u64;
        adjust_chunk_offsets(tree, old_moov_end, delta);
    }
    let new_moov = serialize_mp4_node(tree);
    // 保证 moov box 头是 32-bit size（普通音频文件 <4GB）。
    if new_moov.len() > u32::MAX as usize {
        return Err("mp4 moov too large".to_string());
    }
    let mut out = Vec::with_capacity(bytes.len() - moov.size + new_moov.len());
    out.extend_from_slice(&bytes[..moov.start]);
    out.extend_from_slice(&new_moov);
    out.extend_from_slice(&bytes[moov.start + moov.size..]);
    *bytes = out;
    fs::write(path, bytes).map_err(|e| e.to_string())
}

// ---------------------------- RealMedia (.ra / .rm) ----------------------------

struct RealChunk<'a> {
    id: [u8; 4],
    payload: &'a [u8],
    next: usize,
}

fn next_real_chunk<'a>(bytes: &'a [u8], pos: usize) -> Option<RealChunk<'a>> {
    if pos + 8 > bytes.len() {
        return None;
    }
    let id: [u8; 4] = bytes[pos..pos + 4].try_into().ok()?;
    let size = be_u32(bytes, pos + 4) as usize;
    if size < 8 || pos + size > bytes.len() {
        return None;
    }
    Some(RealChunk {
        id,
        payload: &bytes[pos + 8..pos + size],
        next: pos + size,
    })
}

fn decode_real_ascii(bytes: &[u8]) -> String {
    // jaudiotagger 使用 US_ASCII 读取 CONT 文本；非 ASCII 字节按 Java 解码规则变为替换符。
    bytes
        .iter()
        .map(|b| if *b < 0x80 { *b as char } else { '\u{fffd}' })
        .collect()
}

/// 对应 jaudiotagger `RealFileReader`：从 `.RMF` 后的 `PROP` 读取时长、从 `CONT` 读取
/// title/artist/copyright/comment；`title` 为空时回退 author/copyright，无 album/封面/歌词。
fn read_real_media(path: &str) -> Result<ExtendedAudioInfo, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    // AudioFileReader.MINIMUM_SIZE_FOR_VALID_AUDIO_FILE = 100
    if bytes.len() <= 100 {
        return Err("invalid real media file".to_string());
    }
    let first = next_real_chunk(&bytes, 0).ok_or("invalid real media header")?;
    if &first.id != b".RMF" {
        return Err("invalid real media header".to_string());
    }
    let prop = next_real_chunk(&bytes, first.next).ok_or("missing PROP chunk")?;
    if prop.payload.len() < 30 {
        return Err("invalid PROP chunk".to_string());
    }
    let obj_version = u16::from_be_bytes([prop.payload[0], prop.payload[1]]);
    if obj_version != 0 {
        return Err("unsupported PROP version".to_string());
    }
    // offset 2: maxBitRate, avgBitRate, maxPacketSize, avgPacketSize, packetCount, duration(ms)
    let duration_ms = be_u32(prop.payload, 22) as u64;
    let mut info = ExtendedAudioInfo {
        duration: Some(duration_ms / 1000),
        ..Default::default()
    };

    let mut pos = prop.next;
    let mut found_cont = false;
    while let Some(chunk) = next_real_chunk(&bytes, pos) {
        if &chunk.id == b"CONT" {
            let data = chunk.payload;
            if data.len() < 8 {
                return Err("invalid CONT chunk".to_string());
            }
            let mut lengths = [0usize; 4];
            for (i, slot) in lengths.iter_mut().enumerate() {
                *slot = u16::from_be_bytes([data[i * 2], data[i * 2 + 1]]) as usize;
            }
            let mut p = 8usize;
            let mut values: Vec<String> = Vec::with_capacity(4);
            for len in lengths {
                if p + len > data.len() {
                    return Err("invalid CONT chunk".to_string());
                }
                values.push(decode_real_ascii(&data[p..p + len]));
                p += len;
            }
            if values[0].is_empty() {
                info.name = values[1].clone();
                info.singer = values[2].clone();
            } else {
                info.name = values[0].clone();
                info.singer = values[1].clone();
            }
            found_cont = true;
            break;
        }
        pos = chunk.next;
    }
    if !found_cont {
        return Err("missing CONT chunk".to_string());
    }
    Ok(info)
}

// ---------------------------- WMA / ASF ----------------------------

const ASF_HEADER_GUID: [u8; 16] = [0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C];
const ASF_FILE_PROPS_GUID: [u8; 16] = [0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65];
const ASF_CONTENT_DESC_GUID: [u8; 16] = [0x33, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C];
const ASF_EXT_CONTENT_DESC_GUID: [u8; 16] = [0x40, 0xA4, 0xD0, 0xD2, 0x07, 0xE3, 0xD2, 0x11, 0x97, 0xF0, 0x00, 0xA0, 0xC9, 0x5E, 0xA8, 0x50];
const ASF_HEADER_EXTENSION_GUID: [u8; 16] = [0xB5, 0x03, 0xBF, 0x5F, 0x2E, 0xA9, 0xCF, 0x11, 0x8E, 0xE3, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65];

fn le_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}
fn le_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}
fn le_u64(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes([
        b[off], b[off + 1], b[off + 2], b[off + 3], b[off + 4], b[off + 5], b[off + 6], b[off + 7],
    ])
}

fn parse_wm_picture(data: &[u8]) -> Option<(String, Vec<u8>)> {
    // BYTE picture type; DWORD data len; WCHAR mime\0; WCHAR description\0; BYTE data[]
    if data.len() < 5 {
        return None;
    }
    let data_len = le_u32(data, 1) as usize;
    let mut pos = 5usize;
    let mime_start = pos;
    while pos + 1 < data.len() {
        if data[pos] == 0 && data[pos + 1] == 0 {
            break;
        }
        pos += 2;
    }
    let mime = decode_utf16_le(&data[mime_start..pos]);
    if pos + 2 > data.len() {
        return None;
    }
    pos += 2;
    while pos + 1 < data.len() {
        if data[pos] == 0 && data[pos + 1] == 0 {
            break;
        }
        pos += 2;
    }
    if pos + 2 > data.len() {
        return None;
    }
    pos += 2;
    let end = (pos + data_len).min(data.len());
    if pos >= end {
        return None;
    }
    Some((mime, data[pos..end].to_vec()))
}

fn read_wma(path: &str) -> Result<ExtendedAudioInfo, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 30 || bytes[..16] != ASF_HEADER_GUID {
        return Err("invalid asf header".to_string());
    }
    let header_size = le_u64(&bytes, 16) as usize;
    let header_end = header_size.min(bytes.len());
    let mut info = ExtendedAudioInfo::default();
    let mut duration: Option<u64> = None;
    let mut pos = 30usize;
    while pos + 24 <= header_end {
        let guid: [u8; 16] = bytes[pos..pos + 16].try_into().unwrap();
        let size = le_u64(&bytes, pos + 16) as usize;
        if size < 24 || pos + size > bytes.len() {
            break;
        }
        let payload = &bytes[pos + 24..pos + size];
        if guid == ASF_FILE_PROPS_GUID && payload.len() >= 80 {
            let play_duration = le_u64(payload, 40);
            let preroll = le_u64(payload, 56);
            let secs = (play_duration as f64 / 10_000_000.0 - preroll as f64 / 1000.0).max(0.0);
            duration = Some(secs.round() as u64);
        } else if guid == ASF_CONTENT_DESC_GUID && payload.len() >= 10 {
            let lens = [
                le_u16(payload, 0) as usize,
                le_u16(payload, 2) as usize,
                le_u16(payload, 4) as usize,
                le_u16(payload, 6) as usize,
                le_u16(payload, 8) as usize,
            ];
            let mut p = 10usize;
            let mut vals: Vec<String> = Vec::new();
            for len in lens {
                let end = (p + len).min(payload.len());
                vals.push(decode_utf16_le(&payload[p..end]));
                p = end;
            }
            if vals.len() >= 2 {
                if info.name.is_empty() {
                    info.name = vals[0].clone();
                }
                if info.singer.is_empty() {
                    info.singer = vals[1].clone();
                }
            }
        } else if guid == ASF_EXT_CONTENT_DESC_GUID && payload.len() >= 2 {
            let count = le_u16(payload, 0) as usize;
            let mut p = 2usize;
            for _ in 0..count {
                if p + 2 > payload.len() {
                    break;
                }
                let name_len = le_u16(payload, p) as usize;
                p += 2;
                if p + name_len > payload.len() {
                    break;
                }
                let name = decode_utf16_le(&payload[p..p + name_len]);
                p += name_len;
                if p + 4 > payload.len() {
                    break;
                }
                let value_type = le_u16(payload, p);
                let value_len = le_u16(payload, p + 2) as usize;
                p += 4;
                if p + value_len > payload.len() {
                    break;
                }
                let value = &payload[p..p + value_len];
                p += value_len;
                match name.as_str() {
                    "WM/AlbumTitle" if value_type == 0 => {
                        if info.album_name.is_empty() {
                            info.album_name = decode_utf16_le(value);
                        }
                    }
                    "WM/Artist" if value_type == 0 => {
                        if info.singer.is_empty() {
                            info.singer = decode_utf16_le(value);
                        }
                    }
                    "WM/Lyrics" if value_type == 0 => {
                        if info.lyric.is_empty() {
                            info.lyric = decode_utf16_le(value);
                        }
                    }
                    "WM/Picture" if value_type == 1 => {
                        if info.pic.is_empty() {
                            if let Some((mime, data)) = parse_wm_picture(value) {
                                info.pic_mime = if mime.is_empty() { "image/jpeg".to_string() } else { mime };
                                info.pic = data;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        pos += size;
    }
    info.duration = duration;
    if info.name.is_empty() && info.singer.is_empty() && info.album_name.is_empty() && info.duration.is_none() {
        return Err("invalid asf metadata".to_string());
    }
    Ok(info)
}

#[derive(Debug, Clone)]
struct AsfObject {
    guid: [u8; 16],
    payload: Vec<u8>,
}

#[derive(Debug, Clone)]
struct AsfDescriptor {
    name: String,
    value_type: u16,
    raw_value: Vec<u8>,
}

enum AsfEdit<'a> {
    Metadata { name: &'a str, singer: &'a str, album_name: &'a str },
    Pic { data: &'a [u8], mime: &'a str },
    Lyric(&'a str),
}

enum AsfDescUpdate {
    Remove(String),
    Set { name: String, value_type: u16, raw_value: Vec<u8> },
}

fn encode_utf16le(value: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len() * 2);
    for unit in value.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn utf16le_terminated(value: &str) -> Vec<u8> {
    let mut out = encode_utf16le(value);
    out.extend_from_slice(&[0, 0]);
    out
}

fn parse_asf_objects(data: &[u8]) -> Result<Vec<AsfObject>, String> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        if pos + 24 > data.len() {
            return Err("invalid asf header object".to_string());
        }
        let guid: [u8; 16] = data[pos..pos + 16].try_into().unwrap();
        let size = le_u64(data, pos + 16) as usize;
        if size < 24 || pos + size > data.len() {
            return Err("invalid asf header object size".to_string());
        }
        out.push(AsfObject {
            guid,
            payload: data[pos + 24..pos + size].to_vec(),
        });
        pos += size;
    }
    Ok(out)
}

fn serialize_asf_objects(objects: &[AsfObject]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    for obj in objects {
        let size = 24usize
            .checked_add(obj.payload.len())
            .ok_or("asf object too large")?;
        out.extend_from_slice(&obj.guid);
        out.extend_from_slice(&(size as u64).to_le_bytes());
        out.extend_from_slice(&obj.payload);
    }
    Ok(out)
}

fn parse_asf_header_objects(bytes: &[u8], header_end: usize) -> Result<Vec<AsfObject>, String> {
    if bytes.len() < 30 || header_end > bytes.len() || header_end < 30 {
        return Err("invalid asf header".to_string());
    }
    let count = le_u32(bytes, 24) as usize;
    let mut pos = 30usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if pos + 24 > header_end {
            return Err("invalid asf header object".to_string());
        }
        let guid: [u8; 16] = bytes[pos..pos + 16].try_into().unwrap();
        let size = le_u64(bytes, pos + 16) as usize;
        if size < 24 || pos + size > header_end {
            return Err("invalid asf header object size".to_string());
        }
        out.push(AsfObject {
            guid,
            payload: bytes[pos + 24..pos + size].to_vec(),
        });
        pos += size;
    }
    if pos != header_end {
        return Err("invalid asf header size".to_string());
    }
    Ok(out)
}

fn parse_asf_content_description(payload: &[u8]) -> Result<[String; 5], String> {
    if payload.len() < 10 {
        return Err("invalid asf content description".to_string());
    }
    let mut lengths = [0usize; 5];
    for (i, slot) in lengths.iter_mut().enumerate() {
        *slot = le_u16(payload, i * 2) as usize;
    }
    let mut p = 10usize;
    let mut values = std::array::from_fn(|_| String::new());
    for (i, len) in lengths.into_iter().enumerate() {
        let end = p.checked_add(len).ok_or("invalid asf content description")?;
        if end > payload.len() {
            return Err("invalid asf content description".to_string());
        }
        values[i] = decode_utf16_le(&payload[p..end]);
        p = end;
    }
    Ok(values)
}

fn serialize_asf_content_description(values: &[String; 5]) -> Result<Vec<u8>, String> {
    let encoded: Vec<Vec<u8>> = values.iter().map(|v| utf16le_terminated(v)).collect();
    let mut out = Vec::new();
    for part in &encoded {
        if part.len() > u16::MAX as usize {
            return Err("asf content description too large".to_string());
        }
        out.extend_from_slice(&(part.len() as u16).to_le_bytes());
    }
    for part in encoded {
        out.extend_from_slice(&part);
    }
    Ok(out)
}

fn parse_asf_ext_descriptors(payload: &[u8]) -> Result<Vec<AsfDescriptor>, String> {
    if payload.len() < 2 {
        return Err("invalid asf extended content description".to_string());
    }
    let count = le_u16(payload, 0) as usize;
    let mut p = 2usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if p + 2 > payload.len() {
            return Err("invalid asf descriptor".to_string());
        }
        let name_len = le_u16(payload, p) as usize;
        p += 2;
        if p + name_len + 4 > payload.len() {
            return Err("invalid asf descriptor".to_string());
        }
        let name = decode_utf16_le(&payload[p..p + name_len]);
        p += name_len;
        let value_type = le_u16(payload, p);
        let value_len = le_u16(payload, p + 2) as usize;
        p += 4;
        if p + value_len > payload.len() {
            return Err("invalid asf descriptor".to_string());
        }
        out.push(AsfDescriptor {
            name,
            value_type,
            raw_value: payload[p..p + value_len].to_vec(),
        });
        p += value_len;
    }
    Ok(out)
}

fn serialize_asf_ext_descriptors(descs: &[AsfDescriptor]) -> Result<Vec<u8>, String> {
    if descs.len() > u16::MAX as usize {
        return Err("too many asf descriptors".to_string());
    }
    let mut out = Vec::new();
    out.extend_from_slice(&(descs.len() as u16).to_le_bytes());
    for desc in descs {
        let name = utf16le_terminated(&desc.name);
        if name.len() > u16::MAX as usize || desc.raw_value.len() > u16::MAX as usize {
            return Err("asf descriptor too large".to_string());
        }
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&name);
        out.extend_from_slice(&desc.value_type.to_le_bytes());
        out.extend_from_slice(&(desc.raw_value.len() as u16).to_le_bytes());
        out.extend_from_slice(&desc.raw_value);
    }
    Ok(out)
}

fn apply_asf_desc_update(descs: &mut Vec<AsfDescriptor>, update: AsfDescUpdate) {
    match update {
        AsfDescUpdate::Remove(name) => descs.retain(|d| d.name != name),
        AsfDescUpdate::Set { name, value_type, raw_value } => {
            let first = descs.iter().position(|d| d.name == name);
            descs.retain(|d| d.name != name);
            let desc = AsfDescriptor { name, value_type, raw_value };
            match first {
                Some(idx) => descs.insert(idx.min(descs.len()), desc),
                None => descs.push(desc),
            }
        }
    }
}

fn edit_asf_content_description(
    objects: &mut Vec<AsfObject>,
    values: [String; 5],
) -> Result<(), String> {
    let new_payload = serialize_asf_content_description(&values)?;
    if let Some(idx) = objects.iter().position(|o| o.guid == ASF_CONTENT_DESC_GUID) {
        objects[idx].payload = new_payload;
        return Ok(());
    }
    if let Some(ext_idx) = objects.iter().position(|o| o.guid == ASF_HEADER_EXTENSION_GUID) {
        let mut nested = {
            let payload = &objects[ext_idx].payload;
            if payload.len() < 22 {
                return Err("invalid asf header extension".to_string());
            }
            let data_size = le_u32(payload, 18) as usize;
            if 22 + data_size > payload.len() {
                return Err("invalid asf header extension".to_string());
            }
            parse_asf_objects(&payload[22..22 + data_size])?
        };
        if let Some(idx) = nested.iter().position(|o| o.guid == ASF_CONTENT_DESC_GUID) {
            nested[idx].payload = new_payload;
            let nested_bytes = serialize_asf_objects(&nested)?;
            let payload = &objects[ext_idx].payload;
            let mut new_payload = Vec::with_capacity(22 + nested_bytes.len());
            new_payload.extend_from_slice(&payload[0..18]);
            new_payload.extend_from_slice(&(nested_bytes.len() as u32).to_le_bytes());
            new_payload.extend_from_slice(&nested_bytes);
            objects[ext_idx].payload = new_payload;
            return Ok(());
        }
    }
    objects.push(AsfObject { guid: ASF_CONTENT_DESC_GUID, payload: new_payload });
    Ok(())
}

fn edit_asf_ext_descriptors(
    objects: &mut Vec<AsfObject>,
    updates: Vec<AsfDescUpdate>,
) -> Result<(), String> {
    let apply = |payload: &[u8]| -> Result<Vec<u8>, String> {
        let mut descs = parse_asf_ext_descriptors(payload)?;
        for update in updates {
            apply_asf_desc_update(&mut descs, update);
        }
        serialize_asf_ext_descriptors(&descs)
    };
    if let Some(idx) = objects.iter().position(|o| o.guid == ASF_EXT_CONTENT_DESC_GUID) {
        objects[idx].payload = apply(&objects[idx].payload)?;
        return Ok(());
    }
    if let Some(ext_idx) = objects.iter().position(|o| o.guid == ASF_HEADER_EXTENSION_GUID) {
        let payload = objects[ext_idx].payload.clone();
        if payload.len() < 22 {
            return Err("invalid asf header extension".to_string());
        }
        let data_size = le_u32(&payload, 18) as usize;
        if 22 + data_size > payload.len() {
            return Err("invalid asf header extension".to_string());
        }
        let mut nested = parse_asf_objects(&payload[22..22 + data_size])?;
        if let Some(idx) = nested.iter().position(|o| o.guid == ASF_EXT_CONTENT_DESC_GUID) {
            nested[idx].payload = apply(&nested[idx].payload)?;
            let nested_bytes = serialize_asf_objects(&nested)?;
            let mut new_payload = Vec::with_capacity(22 + nested_bytes.len());
            new_payload.extend_from_slice(&payload[0..18]);
            new_payload.extend_from_slice(&(nested_bytes.len() as u32).to_le_bytes());
            new_payload.extend_from_slice(&nested_bytes);
            objects[ext_idx].payload = new_payload;
            return Ok(());
        }
    }
    let payload = apply(&0u16.to_le_bytes())?;
    objects.push(AsfObject { guid: ASF_EXT_CONTENT_DESC_GUID, payload });
    Ok(())
}

fn write_wma(path: &str, edit: AsfEdit<'_>) -> Result<(), String> {
    let mut bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 30 || bytes[..16] != ASF_HEADER_GUID {
        return Err("invalid asf header".to_string());
    }
    let header_size = le_u64(&bytes, 16) as usize;
    if header_size > bytes.len() {
        return Err("invalid asf header size".to_string());
    }
    let mut objects = parse_asf_header_objects(&bytes, header_size)?;
    match edit {
        AsfEdit::Metadata { name, singer, album_name } => {
            let mut values = if let Some(obj) = objects.iter().find(|o| o.guid == ASF_CONTENT_DESC_GUID) {
                parse_asf_content_description(&obj.payload)?
            } else {
                // 若仅有嵌套在 Header Extension 中的内容描述，沿用其版权/描述/评级字段。
                let mut nested_values = None;
                if let Some(ext) = objects.iter().find(|o| o.guid == ASF_HEADER_EXTENSION_GUID) {
                    if ext.payload.len() >= 22 {
                        let data_size = le_u32(&ext.payload, 18) as usize;
                        if 22 + data_size <= ext.payload.len() {
                            if let Ok(nested) = parse_asf_objects(&ext.payload[22..22 + data_size]) {
                                if let Some(obj) = nested.iter().find(|o| o.guid == ASF_CONTENT_DESC_GUID) {
                                    nested_values = Some(parse_asf_content_description(&obj.payload)?);
                                }
                            }
                        }
                    }
                }
                nested_values.unwrap_or_else(|| std::array::from_fn(|_| String::new()))
            };
            values[0] = name.to_string();
            values[1] = singer.to_string();
            edit_asf_content_description(&mut objects, values)?;
            edit_asf_ext_descriptors(
                &mut objects,
                vec![AsfDescUpdate::Set {
                    name: "WM/AlbumTitle".to_string(),
                    value_type: 0,
                    raw_value: utf16le_terminated(album_name),
                }],
            )?;
        }
        AsfEdit::Lyric(lyric) => {
            let update = if lyric.is_empty() {
                AsfDescUpdate::Remove("WM/Lyrics".to_string())
            } else {
                AsfDescUpdate::Set {
                    name: "WM/Lyrics".to_string(),
                    value_type: 0,
                    raw_value: utf16le_terminated(lyric),
                }
            };
            edit_asf_ext_descriptors(&mut objects, vec![update])?;
        }
        AsfEdit::Pic { data, mime } => {
            let update = if data.is_empty() {
                AsfDescUpdate::Remove("WM/Picture".to_string())
            } else {
                let mut raw = Vec::new();
                raw.push(3u8); // PictureTypes.DEFAULT_ID = 3 (Cover Front)
                raw.extend_from_slice(&(data.len() as u32).to_le_bytes());
                raw.extend_from_slice(&utf16le_terminated(mime));
                raw.extend_from_slice(&utf16le_terminated(""));
                raw.extend_from_slice(data);
                if raw.len() > u16::MAX as usize {
                    return Err("wma cover too large".to_string());
                }
                AsfDescUpdate::Set {
                    name: "WM/Picture".to_string(),
                    value_type: 1,
                    raw_value: raw,
                }
            };
            edit_asf_ext_descriptors(&mut objects, vec![update])?;
        }
    }
    let reserved = [bytes[28], bytes[29]];
    let object_bytes = serialize_asf_objects(&objects)?;
    let mut body = Vec::with_capacity(6 + object_bytes.len());
    body.extend_from_slice(&(objects.len() as u32).to_le_bytes());
    body.extend_from_slice(&reserved);
    body.extend_from_slice(&object_bytes);
    let new_header_size = 24usize
        .checked_add(body.len())
        .ok_or("asf header too large")?;
    let mut out = Vec::with_capacity(new_header_size + bytes.len() - header_size);
    out.extend_from_slice(&ASF_HEADER_GUID);
    out.extend_from_slice(&(new_header_size as u64).to_le_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(&bytes[header_size..]);
    bytes = out;
    fs::write(path, bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str, bytes: &[u8]) -> String {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("local_ext_{stamp}_{name}"));
        fs::write(&path, bytes).unwrap();
        path.to_string_lossy().to_string()
    }

    fn mp4_box(name: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
        out.extend_from_slice(name);
        out.extend_from_slice(payload);
        out
    }

    fn minimal_mp4(chunk_offset: u32) -> Vec<u8> {
        let mut mvhd = vec![0u8; 100];
        mvhd[0..4].copy_from_slice(&[0; 4]); // version/flags
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes()); // timescale
        mvhd[16..20].copy_from_slice(&125_000u32.to_be_bytes()); // duration = 125s
        let mut stco = vec![0u8; 4];
        stco.extend_from_slice(&1u32.to_be_bytes());
        stco.extend_from_slice(&chunk_offset.to_be_bytes());
        let stbl = mp4_box(b"stbl", &mp4_box(b"stco", &stco));
        let minf = mp4_box(b"minf", &stbl);
        let mdia = mp4_box(b"mdia", &minf);
        let trak = mp4_box(b"trak", &mdia);
        let mut moov_payload = mp4_box(b"mvhd", &mvhd);
        moov_payload.extend_from_slice(&trak);
        let ftyp = mp4_box(b"ftyp", b"isom\0\0\0\0isommp42");
        let moov = mp4_box(b"moov", &moov_payload);
        let mdat = mp4_box(b"mdat", b"AUDIO_DATA_1234");
        let mut out = Vec::new();
        out.extend_from_slice(&ftyp);
        out.extend_from_slice(&moov);
        out.extend_from_slice(&mdat);
        out
    }

    #[test]
    fn mp4_reads_duration_and_writes_text_pic_lyric_with_chunk_offsets() {
        // ftyp(8+16=24) + moov + mdat header 8
        let mut probe = minimal_mp4(0);
        // First pass with placeholder offset to learn moov size; then rebuild with real mdat payload offset.
        let moov = find_top_box(&probe, b"moov").unwrap();
        let real_offset = (moov.start + moov.size + 8) as u32;
        probe = minimal_mp4(real_offset);
        let path = temp_file("song.m4a", &probe);
        let info = read_mp4(&path).unwrap();
        assert_eq!(info.duration, Some(125));
        assert!(info.name.is_empty());
        assert!(info.singer.is_empty());

        write_extended_metadata(&path, "m4a", "晴天", "周杰伦", "叶惠美").unwrap();
        write_extended_pic(&path, "m4a", &[0xff, 0xd8, 0xff, 0xe0, 1, 2, 3], "image/jpeg").unwrap();
        write_extended_lyric(&path, "m4a", "[00:00.00]故事的小黄花").unwrap();
        let info = read_extended(&path, "m4a").unwrap();
        assert_eq!(info.name, "晴天");
        assert_eq!(info.singer, "周杰伦");
        assert_eq!(info.album_name, "叶惠美");
        assert_eq!(info.lyric, "[00:00.00]故事的小黄花");
        assert_eq!(info.pic, vec![0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]);
        assert_eq!(info.pic_mime, "image/jpeg");
        assert_eq!(info.duration, Some(125));

        // 校验 stco 已被修正到重写后的 mdat 负载起点。
        let after = fs::read(&path).unwrap();
        let moov_after = find_top_box(&after, b"moov").unwrap();
        let mut tree = parse_box_node(&after[moov_after.start..moov_after.start + moov_after.size], true).unwrap();
        fn find_stco(node: &Mp4Node) -> Option<Vec<u8>> {
            if &node.name == b"stco" { return Some(node.raw.clone()); }
            node.children.as_ref()?.iter().find_map(find_stco)
        }
        let stco = find_stco(&tree).unwrap();
        let chunk_offset = be_u32(&stco, 8) as usize;
        assert_eq!(&after[chunk_offset..chunk_offset + 10], b"AUDIO_DATA");
        let mdat = find_top_box(&after, b"mdat").unwrap();
        assert_eq!(chunk_offset, mdat.start + mdat.header);
        // 清理写入器不会破坏索引外其它树结构
        let _ = tree.children.as_mut();

        write_extended_lyric(&path, "m4a", "").unwrap();
        write_extended_pic(&path, "m4a", &[], "image/jpeg").unwrap();
        write_extended_metadata(&path, "m4a", "", "", "").unwrap();
        let info = read_extended(&path, "m4a").unwrap();
        assert!(info.name.is_empty());
        assert!(info.singer.is_empty());
        assert!(info.album_name.is_empty());
        assert!(info.lyric.is_empty());
        assert!(info.pic.is_empty());
        assert_eq!(info.duration, Some(125));
        let _ = fs::remove_file(path);
    }

    fn utf16le(s: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for u in s.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out
    }

    fn asf_object(guid: &[u8; 16], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(guid);
        out.extend_from_slice(&((24 + payload.len()) as u64).to_le_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn minimal_wma() -> Vec<u8> {
        let mut file_props = vec![0u8; 80];
        // play_duration = 127s in 100ns units, preroll=2000ms -> 125s
        file_props[40..48].copy_from_slice(&(127u64 * 10_000_000).to_le_bytes());
        file_props[56..64].copy_from_slice(&2000u64.to_le_bytes());
        let obj_file_props = asf_object(&ASF_FILE_PROPS_GUID, &file_props);

        let title = utf16le("WMA Song");
        let author = utf16le("WMA Artist");
        let mut content = Vec::new();
        for part in [&title, &author, &Vec::new(), &Vec::new(), &Vec::new()] {
            content.extend_from_slice(&(part.len() as u16).to_le_bytes());
        }
        for part in [&title, &author] {
            content.extend_from_slice(part);
        }
        let obj_content = asf_object(&ASF_CONTENT_DESC_GUID, &content);

        let mut ext = Vec::new();
        ext.extend_from_slice(&3u16.to_le_bytes());
        // WM/AlbumTitle
        let key = utf16le("WM/AlbumTitle");
        let val = utf16le("WMA Album");
        ext.extend_from_slice(&(key.len() as u16).to_le_bytes());
        ext.extend_from_slice(&key);
        ext.extend_from_slice(&0u16.to_le_bytes()); // type string
        ext.extend_from_slice(&(val.len() as u16).to_le_bytes());
        ext.extend_from_slice(&val);
        // WM/Lyrics
        let key = utf16le("WM/Lyrics");
        let val = utf16le("[00:00.00]wma lyric");
        ext.extend_from_slice(&(key.len() as u16).to_le_bytes());
        ext.extend_from_slice(&key);
        ext.extend_from_slice(&0u16.to_le_bytes());
        ext.extend_from_slice(&(val.len() as u16).to_le_bytes());
        ext.extend_from_slice(&val);
        // WM/Picture
        let key = utf16le("WM/Picture");
        let image = vec![0xff, 0xd8, 0xff, 0xe0, 9, 8, 7];
        let mime = utf16le("image/jpeg");
        let desc = utf16le("cover");
        let mut pic_val = Vec::new();
        pic_val.push(3);
        pic_val.extend_from_slice(&(image.len() as u32).to_le_bytes());
        pic_val.extend_from_slice(&mime);
        pic_val.extend_from_slice(&[0, 0]);
        pic_val.extend_from_slice(&desc);
        pic_val.extend_from_slice(&[0, 0]);
        pic_val.extend_from_slice(&image);
        ext.extend_from_slice(&(key.len() as u16).to_le_bytes());
        ext.extend_from_slice(&key);
        ext.extend_from_slice(&1u16.to_le_bytes()); // type binary
        ext.extend_from_slice(&(pic_val.len() as u16).to_le_bytes());
        ext.extend_from_slice(&pic_val);
        let obj_ext = asf_object(&ASF_EXT_CONTENT_DESC_GUID, &ext);

        let mut body = Vec::new();
        body.extend_from_slice(&3u32.to_le_bytes()); // header objects count
        body.extend_from_slice(&[1, 2]);
        body.extend_from_slice(&obj_file_props);
        body.extend_from_slice(&obj_content);
        body.extend_from_slice(&obj_ext);
        let mut out = Vec::new();
        out.extend_from_slice(&ASF_HEADER_GUID);
        out.extend_from_slice(&((24 + body.len()) as u64).to_le_bytes());
        out.extend_from_slice(&body);
        out
    }

    #[test]
    fn wma_reads_duration_content_and_extended_tags() {
        let path = temp_file("song.wma", &minimal_wma());
        let info = read_extended(&path, "wma").unwrap();
        assert_eq!(info.duration, Some(125));
        assert_eq!(info.name, "WMA Song");
        assert_eq!(info.singer, "WMA Artist");
        assert_eq!(info.album_name, "WMA Album");
        assert_eq!(info.lyric, "[00:00.00]wma lyric");
        assert_eq!(info.pic, vec![0xff, 0xd8, 0xff, 0xe0, 9, 8, 7]);
        assert_eq!(info.pic_mime, "image/jpeg");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn wma_writes_metadata_pic_lyric_and_removes_cover() {
        let path = temp_file("rw.wma", &minimal_wma());
        write_extended_metadata(&path, "wma", "晴天", "周杰伦", "叶惠美").unwrap();
        write_extended_pic(&path, "wma", &[0x89, b'P', b'N', b'G', 1, 2, 3, 4], "image/png").unwrap();
        write_extended_lyric(&path, "wma", "[00:00.00]故事的小黄花").unwrap();
        let info = read_extended(&path, "wma").unwrap();
        assert_eq!(info.duration, Some(125));
        assert_eq!(info.name, "晴天");
        assert_eq!(info.singer, "周杰伦");
        assert_eq!(info.album_name, "叶惠美");
        assert_eq!(info.lyric, "[00:00.00]故事的小黄花");
        assert_eq!(info.pic, vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4]);
        assert_eq!(info.pic_mime, "image/png");

        // 覆盖重写同名字段不会产生重复，清空封面/歌词按原版删除对应字段。
        write_extended_metadata(&path, "wma", "七里香", "周杰伦", "七里香").unwrap();
        write_extended_pic(&path, "wma", &[], "image/jpeg").unwrap();
        write_extended_lyric(&path, "wma", "").unwrap();
        let info = read_extended(&path, "wma").unwrap();
        assert_eq!(info.name, "七里香");
        assert_eq!(info.album_name, "七里香");
        assert_eq!(info.singer, "周杰伦");
        assert!(info.lyric.is_empty());
        assert!(info.pic.is_empty());
        let _ = fs::remove_file(path);
    }

    #[test]
    fn wma_writes_into_existing_nested_header_extension() {
        // 扩展内容描述嵌套在 Header Extension 中时也需原地更新（与 jaudiotagger 查找顺序一致）。
        let mut ext = Vec::new();
        ext.extend_from_slice(&[7u8; 16]); // reserved1
        ext.extend_from_slice(&[0u8, 0u8]); // reserved2
        let mut desc = Vec::new();
        desc.extend_from_slice(&1u16.to_le_bytes());
        let name = utf16le_terminated("WM/AlbumTitle");
        desc.extend_from_slice(&(name.len() as u16).to_le_bytes());
        desc.extend_from_slice(&name);
        desc.extend_from_slice(&0u16.to_le_bytes());
        let val = utf16le_terminated("旧专辑");
        desc.extend_from_slice(&(val.len() as u16).to_le_bytes());
        desc.extend_from_slice(&val);
        let nested = asf_object(&ASF_EXT_CONTENT_DESC_GUID, &desc);
        ext.extend_from_slice(&(nested.len() as u32).to_le_bytes());
        ext.extend_from_slice(&nested);
        let ext_obj = asf_object(&ASF_HEADER_EXTENSION_GUID, &ext);
        let mut body = Vec::new();
        body.extend_from_slice(&1u32.to_le_bytes());
        body.extend_from_slice(&[1, 2]);
        body.extend_from_slice(&ext_obj);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&ASF_HEADER_GUID);
        bytes.extend_from_slice(&((24 + body.len()) as u64).to_le_bytes());
        bytes.extend_from_slice(&body);
        let path = temp_file("nested.wma", &bytes);
        write_extended_metadata(&path, "wma", "新歌名", "新歌手", "新专辑").unwrap();
        let info = read_extended(&path, "wma").unwrap();
        assert_eq!(info.name, "新歌名");
        assert_eq!(info.singer, "新歌手");
        // 嵌套扩展内容描述的专辑字段由 write 更新到原位置，顶层内容描述补齐 title/author。
        let raw = fs::read(&path).unwrap();
        assert_eq!(le_u32(&raw, 24), 2);
        let _ = fs::remove_file(path);
    }

    fn real_media_sample(title: &str, author: &str, copyright: &str, comment: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let rmf_payload = [0u8; 12];
        out.extend_from_slice(b".RMF");
        out.extend_from_slice(&((8 + rmf_payload.len()) as u32).to_be_bytes());
        out.extend_from_slice(&rmf_payload);
        let mut prop = Vec::new();
        prop.extend_from_slice(&0u16.to_be_bytes()); // version 0
        prop.extend_from_slice(&128_000u32.to_be_bytes()); // max bitrate
        prop.extend_from_slice(&128_000u32.to_be_bytes()); // avg bitrate
        prop.extend_from_slice(&100u32.to_be_bytes());
        prop.extend_from_slice(&100u32.to_be_bytes());
        prop.extend_from_slice(&10u32.to_be_bytes());
        prop.extend_from_slice(&125_000u32.to_be_bytes()); // duration ms
        prop.extend_from_slice(&0u32.to_be_bytes());
        prop.extend_from_slice(&0u32.to_be_bytes());
        prop.extend_from_slice(&0u32.to_be_bytes());
        prop.extend_from_slice(&1u16.to_be_bytes());
        prop.extend_from_slice(&0u16.to_be_bytes());
        out.extend_from_slice(b"PROP");
        out.extend_from_slice(&((8 + prop.len()) as u32).to_be_bytes());
        out.extend_from_slice(&prop);
        let mut cont = Vec::new();
        for value in [title, author, copyright, comment] {
            cont.extend_from_slice(&(value.len() as u16).to_be_bytes());
        }
        for value in [title, author, copyright, comment] {
            cont.extend_from_slice(value.as_bytes());
        }
        out.extend_from_slice(b"CONT");
        out.extend_from_slice(&((8 + cont.len()) as u32).to_be_bytes());
        out.extend_from_slice(&cont);
        // 填充剩余 chunk，确保超过 jaudiotagger 的最小有效文件长度 100 字节。
        let filler = [0x42u8; 64];
        out.extend_from_slice(b"DATA");
        out.extend_from_slice(&((8 + filler.len()) as u32).to_be_bytes());
        out.extend_from_slice(&filler);
        out
    }

    #[test]
    fn ra_rm_read_duration_and_cont_text() {
        let path = temp_file("song.ra", &real_media_sample("Real Song", "Real Artist", "Copy", "Note"));
        let info = read_extended(&path, "ra").unwrap();
        assert_eq!(info.duration, Some(125));
        assert_eq!(info.name, "Real Song");
        assert_eq!(info.singer, "Real Artist");
        assert!(info.album_name.is_empty());
        assert!(info.pic.is_empty());
        let _ = fs::remove_file(path);

        // title 为空时沿用 author/copyright；文件名扩展名 rm 同样走 RealMedia reader。
        let path = temp_file("song.rm", &real_media_sample("", "Only Author", "Only Copy", ""));
        let info = read_extended(&path, "rm").unwrap();
        assert_eq!(info.duration, Some(125));
        assert_eq!(info.name, "Only Author");
        assert_eq!(info.singer, "Only Copy");
        let _ = fs::remove_file(path);

        // 过短文件无法通过 Reader 最小长度校验。
        let path = temp_file("tiny.ra", b".RMF");
        assert!(read_extended(&path, "ra").is_err());
        let _ = fs::remove_file(path);
    }
}
