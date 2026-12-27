//! 本地音频标签读写（对应原版 `react-native-local-media-metadata` 的
//! `readMetadata/readPic/readLyric/writeMetadata/writePic/writeLyric`）。
//!
//! 纯 Rust 实现 mp3(ID3v2)、flac(Vorbis Comment + PICTURE)、ogg/opus(Vorbis/Opus
//! Comment)、wav(RIFF LIST INFO + 内嵌 ID3)、mp4/m4a(ilst)、aiff(ID3 chunk) 与
//! wma(ASF 文本/封面/歌词/读) 的标签读写，以及 ra/rm(RealMedia 只读)；标签直接落在
//! 原音频文件内，不旁路存储。

use std::fs;
use std::path::Path;

use base64::Engine;

use crate::core::local_media::extname;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioTags {
    pub name: String,
    pub singer: String,
    pub album_name: String,
    pub lyric: String,
    pub pic: Vec<u8>,
    pub pic_mime: String,
}

#[derive(Debug, Clone)]
struct Id3Frame {
    id: String,
    flags: [u8; 2],
    payload: Vec<u8>,
}

fn synchsafe_u32(bytes: &[u8]) -> u32 {
    if bytes.len() < 4 {
        return 0;
    }
    ((bytes[0] as u32 & 0x7f) << 21)
        | ((bytes[1] as u32 & 0x7f) << 14)
        | ((bytes[2] as u32 & 0x7f) << 7)
        | (bytes[3] as u32 & 0x7f)
}

fn make_synchsafe(mut n: u32) -> [u8; 4] {
    let mut out = [0u8; 4];
    for i in (0..4).rev() {
        out[i] = (n & 0x7f) as u8;
        n >>= 7;
    }
    out
}

fn decode_text_payload(payload: &[u8]) -> String {
    if payload.is_empty() {
        return String::new();
    }
    let enc = payload[0];
    let body = &payload[1..];
    decode_encoded_text(enc, body)
}

fn decode_encoded_text(enc: u8, body: &[u8]) -> String {
    match enc {
        1 | 2 => {
            let (be, rest) = if enc == 1 && body.len() >= 2 && body[0] == 0xff && body[1] == 0xfe {
                (false, &body[2..])
            } else if enc == 1 && body.len() >= 2 && body[0] == 0xfe && body[1] == 0xff {
                (true, &body[2..])
            } else {
                (enc == 2, body)
            };
            let mut units = Vec::new();
            let mut i = 0;
            while i + 1 < rest.len() {
                let unit = if be {
                    u16::from_be_bytes([rest[i], rest[i + 1]])
                } else {
                    u16::from_le_bytes([rest[i], rest[i + 1]])
                };
                if unit == 0 {
                    break;
                }
                units.push(unit);
                i += 2;
            }
            char::decode_utf16(units)
                .map(|c| c.unwrap_or('\u{fffd}'))
                .collect()
        }
        3 => String::from_utf8_lossy(body)
            .trim_end_matches('\0')
            .to_string(),
        _ => body
            .iter()
            .take_while(|b| **b != 0)
            .map(|b| *b as char)
            .collect(),
    }
}

fn text_frame(id: &str, text: &str) -> Id3Frame {
    // 统一使用带 BOM 的 UTF-16LE（ID3v2.3/v2.4 均合法），避免中文乱码。
    let mut payload = vec![1u8, 0xff, 0xfe];
    for unit in text.encode_utf16() {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    Id3Frame {
        id: id.to_string(),
        flags: [0, 0],
        payload,
    }
}

fn strip_prefix_at_zero(payload: &[u8], start: usize, enc: u8) -> (usize, usize) {
    let mut pos = start;
    if enc == 1 || enc == 2 {
        while pos + 1 < payload.len() {
            if payload[pos] == 0 && payload[pos + 1] == 0 {
                return (pos, pos + 2);
            }
            pos += 2;
        }
        (payload.len(), payload.len())
    } else {
        while pos < payload.len() {
            if payload[pos] == 0 {
                return (pos, pos + 1);
            }
            pos += 1;
        }
        (payload.len(), payload.len())
    }
}

fn parse_uslt(payload: &[u8]) -> String {
    if payload.len() < 4 {
        return String::new();
    }
    let enc = payload[0];
    let (_, text_start) = strip_prefix_at_zero(payload, 4, enc);
    if text_start >= payload.len() {
        return String::new();
    }
    let body = &payload[text_start..];
    let mut text = decode_encoded_text(enc, body);
    // 清理可能残留的描述分隔 NUL
    while text.starts_with('\0') {
        text.remove(0);
    }
    text.trim_matches('\0').to_string()
}

fn uslt_frame(lyric: &str) -> Id3Frame {
    let mut payload = vec![1u8, b'e', b'n', b'g', 0, 0, 0xff, 0xfe];
    for unit in lyric.encode_utf16() {
        payload.extend_from_slice(&unit.to_le_bytes());
    }
    Id3Frame {
        id: "USLT".to_string(),
        flags: [0, 0],
        payload,
    }
}

fn parse_apic(payload: &[u8]) -> Option<(String, Vec<u8>)> {
    if payload.len() < 4 {
        return None;
    }
    let enc = payload[0];
    let mut pos = 1usize;
    let mime_start = pos;
    while pos < payload.len() && payload[pos] != 0 {
        pos += 1;
    }
    let mime = String::from_utf8_lossy(&payload[mime_start..pos]).to_string();
    if pos >= payload.len() {
        return None;
    }
    pos += 1; // mime NUL
    if pos >= payload.len() {
        return None;
    }
    pos += 1; // picture type
    let (_, data_start) = strip_prefix_at_zero(payload, pos, enc);
    if data_start >= payload.len() {
        return None;
    }
    Some((mime, payload[data_start..].to_vec()))
}

fn apic_frame(pic: &[u8], mime: &str) -> Id3Frame {
    let mut payload = vec![0u8];
    payload.extend_from_slice(mime.as_bytes());
    payload.push(0);
    payload.push(3); // front cover
    payload.push(0); // empty description
    payload.extend_from_slice(pic);
    Id3Frame {
        id: "APIC".to_string(),
        flags: [0, 0],
        payload,
    }
}

fn parse_id3_frames(tag: &[u8]) -> Option<(u8, Vec<Id3Frame>, usize)> {
    if tag.len() < 10 || &tag[..3] != b"ID3" {
        return None;
    }
    let version = tag[3];
    let flags = tag[5];
    let tag_size = synchsafe_u32(&tag[6..10]) as usize;
    let consumed = 10 + tag_size + if flags & 0x10 != 0 && version == 4 { 10 } else { 0 };
    let mut pos = 10usize;
    if flags & 0x40 != 0 && version >= 3 {
        if version == 3 && pos + 4 <= tag.len() {
            let ext = u32::from_be_bytes([tag[pos], tag[pos + 1], tag[pos + 2], tag[pos + 3]]) as usize;
            pos += 4 + ext;
        } else if version == 4 && pos + 4 <= tag.len() {
            let ext = synchsafe_u32(&tag[pos..pos + 4]) as usize;
            pos += ext.max(4);
        }
    }
    let end = (10 + tag_size).min(tag.len());
    let mut frames = Vec::new();
    while pos < end {
        if version == 2 {
            if pos + 6 > end {
                break;
            }
            let raw_id = String::from_utf8_lossy(&tag[pos..pos + 3]).to_string();
            if raw_id.starts_with('\0') {
                break;
            }
            let size = ((tag[pos + 3] as usize) << 16)
                | ((tag[pos + 4] as usize) << 8)
                | tag[pos + 5] as usize;
            let start = pos + 6;
            let stop = (start + size).min(end);
            let payload = tag[start..stop].to_vec();
            if let Some(frame) = convert_v22_frame(&raw_id, payload) {
                frames.push(frame);
            }
            pos = stop;
        } else {
            if pos + 10 > end {
                break;
            }
            let id = String::from_utf8_lossy(&tag[pos..pos + 4]).to_string();
            if id.starts_with('\0') {
                break;
            }
            // 跳过全 0 padding 区。
            if id.bytes().all(|b| b == 0) {
                break;
            }
            let size = if version == 4 {
                synchsafe_u32(&tag[pos + 4..pos + 8]) as usize
            } else {
                u32::from_be_bytes([tag[pos + 4], tag[pos + 5], tag[pos + 6], tag[pos + 7]]) as usize
            };
            let start = pos + 10;
            let stop = (start + size).min(end);
            frames.push(Id3Frame {
                id,
                flags: [tag[pos + 8], tag[pos + 9]],
                payload: tag[start..stop].to_vec(),
            });
            pos = stop;
        }
    }
    Some((version, frames, consumed))
}

fn convert_v22_frame(id: &str, payload: Vec<u8>) -> Option<Id3Frame> {
    let mapped = match id {
        "TT2" => "TIT2",
        "TP1" => "TPE1",
        "TAL" => "TALB",
        "ULT" => "USLT",
        "TLE" => "TLEN",
        "PIC" => {
            // v2.2 PIC: encoding(1) + image format(3) + pic type(1) + desc + data
            if payload.len() < 6 {
                return None;
            }
            let enc = payload[0];
            let fmt = String::from_utf8_lossy(&payload[1..4]).to_ascii_lowercase();
            let mime = if fmt == "png" { "image/png".to_string() } else { "image/jpeg".to_string() };
            let (_, data_start) = strip_prefix_at_zero(&payload, 5, enc);
            let mut apic = vec![0u8];
            apic.extend_from_slice(mime.as_bytes());
            apic.push(0);
            apic.push(3);
            apic.push(0);
            apic.extend_from_slice(&payload[data_start.min(payload.len())..]);
            return Some(Id3Frame { id: "APIC".to_string(), flags: [0, 0], payload: apic });
        }
        _ => return None,
    };
    Some(Id3Frame { id: mapped.to_string(), flags: [0, 0], payload })
}

fn serialize_id3(version: u8, frames: &[Id3Frame]) -> Vec<u8> {
    let version = if version == 4 { 4 } else { 3 };
    let mut body = Vec::new();
    for frame in frames {
        if frame.id.as_bytes().len() != 4 {
            continue;
        }
        body.extend_from_slice(frame.id.as_bytes());
        if version == 4 {
            body.extend_from_slice(&make_synchsafe(frame.payload.len() as u32));
        } else {
            body.extend_from_slice(&(frame.payload.len() as u32).to_be_bytes());
        }
        body.extend_from_slice(&frame.flags);
        body.extend_from_slice(&frame.payload);
    }
    let mut out = Vec::with_capacity(10 + body.len());
    out.extend_from_slice(b"ID3");
    out.push(version);
    out.push(0);
    out.push(0);
    out.extend_from_slice(&make_synchsafe(body.len() as u32));
    out.extend_from_slice(&body);
    out
}

fn file_strip_id3(bytes: &[u8]) -> &[u8] {
    if bytes.len() >= 10 && &bytes[..3] == b"ID3" {
        let flags = bytes[5];
        let size = synchsafe_u32(&bytes[6..10]) as usize;
        let consumed = 10 + size + if flags & 0x10 != 0 && bytes[3] == 4 { 10 } else { 0 };
        if consumed <= bytes.len() {
            return &bytes[consumed..];
        }
    }
    bytes
}

fn read_id3_from_file(path: &str) -> Option<(u8, Vec<Id3Frame>)> {
    let mut file = fs::File::open(path).ok()?;
    use std::io::Read;
    let mut header = [0u8; 10];
    file.read_exact(&mut header).ok()?;
    if &header[..3] != b"ID3" {
        return None;
    }
    let size = synchsafe_u32(&header[6..10]) as usize;
    let total = 10 + size + if header[5] & 0x10 != 0 && header[3] == 4 { 10 } else { 0 };
    let mut buf = vec![0u8; total];
    buf[..10].copy_from_slice(&header);
    file.read_exact(&mut buf[10..]).ok()?;
    let (version, frames, _) = parse_id3_frames(&buf)?;
    Some((version, frames))
}

fn write_id3_file(path: &str, version: u8, frames: &[Id3Frame]) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let audio = file_strip_id3(&bytes);
    let mut out = serialize_id3(version, frames);
    out.extend_from_slice(audio);
    fs::write(path, out).map_err(|e| e.to_string())
}

