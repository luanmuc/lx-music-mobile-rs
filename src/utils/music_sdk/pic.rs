//! 对应原 `src/utils/musicSdk/{kw,kg,tx,wy,mg,au}/pic.js` 与各平台 `index.js`
//! 的 `getPic` / `getMusicDetailPageUrl`：内置封面地址回退与歌曲详情页链接。

use serde_json::{json, Value};

use crate::utils::js::{js_string, js_truthy, utf16_len};
use crate::utils::music_sdk::music_info::{mg_get_music_info, wy_get_music_info};
use crate::utils::music_sdk::{strict_ne_zero, template_string, truthy, SdkHttp};

fn kw(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    let songmid = template_string(song_info.get("songmid"));
    let url = format!(
        "http://artistpicserver.kuwo.cn/pic.web?corp=kuwo&type=rid_pic&pictype=500&size=500&rid={songmid}"
    );
    let response = http.fetch(&url, &json!({}))?;
    let text = match &response.body {
        Value::String(s) => s.clone(),
        Value::Null => "null".to_string(),
        other => js_string(Some(other)),
    };
    if text.starts_with("http") {
        Ok(Value::String(text))
    } else {
        Ok(Value::Null)
    }
}

fn kg(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    let songmid = song_info.get("songmid");
    let is_32 = matches!(songmid, Some(Value::String(s)) if utf16_len(s) == 32);
    let album_audio_id = if is_32 {
        let audio_id = song_info
            .get("audioId")
            .and_then(Value::as_str)
            .ok_or_else(|| "Cannot read properties of undefined (reading 'split')".to_string())?;
        Value::String(audio_id.split('_').next().unwrap_or("").to_string())
    } else {
        songmid.cloned().unwrap_or(Value::Null)
    };
    let resource_name = format!(
        "{} - {}.mp3",
        template_string(song_info.get("singer")),
        template_string(song_info.get("name"))
    );
    let body = json!({
        "appid": 1001,
        "area_code": "1",
        "behavior": "play",
        "clientver": "9020",
        "need_hash_offset": 1,
        "relate": 1,
        "resource": [{
            "album_audio_id": album_audio_id,
            "album_id": song_info.get("albumId").cloned().unwrap_or(Value::Null),
            "hash": song_info.get("hash").cloned().unwrap_or(Value::Null),
            "id": 0,
            "name": resource_name,
            "type": "audio",
        }],
        "token": "",
        "userid": 2626431536u64,
        "vip": 1,
    });
    let options = json!({
        "method": "post",
        "headers": {
            "KG-RC": 1,
            "KG-THash": "expand_search_manager.cpp:852736169:451",
            "User-Agent": "KuGou2012-9020-ExpandSearchManager",
        },
        "body": body,
    });
    let response = http.fetch("http://media.store.kugou.com/v1/get_res_privilege", &options)?;
    let body = &response.body;
    if strict_ne_zero(body.get("error_code")) {
        return Err("图片获取失败".to_string());
    }
    let info = body
        .pointer("/data/0/info")
        .ok_or_else(|| "Cannot read properties of undefined (reading 'info')".to_string())?;
    let imgsize = info.get("imgsize").filter(|v| js_truthy(v));
    if let Some(imgsize) = imgsize {
        let image = info
            .get("image")
            .and_then(Value::as_str)
            .ok_or_else(|| "Cannot read properties of undefined (reading 'replace')".to_string())?;
        let replacement = match imgsize {
            Value::Array(items) => template_string(items.first()),
            Value::String(s) => s
                .chars()
                .next()
                .map(|c| c.to_string())
                .unwrap_or_default(),
            _ => "undefined".to_string(),
        };
        let img = image.replacen("{size}", &replacement, 1);
        if !truthy(Some(&Value::String(img.clone()))) {
            return Err("Pic get failed".to_string());
        }
        Ok(Value::String(img))
    } else {
        let img = info.get("image").cloned().unwrap_or(Value::Null);
        if !truthy(Some(&img)) {
            return Err("Pic get failed".to_string());
        }
        Ok(img)
    }
}

fn tx(song_info: &Value) -> Result<Value, String> {
    let album_id = template_string(song_info.get("albumId"));
    Ok(Value::String(format!(
        "https://y.gtimg.cn/music/photo_new/T002R500x500M000{album_id}.jpg"
    )))
}

fn wy(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    let songmid = template_string(song_info.get("songmid"));
    let info = wy_get_music_info(http, &songmid)?;
    let pic = match info.pointer("/al/picUrl") {
        Some(Value::Null) | None => Value::String(String::new()),
        Some(v) => v.clone(),
    };
    Ok(pic)
}

fn mg(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    let songmid = template_string(song_info.get("songmid"));
    let info = mg_get_music_info(http, &songmid)?
        .ok_or_else(|| "Cannot read properties of undefined (reading 'img')".to_string())?;
    Ok(info.get("img").cloned().unwrap_or(Value::Null))
}

fn au(song_info: &Value) -> Result<Value, String> {
    let pic = song_info
        .get("meta")
        .and_then(|meta| meta.get("picUrl"))
        .filter(|v| js_truthy(v))
        .cloned()
        .unwrap_or(Value::Null);
    Ok(pic)
}

/// 对应原版 `musicSdk[source].getPic(songInfo)`；`null` 表示未取到封面（不作为错误）。
pub fn get_pic(http: &dyn SdkHttp, source: &str, song_info: &Value) -> Result<Value, String> {
    match source {
        "kw" => kw(http, song_info),
        "kg" => kg(http, song_info),
        "tx" => tx(song_info),
        "wy" => wy(http, song_info),
        "mg" => mg(http, song_info),
        "au" => au(song_info),
        other => Err(format!("unsupported pic source: {other}")),
    }
}

/// 对应原版 `musicSdk[source].getMusicDetailPageUrl(songInfo)`。
pub fn get_music_detail_page_url(source: &str, song_info: &Value) -> Result<String, String> {
    let value = |key: &str| template_string(song_info.get(key));
    match source {
        "kw" => Ok(format!(
            "http://www.kuwo.cn/play_detail/{}",
            value("songmid")
        )),
        "kg" => Ok(format!(
            "https://www.kugou.com/song/#hash={}&album_id={}",
            value("hash"),
            value("albumId")
        )),
        "tx" => Ok(format!(
            "https://y.qq.com/n/yqq/song/{}.html",
            value("songmid")
        )),
        "wy" => Ok(format!(
            "https://music.163.com/#/song?id={}",
            value("songmid")
        )),
        "mg" => Ok(format!(
            "http://music.migu.cn/v3/music/song/{}",
            value("copyrightId")
        )),
        "au" => Ok(format!("https://audius.co/tracks/{}", value("id"))),
        other => Err(format!("unsupported detail page source: {other}")),
    }
}