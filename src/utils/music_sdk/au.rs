//! 对应原 `src/utils/musicSdk/au/musicSearch.js`：Audius 搜索与旧结构转换。
//! 上游 `source_availability` 默认关闭 au，适配器保留以便开关恢复时直接接回。

use std::collections::HashSet;

use serde_json::{json, Value};

use crate::core::http_request::encode_uri_component;
use crate::utils::js::js_truthy;
use crate::utils::music_sdk::{format_play_time, SdkHttp, AU_DEFAULT_LIMIT};

const AUDIUS_API: &str = "https://api.audius.co/v1";
const APP_NAME: &str = "LxSource";
const MAX_PAGE_LIMIT: u32 = 100;

fn filter_data(raw_data: Option<&Value>) -> Vec<Value> {
    let mut list = Vec::new();
    let mut ids: HashSet<String> = HashSet::new();
    let Some(items) = raw_data.and_then(Value::as_array) else {
        return list;
    };
    for track in items {
        if !track.is_object() {
            continue;
        }
        let Some(id) = track.get("id") else {
            continue;
        };
        if !js_truthy(id) {
            continue;
        }
        let id_key = serde_json::to_string(id).unwrap_or_default();
        if ids.contains(&id_key) {
            continue;
        }
        if track.get("is_streamable") != Some(&Value::Bool(true)) {
            continue;
        }
        ids.insert(id_key);
        let pic_url = track
            .get("artwork")
            .and_then(|artwork| {
                if !js_truthy(artwork) {
                    return None;
                }
                for key in ["480x480", "150x150", "1000x1000"] {
                    if let Some(v) = artwork.get(key) {
                        if js_truthy(v) {
                            return Some(v.clone());
                        }
                    }
                }
                None
            })
            .unwrap_or(Value::Null);
        let singer = match track
            .get("user")
            .and_then(|user| if js_truthy(user) { user.get("name") } else { None })
        {
            Some(v) if js_truthy(v) => v.clone(),
            _ => Value::String(String::new()),
        };
        let interval = match track.get("duration") {
            Some(v) if js_truthy(v) => format_play_time(Some(v)),
            _ => format_play_time(Some(&json!(0))),
        };
        list.push(json!({
            "songmid": id.clone(),
            "name": track.get("title").cloned().unwrap_or(Value::Null),
            "singer": singer,
            "source": "au",
            "albumId": "",
            "albumName": "",
            "interval": interval,
            "lrc": null,
            "img": pic_url,
            "otherSource": null,
            "types": [{"type": "128k", "size": null}, {"type": "320k", "size": null}],
            "_types": {"128k": {"size": null}, "320k": {"size": null}},
            "typeUrl": {},
        }));
    }
    list
}

pub fn search(
    http: &dyn SdkHttp,
    query: &str,
    page: u32,
    limit: Option<u32>,
) -> Result<Value, String> {
    let mut limit = limit.unwrap_or(AU_DEFAULT_LIMIT);
    if limit > MAX_PAGE_LIMIT {
        limit = MAX_PAGE_LIMIT;
    }
    let offset = (page as i64 - 1) * limit as i64;
    let url = format!(
        "{AUDIUS_API}/tracks/search?query={}&app_name={APP_NAME}&limit={}&offset={}",
        encode_uri_component(query),
        limit,
        offset
    );
    let options = json!({
        "method": "get",
        "headers": { "User-Agent": "LX-Music-Mobile" },
    });
    let response = http.fetch(&url, &options)?;
    let data = response
        .body
        .get("data")
        .filter(|v| js_truthy(v))
        .cloned()
        .unwrap_or_else(|| json!([]));
    let list = filter_data(Some(&data));
    let len = list.len() as i64;
    let limit_i64 = limit as i64;
    let total = if len < limit_i64 {
        (page as i64 - 1) * limit_i64 + len
    } else {
        page as i64 * limit_i64 + 1
    };
    let all_page = if len < limit_i64 {
        page
    } else {
        page + 1
    };
    Ok(json!({
        "list": list,
        "allPage": all_page,
        "limit": limit,
        "total": total,
        "source": "au",
    }))
}
