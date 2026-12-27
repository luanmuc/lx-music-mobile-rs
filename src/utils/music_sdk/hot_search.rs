//! 对应原 `src/utils/musicSdk/{kw,kg,tx,wy,mg,au}/hotSearch.js`：
//! 各平台热搜词列表获取、状态校验、字段提取与 Audius 标题去重。

use std::collections::HashSet;

use serde_json::{json, Value};

use crate::core::music::sdk_utils::decode_name;
use crate::utils::music_sdk::{
    loose_eq, strict_ne_zero, template_string, truthy, wy, SdkHttp,
};

fn error(source: &str, message: &str) -> Result<Value, String> {
    let _ = source;
    Err(message.to_string())
}

pub fn kw(http: &dyn SdkHttp) -> Result<Value, String> {
    let url = "http://hotword.kuwo.cn/hotword.s?prod=kwplayer_ar_9.3.0.1&corp=kuwo&newver=2&vipver=9.3.0.1&source=kwplayer_ar_9.3.0.1_40.apk&p2p=1&notrace=0&uid=0&plat=kwplayer_ar&rformat=json&encoding=utf8&tabid=1";
    let options = json!({
        "method": "get",
        "headers": {
            "User-Agent": "Dalvik/2.1.0 (Linux; U; Android 9;)",
        },
    });
    let response = http.fetch(url, &options)?;
    let body = &response.body;
    if response.status_code != 200
        || body.get("status").and_then(Value::as_str) != Some("ok")
    {
        return error("kw", "获取热搜词失败");
    }
    let raw_list = body.get("tagvalue").and_then(Value::as_array);
    let list = match raw_list {
        Some(items) => items
            .iter()
            .map(|item| item.get("key").cloned().unwrap_or(Value::Null))
            .collect::<Vec<_>>(),
        None => Vec::new(),
    };
    Ok(json!({ "source": "kw", "list": list }))
}

pub fn kg(http: &dyn SdkHttp) -> Result<Value, String> {
    let url = "http://gateway.kugou.com/api/v3/search/hot_tab?signature=ee44edb9d7155821412d220bcaf509dd&appid=1005&clientver=10026&plat=0";
    let options = json!({
        "method": "get",
        "cache": null,
        "headers": {
            "dfid": "1ssiv93oVqMp27cirf2CvoF1",
            "mid": "156798703528610303473757548878786007104",
            "clienttime": 1584257267,
            "x-router": "msearch.kugou.com",
            "user-agent": "Android9-AndroidPhone-10020-130-0-searchrecommendprotocol-wifi",
            "kg-rc": 1,
        },
    });
    let response = http.fetch(url, &options)?;
    let body = &response.body;
    if response.status_code != 200 || strict_ne_zero(body.get("errcode")) {
        return error("kg", "获取热搜词失败");
    }
    let raw_list = body
        .pointer("/data/list")
        .and_then(Value::as_array)
        .ok_or_else(|| "Cannot read properties of undefined (reading 'forEach')".to_string())?;
    let mut list = Vec::new();
    for item in raw_list {
        let keywords = item
            .get("keywords")
            .and_then(Value::as_array)
            .ok_or_else(|| "Cannot read properties of undefined (reading 'map')".to_string())?;
        for k in keywords {
            let decoded = decode_name(k.get("keyword").and_then(Value::as_str));
            list.push(Value::String(decoded));
        }
    }
    Ok(json!({ "source": "kg", "list": list }))
}

pub fn tx(http: &dyn SdkHttp) -> Result<Value, String> {
    let url = "https://u.y.qq.com/cgi-bin/musicu.fcg";
    let options = json!({
        "method": "post",
        "body": {
            "comm": {
                "ct": "19",
                "cv": "1803",
                "guid": "0",
                "patch": "118",
                "psrf_access_token_expiresAt": 0,
                "psrf_qqaccess_token": "",
                "psrf_qqopenid": "",
                "psrf_qqunionid": "",
                "tmeAppID": "qqmusic",
                "tmeLoginType": 0,
                "uin": "0",
                "wid": "0",
            },
            "hotkey": {
                "method": "GetHotkeyForQQMusicPC",
                "module": "tencent_musicsoso_hotkey.HotkeyService",
                "param": {
                    "search_id": "",
                    "uin": 0,
                },
            },
        },
        "headers": {
            "Referer": "https://y.qq.com/portal/player.html",
        },
    });
    let response = http.fetch(url, &options)?;
    let body = &response.body;
    if response.status_code != 200 || strict_ne_zero(body.get("code")) {
        return error("tx", "获取热搜词失败");
    }
    let raw_list = body
        .pointer("/hotkey/data/vec_hotkey")
        .and_then(Value::as_array)
        .ok_or_else(|| "Cannot read properties of undefined (reading 'map')".to_string())?;
    let list = raw_list
        .iter()
        .map(|item| item.get("query").cloned().unwrap_or(Value::Null))
        .collect::<Vec<_>>();
    Ok(json!({ "source": "tx", "list": list }))
}

