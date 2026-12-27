//! 对应原版 `utils/localMediaMetadata.ts` 与 `Mylist/MyList/listAction.ts` 的本地歌曲
//! 扫描/元数据读取/本地 MusicInfo 构建部分。
//!
//! 原版通过 `react-native-local-media-metadata`（jaudiotagger）读取元数据，支持
//! mp3/flac/ogg/wav 与 MP4 系列（m4a/mp4/m4b/m4p）、wma、aiff/aif/aifc 等；
//! 这里用纯 Rust 解析常见标签与流信息（扩展格式见 `local_media_extended`），便于桌面单测与 Android 复用。

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{json, Value};

use crate::utils::common::format_play_time2;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalMusicMetadata {
    pub name: String,
    pub singer: String,
    pub album_name: String,
    pub interval: u64,
    pub ext: String,
}

const AUDIO_EXTS: &[&str] = &[
    "mp3", "flac", "ogg", "oga", "opus", "wav", "m4a", "mp4", "aac", "wma", "ape", "amr",
    "mid", "midi", "mka", "3gp", "3gpp", "m3u", "m4b", "m4p", "mp2", "ra", "ac3", "ts", "aif",
    "aiff",
];

/// MetadataEditModal 表单里的时长文案：对应原版 `formatPlayTime2(interval)`。
pub fn format_play_time_for_metadata(seconds: u64) -> String {
    format_play_time2(seconds as f64)
}

pub fn extname(name: &str) -> String {
    match name.rfind('.') {
        Some(idx) if idx > 0 => name[idx + 1..].to_string(),
        _ => String::new(),
    }
}

/// 对应原版 `scanAudioFiles(dirPath)`：当前目录中扩展名属于音频的文件（不递归）。
pub fn scan_audio_files(dir_path: &str) -> Result<Vec<String>, String> {
    let mut files: Vec<String> = Vec::new();
    let entries = fs::read_dir(dir_path).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else { continue };
        if !file_type.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let ext = extname(&name).to_lowercase();
        if AUDIO_EXTS.contains(&ext.as_str()) {
            files.push(entry.path().to_string_lossy().to_string());
        }
    }
    files.sort();
    Ok(files)
}

/// 对应原版 `buildLocalMusicInfoByFilePath`：未读到标签前的占位信息。
pub fn build_local_music_info_by_file_path(path: &str) -> Value {
    let name = Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let (base, ext) = match name.rfind('.') {
        Some(idx) => (name[..idx].to_string(), name[idx + 1..].to_string()),
        None => (String::new(), name.clone()),
    };
    json!({
        "id": path,
        "name": base,
        "singer": "",
        "source": "local",
        "interval": Value::Null,
        "meta": {
            "albumName": "",
            "filePath": path,
            "songId": path,
            "picUrl": "",
            "ext": ext,
        }
    })
}

/// 对应原版 `buildLocalMusicInfo(filePath, metadata)`。
pub fn build_local_music_info(path: &str, metadata: &LocalMusicMetadata) -> Value {
    json!({
        "id": path,
        "name": metadata.name,
        "singer": metadata.singer,
        "source": "local",
        "interval": format_play_time2(metadata.interval as f64),
        "meta": {
            "albumName": metadata.album_name,
            "filePath": path,
            "songId": path,
            "picUrl": "",
            "ext": metadata.ext,
        }
    })
}

fn read_head(path: &str, max_len: u64) -> Result<(Vec<u8>, u64), String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let total = file.metadata().map(|m| m.len()).unwrap_or(0);
    let take = total.min(max_len) as usize;
    let mut buf = vec![0u8; take];
    let mut read = 0usize;
    while read < take {
        let n = file.read(&mut buf[read..]).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        read += n;
    }
    buf.truncate(read);
    Ok((buf, total))
}

