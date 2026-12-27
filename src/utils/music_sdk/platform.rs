//! 对应原 `src/utils/musicSdk/index.js` 的平台目录聚合与 `kw/index.js` 特殊方法：
//! - `allSources` / `searchSources` / `playbackSources`（受 sourceAvailability 开关过滤）；
//! - `sources` 对象与 `init`（当前内置平台均无初始化任务）；
//! - 顶层仅导出酷我 `tipSearch`；
//! - 酷我 `getMusicInfo` / `handleMusicInfo` / `getMusicUrls`。
//!
//! 搜索/跨源查找已在 `mod.rs` 的 `search_music` / `find_music_for_info` 中实现；
//! 封面/详情页链接统一复用 `pic` 模块；榜单与热词已有独立模块。

use serde_json::{json, Map, Value};

use crate::config::source_availability::{
    is_playback_source_enabled, is_search_source_enabled,
};
use crate::utils::js::js_string;
use crate::utils::music_sdk::kw_songlist::format_singer;
use crate::utils::music_sdk::{pic, template_string, tip_search, ALL_SOURCES, SdkHttp};

fn source_entry(id: &str, name: &str) -> Value {
    json!({ "name": name, "id": id })
}

/// 原 `allSources`：完整六平台目录（含默认关闭的 au），顺序 kw→kg→tx→wy→mg→au。
pub fn all_sources() -> Value {
    Value::Array(
        ALL_SOURCES
            .iter()
            .map(|(id, name)| source_entry(id, name))
            .collect(),
    )
}

/// 原 `searchSources = allSources.filter(source => isSearchSourceEnabled(source.id))`。
pub fn search_sources() -> Value {
    Value::Array(
        ALL_SOURCES
            .iter()
            .filter(|(id, _)| is_search_source_enabled(id))
            .map(|(id, name)| source_entry(id, name))
            .collect(),
    )
}

/// 原 `playbackSources = allSources.filter(source => isPlaybackSourceEnabled(source.id))`。
pub fn playback_sources() -> Value {
    Value::Array(
        ALL_SOURCES
            .iter()
            .filter(|(id, _)| is_playback_source_enabled(id))
            .map(|(id, name)| source_entry(id, name))
            .collect(),
    )
}

/// 对应原 `sources` 导出对象的目录字段（`sources` 是旧字段名，等同 `searchSources`）。
pub fn sources_catalog() -> Value {
    let search = search_sources();
    json!({
        "sources": search,
        "searchSources": search_sources(),
        "playbackSources": playback_sources(),
        "allSources": all_sources(),
    })
}

/// 对应原 `init()`：遍历 `searchSources` 调用平台的 `init()` 并 `Promise.all`。
/// 当前六平台 index 均未导出可调用的 `init`（酷我 init 被注释），因此无任务。
pub fn init() -> Result<Vec<Value>, String> {
    Ok(Vec::new())
}

/// 原版顶层仅导出酷我 `tipSearch`（其余平台 import 被注释）。
pub fn tip_search(http: &dyn SdkHttp, query: &str) -> Result<Vec<String>, String> {
    tip_search::kw(http, query)
}

/// 原版 `musicSdk[source].getPic(songInfo)` 聚合入口。
pub fn get_pic(http: &dyn SdkHttp, source: &str, song_info: &Value) -> Result<Value, String> {
    pic::get_pic(http, source, song_info)
}

/// 原版 `musicSdk[source].getMusicDetailPageUrl(songInfo)` 聚合入口。
pub fn get_music_detail_page_url(source: &str, song_info: &Value) -> Result<String, String> {
    pic::get_music_detail_page_url(source, song_info)
}

