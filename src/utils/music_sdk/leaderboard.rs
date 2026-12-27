//! 对应原 `src/utils/musicSdk/{kw,kg,tx,wy,mg,au}/leaderboard.js`：
//! 六平台榜单目录与单页歌曲列表适配器。

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use regex::Regex;
use serde_json::{json, Map, Value};

use crate::core::http_request::encode_uri_component;
use crate::core::music::sdk_utils::{decode_name, format_singer_name};
use crate::plugins::user_api_crypto::{decode_java_base64, native_aes_decrypt, native_aes_encrypt};
use crate::utils::js::js_truthy;
use crate::utils::music_sdk::au_utils::{fetch_audius, filter_tracks, GENRES};
use crate::utils::music_sdk::music_info::mg_filter_music_info_list;
use crate::utils::music_sdk::wy::weapi;
use crate::utils::music_sdk::wy_music_detail::wy_music_detail_get_list;
use crate::utils::music_sdk::{
    format_play_time, js_parse_int, loose_eq, size_formate, strict_ne_zero, template_string,
    to_md5, SdkHttp,
};

const KW_BOARDS: &[(&str, &str)] = &[
    ("93", "飙升榜"),
    ("17", "新歌榜"),
    ("16", "热歌榜"),
    ("158", "抖音热歌榜"),
    ("292", "铃声榜"),
    ("284", "热评榜"),
    ("290", "ACG新歌榜"),
    ("286", "台湾KKBOX榜"),
    ("279", "冬日暖心榜"),
    ("281", "巴士随身听榜"),
    ("255", "KTV点唱榜"),
    ("280", "家务进行曲榜"),
    ("282", "熬夜修仙榜"),
    ("283", "枕边轻音乐榜"),
    ("278", "古风音乐榜"),
    ("264", "Vlog音乐榜"),
    ("242", "电音榜"),
    ("187", "流行趋势榜"),
    ("204", "现场音乐榜"),
    ("186", "ACG神曲榜"),
    ("185", "最强翻唱榜"),
    ("26", "经典怀旧榜"),
    ("104", "华语榜"),
    ("182", "粤语榜"),
    ("22", "欧美榜"),
    ("184", "韩语榜"),
    ("183", "日语榜"),
    ("145", "会员畅听榜"),
    ("153", "网红新歌榜"),
    ("64", "影视金曲榜"),
    ("176", "DJ嗨歌榜"),
    ("106", "真声音"),
    ("12", "Billboard榜"),
    ("49", "iTunes音乐榜"),
    ("180", "beatport电音榜"),
    ("13", "英国UK榜"),
    ("164", "百大DJ榜"),
    ("246", "YouTube音乐排行榜"),
    ("265", "韩国Genie榜"),
    ("14", "韩国M-net榜"),
    ("8", "香港电台榜"),
    ("15", "日本公信榜"),
    ("151", "腾讯音乐人原创榜"),
];

const KG_BOARDS: &[(&str, &str)] = &[
    ("8888", "TOP500"),
    ("6666", "飙升榜"),
    ("59703", "蜂鸟流行音乐榜"),
    ("52144", "抖音热歌榜"),
    ("52767", "快手热歌榜"),
    ("24971", "DJ热歌榜"),
    ("23784", "网络红歌榜"),
    ("44412", "说唱先锋榜"),
    ("31308", "内地榜"),
    ("33160", "电音榜"),
    ("31313", "香港地区榜"),
    ("51341", "民谣榜"),
    ("54848", "台湾地区榜"),
    ("31310", "欧美榜"),
    ("33162", "ACG新歌榜"),
    ("31311", "韩国榜"),
    ("31312", "日本榜"),
    ("49225", "80后热歌榜"),
    ("49223", "90后热歌榜"),
    ("49224", "00后热歌榜"),
    ("33165", "粤语金曲榜"),
    ("33166", "欧美金曲榜"),
    ("33163", "影视金曲榜"),
    ("51340", "伤感榜"),
    ("35811", "会员专享榜"),
    ("37361", "雷达榜"),
    ("21101", "分享榜"),
    ("46910", "综艺新歌榜"),
    ("30972", "酷狗音乐人原创榜"),
    ("60170", "闽南语榜"),
    ("65234", "儿歌榜"),
    ("4681", "美国BillBoard榜"),
    ("25028", "Beatport电子舞曲榜"),
    ("4680", "英国单曲榜"),
    ("38623", "韩国Melon音乐榜"),
    ("42807", "joox本地热歌榜"),
    ("36107", "小语种热歌榜"),
    ("4673", "日本公信榜"),
    ("46868", "日本SPACE SHOWER榜"),
    ("42808", "KKBOX风云榜"),
    ("60171", "越南语榜"),
    ("60172", "泰语榜"),
    ("59895", "R&B榜"),
    ("59896", "摇滚榜"),
    ("59897", "爵士榜"),
    ("59898", "乡村音乐榜"),
    ("59900", "纯音乐榜"),
    ("59899", "古典榜"),
    ("22603", "5sing音乐榜"),
    ("21335", "繁星音乐榜"),
    ("33161", "古风新歌榜"),
];

const TX_BOARDS: &[(&str, &str)] = &[
    ("4", "流行指数榜"),
    ("26", "热歌榜"),
    ("27", "新歌榜"),
    ("62", "飙升榜"),
    ("58", "说唱榜"),
    ("57", "喜力电音榜"),
    ("28", "网络歌曲榜"),
    ("5", "内地榜"),
    ("3", "欧美榜"),
    ("59", "香港地区榜"),
    ("16", "韩国榜"),
    ("60", "抖快榜"),
    ("29", "影视金曲榜"),
    ("17", "日本榜"),
    ("52", "腾讯音乐人原创榜"),
    ("36", "K歌金曲榜"),
    ("61", "台湾地区榜"),
    ("63", "DJ舞曲榜"),
    ("64", "综艺新歌榜"),
    ("65", "国风热歌榜"),
    ("67", "听歌识曲榜"),
    ("72", "动漫音乐榜"),
    ("73", "游戏音乐榜"),
    ("75", "有声榜"),
    ("131", "校园音乐人排行榜"),
];

