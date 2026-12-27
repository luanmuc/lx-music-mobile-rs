//! 对应原 `src/utils/musicSdk/index.js` 中聚合的 `musicSdk[source].songList` 入口：
//! 按源分派六平台歌单 `sortList/getTags/getList/getListDetail` 适配器。

use serde_json::Value;

use crate::utils::music_sdk::{
    au_songlist, kg_songlist, kw_songlist, mg_songlist, tx_songlist, wy_songlist, SdkHttp,
};

/// 原版 `songList.sortList`（静态目录）。
pub fn sort_list(source: &str) -> Option<Value> {
    match source {
        "kw" => Some(kw_songlist::sort_list()),
        "kg" => Some(kg_songlist::sort_list()),
        "tx" => Some(tx_songlist::sort_list()),
        "wy" => Some(wy_songlist::sort_list()),
        "mg" => Some(mg_songlist::sort_list()),
        "au" => Some(au_songlist::sort_list()),
        _ => None,
    }
}

/// 原版 `songList.getTags()`。
pub fn get_tags(http: &dyn SdkHttp, source: &str) -> Result<Value, String> {
    match source {
        "kw" => kw_songlist::get_tags(http),
        "kg" => kg_songlist::get_tags(http, 0),
        "tx" => tx_songlist::get_tags(http),
        "wy" => wy_songlist::get_tags(http),
        "mg" => mg_songlist::get_tags(http),
        "au" => Ok(au_songlist::get_tags()),
        other => Err(format!("unsupported songlist source: {other}")),
    }
}

/// 原版 `songList.getList(sortId, tagId, page)`。
pub fn get_list(
    http: &dyn SdkHttp,
    source: &str,
    sort_id: &str,
    tag_id: &str,
    page: u32,
) -> Result<Value, String> {
    match source {
        "kw" => kw_songlist::get_list(http, sort_id, Some(tag_id), page, 0),
        "kg" => kg_songlist::get_list(http, sort_id, Some(tag_id), page),
        "tx" => tx_songlist::get_list(http, sort_id, Some(tag_id), page, 0),
        "wy" => wy_songlist::get_list(http, sort_id, Some(tag_id), page, 0),
        "mg" => mg_songlist::get_list(http, sort_id, Some(tag_id), page, 0),
        "au" => au_songlist::get_list(http, Some(sort_id), Some(tag_id), page),
        other => Err(format!("unsupported songlist source: {other}")),
    }
}

/// 原版 `songList.getListDetail(id, page)`。
pub fn get_list_detail(
    http: &dyn SdkHttp,
    source: &str,
    id: &str,
    page: u32,
) -> Result<Value, String> {
    match source {
        "kw" => kw_songlist::get_list_detail(http, id, page, 0),
        "kg" => kg_songlist::get_list_detail(http, id, page),
        "tx" => tx_songlist::get_list_detail(http, id, 0),
        "wy" => wy_songlist::get_list_detail(http, id, page, 0),
        "mg" => mg_songlist::get_list_detail(http, id, page, 0),
        "au" => au_songlist::get_list_detail(http, id, page),
        other => Err(format!("unsupported songlist source: {other}")),
    }
}

/// 原版 `songList.search(text, page, limit)`。
pub fn search(
    http: &dyn SdkHttp,
    source: &str,
    text: &str,
    page: u32,
    limit: u32,
) -> Result<Value, String> {
    match source {
        "kw" => kw_songlist::search(http, text, page, limit),
        "kg" => kg_songlist::search(http, text, page, limit),
        "tx" => tx_songlist::search(http, text, page, limit, 0),
        "wy" => wy_songlist::search(http, text, page, limit),
        "mg" => mg_songlist::search(http, text, page, limit),
        "au" => au_songlist::search(http, text, page, limit),
        other => Err(format!("unsupported songlist source: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_lists_and_unknown_sources() {
        assert_eq!(sort_list("kw").unwrap()[0]["tid"], "new");
        assert_eq!(sort_list("kg").unwrap().as_array().unwrap().len(), 5);
        assert_eq!(sort_list("tx").unwrap()[0]["id"], "-1");
        assert_eq!(sort_list("wy").unwrap()[0]["tid"], "hot");
        assert_eq!(sort_list("mg").unwrap()[0]["id"], "15127315");
        assert_eq!(sort_list("au").unwrap()[0]["id"], "week");
        assert!(sort_list("xm").is_none());
        let http = crate::utils::music_sdk::tests::MockHttp::bodies(vec![]);
        assert!(get_tags(http.as_ref(), "xm").is_err());
        assert!(get_list(http.as_ref(), "xm", "", "", 1).is_err());
        assert!(get_list_detail(http.as_ref(), "xm", "1", 1).is_err());
    }
}