fn id3_get<'a>(frames: &'a [Id3Frame], key: &str) -> Option<&'a Id3Frame> {
    frames.iter().find(|f| f.id == key)
}

fn replace_frame(frames: &mut Vec<Id3Frame>, id: &str, frame: Option<Id3Frame>) {
    frames.retain(|f| f.id != id);
    if let Some(frame) = frame {
        frames.push(frame);
    }
}

fn read_vorbis_comments(payload: &[u8]) -> Option<(String, Vec<String>)> {
    if payload.len() < 4 {
        return None;
    }
    let mut pos = 0usize;
    let vendor_len = u32::from_le_bytes(payload[pos..pos + 4].try_into().ok()?) as usize;
    pos += 4;
    if pos + vendor_len > payload.len() {
        return None;
    }
    let vendor = String::from_utf8_lossy(&payload[pos..pos + vendor_len]).to_string();
    pos += vendor_len;
    if pos + 4 > payload.len() {
        return None;
    }
    let count = u32::from_le_bytes(payload[pos..pos + 4].try_into().ok()?) as usize;
    pos += 4;
    let mut comments = Vec::new();
    for _ in 0..count {
        if pos + 4 > payload.len() {
            break;
        }
        let len = u32::from_le_bytes(payload[pos..pos + 4].try_into().ok()?) as usize;
        pos += 4;
        if pos + len > payload.len() {
            break;
        }
        comments.push(String::from_utf8_lossy(&payload[pos..pos + len]).to_string());
        pos += len;
    }
    Some((vendor, comments))
}

fn serialize_vorbis_comments(vendor: &str, comments: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    out.extend_from_slice(vendor.as_bytes());
    out.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for item in comments {
        out.extend_from_slice(&(item.len() as u32).to_le_bytes());
        out.extend_from_slice(item.as_bytes());
    }
    out
}

fn comment_get(comments: &[String], key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    comments.iter().find_map(|c| {
        c.get(..prefix.len())
            .filter(|head| head.eq_ignore_ascii_case(&prefix))
            .and_then(|_| c.get(prefix.len()..))
            .map(str::to_string)
    })
}

fn comment_set(comments: &mut Vec<String>, key: &str, value: Option<&str>) {
    let prefix = format!("{key}=");
    comments.retain(|c| {
        !c.get(..prefix.len())
            .map(|head| head.eq_ignore_ascii_case(&prefix))
            .unwrap_or(false)
    });
    if let Some(value) = value {
        if !value.is_empty() {
            comments.push(format!("{key}={value}"));
        }
    }
}

fn picture_block(mime: &str, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&3u32.to_be_bytes());
    out.extend_from_slice(&(mime.len() as u32).to_be_bytes());
    out.extend_from_slice(mime.as_bytes());
    out.extend_from_slice(&0u32.to_be_bytes()); // desc len
    out.extend_from_slice(&0u32.to_be_bytes()); // width
    out.extend_from_slice(&0u32.to_be_bytes()); // height
    out.extend_from_slice(&0u32.to_be_bytes()); // depth
    out.extend_from_slice(&0u32.to_be_bytes()); // colors
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(data);
    out
}

fn parse_picture_block(data: &[u8]) -> Option<(String, Vec<u8>)> {
    let mut pos = 0usize;
    let read_u32 = |pos: &mut usize, d: &[u8]| -> Option<u32> {
        if *pos + 4 > d.len() {
            return None;
        }
        let n = u32::from_be_bytes(d[*pos..*pos + 4].try_into().ok()?);
        *pos += 4;
        Some(n)
    };
    let _pic_type = read_u32(&mut pos, data)?;
    let mime_len = read_u32(&mut pos, data)? as usize;
    if pos + mime_len > data.len() {
        return None;
    }
    let mime = String::from_utf8_lossy(&data[pos..pos + mime_len]).to_string();
    pos += mime_len;
    let desc_len = read_u32(&mut pos, data)? as usize;
    if pos + desc_len > data.len() {
        return None;
    }
    pos += desc_len;
    // width, height, depth, colors
    for _ in 0..4 {
        let _ = read_u32(&mut pos, data)?;
    }
    let data_len = read_u32(&mut pos, data)? as usize;
    if pos + data_len > data.len() {
        return None;
    }
    Some((mime, data[pos..pos + data_len].to_vec()))
}