const WY_BOARDS: &[(&str, &str)] = &[
    ("19723756", "飙升榜"),
    ("3779629", "新歌榜"),
    ("2884035", "原创榜"),
    ("3778678", "热歌榜"),
    ("991319590", "说唱榜"),
    ("71384707", "古典榜"),
    ("1978921795", "电音榜"),
    ("5453912201", "黑胶VIP爱听榜"),
    ("71385702", "ACG榜"),
    ("745956260", "韩语榜"),
    ("10520166", "国电榜"),
    ("180106", "UK排行榜周榜"),
    ("60198", "美国Billboard榜"),
    ("3812895", "Beatport全球电子舞曲榜"),
    ("21845217", "KTV唛榜"),
    ("60131", "日本Oricon榜"),
    ("2809513713", "欧美热歌榜"),
    ("2809577409", "欧美新歌榜"),
    ("27135204", "法国 NRJ Vos Hits 周榜"),
    ("3001835560", "ACG动画榜"),
    ("3001795926", "ACG游戏榜"),
    ("3001890046", "ACG VOCALOID榜"),
    ("3112516681", "中国新乡村音乐排行榜"),
    ("5059644681", "日语榜"),
    ("5059633707", "摇滚榜"),
    ("5059642708", "国风榜"),
    ("5338990334", "潜力爆款榜"),
    ("5059661515", "民谣榜"),
    ("6688069460", "听歌识曲榜"),
    ("6723173524", "网络热歌榜"),
    ("6732051320", "俄语榜"),
    ("6732014811", "越南语榜"),
    ("6886768100", "中文DJ榜"),
    ("6939992364", "俄罗斯top hit流行音乐榜"),
    ("7095271308", "泰语榜"),
    ("7356827205", "BEAT排行榜"),
    ("7325478166", "编辑推荐榜VOL.44 天才女子摇滚乐队boygenius剖白卑微心迹"),
    ("7603212484", "LOOK直播歌曲榜"),
    ("7775163417", "赏音榜"),
    ("7785123708", "黑胶VIP新歌榜"),
    ("7785066739", "黑胶VIP热歌榜"),
    ("7785091694", "黑胶VIP爱搜榜"),
];

const MG_BOARDS: &[(&str, &str)] = &[
    ("27553319", "新歌榜"),
    ("27186466", "热歌榜"),
    ("27553408", "原创榜"),
    ("75959118", "音乐风向榜"),
    ("76557036", "彩铃分贝榜"),
    ("76557745", "会员臻爱榜"),
    ("23189800", "港台榜"),
    ("23189399", "内地榜"),
    ("19190036", "欧美榜"),
    ("83176390", "国风金曲榜"),
];

fn board_items(source: &str, boards: &[(&str, &str)], include_source: bool) -> Vec<Value> {
    boards
        .iter()
        .map(|(bangid, name)| {
            let mut obj = Map::new();
            obj.insert("id".to_string(), json!(format!("{source}__{bangid}")));
            obj.insert("name".to_string(), json!(name));
            obj.insert("bangid".to_string(), json!(bangid));
            if include_source {
                obj.insert("source".to_string(), json!(source));
            }
            Value::Object(obj)
        })
        .collect()
}

