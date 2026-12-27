//! 对应原 `src/utils/musicSdk/{kw,kg,tx,wy,mg}/tipSearch.js`：
//! 搜索框联想词获取；酷狗/咪咕复用各自 `createHttpFetch` 的重试与响应信封规则。

use serde_json::{json, Value};

use crate::core::http_request::encode_uri_component;
use crate::core::music::sdk_utils::format_singer_name;
use crate::utils::music_sdk::{
    create_http_fetch_kg, create_http_fetch_mg, loose_eq, template_string, truthy, wy, SdkHttp,
};

pub fn kw(http: &dyn SdkHttp, query: &str) -> Result<Vec<String>, String> {
    let url = format!(
        "https://tips.kuwo.cn/t.s?corp=kuwo&newver=3&p2p=1&notrace=0&c=mbox&w={}&encoding=utf8&rformat=json",
        encode_uri_component(query)
    );
    // 原版把 Referer 放在顶层（request.js 只读取 headers，因此实际不发送该头）；保持调用形态。
    let options = json!({ "Referer": "http://www.kuwo.cn/" });
    let response = http.fetch(&url, &options)?;
    if response.status_code != 200 || !truthy(response.body.get("WORDITEMS")) {
        return Err("请求失败".to_string());
    }
    let items = response
        .body
        .get("WORDITEMS")
        .and_then(Value::as_array)
        .ok_or_else(|| "rawData.map is not a function".to_string())?;
    Ok(items
        .iter()
        .map(|item| template_string(item.get("RELWORD")))
        .collect())
}

pub fn kg(http: &dyn SdkHttp, query: &str) -> Result<Vec<String>, String> {
    let url = format!(
        "https://searchtip.kugou.com/getSearchTip?MusicTipCount=10&keyword={}",
        encode_uri_component(query)
    );
    let options = json!({
        "headers": { "referer": "https://www.kugou.com/" },
    });
    let fetched = create_http_fetch_kg(http, &url, &options)?;
    let data = fetched
        .as_array()
        .ok_or_else(|| "Cannot read properties of undefined (reading '0')".to_string())?;
    let first = data
        .first()
        .ok_or_else(|| "Cannot read properties of undefined (reading 'RecordDatas')".to_string())?;
    let raw = first
        .get("RecordDatas")
        .and_then(Value::as_array)
        .ok_or_else(|| "rawData.map is not a function".to_string())?;
    Ok(raw
        .iter()
        .map(|info| template_string(info.get("HintInfo")))
        .collect())
}

pub fn tx(http: &dyn SdkHttp, query: &str) -> Result<Vec<String>, String> {
    let url = format!(
        "https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg?is_xml=0&format=json&key={}&loginUin=0&hostUin=0&format=json&inCharset=utf8&outCharset=utf-8&notice=0&platform=yqq&needNewCode=0",
        encode_uri_component(query)
    );
    let options = json!({
        "headers": { "Referer": "https://y.qq.com/portal/player.html" },
    });
    let response = http.fetch(&url, &options)?;
    if response.status_code != 200 || !loose_eq(response.body.get("code"), &json!(0)) {
        return Err("请求失败".to_string());
    }
    let raw = response
        .body
        .pointer("/data/song/itemlist")
        .and_then(Value::as_array)
        .ok_or_else(|| "Cannot read properties of undefined (reading 'itemlist')".to_string())?;
    Ok(raw
        .iter()
        .map(|info| {
            format!(
                "{} - {}",
                template_string(info.get("name")),
                template_string(info.get("singer"))
            )
        })
        .collect())
}

pub fn wy(http: &dyn SdkHttp, query: &str) -> Result<Vec<String>, String> {
    let options = json!({
        "method": "post",
        "headers": {
            "referer": "https://music.163.com/",
            "origin": "https://music.163.com/",
        },
        "form": Value::Object(wy::weapi(&json!({ "s": query }))),
    });
    let response = http.fetch("https://music.163.com/weapi/search/suggest/web", &options)?;
    if response.status_code != 200
        || !loose_eq(response.body.get("code"), &json!(200))
    {
        return Err("请求失败".to_string());
    }
    let raw = response
        .body
        .pointer("/result/songs")
        .and_then(Value::as_array)
        .ok_or_else(|| "Cannot read properties of undefined (reading 'songs')".to_string())?;
    Ok(raw
        .iter()
        .map(|info| {
            format!(
                "{} - {}",
                template_string(info.get("name")),
                format_singer_name(info.get("artists"), "name", "、")
            )
        })
        .collect())
}

pub fn mg(http: &dyn SdkHttp, query: &str) -> Result<Vec<String>, String> {
    let url = format!(
        "https://music.migu.cn/v3/api/search/suggest?keyword={}",
        encode_uri_component(query)
    );
    let options = json!({
        "headers": { "referer": "https://music.migu.cn/v3" },
    });
    let fetched = create_http_fetch_mg(http, &url, &options)?;
    let raw = fetched
        .get("songs")
        .and_then(Value::as_array)
        .ok_or_else(|| "rawData.map is not a function".to_string())?;
    Ok(raw
        .iter()
        .map(|info| {
            format!(
                "{} - {}",
                template_string(info.get("name")),
                template_string(info.get("singerName"))
            )
        })
        .collect())
}

pub fn search(http: &dyn SdkHttp, source: &str, query: &str) -> Result<Vec<String>, String> {
    match source {
        "kw" => kw(http, query),
        "kg" => kg(http, query),
        "tx" => tx(http, query),
        "wy" => wy(http, query),
        "mg" => mg(http, query),
        other => Err(format!("unsupported tip search source: {other}")),
    }
}