fn flac_read_blocks(bytes: &[u8]) -> Option<(Vec<(u8, Vec<u8>)>, usize)> {
    if bytes.len() < 4 || &bytes[..4] != b"fLaC" {
        return None;
    }
    let mut pos = 4usize;
    let mut blocks = Vec::new();
    loop {
        if pos + 4 > bytes.len() {
            return None;
        }
        let header = bytes[pos];
        let last = header & 0x80 != 0;
        let btype = header & 0x7f;
        let len = ((bytes[pos + 1] as usize) << 16)
            | ((bytes[pos + 2] as usize) << 8)
            | bytes[pos + 3] as usize;
        pos += 4;
        if pos + len > bytes.len() {
            return None;
        }
        blocks.push((btype, bytes[pos..pos + len].to_vec()));
        pos += len;
        if last {
            break;
        }
    }
    Some((blocks, pos))
}

fn flac_write_blocks(path: &str, blocks: &[(u8, Vec<u8>)], audio: &[u8]) -> Result<(), String> {
    let mut out = b"fLaC".to_vec();
    let len = blocks.len();
    for (idx, (btype, data)) in blocks.iter().enumerate() {
        let last = idx + 1 == len;
        out.push(if last { 0x80 | btype } else { *btype });
        out.push((data.len() >> 16) as u8);
        out.push((data.len() >> 8) as u8);
        out.push(data.len() as u8);
        out.extend_from_slice(data);
    }
    out.extend_from_slice(audio);
    fs::write(path, out).map_err(|e| e.to_string())
}

fn flac_update_comments(blocks: &mut Vec<(u8, Vec<u8>)>, mutate: impl FnOnce(&mut Vec<String>)) {
    if let Some(idx) = blocks.iter().position(|(t, _)| *t == 4) {
        let payload = &blocks[idx].1;
        let (vendor, mut comments) = read_vorbis_comments(payload).unwrap_or_else(|| ("lx-music".to_string(), Vec::new()));
        mutate(&mut comments);
        blocks[idx].1 = serialize_vorbis_comments(&vendor, &comments);
    } else {
        let vendor = "lx-music".to_string();
        let mut comments = Vec::new();
        mutate(&mut comments);
        let block = serialize_vorbis_comments(&vendor, &comments);
        let insert_at = blocks.len().min(1); // STREAMINFO 必须在首块
        blocks.insert(insert_at, (4, block));
    }
}

fn ogg_crc(page: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in page {
        crc ^= (b as u32) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 { (crc << 1) ^ 0x04c1_1db7 } else { crc << 1 };
        }
    }
    crc
}

#[derive(Clone)]
struct OggPage {
    header_type: u8,
    granule: u64,
    segments: Vec<u8>,
    payload: Vec<u8>,
}

fn parse_ogg_pages(bytes: &[u8]) -> Result<Vec<OggPage>, String> {
    let mut pages = Vec::new();
    let mut pos = 0usize;
    while pos + 27 <= bytes.len() {
        if &bytes[pos..pos + 4] != b"OggS" {
            return Err("invalid ogg page".to_string());
        }
        let header_type = bytes[pos + 5];
        let granule = u64::from_le_bytes(bytes[pos + 6..pos + 14].try_into().unwrap());
        let n_seg = bytes[pos + 26] as usize;
        if pos + 27 + n_seg > bytes.len() {
            return Err("truncated ogg page".to_string());
        }
        let segments = bytes[pos + 27..pos + 27 + n_seg].to_vec();
        let payload_len: usize = segments.iter().map(|v| *v as usize).sum();
        let start = pos + 27 + n_seg;
        if start + payload_len > bytes.len() {
            return Err("truncated ogg payload".to_string());
        }
        let payload = bytes[start..start + payload_len].to_vec();
        pages.push(OggPage { header_type, granule, segments, payload });
        pos = start + payload_len;
    }
    Ok(pages)
}

fn ogg_packet_segments(packet_len: usize) -> Vec<u8> {
    let mut segs = Vec::new();
    let mut rem = packet_len;
    while rem >= 255 {
        segs.push(255);
        rem -= 255;
    }
    segs.push(rem as u8);
    segs
}

fn build_ogg_page(header_type: u8, granule: u64, seq: u32, segments: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut page = Vec::with_capacity(27 + segments.len() + payload.len());
    page.extend_from_slice(b"OggS");
    page.push(0);
    page.push(header_type);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&0u32.to_le_bytes());
    page.extend_from_slice(&seq.to_le_bytes());
    page.extend_from_slice(&[0u8; 4]); // crc placeholder
    page.push(segments.len() as u8);
    page.extend_from_slice(segments);
    page.extend_from_slice(payload);
    let crc = ogg_crc(&page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    page
}

fn rebuild_ogg_page(page: &OggPage, header_type: u8, seq: u32) -> Vec<u8> {
    build_ogg_page(header_type, page.granule, seq, &page.segments, &page.payload)
}

fn read_ogg_packets(pages: &[OggPage], wanted: usize) -> Result<(Vec<Vec<u8>>, usize), String> {
    let mut packets = Vec::new();
    let mut current = Vec::new();
    for (p_idx, page) in pages.iter().enumerate() {
        let mut offset = 0usize;
        for seg in &page.segments {
            let len = *seg as usize;
            if offset + len > page.payload.len() {
                return Err("invalid ogg lacing".to_string());
            }
            current.extend_from_slice(&page.payload[offset..offset + len]);
            offset += len;
            if len < 255 {
                packets.push(std::mem::take(&mut current));
            }
        }
        if packets.len() >= wanted {
            if !current.is_empty() || offset != page.payload.len() {
                return Err("ogg header shares page with audio".to_string());
            }
            packets.truncate(wanted);
            return Ok((packets, p_idx + 1));
        }
    }
    Err("ogg header packets incomplete".to_string())
}

fn ogg_comment_prefix(packet: &[u8]) -> Result<(usize, bool), String> {
    if packet.len() >= 7 && &packet[..7] == b"\x03vorbis" {
        return Ok((7, false));
    }
    if packet.len() >= 8 && &packet[..8] == b"OpusTags" {
        return Ok((8, true));
    }
    Err("unsupported ogg codec".to_string())
}

fn ogg_header_count(packet0: &[u8]) -> Result<usize, String> {
    if packet0.len() >= 7 && &packet0[..7] == b"\x01vorbis" {
        Ok(3)
    } else if packet0.len() >= 8 && &packet0[..8] == b"OpusHead" {
        Ok(2)
    } else {
        Err("unsupported ogg codec".to_string())
    }
}

fn ogg_rewrite(path: &str, mutate: impl FnOnce(&mut Vec<String>)) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let pages = parse_ogg_pages(&bytes)?;
    if pages.is_empty() {
        return Err("empty ogg".to_string());
    }
    let header_count = ogg_header_count(&pages[0].payload)?;
    let (mut packets, used) = read_ogg_packets(&pages, header_count)?;
    let (prefix_len, _opus) = ogg_comment_prefix(&packets[1])?;
    let (vendor, mut comments) = read_vorbis_comments(&packets[1][prefix_len..])
        .unwrap_or_else(|| ("lx-music".to_string(), Vec::new()));
    mutate(&mut comments);
    let mut new_comment = packets[1][..prefix_len].to_vec();
    new_comment.extend_from_slice(&serialize_vorbis_comments(&vendor, &comments));
    packets[1] = new_comment;

    let mut out = Vec::new();
    for (idx, packet) in packets.iter().enumerate() {
        let segs = ogg_packet_segments(packet.len());
        let header_type = if idx == 0 { 0x02 } else { 0x00 };
        out.extend_from_slice(&build_ogg_page(header_type, 0, idx as u32, &segs, packet));
    }
    for (idx, page) in pages.iter().enumerate().skip(used) {
        let new_seq = header_count as u32 + (idx - used) as u32;
        out.extend_from_slice(&rebuild_ogg_page(page, page.header_type, new_seq));
    }
    fs::write(path, out).map_err(|e| e.to_string())
}

fn ogg_comment_payload(path: &str) -> Result<Vec<String>, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let pages = parse_ogg_pages(&bytes)?;
    if pages.is_empty() {
        return Err("empty ogg".to_string());
    }
    let header_count = ogg_header_count(&pages[0].payload)?;
    let (packets, _) = read_ogg_packets(&pages, header_count)?;
    let (prefix_len, _) = ogg_comment_prefix(&packets[1])?;
    let (_, comments) = read_vorbis_comments(&packets[1][prefix_len..])
        .ok_or_else(|| "invalid ogg comment".to_string())?;
    Ok(comments)
}