fn au_slug(value: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in value.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

#[derive(Clone, Copy)]
enum AuBoardKind {
    Tracks { time: &'static str },
    Underground,
    Winners { path: &'static str },
    Genre { genre: &'static str },
}

struct AuBoard {
    code: String,
    name: String,
    kind: AuBoardKind,
}

fn au_board_defs() -> Vec<AuBoard> {
    let mut defs = Vec::new();
    for (code, name, time) in [
        ("week_all", "本周热歌榜", "week"),
        ("month_all", "本月热歌榜", "month"),
        ("allTime_all", "历史热歌榜", "allTime"),
    ] {
        defs.push(AuBoard {
            code: code.to_string(),
            name: name.to_string(),
            kind: AuBoardKind::Tracks { time },
        });
    }
    defs.push(AuBoard {
        code: "underground".to_string(),
        name: "地下榜".to_string(),
        kind: AuBoardKind::Underground,
    });
    defs.push(AuBoard {
        code: "winners".to_string(),
        name: "优胜单曲榜".to_string(),
        kind: AuBoardKind::Winners {
            path: "/tracks/trending/winners",
        },
    });
    defs.push(AuBoard {
        code: "winners_underground".to_string(),
        name: "地下优胜榜".to_string(),
        kind: AuBoardKind::Winners {
            path: "/tracks/trending/underground/winners",
        },
    });
    for (name, value) in GENRES {
        defs.push(AuBoard {
            code: format!("week_{}", au_slug(value)),
            name: format!("{name}榜"),
            kind: AuBoardKind::Genre { genre: value },
        });
    }
    defs
}

fn au_boards_json() -> Vec<Value> {
    au_board_defs()
        .into_iter()
        .map(|board| {
            json!({
                "id": format!("au__{}", board.code),
                "name": board.name,
                "bangid": board.code,
                "source": "au",
            })
        })
        .collect()
}

/// 对应各平台 `leaderboard.getBoards()`（当前原版全部返回内置静态目录）。
pub fn get_boards(source: &str) -> Result<Value, String> {
    match source {
        "kw" => Ok(json!({"list": board_items("kw", KW_BOARDS, false), "source": "kw"})),
        "kg" => Ok(json!({"list": board_items("kg", KG_BOARDS, false), "source": "kg"})),
        "tx" => Ok(json!({"list": board_items("tx", TX_BOARDS, false), "source": "tx"})),
        "wy" => Ok(json!({"list": board_items("wy", WY_BOARDS, false), "source": "wy"})),
        "mg" => Ok(json!({"list": board_items("mg", MG_BOARDS, true), "source": "mg"})),
        "au" => Ok(json!({"list": au_boards_json(), "source": "au"})),
        other => Err(format!("unsupported leaderboard source: {other}")),
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ============================== KW ==============================

const WBD_AES_KEY: &str = "cFcnPcf6Kb85RC1y3V6M5A==";
const WBD_APP_ID: &str = "y67sprxhhpws";

fn kw_build_param_at(json_data: &Value, time_ms: i64) -> String {
    let json_text = serde_json::to_string(json_data).unwrap_or_default();
    let data_b64 = STANDARD.encode(json_text.as_bytes());
    let encode_data = native_aes_encrypt(&data_b64, WBD_AES_KEY, "", "AES");
    let sign = to_md5(&format!("{WBD_APP_ID}{encode_data}{time_ms}")).to_uppercase();
    format!(
        "data={}&time={}&appId={}&sign={}",
        encode_uri_component(&encode_data),
        time_ms,
        WBD_APP_ID,
        sign
    )
}

fn kw_build_param(json_data: &Value) -> String {
    kw_build_param_at(json_data, now_ms())
}

fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err("URIError".to_string());
            }
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            match (hi, lo) {
                (Some(h), Some(l)) => {
                    out.push(((h << 4) | l) as u8);
                    i += 3;
                }
                _ => return Err("URIError".to_string()),
            }
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "URIError".to_string())
}

fn kw_decode_data(body: &Value) -> Result<Value, String> {
    let body_str = body
        .as_str()
        .ok_or_else(|| "decodeData: body is not a string".to_string())?;
    let decoded = percent_decode(body_str)?;
    let Some(cipher_bytes) = decode_java_base64(&decoded) else {
        return Err("decodeData: invalid base64".to_string());
    };
    let _ = cipher_bytes;
    let plain = native_aes_decrypt(&decoded, WBD_AES_KEY, "", "AES");
    serde_json::from_str(&plain).map_err(|err| format!("decodeData: {err}"))
}

fn kw_quality_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"level:([A-Za-z0-9_]+),bitrate:([0-9]+),format:([A-Za-z0-9_]+),size:([A-Za-z0-9_.]+)")
            .unwrap()
    })
}

fn kw_filter_data(raw_list: &[Value]) -> Result<Vec<Value>, String> {
    let mut list = Vec::new();
    for item in raw_list {
        let n_minfo = item
            .get("n_minfo")
            .and_then(Value::as_str)
            .ok_or_else(|| "n_minfo.split is not a function".to_string())?;
        let mut types: Vec<Value> = Vec::new();
        let mut types_map = Map::new();
        let mut qualitys: HashSet<String> = HashSet::new();
        for entry in n_minfo.split(';') {
            let Some(caps) = kw_quality_regex().captures(entry) else {
                continue;
            };
            let quality = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let size = caps
                .get(4)
                .map(|m| m.as_str().to_uppercase())
                .unwrap_or_default();
            if !qualitys.insert(quality.to_string()) {
                continue;
            }
            let (kind, map_key) = match quality {
                "4000" => ("flac24bit", "flac24bit"),
                "2000" => ("flac", "flac"),
                "320" => ("320k", "320k"),
                "128" => ("128k", "128k"),
                _ => continue,
            };
            types.push(json!({"type": kind, "size": size}));
            let mut entry = Map::new();
            entry.insert("size".to_string(), json!(size));
            types_map.insert(map_key.to_string(), Value::Object(entry));
        }
        types.sort_by_key(|v| match v.get("type").and_then(Value::as_str) {
            Some("flac24bit") => 4,
            Some("flac") => 3,
            Some("320k") => 2,
            Some("128k") => 1,
            _ => 0,
        });

        let singer = match item.get("artist").and_then(Value::as_str) {
            Some(raw) => decode_name(Some(raw)).replace('&', "、"),
            None => String::new(),
        };
        let name = decode_name(item.get("name").and_then(Value::as_str));
        let album_name = decode_name(item.get("album").and_then(Value::as_str));
        let duration = js_parse_int(item.get("duration"));
        let interval = format_play_time(duration.map(|d| json!(d)).as_ref());
        list.push(json!({
            "singer": singer,
            "name": name,
            "albumName": album_name,
            "albumId": item.get("albumId").cloned().unwrap_or(Value::Null),
            "songmid": item.get("id").cloned().unwrap_or(Value::Null),
            "source": "kw",
            "interval": interval,
            "img": item.get("pic").cloned().unwrap_or(Value::Null),
            "lrc": null,
            "otherSource": null,
            "types": types,
            "_types": types_map,
            "typeUrl": {},
        }));
    }
    Ok(list)
}