/// 对应原 `kw/index.js` 的 `getMusicInfo(songInfo)`：
/// GET `http://www.kuwo.cn/api/www/music/musicInfo?mid=${songInfo.songmid}`；
/// 仅当 `body.code === 200` 严格相等时返回 `body.data`，否则以 `body.msg` 报错。
pub fn kw_get_music_info(http: &dyn SdkHttp, song_info: &Value) -> Result<Value, String> {
    let songmid = template_string(song_info.get("songmid"));
    let url = format!("http://www.kuwo.cn/api/www/music/musicInfo?mid={songmid}");
    let response = http.fetch(&url, &json!({}))?;
    let code_is_200 = matches!(
        response.body.get("code"),
        Some(Value::Number(n)) if n.as_f64() == Some(200.0)
    );
    if code_is_200 {
        return response
            .body
            .get("data")
            .cloned()
            .ok_or_else(|| "Cannot read properties of undefined (reading 'name')".to_string());
    }
    let msg = match response.body.get("msg") {
        Some(Value::String(s)) => s.clone(),
        Some(other) => js_string(Some(other)),
        None => "undefined".to_string(),
    };
    Err(msg)
}

/// 对应原 `kw/index.js` 的 `handleMusicInfo(songInfo)`：
/// 拉取 `getMusicInfo` 后写回 `name/singer/img/albumName` 并返回同一个 songInfo。
/// 请求失败时不修改 `song_info`（原版 `.then` 内不会执行）。
pub fn kw_handle_music_info(
    http: &dyn SdkHttp,
    song_info: &mut Value,
) -> Result<Value, String> {
    let info = kw_get_music_info(http, song_info)?;
    let singer = format_singer(&template_string(info.get("artist")));
    let obj = song_info
        .as_object_mut()
        .ok_or_else(|| "Cannot set property 'name' of undefined".to_string())?;
    obj.insert("name".to_string(), info.get("name").cloned().unwrap_or(Value::Null));
    obj.insert("singer".to_string(), Value::String(singer));
    obj.insert("img".to_string(), info.get("pic").cloned().unwrap_or(Value::Null));
    obj.insert(
        "albumName".to_string(),
        info.get("album").cloned().unwrap_or(Value::Null),
    );
    Ok(song_info.clone())
}

/// 对应原 `kw/index.js` 的 `getMusicUrls(musicInfo, cb)`：
/// 遍历 `musicInfo.types`，逐个调用 `getMusicUrl(songId, type.type)`（原版为 `apis('kw')`），
/// 全部成功后将结果按 `info.type` 组装成 `typeUrl` 对象传给回调。
/// Rust 以返回 `Result<Value, String>` 代替回调；任一失败时与原版 `Promise.all` 一样不产出结果。
pub fn kw_get_music_urls<F>(music_info: &Value, mut get_url: F) -> Result<Value, String>
where
    F: FnMut(&str, &str) -> Result<Value, String>,
{
    let song_id = template_string(music_info.get("songmid"));
    let types = music_info
        .get("types")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut urls: Vec<Value> = Vec::with_capacity(types.len());
    for entry in &types {
        let quality_type = template_string(entry.get("type"));
        let info = get_url(&song_id, &quality_type)?;
        urls.push(info);
    }
    let mut type_url: Map<String, Value> = Map::new();
    for info in urls {
        let key = template_string(info.get("type"));
        type_url.insert(key, info.get("url").cloned().unwrap_or(Value::Null));
    }
    Ok(Value::Object(type_url))
}