fn wav_chunks(bytes: &[u8]) -> Result<Vec<( [u8; 4], Vec<u8>)>, String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid wav".to_string());
    }
    let mut pos = 12usize;
    let mut chunks = Vec::new();
    while pos + 8 <= bytes.len() {
        let id: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap();
        let size = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into().unwrap()) as usize;
        pos += 8;
        let end = (pos + size).min(bytes.len());
        chunks.push((id, bytes[pos..end].to_vec()));
        pos = end + (size & 1);
    }
    Ok(chunks)
}

fn wav_write_chunks(path: &str, chunks: &[( [u8; 4], Vec<u8>)]) -> Result<(), String> {
    let mut data = Vec::new();
    for (id, payload) in chunks {
        data.extend_from_slice(id);
        data.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        data.extend_from_slice(payload);
        if payload.len() % 2 == 1 {
            data.push(0);
        }
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&((4 + data.len()) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(&data);
    fs::write(path, out).map_err(|e| e.to_string())
}

fn wav_info_update(chunks: &[([u8; 4], Vec<u8>)], updates: &[( [u8; 4], String)]) -> Vec<([u8; 4], Vec<u8>)> {
    let mut out = Vec::new();
    let mut info_built = false;
    'outer: for (id, payload) in chunks {
        if *id == *b"LIST" && payload.len() >= 4 && &payload[..4] == b"INFO" {
            if !info_built {
                let mut sub: Vec<([u8; 4], Vec<u8>)> = Vec::new();
                let mut p = 4usize;
                while p + 8 <= payload.len() {
                    let sid: [u8; 4] = payload[p..p + 4].try_into().unwrap();
                    let len = u32::from_le_bytes(payload[p + 4..p + 8].try_into().unwrap()) as usize;
                    p += 8;
                    let end = (p + len).min(payload.len());
                    sub.push((sid, payload[p..end].to_vec()));
                    p = end + (len & 1);
                }
                for (uid, text) in updates {
                    sub.retain(|(sid, _)| sid != uid);
                    if !text.is_empty() {
                        let mut val = text.as_bytes().to_vec();
                        val.push(0);
                        sub.push((*uid, val));
                    }
                }
                let mut block = b"INFO".to_vec();
                for (sid, val) in &sub {
                    block.extend_from_slice(sid);
                    block.extend_from_slice(&(val.len() as u32).to_le_bytes());
                    block.extend_from_slice(val);
                    if val.len() % 2 == 1 {
                        block.push(0);
                    }
                }
                out.push((*b"LIST", block));
                info_built = true;
            }
            continue 'outer;
        }
        out.push((*id, payload.clone()));
    }
    if !info_built {
        let mut block = b"INFO".to_vec();
        for (uid, text) in updates {
            if text.is_empty() {
                continue;
            }
            let mut val = text.as_bytes().to_vec();
            val.push(0);
            block.extend_from_slice(uid);
            block.extend_from_slice(&(val.len() as u32).to_le_bytes());
            block.extend_from_slice(&val);
            if val.len() % 2 == 1 {
                block.push(0);
            }
        }
        out.push((*b"LIST", block));
    }
    out
}

fn aiff_chunks_bytes(bytes: &[u8]) -> Result<Vec<([u8; 4], usize, usize, usize)>, String> {
    if bytes.len() < 12 || &bytes[..4] != b"FORM" || !matches!(&bytes[8..12], b"AIFF" | b"AIFC") {
        return Err("invalid aiff".to_string());
    }
    let mut out = Vec::new();
    let mut pos = 12usize;
    while pos + 8 <= bytes.len() {
        let id: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap();
        let size = u32::from_be_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]) as usize;
        let start = pos + 8;
        if start + size > bytes.len() {
            break;
        }
        out.push((id, pos, start, size));
        pos = start + size + (size & 1);
    }
    Ok(out)
}

fn read_aiff_id3_chunks(path: &str) -> Result<Option<(u8, Vec<Id3Frame>)>, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    for (id, _, start, size) in aiff_chunks_bytes(&bytes)? {
        if id.eq_ignore_ascii_case(b"ID3 ") || id.eq_ignore_ascii_case(b"id3 ") {
            if let Some((version, frames, _)) = parse_id3_frames(&bytes[start..start + size]) {
                return Ok(Some((version, frames)));
            }
        }
    }
    Ok(None)
}

fn write_aiff_id3(path: &str, version: u8, frames: &[Id3Frame]) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let chunks = aiff_chunks_bytes(&bytes)?;
    let mut out = Vec::with_capacity(bytes.len() + 1024);
    out.extend_from_slice(&bytes[..8]);
    out.extend_from_slice(&bytes[8..12]);
    for (id, pos, start, size) in chunks {
        if id.eq_ignore_ascii_case(b"ID3 ") || id.eq_ignore_ascii_case(b"id3 ") {
            continue;
        }
        let _ = pos;
        out.extend_from_slice(&bytes[pos..start + size]);
        if size & 1 == 1 {
            out.push(0);
        }
    }
    if !frames.is_empty() {
        let tag = serialize_id3(version, frames);
        out.extend_from_slice(b"ID3 ");
        out.extend_from_slice(&(tag.len() as u32).to_be_bytes());
        out.extend_from_slice(&tag);
        if tag.len() & 1 == 1 {
            out.push(0);
        }
    }
    let form_size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&form_size.to_be_bytes());
    fs::write(path, &out).map_err(|e| e.to_string())
}

fn read_wav_id3_chunk(path: &str) -> Result<Option<(u8, Vec<Id3Frame>)>, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let chunks = wav_chunks(&bytes)?;
    for (id, payload) in chunks {
        if id.eq_ignore_ascii_case(b"id3 ") {
            if let Some((version, frames, _)) = parse_id3_frames(&payload) {
                return Ok(Some((version, frames)));
            }
        }
    }
    Ok(None)
}

fn write_wav_id3(path: &str, version: u8, frames: &[Id3Frame]) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    let mut chunks = wav_chunks(&bytes)?;
    chunks.retain(|(id, _)| !id.eq_ignore_ascii_case(b"id3 "));
    if !frames.is_empty() {
        chunks.push((*b"id3 ", serialize_id3(version, frames)));
    }
    wav_write_chunks(path, &chunks)
}

fn read_dsf_id3(path: &str) -> Result<Option<(u8, Vec<Id3Frame>)>, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 28 || &bytes[..4] != b"DSD " {
        return Err("invalid dsf".to_string());
    }
    let ptr = u64::from_le_bytes(bytes[20..28].try_into().unwrap()) as usize;
    if ptr > 0 && ptr + 10 <= bytes.len() && &bytes[ptr..ptr + 3] == b"ID3" {
        if let Some((version, frames, _)) = parse_id3_frames(&bytes[ptr..]) {
            return Ok(Some((version, frames)));
        }
    }
    Ok(None)
}

fn write_dsf_id3(path: &str, version: u8, frames: &[Id3Frame]) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 28 || &bytes[..4] != b"DSD " {
        return Err("invalid dsf".to_string());
    }
    let meta_ptr = u64::from_le_bytes(bytes[20..28].try_into().unwrap()) as usize;
    let cut = if meta_ptr >= 28 && meta_ptr <= bytes.len() { meta_ptr } else { bytes.len() };
    let mut out = bytes[..cut].to_vec();
    let new_ptr = if frames.is_empty() {
        0u64
    } else {
        let tag = serialize_id3(version, frames);
        let ptr = out.len() as u64;
        out.extend_from_slice(&tag);
        ptr
    };
    let file_size = out.len() as u64;
    out[12..20].copy_from_slice(&file_size.to_le_bytes());
    out[20..28].copy_from_slice(&new_ptr.to_le_bytes());
    fs::write(path, out).map_err(|e| e.to_string())
}

fn read_dff_id3(path: &str) -> Result<Option<(u8, Vec<Id3Frame>)>, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 16 || &bytes[..4] != b"FRM8" {
        return Err("invalid dff".to_string());
    }
    let mut pos = 16usize;
    while pos + 12 <= bytes.len() {
        let id: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap();
        let size = u64::from_be_bytes(bytes[pos + 4..pos + 12].try_into().unwrap()) as usize;
        if size < 12 || pos + size > bytes.len() {
            break;
        }
        if &id == b"ID3 " {
            let payload = &bytes[pos + 12..pos + size];
            if let Some((version, frames, _)) = parse_id3_frames(payload) {
                return Ok(Some((version, frames)));
            }
        }
        pos += size + (size & 1);
    }
    Ok(None)
}