pub fn kw_get_list(
    http: &dyn SdkHttp,
    bangid: &str,
    page: u32,
) -> Result<Value, String> {
    let mut retry_num = 0i64;
    loop {
        retry_num += 1;
        if retry_num > 3 {
            return Err("try max num".to_string());
        }
        let request_body = json!({
            "uid": "",
            "devId": "",
            "sFrom": "kuwo_sdk",
            "user_type": "AP",
            "carSource": "kwplayercar_ar_6.0.1.0_apk_keluze.apk",
            "id": bangid,
            "pn": page as i64 - 1,
            "rn": 100,
        });
        let url = format!(
            "https://wbd.kuwo.cn/api/bd/bang/bang_info?{}",
            kw_build_param(&request_body)
        );
        let response = http.fetch(&url, &json!({"cache": "default"}))?;
        let raw_data = kw_decode_data(&response.body)?;
        let data = raw_data.get("data");
        let musiclist = data.and_then(|d| d.get("musiclist"));
        let code_ok = raw_data.get("code").map(|v| loose_eq(Some(v), &json!(200))).unwrap_or(false);
        if response.status_code != 200
            || !code_ok
            || !musiclist.map(js_truthy).unwrap_or(false)
        {
            continue;
        }
        let raw_list = musiclist
            .and_then(Value::as_array)
            .ok_or_else(|| "musiclist.map is not a function".to_string())?;
        let list = kw_filter_data(raw_list)?;
        let total = data.and_then(|d| d.get("total"));
        let total_value = match total {
            None | Some(Value::Null) => Value::Null,
            Some(v) => match js_parse_int(Some(v)) {
                Some(n) => json!(n),
                None => Value::Null,
            },
        };
        return Ok(json!({
            "total": total_value,
            "list": list,
            "limit": 100,
            "page": page,
            "source": "kw",
        }));
    }
}

// ============================== KG ==============================

fn kg_filter_data(raw_list: &[Value]) -> Vec<Value> {
    raw_list
        .iter()
        .map(|item| {
            let mut types: Vec<Value> = Vec::new();
            let mut types_map = Map::new();
            let mut add = |quality: &str, size_key: &str, hash_key: &str| {
                if strict_ne_zero(item.get(size_key)) {
                    let size = size_formate(item.get(size_key));
                    let hash = item.get(hash_key).cloned().unwrap_or(Value::Null);
                    types.push(json!({"type": quality, "size": size, "hash": hash}));
                    let mut entry = Map::new();
                    entry.insert("size".to_string(), json!(size));
                    entry.insert("hash".to_string(), hash);
                    types_map.insert(quality.to_string(), Value::Object(entry));
                }
            };
            add("128k", "filesize", "hash");
            add("320k", "320filesize", "320hash");
            add("flac", "sqfilesize", "sqhash");
            add("flac24bit", "filesize_high", "hash_high");
            json!({
                "singer": format_singer_name(item.get("authors"), "author_name", "、"),
                "name": decode_name(item.get("songname").and_then(Value::as_str)),
                "albumName": decode_name(item.get("remark").and_then(Value::as_str)),
                "albumId": item.get("album_id").cloned().unwrap_or(Value::Null),
                "songmid": item.get("audio_id").cloned().unwrap_or(Value::Null),
                "source": "kg",
                "interval": format_play_time(item.get("duration")),
                "img": null,
                "lrc": null,
                "hash": item.get("hash").cloned().unwrap_or(Value::Null),
                "otherSource": null,
                "types": types,
                "_types": types_map,
                "typeUrl": {},
            })
        })
        .collect()
}

pub fn kg_get_list(
    http: &dyn SdkHttp,
    bangid: &str,
    page: u32,
) -> Result<Value, String> {
    let mut retry_num = 0i64;
    loop {
        retry_num += 1;
        if retry_num > 3 {
            return Err("try max num".to_string());
        }
        let url = format!(
            "http://mobilecdnbj.kugou.com/api/v3/rank/song?version=9108&ranktype=1&plat=0&pagesize=100&area_code=1&page={page}&rankid={bangid}&with_res_tag=0&show_portrait_mv=1"
        );
        let response = http.fetch(&url, &json!({}))?;
        let errcode = response.body.get("errcode");
        if !loose_eq_zero(errcode) {
            continue;
        }
        let Some(data) = response.body.get("data") else {
            return Err("Cannot read properties of undefined (reading 'total')".to_string());
        };
        let raw_list = data
            .get("info")
            .and_then(Value::as_array)
            .ok_or_else(|| "info.map is not a function".to_string())?;
        let list = kg_filter_data(raw_list);
        return Ok(json!({
            "total": data.get("total").cloned().unwrap_or(Value::Null),
            "list": list,
            "limit": 100,
            "page": page,
            "source": "kg",
        }));
    }
}

fn loose_eq_zero(value: Option<&Value>) -> bool {
    loose_eq(value, &json!(0))
}

// ============================== TX ==============================

#[derive(Clone)]
struct TxPeriod {
    #[allow(dead_code)]
    name: String,
    #[allow(dead_code)]
    bangid: String,
    period: String,
}

fn tx_periods() -> &'static Mutex<HashMap<String, TxPeriod>> {
    static PERIODS: OnceLock<Mutex<HashMap<String, TxPeriod>>> = OnceLock::new();
    PERIODS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn tx_period_list_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"<i class="play_cover__btn c_tx_link js_icon_play" data-listkey=".+?" data-listname=".+?" data-tid=".+?" data-date=".+?" .+?</i>"#)
            .unwrap()
    })
}

fn tx_period_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"data-listname="(.+?)" data-tid=".*?/(.+?)" data-date="(.+?)" .+?</i>"#).unwrap()
    })
}

fn tx_get_periods(http: &dyn SdkHttp, bangid: &str) -> Result<Option<String>, String> {
    let response = http.fetch(
        "https://c.y.qq.com/node/pc/wk_v15/top.html",
        &json!({}),
    )?;
    let html = response
        .body
        .as_str()
        .ok_or_else(|| "get data failed".to_string())?;
    let items: Vec<&str> = tx_period_list_regex()
        .find_iter(html)
        .map(|m| m.as_str())
        .collect();
    if items.is_empty() {
        return Err("get data failed".to_string());
    }
    {
        let mut periods = tx_periods().lock().unwrap();
        for item in items {
            let Some(caps) = tx_period_regex().captures(item) else {
                continue;
            };
            let name = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let code = caps.get(2).map(|m| m.as_str()).unwrap_or("");
            let period = caps.get(3).map(|m| m.as_str()).unwrap_or("");
            periods.insert(
                code.to_string(),
                TxPeriod {
                    name: name.to_string(),
                    bangid: code.to_string(),
                    period: period.to_string(),
                },
            );
        }
    }
    let period = tx_periods()
        .lock()
        .unwrap()
        .get(bangid)
        .map(|info| info.period.clone());
    Ok(period)
}