pub fn wy(http: &dyn SdkHttp) -> Result<Value, String> {
    let body = wy::eapi_request(
        http,
        "/api/search/chart/detail",
        &json!({ "id": "HOT_SEARCH_SONG#@#" }),
    )?;
    let code_is_200 = matches!(
        body.get("code"),
        Some(Value::Number(n)) if n.as_f64() == Some(200.0)
    );
    if !code_is_200 {
        return error("wy", "获取热搜词失败");
    }
    let raw_list = body
        .pointer("/data/itemList")
        .and_then(Value::as_array)
        .ok_or_else(|| "Cannot read properties of undefined (reading 'map')".to_string())?;
    let list = raw_list
        .iter()
        .map(|item| item.get("searchWord").cloned().unwrap_or(Value::Null))
        .collect::<Vec<_>>();
    Ok(json!({ "source": "wy", "list": list }))
}

pub fn mg(http: &dyn SdkHttp) -> Result<Value, String> {
    let url = "http://jadeite.migu.cn:7090/music_search/v3/search/hotword";
    let options = json!({ "method": "get" });
    let response = http.fetch(url, &options)?;
    let body = &response.body;
    if response.status_code != 200 || body.get("code").and_then(Value::as_str) != Some("000000") {
        return error("mg", "获取热搜词失败");
    }
    let raw_list = body
        .pointer("/data/hotwords")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(|first| first.get("hotwordList"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let list = raw_list
        .iter()
        .filter(|item| loose_eq(item.get("resourceType"), &Value::String("song".to_string())))
        .map(|item| item.get("word").cloned().unwrap_or(Value::Null))
        .collect::<Vec<_>>();
    Ok(json!({ "source": "mg", "list": list }))
}

pub fn au(http: &dyn SdkHttp) -> Result<Value, String> {
    let url = "https://api.audius.co/v1/tracks/trending?app_name=LxSource&limit=20";
    let options = json!({
        "method": "get",
        "headers": { "User-Agent": "LX-Music-Mobile" },
    });
    let response = http.fetch(url, &options)?;
    if response.status_code != 200 {
        return error("au", "获取 Audius 热门失败");
    }
    let data = match response.body.get("data") {
        Some(v) if truthy(Some(v)) => v,
        _ => return Ok(json!({ "source": "au", "list": [] })),
    };
    let items = data
        .as_array()
        .ok_or_else(|| "data is not iterable".to_string())?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut list = Vec::new();
    for track in items {
        let Some(title) = track.get("title") else {
            continue;
        };
        if !truthy(Some(title)) {
            continue;
        }
        let word = template_string(Some(title));
        if seen.contains(&word) {
            continue;
        }
        seen.insert(word.clone());
        list.push(Value::String(word));
    }
    Ok(json!({ "source": "au", "list": list }))
}

/// 对应原版各平台 `hotSearch.getList(retryNum = 0)`；
/// `retry_num > 2` 时在任何请求前直接拒绝。
pub fn get_list_with_retry(
    http: &dyn SdkHttp,
    source: &str,
    retry_num: u32,
) -> Result<Value, String> {
    if retry_num > 2 {
        return Err("try max num".to_string());
    }
    match source {
        "kw" => kw(http),
        "kg" => kg(http),
        "tx" => tx(http),
        "wy" => wy(http),
        "mg" => mg(http),
        "au" => au(http),
        other => Err(format!("unsupported hot search source: {other}")),
    }
}

pub fn get_list(http: &dyn SdkHttp, source: &str) -> Result<Value, String> {
    get_list_with_retry(http, source, 0)
}