fn write_dff_id3(path: &str, version: u8, frames: &[Id3Frame]) -> Result<(), String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    if bytes.len() < 16 || &bytes[..4] != b"FRM8" {
        return Err("invalid dff".to_string());
    }
    let mut out = bytes[..16].to_vec();
    let mut pos = 16usize;
    while pos + 12 <= bytes.len() {
        let id: [u8; 4] = bytes[pos..pos + 4].try_into().unwrap();
        let size = u64::from_be_bytes(bytes[pos + 4..pos + 12].try_into().unwrap()) as usize;
        if size < 12 || pos + size > bytes.len() {
            break;
        }
        let end = (pos + size + (size & 1)).min(bytes.len());
        if &id != b"ID3 " {
            out.extend_from_slice(&bytes[pos..end]);
        }
        pos = end;
    }
    if !frames.is_empty() {
        let tag = serialize_id3(version, frames);
        out.extend_from_slice(b"ID3 ");
        out.extend_from_slice(&((tag.len() as u64 + 12).to_be_bytes()));
        out.extend_from_slice(&tag);
        if tag.len() & 1 == 1 {
            out.push(0);
        }
    }
    let frm_size = (out.len() - 12) as u64;
    out[4..12].copy_from_slice(&frm_size.to_be_bytes());
    fs::write(path, out).map_err(|e| e.to_string())
}

fn read_dsd_id3(path: &str) -> Result<Option<(u8, Vec<Id3Frame>)>, String> {
    if extname(path).eq_ignore_ascii_case("dsf") {
        read_dsf_id3(path)
    } else {
        read_dff_id3(path)
    }
}

fn write_dsd_id3(path: &str, version: u8, frames: &[Id3Frame]) -> Result<(), String> {
    if extname(path).eq_ignore_ascii_case("dsf") {
        write_dsf_id3(path, version, frames)
    } else {
        write_dff_id3(path, version, frames)
    }
}

fn apply_id3_tags(tags: &mut AudioTags, frames: &[Id3Frame]) {
    tags.name = id3_get(frames, "TIT2").map(|f| decode_text_payload(&f.payload)).unwrap_or_default();
    tags.singer = id3_get(frames, "TPE1").map(|f| decode_text_payload(&f.payload)).unwrap_or_default();
    tags.album_name = id3_get(frames, "TALB").map(|f| decode_text_payload(&f.payload)).unwrap_or_default();
    tags.lyric = id3_get(frames, "USLT").map(|f| parse_uslt(&f.payload)).unwrap_or_default();
    for frame in frames.iter().filter(|f| f.id == "APIC") {
        if let Some((mime, data)) = parse_apic(&frame.payload) {
            tags.pic_mime = if mime.is_empty() || mime == "-->" { "image/jpeg".to_string() } else { mime };
            tags.pic = data;
            break;
        }
    }
}

fn read_text_tags_from_bytes(path: &str) -> Result<AudioTags, String> {
    let ext = extname(path).to_lowercase();
    let mut tags = AudioTags::default();
    match ext.as_str() {
        "mp3" => {
            if let Some((_, frames)) = read_id3_from_file(path) {
                tags.name = id3_get(&frames, "TIT2").map(|f| decode_text_payload(&f.payload)).unwrap_or_default();
                tags.singer = id3_get(&frames, "TPE1").map(|f| decode_text_payload(&f.payload)).unwrap_or_default();
                tags.album_name = id3_get(&frames, "TALB").map(|f| decode_text_payload(&f.payload)).unwrap_or_default();
                tags.lyric = id3_get(&frames, "USLT").map(|f| parse_uslt(&f.payload)).unwrap_or_default();
                for frame in frames.iter().filter(|f| f.id == "APIC") {
                    if let Some((mime, data)) = parse_apic(&frame.payload) {
                        tags.pic_mime = if mime.is_empty() || mime == "-->" { "image/jpeg".to_string() } else { mime };
                        tags.pic = data;
                        break;
                    }
                }
            }
        }
        "flac" => {
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            let (blocks, _) = flac_read_blocks(&bytes).ok_or("invalid flac")?;
            for (btype, data) in &blocks {
                if *btype == 4 {
                    if let Some((_, comments)) = read_vorbis_comments(data) {
                        tags.name = comment_get(&comments, "TITLE").unwrap_or_default();
                        tags.singer = comment_get(&comments, "ARTIST").unwrap_or_default();
                        tags.album_name = comment_get(&comments, "ALBUM").unwrap_or_default();
                        tags.lyric = comment_get(&comments, "LYRICS").unwrap_or_default();
                    }
                } else if *btype == 6 {
                    if let Some((mime, pic)) = parse_picture_block(data) {
                        tags.pic_mime = mime;
                        tags.pic = pic;
                    }
                }
            }
        }
        "ogg" | "oga" | "opus" => {
            let comments = ogg_comment_payload(path)?;
            tags.name = comment_get(&comments, "TITLE").unwrap_or_default();
            tags.singer = comment_get(&comments, "ARTIST").unwrap_or_default();
            tags.album_name = comment_get(&comments, "ALBUM").unwrap_or_default();
            tags.lyric = comment_get(&comments, "LYRICS").unwrap_or_default();
            if let Some(encoded) = comment_get(&comments, "METADATA_BLOCK_PICTURE") {
                if let Ok(data) = base64::engine::general_purpose::STANDARD.decode(encoded.trim()) {
                    if let Some((mime, pic)) = parse_picture_block(&data) {
                        tags.pic_mime = mime;
                        tags.pic = pic;
                    }
                }
            }
        }
        "wav" => {
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            let chunks = wav_chunks(&bytes)?;
            for (id, payload) in &chunks {
                if *id == *b"LIST" && payload.len() >= 4 && &payload[..4] == b"INFO" {
                    let mut p = 4usize;
                    while p + 8 <= payload.len() {
                        let sid: [u8; 4] = payload[p..p + 4].try_into().unwrap();
                        let len = u32::from_le_bytes(payload[p + 4..p + 8].try_into().unwrap()) as usize;
                        p += 8;
                        let end = (p + len).min(payload.len());
                        let text = String::from_utf8_lossy(&payload[p..end]).trim_end_matches('\0').trim().to_string();
                        match &sid {
                            b"INAM" => tags.name = text,
                            b"IART" => tags.singer = text,
                            b"IPRD" => tags.album_name = text,
                            _ => {}
                        }
                        p = end + (len & 1);
                    }
                }
            }
            if let Some((_, frames)) = read_wav_id3_chunk(path)? {
                if tags.lyric.is_empty() {
                    tags.lyric = id3_get(&frames, "USLT").map(|f| parse_uslt(&f.payload)).unwrap_or_default();
                }
                if tags.pic.is_empty() {
                    for frame in frames.iter().filter(|f| f.id == "APIC") {
                        if let Some((mime, data)) = parse_apic(&frame.payload) {
                            tags.pic_mime = mime;
                            tags.pic = data;
                            break;
                        }
                    }
                }
            }
        }
        "m4a" | "mp4" | "m4b" | "m4p" | "wma" | "ra" | "rm" => {
            let info = crate::core::local_media_extended::read_extended(path, &ext)?;
            tags.name = info.name;
            tags.singer = info.singer;
            tags.album_name = info.album_name;
            tags.lyric = info.lyric;
            tags.pic_mime = info.pic_mime;
            tags.pic = info.pic;
        }
        "dsf" | "dff" => {
            if let Some((_, frames)) = read_dsd_id3(path)? {
                apply_id3_tags(&mut tags, &frames);
            }
        }
        "aif" | "aiff" | "aifc" => {
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            for (id, _, start, size) in aiff_chunks_bytes(&bytes)? {
                let payload = &bytes[start..start + size];
                if id == *b"NAME" && tags.name.is_empty() {
                    tags.name = String::from_utf8_lossy(payload).trim_matches('\0').trim().to_string();
                } else if id == *b"AUTH" && tags.singer.is_empty() {
                    tags.singer = String::from_utf8_lossy(payload).trim_matches('\0').trim().to_string();
                }
            }
            if let Some((_, frames)) = read_aiff_id3_chunks(path)? {
                let id3_name = id3_get(&frames, "TIT2").map(|f| decode_text_payload(&f.payload)).unwrap_or_default();
                let id3_singer = id3_get(&frames, "TPE1").map(|f| decode_text_payload(&f.payload)).unwrap_or_default();
                let id3_album = id3_get(&frames, "TALB").map(|f| decode_text_payload(&f.payload)).unwrap_or_default();
                if !id3_name.is_empty() { tags.name = id3_name; }
                if !id3_singer.is_empty() { tags.singer = id3_singer; }
                tags.album_name = id3_album;
                tags.lyric = id3_get(&frames, "USLT").map(|f| parse_uslt(&f.payload)).unwrap_or_default();
                for frame in frames.iter().filter(|f| f.id == "APIC") {
                    if let Some((mime, data)) = parse_apic(&frame.payload) {
                        tags.pic_mime = if mime.is_empty() || mime == "-->" { "image/jpeg".to_string() } else { mime };
                        tags.pic = data;
                        break;
                    }
                }
            }
        }
        _ => return Err("unsupported audio format".to_string()),
    }
    Ok(tags)
}