fn tx_list_detail_request(
    http: &dyn SdkHttp,
    topid: i64,
    period: Option<&str>,
    limit: i64,
) -> Result<Value, String> {
    let mut param = Map::new();
    param.insert("topid".to_string(), json!(topid));
    param.insert("num".to_string(), json!(limit));
    if let Some(period) = period {
        param.insert("period".to_string(), json!(period));
    }
    let body = json!({
        "toplist": {
            "module": "musicToplist.ToplistInfoServer",
            "method": "GetDetail",
            "param": Value::Object(param),
        },
        "comm": {
            "uin": 0,
            "format": "json",
            "ct": 20,
            "cv": 1859,
        },
    });
    let options = json!({
        "method": "post",
        "headers": {
            "User-Agent": "Mozilla/5.0 (compatible; MSIE 9.0; Windows NT 6.1; WOW64; Trident/5.0)",
        },
        "body": body,
    });
    let response = http.fetch("https://u.y.qq.com/cgi-bin/musicu.fcg", &options)?;
    Ok(response.body)
}

fn tx_filter_data(raw_list: &[Value]) -> Result<Vec<Value>, String> {
    let mut list = Vec::new();
    for item in raw_list {
        let file = item
            .get("file")
            .ok_or_else(|| "Cannot read properties of undefined (reading 'size_128mp3')".to_string())?;
        let mut types: Vec<Value> = Vec::new();
        let mut types_map = Map::new();
        for (size_key, quality) in [
            ("size_128mp3", "128k"),
            ("size_320mp3", "320k"),
            ("size_flac", "flac"),
            ("size_hires", "flac24bit"),
        ] {
            if strict_ne_zero(file.get(size_key)) {
                let size = size_formate(file.get(size_key));
                types.push(json!({"type": quality, "size": size}));
                let mut entry = Map::new();
                entry.insert("size".to_string(), json!(size));
                types_map.insert(quality.to_string(), Value::Object(entry));
            }
        }
        let album = item
            .get("album")
            .ok_or_else(|| "Cannot read properties of undefined (reading 'name')".to_string())?;
        let album_name = album.get("name").cloned().unwrap_or(Value::Null);
        let album_mid = album.get("mid").cloned().unwrap_or(Value::Null);
        let album_name_str = album_name.as_str().unwrap_or("");
        let img = if album_name_str.is_empty() || album_name_str == "空" {
            match item.get("singer").and_then(Value::as_array) {
                Some(singers) if !singers.is_empty() => {
                    let mid = singers[0].get("mid");
                    format!(
                        "https://y.gtimg.cn/music/photo_new/T001R500x500M000{}.jpg",
                        template_string(mid)
                    )
                }
                _ => String::new(),
            }
        } else {
            format!(
                "https://y.gtimg.cn/music/photo_new/T002R500x500M000{}.jpg",
                template_string(Some(&album_mid))
            )
        };
        list.push(json!({
            "singer": format_singer_name(item.get("singer"), "name", "、"),
            "name": item.get("title").cloned().unwrap_or(Value::Null),
            "albumName": album_name,
            "albumId": album_mid,
            "source": "tx",
            "interval": format_play_time(item.get("interval")),
            "songId": item.get("id").cloned().unwrap_or(Value::Null),
            "albumMid": album.get("mid").cloned().unwrap_or(Value::Null),
            "strMediaMid": file.get("media_mid").cloned().unwrap_or(Value::Null),
            "songmid": item.get("mid").cloned().unwrap_or(Value::Null),
            "img": img,
            "lrc": null,
            "otherSource": null,
            "types": types,
            "_types": types_map,
            "typeUrl": {},
        }));
    }
    Ok(list)
}

fn strict_number_eq(value: Option<&Value>, target: f64) -> bool {
    matches!(value, Some(Value::Number(n)) if n.as_f64() == Some(target))
}

pub fn tx_get_list(
    http: &dyn SdkHttp,
    bangid: &str,
    _page: u32,
) -> Result<Value, String> {
    let mut retry_num = 0i64;
    loop {
        retry_num += 1;
        if retry_num > 3 {
            return Err("try max num".to_string());
        }
        let parsed_id = js_parse_int(Some(&json!(bangid))).unwrap_or(0);
        let key = parsed_id.to_string();
        let period = {
            let cached = tx_periods()
                .lock()
                .unwrap()
                .get(&key)
                .map(|info| info.period.clone());
            match cached {
                Some(p) => Some(p),
                None => tx_get_periods(http, &key)?,
            }
        };
        let body = tx_list_detail_request(http, parsed_id, period.as_deref(), 300)?;
        let code_ok = strict_number_eq(body.get("code"), 0.0);
        if !code_ok {
            continue;
        }
        let song_info_list = body
            .pointer("/toplist/data/songInfoList")
            .and_then(Value::as_array)
            .ok_or_else(|| "Cannot read properties of undefined (reading 'length')".to_string())?;
        let list = tx_filter_data(song_info_list)?;
        return Ok(json!({
            "total": song_info_list.len(),
            "list": list,
            "limit": 300,
            "page": 1,
            "source": "tx",
        }));
    }
}

// ============================== WY ==============================