/// 与原版 `getMusicUrls` 中结果对象的字段约定一致，供调用方组装取链回调结果。
pub fn music_url_info(url_type: &str, url: &str) -> Value {
    json!({ "type": url_type, "url": url })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::music_sdk::tests::MockHttp;

    fn ids(value: &Value) -> Vec<String> {
        value
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn source_catalog_matches_baseline_order_and_availability() {
        assert_eq!(ids(&all_sources()), vec!["kw", "kg", "tx", "wy", "mg", "au"]);
        assert_eq!(ids(&search_sources()), vec!["kw", "kg", "tx", "wy", "mg"]);
        assert_eq!(ids(&playback_sources()), vec!["kw", "kg", "tx", "wy", "mg"]);
        let first = &all_sources()[0];
        assert_eq!(first["name"], "酷我音乐");
        assert_eq!(first["id"], "kw");
        let catalog = sources_catalog();
        assert_eq!(catalog["sources"], catalog["searchSources"]);
        assert_eq!(catalog["allSources"].as_array().unwrap().len(), 6);
        assert!(init().unwrap().is_empty());
    }

    #[test]
    fn kw_get_music_info_strict_code_and_error_message() {
        let http = MockHttp::bodies(vec![json!({
            "code": 200,
            "data": {
                "name": "晴天", "artist": "周杰伦&方文山",
                "pic": "http://pic", "album": "叶惠美"
            }
        })]);
        let mut song = json!({"songmid": "M1", "name": "old", "singer": "old", "img": null, "albumName": null});
        let result = kw_handle_music_info(http.as_ref(), &mut song).unwrap();
        assert_eq!(result["name"], "晴天");
        assert_eq!(result["singer"], "周杰伦、方文山");
        assert_eq!(result["img"], "http://pic");
        assert_eq!(result["albumName"], "叶惠美");
        assert!(http.requests()[0].0.contains("mid=M1"));

        let http = MockHttp::bodies(vec![json!({"code": "200", "msg": "strict failed"})]);
        let song = json!({"songmid": "M1"});
        assert_eq!(kw_get_music_info(http.as_ref(), &song).unwrap_err(), "strict failed");
        assert_eq!(song.get("name"), None);

        let http = MockHttp::bodies(vec![json!({"code": 403, "msg": "forbidden"})]);
        let mut song = json!({"songmid": "M1", "name": "keep"});
        assert_eq!(kw_handle_music_info(http.as_ref(), &mut song).unwrap_err(), "forbidden");
        assert_eq!(song["name"], "keep");
    }

    #[test]
    fn kw_get_music_urls_assembles_type_url_map_and_propagates_errors() {
        let music_info = json!({
            "songmid": 123,
            "types": [
                {"type": "128k", "size": "4M"},
                {"type": "320k", "size": "10M"},
                {"type": "flac", "size": "30M"}
            ]
        });
        let mut calls: Vec<(String, String)> = Vec::new();
        let urls = kw_get_music_urls(&music_info, |song_id, quality| {
            calls.push((song_id.to_string(), quality.to_string()));
            Ok(json!({"type": format!("{quality}-resolved"), "url": format!("http://cdn/{song_id}/{quality}")}))
        })
        .unwrap();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0], ("123".to_string(), "128k".to_string()));
        assert_eq!(urls["128k-resolved"], "http://cdn/123/128k");
        assert_eq!(urls["flac-resolved"], "http://cdn/123/flac");

        let err = kw_get_music_urls(&music_info, |_, quality| {
            if quality == "320k" {
                Err("boom".to_string())
            } else {
                Ok(json!({"type": quality, "url": "u"}))
            }
        })
        .unwrap_err();
        assert_eq!(err, "boom");
    }

    #[test]
    fn top_level_tip_search_and_pic_dispatch() {
        let http = MockHttp::bodies(vec![
            json!({"WORDITEMS": [{"RELWORD": "晴天 周杰伦"}, {"RELWORD": "晴天娃娃"}]}),
        ]);
        assert_eq!(
            tip_search(http.as_ref(), "晴天 周杰伦").unwrap(),
            vec!["晴天 周杰伦".to_string(), "晴天娃娃".to_string()]
        );
        assert_eq!(
            get_music_detail_page_url("kw", &json!({"songmid": "M1"})).unwrap(),
            "http://www.kuwo.cn/play_detail/M1"
        );
        // `get_pic` 中 tx 为同步实现，不触网。
        assert_eq!(
            get_pic(http.as_ref(), "tx", &json!({"albumId": "AL1"})).unwrap(),
            "https://y.gtimg.cn/music/photo_new/T002R500x500M000AL1.jpg"
        );
    }
}