/// 读取音频内嵌标签（文本/歌词/封面原始字节）。
pub fn read_audio_tags(path: &str) -> Result<AudioTags, String> {
    let ext = extname(path).to_lowercase();
    if !matches!(ext.as_str(), "mp3" | "flac" | "ogg" | "oga" | "opus" | "wav" | "m4a" | "mp4" | "m4b" | "m4p" | "wma" | "ra" | "rm" | "aif" | "aiff" | "aifc" | "dsf" | "dff") {
        return Err("unsupported audio format".to_string());
    }
    read_text_tags_from_bytes(path)
}

/// 对应 `writeMetadata(filePath, { name, singer, albumName })`。
pub fn write_metadata_tags(path: &str, name: &str, singer: &str, album_name: &str) -> Result<(), String> {
    let ext = extname(path).to_lowercase();
    match ext.as_str() {
        "mp3" => {
            let (version, mut frames) = read_id3_from_file(path).unwrap_or((3, Vec::new()));
            replace_frame(&mut frames, "TIT2", Some(text_frame("TIT2", name)));
            replace_frame(&mut frames, "TPE1", Some(text_frame("TPE1", singer)));
            replace_frame(&mut frames, "TALB", Some(text_frame("TALB", album_name)));
            write_id3_file(path, version, &frames)
        }
        "flac" => {
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            let (mut blocks, audio_start) = flac_read_blocks(&bytes).ok_or("invalid flac")?;
            flac_update_comments(&mut blocks, |comments| {
                comment_set(comments, "TITLE", if name.is_empty() { None } else { Some(name) });
                comment_set(comments, "ARTIST", if singer.is_empty() { None } else { Some(singer) });
                comment_set(comments, "ALBUM", if album_name.is_empty() { None } else { Some(album_name) });
            });
            flac_write_blocks(path, &blocks, &bytes[audio_start..])
        }
        "ogg" | "oga" | "opus" => ogg_rewrite(path, |comments| {
            comment_set(comments, "TITLE", if name.is_empty() { None } else { Some(name) });
            comment_set(comments, "ARTIST", if singer.is_empty() { None } else { Some(singer) });
            comment_set(comments, "ALBUM", if album_name.is_empty() { None } else { Some(album_name) });
        }),
        "wav" => {
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            let chunks = wav_chunks(&bytes)?;
            let updated = wav_info_update(
                &chunks,
                &[
                    (*b"INAM", name.to_string()),
                    (*b"IART", singer.to_string()),
                    (*b"IPRD", album_name.to_string()),
                ],
            );
            wav_write_chunks(path, &updated)
        }
        "m4a" | "mp4" | "m4b" | "m4p" | "wma" => {
            crate::core::local_media_extended::write_extended_metadata(path, &ext, name, singer, album_name)
        }
        "ra" | "rm" => Err("unsupported audio format".to_string()),
        "aif" | "aiff" | "aifc" => {
            let (version, mut frames) = read_aiff_id3_chunks(path)?.unwrap_or((3, Vec::new()));
            let set_or_remove = |frames: &mut Vec<Id3Frame>, id: &str, text: &str| {
                replace_frame(frames, id, if text.is_empty() { None } else { Some(text_frame(id, text)) });
            };
            set_or_remove(&mut frames, "TIT2", name);
            set_or_remove(&mut frames, "TPE1", singer);
            set_or_remove(&mut frames, "TALB", album_name);
            write_aiff_id3(path, version, &frames)
        }
        "dsf" | "dff" => {
            let (version, mut frames) = read_dsd_id3(path)?.unwrap_or((3, Vec::new()));
            let set_or_remove = |frames: &mut Vec<Id3Frame>, id: &str, text: &str| {
                replace_frame(frames, id, if text.is_empty() { None } else { Some(text_frame(id, text)) });
            };
            set_or_remove(&mut frames, "TIT2", name);
            set_or_remove(&mut frames, "TPE1", singer);
            set_or_remove(&mut frames, "TALB", album_name);
            write_dsd_id3(path, version, &frames)
        }
        _ => Err("unsupported audio format".to_string()),
    }
}

/// 对应 `writePic(filePath, picPath)`：`pic_path` 为空表示移除封面。
pub fn write_pic_tag(path: &str, pic_path: &str) -> Result<(), String> {
    let ext = extname(path).to_lowercase();
    let (mime, data) = if pic_path.is_empty() {
        ("image/jpeg".to_string(), Vec::new())
    } else {
        let data = fs::read(pic_path).map_err(|e| e.to_string())?;
        (guess_mime(pic_path, &data), data)
    };
    match ext.as_str() {
        "mp3" => {
            let (version, mut frames) = read_id3_from_file(path).unwrap_or((3, Vec::new()));
            let frame = if data.is_empty() { None } else { Some(apic_frame(&data, &mime)) };
            replace_frame(&mut frames, "APIC", frame);
            write_id3_file(path, version, &frames)
        }
        "flac" => {
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            let (mut blocks, audio_start) = flac_read_blocks(&bytes).ok_or("invalid flac")?;
            blocks.retain(|(t, _)| *t != 6);
            if !data.is_empty() {
                let insert_at = blocks.iter().position(|(t, _)| *t == 1).unwrap_or(blocks.len());
                blocks.insert(insert_at, (6, picture_block(&mime, &data)));
            }
            flac_write_blocks(path, &blocks, &bytes[audio_start..])
        }
        "ogg" | "oga" | "opus" => {
            let encoded = if data.is_empty() {
                None
            } else {
                Some(base64::engine::general_purpose::STANDARD.encode(picture_block(&mime, &data)))
            };
            ogg_rewrite(path, |comments| {
                comment_set(comments, "METADATA_BLOCK_PICTURE", encoded.as_deref());
            })
        }
        "wav" => {
            let (version, mut frames) = read_wav_id3_chunk(path)?.unwrap_or((3, Vec::new()));
            let frame = if data.is_empty() { None } else { Some(apic_frame(&data, &mime)) };
            replace_frame(&mut frames, "APIC", frame);
            write_wav_id3(path, version, &frames)
        }
        "m4a" | "mp4" | "m4b" | "m4p" | "wma" => {
            crate::core::local_media_extended::write_extended_pic(path, &ext, &data, &mime)
        }
        "ra" | "rm" => Err("unsupported audio format".to_string()),
        "aif" | "aiff" | "aifc" => {
            let (version, mut frames) = read_aiff_id3_chunks(path)?.unwrap_or((3, Vec::new()));
            let frame = if data.is_empty() { None } else { Some(apic_frame(&data, &mime)) };
            replace_frame(&mut frames, "APIC", frame);
            write_aiff_id3(path, version, &frames)
        }
        "dsf" | "dff" => {
            let (version, mut frames) = read_dsd_id3(path)?.unwrap_or((3, Vec::new()));
            let frame = if data.is_empty() { None } else { Some(apic_frame(&data, &mime)) };
            replace_frame(&mut frames, "APIC", frame);
            write_dsd_id3(path, version, &frames)
        }
        _ => Err("unsupported audio format".to_string()),
    }
}