fn wy_get_list(http: &dyn SdkHttp, bangid: &str, page: u32) -> Result<Value, String> {
    let mut retry_num = 0i64;
    loop {
        retry_num += 1;
        if retry_num > 6 {
            return Err("try max num".to_string());
        }
        let response = match http.fetch(
            "https://music.163.com/weapi/v3/playlist/detail",
            &json!({
                "method": "post",
                "form": Value::Object(weapi(&json!({
                    "id": bangid,
                    "n": 100000,
                    "p": 1,
                }))),
            }),
        ) {
            Ok(response) => response,
            Err(_) => continue,
        };
        if response.status_code != 200 || !strict_number_eq(response.body.get("code"), 200.0) {
            continue;
        }
        let Some(track_ids) = response
            .body
            .pointer("/playlist/trackIds")
            .and_then(Value::as_array)
        else {
            continue;
        };
        let ids: Vec<Value> = track_ids
            .iter()
            .map(|track| track.get("id").cloned().unwrap_or(Value::Null))
            .collect();
        let detail = match wy_music_detail_get_list(http, &ids, 0) {
            Ok(detail) => detail,
            Err(err) => {
                if err == "try max num" {
                    return Err(err);
                }
                continue;
            }
        };
        let list = detail
            .get("list")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        return Ok(json!({
            "total": list.len(),
            "list": list,
            "limit": 100000,
            "page": page,
            "source": "wy",
        }));
    }
}

// ============================== MG ==============================

pub fn mg_get_list(
    http: &dyn SdkHttp,
    bangid: &str,
    page: u32,
) -> Result<Value, String> {
    let mut retry_num = 0i64;
    loop {
        retry_num += 1;
        if retry_num > 3 {
            return Err("try max num".to_string());
        }
        let url = format!(
            "https://app.c.nf.migu.cn/MIGUM2.0/v1.0/content/querycontentbyId.do?columnId={bangid}&needAll=0"
        );
        let response = http.fetch(&url, &json!({}))?;
        let code_ok = response.body.get("code").and_then(Value::as_str) == Some("000000");
        if response.status_code != 200 || !code_ok {
            continue;
        }
        let contents = response
            .body
            .pointer("/columnInfo/contents")
            .and_then(Value::as_array)
            .ok_or_else(|| "Cannot read properties of undefined (reading 'map')".to_string())?;
        let raw: Vec<Value> = contents
            .iter()
            .map(|item| item.get("objectInfo").cloned().unwrap_or(Value::Null))
            .collect();
        let list = mg_filter_music_info_list(&raw);
        return Ok(json!({
            "total": list.len(),
            "list": list,
            "limit": 200,
            "page": page,
            "source": "mg",
        }));
    }
}

// ============================== AU ==============================

pub fn au_get_list(
    http: &dyn SdkHttp,
    bangid: &str,
    page: u32,
) -> Result<Value, String> {
    let Some(board) = au_board_defs().into_iter().find(|b| b.code == bangid) else {
        return Err("UNKNOWN_BOARD".to_string());
    };
    let limit: u32 = match board.kind {
        AuBoardKind::Winners { .. } => 10,
        _ => 100,
    };
    let mut params: Vec<(&str, Value)> = Vec::new();
    let path: &str = match board.kind {
        AuBoardKind::Winners { path } => path,
        AuBoardKind::Underground => {
            params.push(("limit", json!(100)));
            "/tracks/trending/underground"
        }
        AuBoardKind::Genre { genre } => {
            params.push(("time", json!("week")));
            params.push(("genre", json!(genre)));
            params.push(("limit", json!(100)));
            "/tracks/trending"
        }
        AuBoardKind::Tracks { time } => {
            params.push(("time", json!(time)));
            params.push(("limit", json!(100)));
            "/tracks/trending"
        }
    };
    let data = fetch_audius(http, path, &params, 0)?;
    let list = filter_tracks(Some(&data));
    Ok(json!({
        "total": list.len(),
        "list": list,
        "limit": limit,
        "page": page,
        "source": "au",
    }))
}