fn read_range(file: &mut fs::File, offset: u64, len: usize) -> Vec<u8> {
    if file.seek(SeekFrom::Start(offset)).is_err() {
        return Vec::new();
    }
    let mut buf = vec![0u8; len];
    let mut read = 0usize;
    while read < len {
        match file.read(&mut buf[read..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => read += n,
        }
    }
    buf.truncate(read);
    buf
}

/// 读取指定音频文件元数据；不支持或无法解析时返回 `None`（对应原版 readMetadata 解析失败）。
pub fn read_metadata(path: &str) -> Option<LocalMusicMetadata> {
    let ext = extname(path).to_lowercase();
    let (head, total) = read_head(path, 1024 * 1024).ok()?;
    let mut meta = match ext.as_str() {
        "mp3" => parse_mp3(path, &head, total)?,
        "flac" => parse_flac(&head)?,
        "ogg" | "oga" | "opus" => parse_ogg(path, &head, total)?,
        "wav" => parse_wav(&head)?,
        // 原版 react-native-local-media-metadata（jaudiotagger）支持 MP4 系列、WMA 与
        // RealMedia（RA/RM，仅读取时长/标题/作者）；aac/ape/amr 无 reader，原版会 reject。
        "m4a" | "mp4" | "m4b" | "m4p" | "wma" | "ra" | "rm" => {
            let info = crate::core::local_media_extended::read_extended(path, &ext).ok()?;
            LocalMusicMetadata {
                name: info.name,
                singer: info.singer,
                album_name: info.album_name,
                interval: info.duration.unwrap_or(0),
                ext: ext.clone(),
            }
        }
        "aif" | "aiff" | "aifc" => {
            let mut info = crate::core::local_media_extended::read_aiff_info(path).ok()?;
            if let Ok(tags) = crate::core::local_media_tags::read_audio_tags(path) {
                if !tags.name.is_empty() { info.name = tags.name; }
                if !tags.singer.is_empty() { info.singer = tags.singer; }
                if !tags.album_name.is_empty() { info.album_name = tags.album_name; }
            }
            LocalMusicMetadata {
                name: info.name,
                singer: info.singer,
                album_name: info.album_name,
                interval: info.duration.unwrap_or(0),
                ext: ext.clone(),
            }
        }
        "dsf" | "dff" => {
            let mut info = if ext == "dsf" {
                crate::core::local_media_extended::read_dsf_info(path).ok()?
            } else {
                crate::core::local_media_extended::read_dff_info(path).ok()?
            };
            if let Ok(tags) = crate::core::local_media_tags::read_audio_tags(path) {
                if !tags.name.is_empty() { info.name = tags.name; }
                if !tags.singer.is_empty() { info.singer = tags.singer; }
                if !tags.album_name.is_empty() { info.album_name = tags.album_name; }
            }
            LocalMusicMetadata {
                name: info.name,
                singer: info.singer,
                album_name: info.album_name,
                interval: info.duration.unwrap_or(0),
                ext: ext.clone(),
            }
        }
        _ => return None,
    };
    meta.ext = ext;
    if meta.name.is_empty() {
        let file_name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let base = match file_name.rfind('.') {
            Some(idx) => file_name[..idx].to_string(),
            None => file_name.clone(),
        };
        meta.name = base;
    }
    Some(meta)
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

fn decode_id3_text(payload: &[u8]) -> String {
    if payload.is_empty() {
        return String::new();
    }
    let encoding = payload[0];
    let body = &payload[1..];
    let text = match encoding {
        1 | 2 => {
            let (be, rest) = if encoding == 1 && body.len() >= 2 && body[0] == 0xff && body[1] == 0xfe {
                (false, &body[2..])
            } else if encoding == 1 && body.len() >= 2 && body[0] == 0xfe && body[1] == 0xff {
                (true, &body[2..])
            } else {
                (encoding == 2, body)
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
                .collect::<String>()
        }
        3 => String::from_utf8_lossy(body)
            .trim_end_matches('\0')
            .to_string(),
        _ => body
            .iter()
            .take_while(|b| **b != 0)
            .map(|b| *b as char)
            .collect::<String>(),
    };
    text.trim_matches('\0').trim().to_string()
}

fn parse_id3v2(head: &[u8]) -> (String, String, String, Option<u64>, usize) {
    let mut title = String::new();
    let mut artist = String::new();
    let mut album = String::new();
    let mut tlen: Option<u64> = None;
    if head.len() < 10 || &head[..3] != b"ID3" {
        return (title, artist, album, tlen, 0);
    }
    let version = head[3];
    let flags = head[5];
    let tag_size = synchsafe_u32(&head[6..10]) as usize;
    let mut pos = 10usize;
    if flags & 0x40 != 0 && version >= 3 {
        if version == 3 && pos + 4 <= head.len() {
            let ext_size = u32::from_be_bytes([head[pos], head[pos + 1], head[pos + 2], head[pos + 3]]) as usize;
            pos += 4 + ext_size;
        } else if version == 4 && pos + 4 <= head.len() {
            let ext_size = synchsafe_u32(&head[pos..pos + 4]) as usize;
            pos += ext_size.max(4);
        }
    }
    let tag_end = (10 + tag_size).min(head.len());
    while pos < tag_end {
        if version == 2 {
            if pos + 6 > tag_end {
                break;
            }
            let id = String::from_utf8_lossy(&head[pos..pos + 3]).to_string();
            let size = ((head[pos + 3] as usize) << 16)
                | ((head[pos + 4] as usize) << 8)
                | head[pos + 5] as usize;
            pos += 6;
            if head[pos..pos.min(tag_end)].first() == Some(&0) {
                break;
            }
            let end = (pos + size).min(tag_end);
            let payload = &head[pos..end];
            match id.as_str() {
                "TT2" => title = decode_id3_text(payload),
                "TP1" => artist = decode_id3_text(payload),
                "TAL" => album = decode_id3_text(payload),
                "TLE" => tlen = decode_id3_text(payload).parse().ok(),
                _ => {}
            }
            pos = end;
        } else {
            if pos + 10 > tag_end {
                break;
            }
            let id = String::from_utf8_lossy(&head[pos..pos + 4]).to_string();
            if id.starts_with('\0') {
                break;
            }
            let size = if version == 4 {
                synchsafe_u32(&head[pos + 4..pos + 8]) as usize
            } else {
                u32::from_be_bytes([head[pos + 4], head[pos + 5], head[pos + 6], head[pos + 7]]) as usize
            };
            pos += 10;
            let end = (pos + size).min(tag_end);
            let payload = &head[pos..end];
            match id.as_str() {
                "TIT2" => title = decode_id3_text(payload),
                "TPE1" => artist = decode_id3_text(payload),
                "TALB" => album = decode_id3_text(payload),
                "TLEN" => tlen = decode_id3_text(payload).parse().ok(),
                _ => {}
            }
            pos = end;
        }
    }
    let consumed = 10 + tag_size + if flags & 0x10 != 0 { 10 } else { 0 };
    (title, artist, album, tlen, consumed)
}

fn parse_id3v1(path: &str, total: u64) -> Option<(String, String, String)> {
    if total < 128 {
        return None;
    }
    let mut file = fs::File::open(path).ok()?;
    let buf = read_range(&mut file, total - 128, 128);
    if buf.len() < 128 || &buf[..3] != b"TAG" {
        return None;
    }
    let text = |range: std::ops::Range<usize>| -> String {
        buf[range]
            .iter()
            .take_while(|b| **b != 0)
            .map(|b| *b as char)
            .collect::<String>()
            .trim()
            .to_string()
    };
    Some((text(3..33), text(33..63), text(63..93)))
}

fn mpeg_bitrate_kbps(version_bits: u8, layer_bits: u8, idx: usize) -> Option<u32> {
    if idx == 0 || idx == 15 {
        return None;
    }
    let layer = match layer_bits {
        3 => 1,
        2 => 2,
        1 => 3,
        _ => return None,
    };
    let table: &[u32] = match (version_bits, layer) {
        (3, 1) => &[0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
        (3, 2) => &[0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
        (3, 3) => &[0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
        (_, 1) => &[0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
        (_, _) => &[0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    };
    table.get(idx).copied().map(|v| {
        if (version_bits != 3) && layer != 1 {
            v
        } else {
            v
        }
    })
}

fn parse_mp3_frame_header(h: &[u8]) -> Option<(u8, u8, u32, u32, usize, usize, usize)> {
    if h.len() < 4 || h[0] != 0xff || (h[1] & 0xe0) != 0xe0 {
        return None;
    }
    let version_bits = (h[1] >> 3) & 0x03;
    let layer_bits = (h[1] >> 1) & 0x03;
    if version_bits == 1 || layer_bits == 0 {
        return None;
    }
    let bitrate_idx = ((h[2] >> 4) & 0x0f) as usize;
    let sample_idx = ((h[2] >> 2) & 0x03) as usize;
    if sample_idx == 3 {
        return None;
    }
    let bitrate = mpeg_bitrate_kbps(version_bits, layer_bits, bitrate_idx)? * 1000;
    let base_rates = [44100u32, 48000, 32000];
    let sample_rate = match version_bits {
        3 => base_rates[sample_idx],
        2 => base_rates[sample_idx] / 2,
        _ => base_rates[sample_idx] / 4,
    };
    let channel_mode = (h[3] >> 6) & 0x03;
    let stereo = channel_mode != 3;
    let layer = match layer_bits {
        3 => 1,
        2 => 2,
        _ => 3,
    };
    let samples = match layer {
        1 => 384,
        2 => 1152,
        _ => if version_bits == 3 { 1152 } else { 576 },
    };
    let side_info = match (version_bits == 3, stereo) {
        (true, true) => 32,
        (true, false) => 17,
        (false, true) => 17,
        (false, false) => 9,
    };
    Some((version_bits, layer_bits, bitrate, sample_rate, samples, side_info, layer))
}

fn parse_mp3(path: &str, head: &[u8], total: u64) -> Option<LocalMusicMetadata> {
    let (mut title, mut artist, mut album, tlen, tag_size) = parse_id3v2(head);
    if title.is_empty() && artist.is_empty() && album.is_empty() {
        if let Some((t, a, al)) = parse_id3v1(path, total) {
            title = t;
            artist = a;
            album = al;
        }
    }
    let mut file = fs::File::open(path).ok()?;
    let audio_probe = if tag_size >= head.len() && tag_size < total as usize {
        read_range(&mut file, tag_size as u64, 256 * 1024)
    } else {
        head[tag_size.min(head.len())..].to_vec()
    };
    let mut interval = tlen.unwrap_or(0);
    let mut found = None;
    for i in 0..audio_probe.len().saturating_sub(4) {
        if let Some(header) = parse_mp3_frame_header(&audio_probe[i..i + 4]) {
            found = Some((i, header));
            break;
        }
    }
    if let Some((frame_off, (_ver, _layer, bitrate, sample_rate, samples, side_info, _))) = found {
        if interval == 0 {
            let xing_off = frame_off + 4 + side_info;
            if xing_off + 12 <= audio_probe.len()
                && (&audio_probe[xing_off..xing_off + 4] == b"Xing"
                    || &audio_probe[xing_off..xing_off + 4] == b"Info")
            {
                let flags = u32::from_be_bytes([
                    audio_probe[xing_off + 4],
                    audio_probe[xing_off + 5],
                    audio_probe[xing_off + 6],
                    audio_probe[xing_off + 7],
                ]);
                if flags & 1 != 0 {
                    let frames = u32::from_be_bytes([
                        audio_probe[xing_off + 8],
                        audio_probe[xing_off + 9],
                        audio_probe[xing_off + 10],
                        audio_probe[xing_off + 11],
                    ]) as f64;
                    interval = (frames * samples as f64 / sample_rate as f64).round() as u64;
                }
            }
            if interval == 0 && bitrate > 0 {
                let has_id3v1 = total >= 128 && {
                    let tail = read_range(&mut file, total - 128, 3);
                    tail == b"TAG"
                };
                let audio_start = if tag_size > 0 && tag_size < total as usize {
                    tag_size as u64
                } else {
                    frame_off as u64
                };
                let audio_bytes = total
                    .saturating_sub(audio_start)
                    .saturating_sub(if has_id3v1 { 128 } else { 0 });
                interval = (audio_bytes as f64 * 8.0 / bitrate as f64).round() as u64;
            }
        }
    }
    if title.is_empty() && artist.is_empty() && album.is_empty() && interval == 0 {
        return None;
    }
    Some(LocalMusicMetadata {
        name: title,
        singer: artist,
        album_name: album,
        interval,
        ext: "mp3".to_string(),
    })
}

fn read_u32_le(data: &[u8]) -> u32 {
    u32::from_le_bytes([data[0], data[1], data[2], data[3]])
}

fn parse_vorbis_comments(data: &[u8], start: usize) -> (String, String, String) {
    let mut title = String::new();
    let mut artist = String::new();
    let mut album = String::new();
    let mut pos = start;
    if pos + 4 > data.len() {
        return (title, artist, album);
    }
    let vendor_len = read_u32_le(&data[pos..pos + 4]) as usize;
    pos = pos.saturating_add(4 + vendor_len);
    if pos + 4 > data.len() {
        return (title, artist, album);
    }
    let count = read_u32_le(&data[pos..pos + 4]) as usize;
    pos += 4;
    for _ in 0..count {
        if pos + 4 > data.len() {
            break;
        }
        let len = read_u32_le(&data[pos..pos + 4]) as usize;
        pos += 4;
        if pos + len > data.len() {
            break;
        }
        let item = String::from_utf8_lossy(&data[pos..pos + len]).to_string();
        pos += len;
        if let Some((key, value)) = item.split_once('=') {
            match key.to_ascii_uppercase().as_str() {
                "TITLE" if title.is_empty() => title = value.to_string(),
                "ARTIST" if artist.is_empty() => artist = value.to_string(),
                "ALBUM" if album.is_empty() => album = value.to_string(),
                _ => {}
            }
        }
    }
    (title, artist, album)
}

fn parse_flac(head: &[u8]) -> Option<LocalMusicMetadata> {
    if head.len() < 4 || &head[..4] != b"fLaC" {
        return None;
    }
    let mut pos = 4usize;
    let mut interval = 0u64;
    let mut title = String::new();
    let mut artist = String::new();
    let mut album = String::new();
    let mut saw_streaminfo = false;
    while pos + 4 <= head.len() {
        let header = head[pos];
        let last = header & 0x80 != 0;
        let block_type = header & 0x7f;
        let len = ((head[pos + 1] as usize) << 16)
            | ((head[pos + 2] as usize) << 8)
            | head[pos + 3] as usize;
        pos += 4;
        if pos + len > head.len() {
            break;
        }
        let block = &head[pos..pos + len];
        match block_type {
            0 if block.len() >= 18 => {
                saw_streaminfo = true;
                let sample_rate = ((block[10] as u32) << 12)
                    | ((block[11] as u32) << 4)
                    | ((block[12] as u32) >> 4);
                let total_samples = (((block[13] & 0x0f) as u64) << 32)
                    | ((block[14] as u64) << 24)
                    | ((block[15] as u64) << 16)
                    | ((block[16] as u64) << 8)
                    | block[17] as u64;
                if sample_rate > 0 {
                    interval = (total_samples as f64 / sample_rate as f64).round() as u64;
                }
            }
            4 => {
                let (t, a, al) = parse_vorbis_comments(block, 0);
                title = t;
                artist = a;
                album = al;
            }
            _ => {}
        }
        pos += len;
        if last {
            break;
        }
    }
    if !saw_streaminfo {
        return None;
    }
    Some(LocalMusicMetadata {
        name: title,
        singer: artist,
        album_name: album,
        interval,
        ext: "flac".to_string(),
    })
}

fn parse_ogg(path: &str, head: &[u8], total: u64) -> Option<LocalMusicMetadata> {
    let id_pos = head.windows(7).position(|w| w == b"\x01vorbis")?;
    if id_pos + 16 > head.len() {
        return None;
    }
    let sample_rate = read_u32_le(&head[id_pos + 12..id_pos + 16]);
    if sample_rate == 0 {
        return None;
    }
    let mut title = String::new();
    let mut artist = String::new();
    let mut album = String::new();
    if let Some(comment_rel) = head[id_pos..].windows(7).position(|w| w == b"\x03vorbis") {
        let (t, a, al) = parse_vorbis_comments(head, id_pos + comment_rel + 7);
        title = t;
        artist = a;
        album = al;
    }
    let mut interval = 0u64;
    if total >= 14 {
        let mut file = fs::File::open(path).ok()?;
        let tail_len = total.min(128 * 1024);
        let tail = read_range(&mut file, total - tail_len, tail_len as usize);
        if let Some(pos) = tail.windows(4).rposition(|w| w == b"OggS") {
            if pos + 14 <= tail.len() {
                let granule = u64::from_le_bytes([
                    tail[pos + 6],
                    tail[pos + 7],
                    tail[pos + 8],
                    tail[pos + 9],
                    tail[pos + 10],
                    tail[pos + 11],
                    tail[pos + 12],
                    tail[pos + 13],
                ]);
                if granule != u64::MAX {
                    interval = (granule as f64 / sample_rate as f64).round() as u64;
                }
            }
        }
    }
    Some(LocalMusicMetadata {
        name: title,
        singer: artist,
        album_name: album,
        interval,
        ext: "ogg".to_string(),
    })
}

fn parse_wav(head: &[u8]) -> Option<LocalMusicMetadata> {
    if head.len() < 12 || &head[..4] != b"RIFF" || &head[8..12] != b"WAVE" {
        return None;
    }
    let mut pos = 12usize;
    let mut byte_rate = 0u32;
    let mut data_size = 0u64;
    let mut title = String::new();
    let mut artist = String::new();
    let mut album = String::new();
    while pos + 8 <= head.len() {
        let id = &head[pos..pos + 4];
        let size = read_u32_le(&head[pos + 4..pos + 8]) as usize;
        pos += 8;
        let end = (pos + size).min(head.len());
        let data = &head[pos..end];
        match id {
            b"fmt " if data.len() >= 12 => {
                byte_rate = read_u32_le(&data[8..12]);
            }
            b"data" => {
                data_size = size as u64;
            }
            b"LIST" if data.len() >= 4 && &data[..4] == b"INFO" => {
                let mut p = 4usize;
                while p + 8 <= data.len() {
                    let sub_id = &data[p..p + 4];
                    let sub_size = read_u32_le(&data[p + 4..p + 8]) as usize;
                    p += 8;
                    let sub_end = (p + sub_size).min(data.len());
                    let text = String::from_utf8_lossy(&data[p..sub_end])
                        .trim_end_matches('\0')
                        .trim()
                        .to_string();
                    match sub_id {
                        b"INAM" => title = text,
                        b"IART" => artist = text,
                        b"IPRD" => album = text,
                        _ => {}
                    }
                    p = sub_end + (sub_size & 1);
                }
            }
            _ => {}
        }
        pos = end + (size & 1);
    }
    let interval = if byte_rate > 0 {
        (data_size as f64 / byte_rate as f64).round() as u64
    } else {
        0
    };
    Some(LocalMusicMetadata {
        name: title,
        singer: artist,
        album_name: album,
        interval,
        ext: "wav".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_file(name: &str, bytes: &[u8]) -> String {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let (stem, ext) = name.rsplit_once('.').unwrap_or((name, "tmp"));
        let path = std::env::temp_dir().join(format!("local_media_{stem}_{stamp}.{ext}"));
        fs::write(&path, bytes).unwrap();
        path.to_string_lossy().to_string()
    }

    fn syncsafe(mut n: u32) -> [u8; 4] {
        let mut out = [0u8; 4];
        for i in (0..4).rev() {
            out[i] = (n & 0x7f) as u8;
            n >>= 7;
        }
        out
    }

    fn id3v23_frame(id: &str, text: &str) -> Vec<u8> {
        let mut payload = vec![3u8];
        payload.extend_from_slice(text.as_bytes());
        let mut out = id.to_string().into_bytes();
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&payload);
        out
    }

    #[test]
    fn reads_mp3_id3v23_tags_and_cbr_duration() {
        let mut bytes = Vec::new();
        let mut frames = Vec::new();
        frames.extend(id3v23_frame("TIT2", "晴天"));
        frames.extend(id3v23_frame("TPE1", "周杰伦"));
        frames.extend(id3v23_frame("TALB", "叶惠美"));
        bytes.extend_from_slice(b"ID3");
        bytes.push(3);
        bytes.push(0);
        bytes.push(0);
        bytes.extend_from_slice(&syncsafe(frames.len() as u32));
        let tag_size = bytes.len() + frames.len();
        bytes.extend_from_slice(&frames);
        // MPEG1 Layer3 128kbps 44.1kHz frame sync
        bytes.extend_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        bytes.resize(tag_size + 16004, 0);
        let path = temp_file("song.mp3", &bytes);
        let meta = read_metadata(&path).unwrap();
        assert_eq!(meta.name, "晴天");
        assert_eq!(meta.singer, "周杰伦");
        assert_eq!(meta.album_name, "叶惠美");
        assert_eq!(meta.ext, "mp3");
        assert_eq!(meta.interval, 1);
        let info = build_local_music_info(&path, &meta);
        assert_eq!(info["source"], "local");
        assert_eq!(info["interval"], "00:01");
        assert_eq!(info["meta"]["filePath"], path);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn reads_flac_streaminfo_and_vorbis_comments() {
        let mut bytes = b"fLaC".to_vec();
        let mut streaminfo = vec![0u8; 34];
        // sample rate 44100 (0xAC44), channels=2, bps=16, total_samples=88200
        let sample_rate: u64 = 44100;
        let total: u64 = 88200;
        let packed: u64 = (sample_rate << 44) | (1u64 << 41) | (15u64 << 36) | total;
        streaminfo[10..18].copy_from_slice(&packed.to_be_bytes());
        bytes.push(0x00); // not last, STREAMINFO
        bytes.extend_from_slice(&[0, 0, 34]);
        bytes.extend_from_slice(&streaminfo);
        let mut vc = Vec::new();
        vc.extend_from_slice(&4u32.to_le_bytes());
        vc.extend_from_slice(b"test");
        vc.extend_from_slice(&3u32.to_le_bytes());
        for item in ["TITLE=夜曲", "ARTIST=周杰伦", "ALBUM=十一月的萧邦"] {
            vc.extend_from_slice(&(item.len() as u32).to_le_bytes());
            vc.extend_from_slice(item.as_bytes());
        }
        bytes.push(0x84); // last, VORBIS_COMMENT
        let len = vc.len() as u32;
        bytes.extend_from_slice(&[(len >> 16) as u8, (len >> 8) as u8, len as u8]);
        bytes.extend_from_slice(&vc);
        let path = temp_file("song.flac", &bytes);
        let meta = read_metadata(&path).unwrap();
        assert_eq!(meta.name, "夜曲");
        assert_eq!(meta.singer, "周杰伦");
        assert_eq!(meta.album_name, "十一月的萧邦");
        assert_eq!(meta.interval, 2);
        assert_eq!(meta.ext, "flac");
        let _ = fs::remove_file(path);
    }

    #[test]
    fn reads_wav_fmt_and_info_tags() {
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&16000u32.to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&32000u32.to_le_bytes());
        bytes.resize(bytes.len() + 32000, 0);
        bytes.extend_from_slice(b"LIST");
        let mut info = b"INFO".to_vec();
        for (id, text) in [("INAM", "Test"), ("IART", "Singer"), ("IPRD", "Album")] {
            info.extend_from_slice(id.as_bytes());
            let mut value = text.as_bytes().to_vec();
            value.push(0);
            info.extend_from_slice(&(value.len() as u32).to_le_bytes());
            info.extend_from_slice(&value);
            if value.len() % 2 == 1 {
                info.push(0);
            }
        }
        bytes.extend_from_slice(&(info.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&info);
        let path = temp_file("song.wav", &bytes);
        let meta = read_metadata(&path).unwrap();
        assert_eq!(meta.name, "Test");
        assert_eq!(meta.singer, "Singer");
        assert_eq!(meta.album_name, "Album");
        assert_eq!(meta.interval, 2);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn read_metadata_dispatches_m4a_and_falls_back_to_file_stem() {
        fn bx(name: &[u8; 4], payload: &[u8]) -> Vec<u8> {
            let mut v = Vec::new();
            v.extend_from_slice(&((8 + payload.len()) as u32).to_be_bytes());
            v.extend_from_slice(name);
            v.extend_from_slice(payload);
            v
        }
        let mut mvhd = vec![0u8; 100];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&3000u32.to_be_bytes());
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&bx(b"ftyp", b"isom\0\0\0\0isommp42"));
        bytes.extend_from_slice(&bx(b"moov", &bx(b"mvhd", &mvhd)));
        let path = temp_file("我的歌.m4a", &bytes);
        let meta = read_metadata(&path).unwrap();
        assert!(meta.name.contains("我的歌"));
        assert!(!meta.name.ends_with(".m4a"));
        assert_eq!(meta.ext, "m4a");
        assert_eq!(meta.interval, 3);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn scan_filters_audio_files_and_builds_placeholder() {
        let dir = std::env::temp_dir().join(format!(
            "local_media_scan_{}",
            SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.mp3"), b"x").unwrap();
        fs::write(dir.join("b.flac"), b"x").unwrap();
        fs::write(dir.join("c.txt"), b"x").unwrap();
        fs::write(dir.join("d.OGG"), b"x").unwrap();
        let files = scan_audio_files(dir.to_str().unwrap()).unwrap();
        assert_eq!(files.len(), 3);
        assert!(files[0].ends_with("a.mp3"));
        assert!(files[1].ends_with("b.flac"));
        assert!(files[2].ends_with("d.OGG"));
        let built = build_local_music_info_by_file_path("/music/My Song.mp3");
        assert_eq!(built["id"], "/music/My Song.mp3");
        assert_eq!(built["name"], "My Song");
        assert_eq!(built["meta"]["ext"], "mp3");
        let _ = fs::remove_dir_all(&dir);
    }
}