/// 对应 `writeLyric(filePath, lyric)`。
pub fn write_lyric_tag(path: &str, lyric: &str) -> Result<(), String> {
    let ext = extname(path).to_lowercase();
    match ext.as_str() {
        "mp3" => {
            let (version, mut frames) = read_id3_from_file(path).unwrap_or((3, Vec::new()));
            let frame = if lyric.is_empty() { None } else { Some(uslt_frame(lyric)) };
            replace_frame(&mut frames, "USLT", frame);
            write_id3_file(path, version, &frames)
        }
        "flac" => {
            let bytes = fs::read(path).map_err(|e| e.to_string())?;
            let (mut blocks, audio_start) = flac_read_blocks(&bytes).ok_or("invalid flac")?;
            flac_update_comments(&mut blocks, |comments| {
                comment_set(comments, "LYRICS", if lyric.is_empty() { None } else { Some(lyric) });
            });
            flac_write_blocks(path, &blocks, &bytes[audio_start..])
        }
        "ogg" | "oga" | "opus" => ogg_rewrite(path, |comments| {
            comment_set(comments, "LYRICS", if lyric.is_empty() { None } else { Some(lyric) });
        }),
        "wav" => {
            let (version, mut frames) = read_wav_id3_chunk(path)?.unwrap_or((3, Vec::new()));
            let frame = if lyric.is_empty() { None } else { Some(uslt_frame(lyric)) };
            replace_frame(&mut frames, "USLT", frame);
            write_wav_id3(path, version, &frames)
        }
        "m4a" | "mp4" | "m4b" | "m4p" | "wma" => {
            crate::core::local_media_extended::write_extended_lyric(path, &ext, lyric)
        }
        "ra" | "rm" => Err("unsupported audio format".to_string()),
        "aif" | "aiff" | "aifc" => {
            let (version, mut frames) = read_aiff_id3_chunks(path)?.unwrap_or((3, Vec::new()));
            let frame = if lyric.is_empty() { None } else { Some(uslt_frame(lyric)) };
            replace_frame(&mut frames, "USLT", frame);
            write_aiff_id3(path, version, &frames)
        }
        "dsf" | "dff" => {
            let (version, mut frames) = read_dsd_id3(path)?.unwrap_or((3, Vec::new()));
            let frame = if lyric.is_empty() { None } else { Some(uslt_frame(lyric)) };
            replace_frame(&mut frames, "USLT", frame);
            write_dsd_id3(path, version, &frames)
        }
        _ => Err("unsupported audio format".to_string()),
    }
}

fn guess_mime(path: &str, data: &[u8]) -> String {
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        return "image/png".to_string();
    }
    if data.starts_with(&[0xff, 0xd8]) {
        return "image/jpeg".to_string();
    }
    if data.len() >= 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
        return "image/webp".to_string();
    }
    match extname(path).to_lowercase().as_str() {
        "png" => "image/png".to_string(),
        "webp" => "image/webp".to_string(),
        _ => "image/jpeg".to_string(),
    }
}

/// 把内嵌封面写出到缓存文件并返回路径；无封面返回 `None`。
pub fn read_pic_to_cache(path: &str, cache_dir: &str) -> Option<String> {
    let tags = read_audio_tags(path).ok()?;
    if tags.pic.is_empty() {
        return None;
    }
    fs::create_dir_all(cache_dir).ok()?;
    let ext = if tags.pic_mime.contains("png") {
        "png"
    } else if tags.pic_mime.contains("webp") {
        "webp"
    } else {
        "jpg"
    };
    let mut hash = 0xcbf29ce484222325u64;
    for b in path.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let file_name = format!("pic_{hash:016x}.{ext}");
    let out_path = Path::new(cache_dir).join(file_name);
    fs::write(&out_path, &tags.pic).ok()?;
    Some(out_path.to_string_lossy().to_string())
}