/// 对应 `musicSdk[source].leaderboard.getList(bangid, page)`。
pub fn get_list(
    http: &dyn SdkHttp,
    source: &str,
    bangid: &str,
    page: u32,
) -> Result<Value, String> {
    match source {
        "kw" => kw_get_list(http, bangid, page),
        "kg" => kg_get_list(http, bangid, page),
        "tx" => tx_get_list(http, bangid, page),
        "wy" => wy_get_list(http, bangid, page),
        "mg" => mg_get_list(http, bangid, page),
        "au" => au_get_list(http, bangid, page),
        other => Err(format!("unsupported leaderboard source: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::music_sdk::tests::{ok_response, MockHttp};

    #[test]
    fn boards_catalog_counts_and_shapes() {
        for (source, count, include_source) in [
            ("kw", 43usize, false),
            ("kg", 51, false),
            ("tx", 25, false),
            ("wy", 42, false),
            ("mg", 10, true),
            ("au", 18, true),
        ] {
            let result = get_boards(source).unwrap();
            assert_eq!(result["source"], source);
            let list = result["list"].as_array().unwrap();
            assert_eq!(list.len(), count, "{source}");
            let first = &list[0];
            assert!(first["id"].as_str().unwrap().starts_with(&format!("{source}__")));
            assert!(first["bangid"].is_string());
            assert!(first["name"].is_string());
            if include_source {
                assert_eq!(first["source"], source);
            } else {
                assert!(first.get("source").is_none());
            }
        }
        assert!(get_boards("xm").is_err());
        let au = get_boards("au").unwrap();
        let list = au["list"].as_array().unwrap();
        assert_eq!(list[0]["id"], "au__week_all");
        assert_eq!(list[3]["id"], "au__underground");
        assert_eq!(list.last().unwrap()["name"], "Trap榜");
        assert_eq!(list.last().unwrap()["bangid"], "week_Trap");
    }

    #[test]
    fn kw_wbd_param_and_list_parse() {
        let request_body = json!({
            "uid": "",
            "devId": "",
            "sFrom": "kuwo_sdk",
            "user_type": "AP",
            "carSource": "kwplayercar_ar_6.0.1.0_apk_keluze.apk",
            "id": "16",
            "pn": 0,
            "rn": 100,
        });
        let param = kw_build_param_at(&request_body, 1700000000000);
        let mut query = HashMap::new();
        for pair in param.split('&') {
            let (k, v) = pair.split_once('=').unwrap();
            query.insert(k.to_string(), v.to_string());
        }
        assert_eq!(query.get("time").unwrap(), "1700000000000");
        assert_eq!(query.get("appId").unwrap(), WBD_APP_ID);
        let data = percent_decode(query.get("data").unwrap()).unwrap();
        let plain = native_aes_decrypt(&data, WBD_AES_KEY, "", "AES");
        let parsed: Value = serde_json::from_str(&plain).unwrap();
        assert_eq!(parsed["id"], "16");
        let expected_sign = to_md5(&format!("{WBD_APP_ID}{data}1700000000000")).to_uppercase();
        assert_eq!(query.get("sign").unwrap(), &expected_sign);

        let raw_response = json!({
            "code": 200,
            "data": {
                "total": "2",
                "musiclist": [
                    {
                        "artist": "A&B",
                        "name": "歌名",
                        "album": "专辑",
                        "albumId": 11,
                        "id": 123,
                        "duration": "245",
                        "pic": "http://pic",
                        "n_minfo": "level:standard,bitrate:128,format:mp3,size:1024;level:exhigh,bitrate:320,format:mp3,size:4096;level:hires,bitrate:4000,format:flac,size:20480;level:lossless,bitrate:2000,format:flac,size:8192;bitrate:320,format:mp3,size:9999"
                    }
                ]
            }
        });
        let plain_json = serde_json::to_string(&raw_response).unwrap();
        let encrypted = native_aes_encrypt(
            &STANDARD.encode(plain_json.as_bytes()),
            WBD_AES_KEY,
            "",
            "AES",
        );
        let http = MockHttp::new(vec![ok_response(Value::String(encrypted))]);
        let result = kw_get_list(http.as_ref(), "16", 1).unwrap();
        assert_eq!(result["total"], 2);
        assert_eq!(result["limit"], 100);
        assert_eq!(result["page"], 1);
        assert_eq!(result["source"], "kw");
        let item = &result["list"][0];
        assert_eq!(item["singer"], "A、B");
        assert_eq!(item["name"], "歌名");
        assert_eq!(item["interval"], "04:05");
        let types: Vec<&str> = item["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["128k", "320k", "flac", "flac24bit"]);
        assert_eq!(item["types"][0]["size"], "1024");
        assert_eq!(item["_types"]["flac24bit"]["size"], "20480");
        let req = &http.requests()[0];
        assert!(req.0.starts_with("https://wbd.kuwo.cn/api/bd/bang/bang_info?data="));
        assert_eq!(req.1, json!({"cache": "default"}));
    }

    #[test]
    fn kg_list_retries_and_parses_strict_qualities() {
        let http = MockHttp::bodies(vec![
            json!({"errcode": 1}),
            json!({
                "errcode": 0,
                "data": {
                    "total": 5,
                    "info": [{
                        "authors": [{"author_name": "酷狗歌手"}],
                        "songname": "测试",
                        "remark": "专辑",
                        "album_id": "a1",
                        "audio_id": 77,
                        "duration": 100,
                        "hash": "h128",
                        "filesize": 1024,
                        "320filesize": 0,
                        "sqfilesize": 4096,
                        "sqhash": "hflac",
                        "filesize_high": 0,
                        "hash_high": "hhi"
                    }]
                }
            }),
        ]);
        let result = kg_get_list(http.as_ref(), "8888", 2).unwrap();
        assert_eq!(result["total"], 5);
        assert_eq!(result["page"], 2);
        let item = &result["list"][0];
        assert_eq!(item["singer"], "酷狗歌手");
        assert_eq!(item["name"], "测试");
        assert_eq!(item["interval"], "01:40");
        let types: Vec<&str> = item["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["128k", "flac"]);
        assert_eq!(item["_types"]["flac"]["hash"], "hflac");
        assert_eq!(http.requests().len(), 2);
        assert!(http.requests()[0].0.contains("rankid=8888"));
        assert!(http.requests()[0].0.contains("page=2"));
        assert!(http.requests()[0].0.contains("pagesize=100"));
    }

    #[test]
    fn tx_list_uses_cached_period_and_reverses_result_page_to_one() {
        let html = r#"<i class="play_cover__btn c_tx_link js_icon_play" data-listkey="a" data-listname="2026第52周" data-tid="qq/99901" data-date="2026-12-25" ></i>"#;
        let detail = json!({
            "code": 0,
            "toplist": {
                "data": {
                    "songInfoList": [{
                        "singer": [{"name": "歌手", "mid": "sm1"}],
                        "title": "标题",
                        "album": {"name": "", "mid": "am1"},
                        "file": {"media_mid": "mm1", "size_128mp3": 1024, "size_320mp3": 0, "size_flac": 4096, "size_hires": 0},
                        "interval": 200,
                        "id": 9001,
                        "mid": "mid1"
                    }]
                }
            }
        });
        let http = MockHttp::bodies(vec![
            json!(html),
            detail.clone(),
            detail,
        ]);
        let result = tx_get_list(http.as_ref(), "99901", 3).unwrap();
        assert_eq!(result["page"], 1);
        assert_eq!(result["limit"], 300);
        assert_eq!(result["total"], 1);
        let item = &result["list"][0];
        assert_eq!(item["singer"], "歌手");
        assert_eq!(item["img"], "https://y.gtimg.cn/music/photo_new/T001R500x500M000sm1.jpg");
        let types: Vec<&str> = item["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["128k", "flac"]);
        let requests = http.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].0, "https://c.y.qq.com/node/pc/wk_v15/top.html");
        let body = &requests[1].1["body"];
        assert_eq!(body["toplist"]["param"]["topid"], 99901);
        assert_eq!(body["toplist"]["param"]["period"], "2026-12-25");
        assert_eq!(body["toplist"]["param"]["num"], 300);
        // 第二次调用命中 periods 缓存，不再请求周期 HTML。
        let result2 = tx_get_list(http.as_ref(), "99901", 1).unwrap();
        assert_eq!(result2["total"], 1);
        let requests2 = http.requests();
        assert_eq!(requests2.len(), 3);
        assert_eq!(requests2[2].0, "https://u.y.qq.com/cgi-bin/musicu.fcg");
    }

    #[test]
    fn wy_list_fetches_playlist_then_song_detail() {
        let playlist = json!({
            "code": 200,
            "playlist": {"trackIds": [{"id": 1}, {"id": 2}]}
        });
        let detail = json!({
            "code": 200,
            "songs": [
                {
                    "id": 1,
                    "name": "第一首",
                    "ar": [{"name": "甲"}],
                    "al": {"id": 10, "name": "专辑A", "picUrl": "http://p1"},
                    "dt": 180000,
                    "h": {"size": 2048},
                    "l": {"size": 1024}
                },
                {
                    "id": 2,
                    "pc": {"ar": "乙", "sn": "第二首", "alb": "专辑B"},
                    "al": {"id": 20},
                    "dt": 60000
                }
            ],
            "privileges": [
                {"id": 1, "maxbr": 999000},
                {"id": 2, "maxbr": 192000}
            ]
        });
        let http = MockHttp::bodies(vec![playlist, detail]);
        let result = wy_get_list(http.as_ref(), "3778678", 1).unwrap();
        assert_eq!(result["total"], 2);
        assert_eq!(result["limit"], 100000);
        let first = &result["list"][0];
        assert_eq!(first["singer"], "甲");
        assert_eq!(first["interval"], "03:00");
        let types: Vec<&str> = first["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["128k", "320k", "flac"]);
        let second = &result["list"][1];
        assert_eq!(second["singer"], "乙");
        assert_eq!(second["name"], "第二首");
        assert_eq!(second["albumName"], "专辑B");
        let requests = http.requests();
        assert_eq!(requests.len(), 2);
        assert!(requests[0].1["form"]["params"].is_string());
        assert!(requests[1].1["form"]["params"].is_string());
    }

    #[test]
    fn mg_list_retries_and_normalizes_objects() {
        let http = MockHttp::bodies(vec![
            json!({"code": "000001"}),
            json!({
                "code": "000000",
                "columnInfo": {
                    "contents": [{
                        "objectInfo": {
                            "songId": "1001",
                            "songName": "咪咕歌",
                            "album": "咪咕专辑",
                            "albumId": "al1",
                            "copyrightId": "c1",
                            "artists": [{"name": "咪咕歌手"}],
                            "length": "03:45",
                            "newRateFormats": [
                                {"formatType": "HQ", "size": "2048"},
                                {"formatType": "SQ", "size": "4096"}
                            ],
                            "albumImgs": [{"img": "http://img"}]
                        }
                    }]
                }
            }),
        ]);
        let result = mg_get_list(http.as_ref(), "27553319", 1).unwrap();
        assert_eq!(result["total"], 1);
        assert_eq!(result["limit"], 200);
        let item = &result["list"][0];
        assert_eq!(item["singer"], "咪咕歌手");
        assert_eq!(item["name"], "咪咕歌");
        assert_eq!(item["interval"], "03:45");
        let types: Vec<&str> = item["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, vec!["320k", "flac"]);
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn au_list_uses_genre_time_params_and_retries_fetch() {
        let track = json!({
            "id": "t1",
            "title": "曲目",
            "duration": 125,
            "is_streamable": true,
            "user": {"name": "作者"},
            "artwork": {"150x150": "http://small", "480x480": "http://big"}
        });
        let http = MockHttp::new(vec![
            Err("net down".to_string()),
            ok_response(json!({"data": [track, track]})),
        ]);
        let result = au_get_list(http.as_ref(), "week_Hip-Hop-Rap", 2).unwrap();
        assert_eq!(result["limit"], 100);
        assert_eq!(result["page"], 2);
        assert_eq!(result["total"], 1);
        let item = &result["list"][0];
        assert_eq!(item["songmid"], "t1");
        assert_eq!(item["name"], "曲目");
        assert_eq!(item["singer"], "作者");
        assert_eq!(item["interval"], "02:05");
        assert_eq!(item["img"], "http://big");
        let requests = http.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(
            requests[0].0,
            "https://api.audius.co/v1/tracks/trending?app_name=LxSource&time=week&genre=Hip-Hop%2FRap&limit=100"
        );
        let winners = MockHttp::bodies(vec![json!({"data": []})]);
        let result = au_get_list(winners.as_ref(), "winners", 1).unwrap();
        assert_eq!(result["limit"], 10);
        assert_eq!(
            winners.requests()[0].0,
            "https://api.audius.co/v1/tracks/trending/winners?app_name=LxSource"
        );
        assert!(au_get_list(winners.as_ref(), "unknown", 1).is_err());
    }
}