/// 读取内嵌歌词，无歌词返回空串。
pub fn read_lyric_tag(path: &str) -> String {
    read_audio_tags(path).map(|t| t.lyric).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str, bytes: &[u8]) -> String {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("media_tags_{stamp}_{name}"));
        fs::write(&path, bytes).unwrap();
        path.to_string_lossy().to_string()
    }

    #[test]
    fn aiff_reads_duration_and_writes_id3_tags_preserving_audio() {
        fn chunk(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
            let mut v = Vec::new();
            v.extend_from_slice(id);
            v.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            v.extend_from_slice(payload);
            if payload.len() & 1 == 1 { v.push(0); }
            v
        }
        let mut comm = Vec::new();
        comm.extend_from_slice(&2u16.to_be_bytes());
        comm.extend_from_slice(&88200u32.to_be_bytes()); // 2s @ 44100
        comm.extend_from_slice(&16u16.to_be_bytes());
        comm.extend_from_slice(&[0x40, 0x0e, 0xac, 0x44, 0, 0, 0, 0, 0, 0]);
        let mut body = b"AIFF".to_vec();
        body.extend_from_slice(&chunk(b"COMM", &comm));
        body.extend_from_slice(&chunk(b"NAME", "Aiff 歌名".as_bytes()));
        body.extend_from_slice(&chunk(b"AUTH", "Aiff 歌手".as_bytes()));
        body.extend_from_slice(&chunk(b"SSND", &[0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5]));
        let mut bytes = b"FORM".to_vec();
        bytes.extend_from_slice(&(body.len() as u32).to_be_bytes());
        bytes.extend_from_slice(&body);
        let path = temp_file("song.aiff", &bytes);
        let meta = crate::core::local_media::read_metadata(&path).unwrap();
        assert_eq!(meta.interval, 2);
        assert_eq!(meta.name, "Aiff 歌名");
        assert_eq!(meta.singer, "Aiff 歌手");
        write_metadata_tags(&path, "Aiff 标题", "Aiff 作者", "Aiff 专辑").unwrap();
        write_lyric_tag(&path, "[00:00.00]aiff 歌词").unwrap();
        let pic_path = temp_file("aiff_cover.png", &[0x89, b'P', b'N', b'G', 7, 8]);
        write_pic_tag(&path, &pic_path).unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert_eq!(tags.name, "Aiff 标题");
        assert_eq!(tags.singer, "Aiff 作者");
        assert_eq!(tags.album_name, "Aiff 专辑");
        assert_eq!(tags.lyric, "[00:00.00]aiff 歌词");
        assert_eq!(tags.pic, vec![0x89, b'P', b'N', b'G', 7, 8]);
        let after = fs::read(&path).unwrap();
        assert!(after.windows(5).any(|w| w == [1, 2, 3, 4, 5]));
        let meta = crate::core::local_media::read_metadata(&path).unwrap();
        assert_eq!(meta.name, "Aiff 标题");
        assert_eq!(meta.interval, 2);
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(pic_path);
    }

    #[test]
    fn m4a_tags_dispatch_reads_and_writes_through_extended_module() {
        let mut bytes = Vec::new();
        // 最小可解析 ftyp+moov（mvhd duration 2s），提供给标签读写分支做集成校验。
        let mut mvhd = vec![0u8; 100];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&2000u32.to_be_bytes());
        fn bx(name: &[u8;4], payload: &[u8]) -> Vec<u8> { let mut v=Vec::new(); v.extend_from_slice(&((8+payload.len()) as u32).to_be_bytes()); v.extend_from_slice(name); v.extend_from_slice(payload); v }
        let moov_payload = bx(b"mvhd", &mvhd);
        let mut ftyp_payload = b"isom".to_vec(); ftyp_payload.extend_from_slice(&[0,0,0,0]); ftyp_payload.extend_from_slice(b"isommp42");
        bytes.extend_from_slice(&bx(b"ftyp", &ftyp_payload));
        bytes.extend_from_slice(&bx(b"moov", &moov_payload));
        let path = temp_file("dispatch.m4a", &bytes);
        write_metadata_tags(&path, "M4A 标题", "歌手", "专辑").unwrap();
        write_lyric_tag(&path, "[00:00.00]歌词").unwrap();
        let pic_path = temp_file("cover.jpg", &[0xff, 0xd8, 0xff, 0xe0, 4, 5]);
        write_pic_tag(&path, &pic_path).unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert_eq!(tags.name, "M4A 标题");
        assert_eq!(tags.singer, "歌手");
        assert_eq!(tags.album_name, "专辑");
        assert_eq!(tags.lyric, "[00:00.00]歌词");
        assert_eq!(tags.pic, vec![0xff, 0xd8, 0xff, 0xe0, 4, 5]);
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(pic_path);
    }

    #[test]
    fn mp3_write_read_text_pic_lyric_and_preserve_audio() {
        let mut bytes = b"ID3\x03\x00\x00\x00\x00\x00\x00".to_vec();
        bytes.extend_from_slice(&[0xff, 0xfb, 0x90, 0x00, 1, 2, 3, 4]);
        let path = temp_file("song.mp3", &bytes);
        write_metadata_tags(&path, "晴天", "周杰伦", "叶惠美").unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert_eq!(tags.name, "晴天");
        assert_eq!(tags.singer, "周杰伦");
        assert_eq!(tags.album_name, "叶惠美");
        let pic_path = temp_file("cover.png", &[0x89, b'P', b'N', b'G', 1, 2, 3]);
        write_pic_tag(&path, &pic_path).unwrap();
        write_lyric_tag(&path, "[00:01.00]你好").unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert_eq!(tags.pic, vec![0x89, b'P', b'N', b'G', 1, 2, 3]);
        assert_eq!(tags.lyric, "[00:01.00]你好");
        // 再次修改元数据不丢封面/歌词，且音频原始字节仍在末尾
        write_metadata_tags(&path, "七里香", "周杰伦", "七里香").unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert_eq!(tags.name, "七里香");
        assert!(!tags.pic.is_empty());
        assert_eq!(tags.lyric, "[00:01.00]你好");
        let raw = fs::read(&path).unwrap();
        assert!(raw.windows(4).any(|w| w == [0xff, 0xfb, 0x90, 0x00]));
        write_pic_tag(&path, "").unwrap();
        write_lyric_tag(&path, "").unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert!(tags.pic.is_empty());
        assert!(tags.lyric.is_empty());
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(pic_path);
    }

    #[test]
    fn flac_write_read_comments_picture_and_audio_preserved() {
        let mut bytes = b"fLaC".to_vec();
        let mut streaminfo = vec![0u8; 34];
        streaminfo[10] = 0x0a;
        bytes.push(0x00);
        bytes.extend_from_slice(&[0, 0, 34]);
        bytes.extend_from_slice(&streaminfo);
        let vc = serialize_vorbis_comments("old", &["TITLE=旧".to_string()]);
        bytes.push(0x84);
        bytes.extend_from_slice(&[(vc.len() >> 16) as u8, (vc.len() >> 8) as u8, vc.len() as u8]);
        bytes.extend_from_slice(&vc);
        bytes.extend_from_slice(b"AUDIOBYTES");
        let path = temp_file("song.flac", &bytes);
        write_metadata_tags(&path, "夜曲", "周杰伦", "十一月的萧邦").unwrap();
        write_pic_tag(&path, "").unwrap();
        write_lyric_tag(&path, "[00:02.00]歌词").unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert_eq!(tags.name, "夜曲");
        assert_eq!(tags.singer, "周杰伦");
        assert_eq!(tags.album_name, "十一月的萧邦");
        assert_eq!(tags.lyric, "[00:02.00]歌词");
        let raw = fs::read(&path).unwrap();
        assert!(raw.ends_with(b"AUDIOBYTES"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn ogg_write_read_comments_keeps_audio_page() {
        // 构造最小 ogg vorbis：3 个 header page + 1 个音频 page
        let id_packet = [b"\x01vorbis".as_slice(), &[0u8; 16]].concat();
        let vc = serialize_vorbis_comments("old", &["TITLE=旧".to_string()]);
        let comment_packet = [b"\x03vorbis".as_slice(), vc.as_slice()].concat();
        let setup_packet = b"\x05vorbissetup".to_vec();
        let audio_packet = b"audio-data".to_vec();
        let mut ogg = Vec::new();
        for (idx, packet) in [id_packet, comment_packet, setup_packet].iter().enumerate() {
            let segs = ogg_packet_segments(packet.len());
            ogg.extend_from_slice(&build_ogg_page(if idx == 0 { 0x02 } else { 0 }, 0, idx as u32, &segs, packet));
        }
        let segs = ogg_packet_segments(audio_packet.len());
        ogg.extend_from_slice(&build_ogg_page(0x04, 44100, 3, &segs, &audio_packet));
        let path = temp_file("song.ogg", &ogg);
        write_metadata_tags(&path, "晴天", "周杰伦", "叶惠美").unwrap();
        write_lyric_tag(&path, "[00:01.00]词").unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert_eq!(tags.name, "晴天");
        assert_eq!(tags.singer, "周杰伦");
        assert_eq!(tags.lyric, "[00:01.00]词");
        let raw = fs::read(&path).unwrap();
        assert!(raw.windows(audio_packet.len()).any(|w| w == audio_packet.as_slice()));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn wav_write_read_info_and_embedded_id3() {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&[0u8; 16]);
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&4u32.to_le_bytes());
        bytes.extend_from_slice(&[1, 2, 3, 4]);
        let path = temp_file("song.wav", &bytes);
        write_metadata_tags(&path, "Test", "Singer", "Album").unwrap();
        write_lyric_tag(&path, "[00:01.00]wav").unwrap();
        write_pic_tag(&path, "").unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert_eq!(tags.name, "Test");
        assert_eq!(tags.singer, "Singer");
        assert_eq!(tags.album_name, "Album");
        assert_eq!(tags.lyric, "[00:01.00]wav");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn dsf_and_dff_read_duration_and_rewrite_id3() {
        // DSF: 28 字节头 + fmt 块（采样率 2822400，采样数 5644800 -> 2000ms）+ 数据块。
        let mut dsf = Vec::new();
        dsf.extend_from_slice(b"DSD ");
        dsf.extend_from_slice(&28u64.to_le_bytes());
        dsf.extend_from_slice(&0u64.to_le_bytes());
        dsf.extend_from_slice(&0u64.to_le_bytes());
        dsf.extend_from_slice(b"fmt ");
        dsf.extend_from_slice(&52u64.to_le_bytes());
        let mut fmt_payload = vec![0u8; 40];
        fmt_payload[16..20].copy_from_slice(&2_822_400u32.to_le_bytes());
        fmt_payload[24..32].copy_from_slice(&5_644_800u64.to_le_bytes());
        dsf.extend_from_slice(&fmt_payload);
        dsf.extend_from_slice(b"data");
        dsf.extend_from_slice(&(12u64 + 8).to_le_bytes());
        dsf.extend_from_slice(&[1u8; 8]);
        let total = dsf.len() as u64;
        dsf[12..20].copy_from_slice(&total.to_le_bytes());
        let path = temp_file("song.dsf", &dsf);
        let info = crate::core::local_media_extended::read_dsf_info(&path).unwrap();
        assert_eq!(info.duration, Some(2000));
        write_metadata_tags(&path, "DSF 标题", "DSF 歌手", "DSF 专辑").unwrap();
        write_lyric_tag(&path, "[00:01.00]dsf").unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert_eq!(tags.name, "DSF 标题");
        assert_eq!(tags.singer, "DSF 歌手");
        assert_eq!(tags.album_name, "DSF 专辑");
        assert_eq!(tags.lyric, "[00:01.00]dsf");
        let info2 = crate::core::local_media_extended::read_dsf_info(&path).unwrap();
        assert_eq!(info2.duration, Some(2000));
        let _ = fs::remove_file(path);

        // DFF: FRM8(DSD ) + PROP(SND (FS 44100 / CHNL 2ch)) + DSD 数据（22050 字节/2 声道*8/44100 = 2000ms）。
        let mut prop = Vec::new();
        prop.extend_from_slice(b"SND ");
        prop.extend_from_slice(b"FS  ");
        prop.extend_from_slice(&16u64.to_be_bytes());
        prop.extend_from_slice(&44100u32.to_be_bytes());
        prop.extend_from_slice(b"CHNL");
        prop.extend_from_slice(&22u64.to_be_bytes());
        prop.extend_from_slice(&2u16.to_be_bytes());
        prop.extend_from_slice(&[0u8; 8]);
        let mut body = Vec::new();
        body.extend_from_slice(b"PROP");
        body.extend_from_slice(&((12 + prop.len()) as u64).to_be_bytes());
        body.extend_from_slice(&prop);
        body.extend_from_slice(b"DSD ");
        body.extend_from_slice(&(12u64 + 22050).to_be_bytes());
        body.extend_from_slice(&vec![0u8; 22050]);
        let mut dff = Vec::new();
        dff.extend_from_slice(b"FRM8");
        dff.extend_from_slice(&((4 + body.len()) as u64).to_be_bytes());
        dff.extend_from_slice(b"DSD ");
        dff.extend_from_slice(&body);
        let path = temp_file("song.dff", &dff);
        let info = crate::core::local_media_extended::read_dff_info(&path).unwrap();
        assert_eq!(info.duration, Some(2000));
        write_metadata_tags(&path, "DFF 标题", "DFF 歌手", "DFF 专辑").unwrap();
        write_pic_tag(&path, "").unwrap();
        let tags = read_audio_tags(&path).unwrap();
        assert_eq!(tags.name, "DFF 标题");
        assert_eq!(tags.singer, "DFF 歌手");
        assert_eq!(tags.album_name, "DFF 专辑");
        let info2 = crate::core::local_media_extended::read_dff_info(&path).unwrap();
        assert_eq!(info2.duration, Some(2000));
        let _ = fs::remove_file(path);
    }
}
