use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value};

use super::*;
use crate::core::http_client::HttpResponse;

pub(crate) fn ok_response(body: Value) -> Result<HttpResponse, String> {
    Ok(HttpResponse {
        headers: Map::new(),
        body,
        status_code: 200,
        status_message: "OK".to_string(),
        url: String::new(),
        ok: true,
    })
}

pub(crate) struct MockHttp {
    responses: Mutex<VecDeque<Result<HttpResponse, String>>>,
    requests: Mutex<Vec<(String, Value)>>,
}

impl MockHttp {
    pub(crate) fn new(responses: Vec<Result<HttpResponse, String>>) -> Arc<Self> {
        Arc::new(Self {
            responses: Mutex::new(responses.into_iter().collect()),
            requests: Mutex::new(Vec::new()),
        })
    }

    pub(crate) fn bodies(bodies: Vec<Value>) -> Arc<Self> {
        Self::new(bodies.into_iter().map(ok_response).collect())
    }

    pub(crate) fn requests(&self) -> Vec<(String, Value)> {
        self.requests.lock().unwrap().clone()
    }
}

impl SdkHttp for MockHttp {
    fn fetch(&self, url: &str, options: &Value) -> Result<HttpResponse, String> {
        self.requests
            .lock()
            .unwrap()
            .push((url.to_string(), options.clone()));
        match self.responses.lock().unwrap().pop_front() {
            Some(result) => result,
            None => Err(format!("unexpected request: {url}")),
        }
    }
}

struct RouterHttp {
    routes: HashMap<&'static str, Value>,
    fail_key: Option<&'static str>,
    requests: Mutex<Vec<(String, Value)>>,
}

impl RouterHttp {
    fn new(routes: HashMap<&'static str, Value>) -> Arc<Self> {
        Arc::new(Self {
            routes,
            fail_key: None,
            requests: Mutex::new(Vec::new()),
        })
    }

    fn failing(routes: HashMap<&'static str, Value>, key: &'static str) -> Arc<Self> {
        Arc::new(Self {
            routes,
            fail_key: Some(key),
            requests: Mutex::new(Vec::new()),
        })
    }

    fn requests(&self) -> Vec<(String, Value)> {
        self.requests.lock().unwrap().clone()
    }
}

impl SdkHttp for RouterHttp {
    fn fetch(&self, url: &str, options: &Value) -> Result<HttpResponse, String> {
        self.requests
            .lock()
            .unwrap()
            .push((url.to_string(), options.clone()));
        if let Some(key) = self.fail_key {
            if url.contains(key) {
                return Err("boom".to_string());
            }
        }
        for (key, body) in &self.routes {
            if url.contains(key) {
                return ok_response(body.clone());
            }
        }
        Err(format!("unexpected request: {url}"))
    }
}

fn empty_routes() -> HashMap<&'static str, Value> {
    let mut routes = HashMap::new();
    routes.insert(
        "search.kuwo.cn",
        json!({"TOTAL": "0", "SHOW": "1", "abslist": []}),
    );
    routes.insert(
        "songsearch.kugou.com",
        json!({"error_code": 0, "data": {"lists": [], "total": 0}}),
    );
    routes.insert(
        "u.y.qq.com",
        json!({
            "code": 0,
            "music.search.SearchCgiService": {
                "code": 0,
                "data": {"body": {"song": {"list": []}}, "meta": {"sum": 0}},
            },
        }),
    );
    routes.insert(
        "interface.music.163.com",
        json!({"code": 200, "data": {"resources": [], "totalCount": 0}}),
    );
    routes.insert(
        "jadeite.migu.cn",
        json!({"code": "000000", "songResultData": {"resultList": [], "totalCount": 0}}),
    );
    routes
}

#[test]
fn kw_search_retries_on_show_zero_and_parses_types() {
    let http = MockHttp::bodies(vec![
        json!({"TOTAL": "2", "SHOW": "0", "abslist": []}),
        json!({
            "TOTAL": "2",
            "SHOW": "1",
            "abslist": [
                {
                    "MUSICRID": "MUSIC_123",
                    "N_MINFO": "level:A,bitrate:128,format:mp3,size:3.2mb;level:B,bitrate:320,format:mp3,size:8.0mb",
                    "DURATION": "245",
                    "SONGNAME": "A &amp; B",
                    "ARTIST": "X&amp;Y",
                    "ALBUMID": "9",
                    "ALBUM": "Alb &amp; Z"
                },
                {"MUSICRID": 456, "N_MINFO": "level:A,bitrate:128,format:mp3,size:1mb"},
                {
                    "MUSICRID": "OTHER_77",
                    "N_MINFO": "level:X,bitrate:999,format:mp3,size:1mb",
                    "DURATION": "x",
                    "SONGNAME": "S",
                    "ARTIST": "A&B",
                    "ALBUMID": "",
                    "ALBUM": ""
                }
            ]
        }),
    ]);
    let result = kw::search(&*http, "A B", 1, Some(10)).unwrap();
    let requests = http.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0]
        .0
        .contains("http://search.kuwo.cn/r.s?client=kt&all=A%20B&pn=0&rn=10&uid=794762570"));
    assert!(requests[0].0.contains("rformat=json"));
    let list = result["list"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let first = &list[0];
    assert_eq!(first["name"], "A & B");
    assert_eq!(first["singer"], "X、Y");
    assert_eq!(first["songmid"], "123");
    assert_eq!(first["albumId"], "9");
    assert_eq!(first["albumName"], "Alb & Z");
    assert_eq!(first["interval"], "04:05");
    let types = first["types"].as_array().unwrap();
    assert_eq!(types.len(), 2);
    assert_eq!(types[0]["type"], "320k");
    assert_eq!(types[0]["size"], "8.0mb");
    assert_eq!(types[1]["type"], "128k");
    assert_eq!(first["_types"]["320k"]["size"], "8.0MB");
    assert_eq!(first["_types"]["128k"]["size"], "3.2MB");
    let second = &list[1];
    assert_eq!(second["songmid"], "OTHER_77");
    assert_eq!(second["interval"], "--/--");
    assert_eq!(second["types"], json!([]));
    assert_eq!(result["total"], 2);
    assert_eq!(result["allPage"], 1);
    assert_eq!(result["limit"], 10);
    assert_eq!(result["source"], "kw");
}

#[test]
fn kw_search_retries_missing_n_minfo_and_stops_after_three_attempts() {
    let bodies = vec![
        json!({"TOTAL": "1", "SHOW": "1", "abslist": [{"MUSICRID": "MUSIC_1"}]}),
        json!({"TOTAL": "1", "SHOW": "1", "abslist": [{"MUSICRID": "MUSIC_1"}]}),
        json!({"TOTAL": "1", "SHOW": "1", "abslist": [{"MUSICRID": "MUSIC_1"}]}),
    ];
    let http = MockHttp::bodies(bodies);
    let err = kw::search(&*http, "x", 1, None).unwrap_err();
    assert_eq!(err, "try max num");
    assert_eq!(http.requests().len(), 3);

    let none = kw::handle_result(Some(&json!([{"MUSICRID": "MUSIC_1", "N_MINFO": ""}])));
    assert!(none.is_none());
}

#[test]
fn kg_search_retries_and_flattens_dedupes_groups() {
    let http = MockHttp::bodies(vec![
        json!({"error_code": "0", "data": {"lists": [], "total": 0}}),
        json!({"error_code": 1, "data": {"lists": [], "total": 0}}),
        json!({
            "error_code": 0,
            "data": {
                "total": 42,
                "lists": [
                    {
                        "Audioid": 100,
                        "FileHash": "hash1",
                        "FileSize": 1024,
                        "HQFileSize": 0,
                        "SQFileSize": 2048,
                        "ResFileSize": 4096,
                        "FileHash": "hash1",
                        "HQFileHash": "hq1",
                        "SQFileHash": "sq1",
                        "ResFileHash": "res1",
                        "Singers": [{"name": "A &amp; B"}],
                        "OriSongName": "Song &amp; Name",
                        "Suffix": "flac",
                        "AlbumName": "Alb &amp; X",
                        "AlbumID": "alb1",
                        "Duration": 125,
                        "Grp": [
                            {"Audioid": 200, "FileHash": "hash2", "FileSize": 512, "HQFileSize": 0, "SQFileSize": 0, "ResFileSize": 0, "Singers": [], "OriSongName": "Child", "AlbumName": "", "AlbumID": 2, "Duration": 60},
                            {"Audioid": 100, "FileHash": "hash1", "FileSize": 1, "OriSongName": "Dup", "Singers": [], "Duration": 1}
                        ]
                    }
                ]
            }
        }),
    ]);
    let result = kg::search(&*http, "Song", 1, Some(20)).unwrap();
    let requests = http.requests();
    assert_eq!(requests.len(), 3);
    assert!(requests[2]
        .0
        .starts_with("https://songsearch.kugou.com/song_search_v2?keyword=Song&page=1&pagesize=20&userid=0"));
    let list = result["list"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let first = &list[0];
    assert_eq!(first["name"], "Song & Name flac");
    assert_eq!(first["singer"], "A & B");
    assert_eq!(first["albumName"], "Alb & X");
    assert_eq!(first["albumId"], "alb1");
    assert_eq!(first["songmid"], 100);
    assert_eq!(first["hash"], "hash1");
    assert_eq!(first["interval"], "02:05");
    assert_eq!(first["_interval"], 125);
    let types = first["types"].as_array().unwrap();
    let qualities: Vec<&str> = types.iter().map(|t| t["type"].as_str().unwrap()).collect();
    assert_eq!(qualities, vec!["128k", "flac", "flac24bit"]);
    assert_eq!(types[0]["hash"], "hash1");
    assert_eq!(types[1]["hash"], "sq1");
    assert_eq!(types[2]["hash"], "res1");
    assert_eq!(types[0]["size"], "1.00 KiB");
    assert_eq!(first["_types"]["flac"]["hash"], "sq1");
    let child = &list[1];
    assert_eq!(child["name"], "Child");
    assert_eq!(child["songmid"], 200);
    assert_eq!(child["interval"], "01:00");
    assert_eq!(result["total"], 42);
    assert_eq!(result["allPage"], 3);
    assert_eq!(result["source"], "kg");
}

#[test]
fn kg_search_errors_after_three_failed_attempts() {
    let http = MockHttp::bodies(vec![
        json!({"error_code": 1}),
        json!({"error_code": 1}),
        json!({"error_code": 1}),
    ]);
    assert_eq!(kg::search(&*http, "x", 1, None).unwrap_err(), "try max num");
    assert_eq!(http.requests().len(), 3);
}

#[test]
fn tx_zzc_sign_golden_vector() {
    assert_eq!(
        tx::zzc_sign("hello"),
        "zzcfa14dde89n1iwax0l5rimr0qwjexceiov4daaee8d6"
    );
    let id = tx::get_search_id();
    assert_eq!(id.len(), 37);
    assert!(id.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()));
}

#[test]
fn tx_search_retries_then_parses_song_fields_and_signs_body() {
    let invalid = json!({
        "code": 1,
        "music.search.SearchCgiService": {"code": 0, "data": {"body": {"song": {"list": []}}, "meta": {"sum": 0}}}
    });
    let valid = json!({
        "code": 0,
        "music.search.SearchCgiService": {
            "code": 0,
            "data": {
                "body": {
                    "song": {
                        "list": [
                            {
                                "file": {"media_mid": "mid1", "size_128mp3": 1000, "size_320mp3": 0, "size_flac": 2048, "size_hires": 0},
                                "album": {"name": "专辑", "mid": "alb1"},
                                "singer": [{"name": "A", "mid": "s1"}, {"name": "B", "mid": "s2"}],
                                "title": "标题",
                                "interval": 125,
                                "id": 12345,
                                "mid": "songmid1"
                            },
                            {
                                "file": {"media_mid": "mid2", "size_128mp3": 0, "size_320mp3": 4096, "size_flac": 0, "size_hires": 8192},
                                "album": null,
                                "singer": [{"name": "C", "mid": "s9"}],
                                "title": "无专辑",
                                "interval": 0,
                                "id": 2,
                                "mid": "songmid2"
                            }
                        ]
                    }
                },
                "meta": {"sum": "42"}
            }
        }
    });
    let http = MockHttp::bodies(vec![invalid, valid]);
    let result = tx::search(&*http, "hello", 1, Some(50)).unwrap();
    let requests = http.requests();
    assert_eq!(requests.len(), 2);
    let options = &requests[1].1;
    assert_eq!(options["method"], "post");
    assert_eq!(options["headers"]["User-Agent"], "QQMusic 14090508(android 12)");
    let body = &options["body"];
    assert_eq!(body["comm"]["_channelid"], "0");
    assert_eq!(body["comm"]["psrf_access_token_expiresAt"], 0);
    assert_eq!(body["music.search.SearchCgiService"]["method"], "DoSearchForQQMusicDesktop");
    assert_eq!(body["music.search.SearchCgiService"]["param"]["query"], "hello");
    assert_eq!(body["music.search.SearchCgiService"]["param"]["num_per_page"], 50);
    let expected_sign = tx::zzc_sign(&serde_json::to_string(body).unwrap());
    assert_eq!(
        requests[1].0,
        format!("https://u.y.qq.com/cgi-bin/musics.fcg?sign={expected_sign}")
    );
    let list = result["list"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let first = &list[0];
    assert_eq!(first["name"], "标题");
    assert_eq!(first["singer"], "A、B");
    assert_eq!(first["albumName"], "专辑");
    assert_eq!(first["albumId"], "alb1");
    assert_eq!(first["albumMid"], "alb1");
    assert_eq!(first["songmid"], "songmid1");
    assert_eq!(first["songId"], 12345);
    assert_eq!(first["strMediaMid"], "mid1");
    assert_eq!(first["interval"], "02:05");
    assert_eq!(first["img"], "https://y.gtimg.cn/music/photo_new/T002R500x500M000alb1.jpg");
    let types = first["types"].as_array().unwrap();
    let qualities: Vec<&str> = types.iter().map(|t| t["type"].as_str().unwrap()).collect();
    assert_eq!(qualities, vec!["128k", "flac"]);
    assert_eq!(types[0]["size"], "1000.00 B");
    assert_eq!(types[1]["size"], "2.00 KiB");
    assert_eq!(first["_types"]["flac"]["size"], "2.00 KiB");
    let second = &list[1];
    assert_eq!(second["albumName"], "");
    assert_eq!(second["albumId"], "");
    assert_eq!(second["albumMid"], "");
    assert_eq!(second["interval"], Value::Null);
    assert_eq!(second["img"], "https://y.gtimg.cn/music/photo_new/T001R500x500M000s9.jpg");
    let second_types = second["types"].as_array().unwrap();
    let second_qualities: Vec<&str> = second_types.iter().map(|t| t["type"].as_str().unwrap()).collect();
    assert_eq!(second_qualities, vec!["320k", "flac24bit"]);
    assert_eq!(result["total"], "42");
    assert_eq!(result["allPage"], 1);
    assert_eq!(result["source"], "tx");
}

#[test]
fn tx_search_gives_up_after_six_bad_responses() {
    let bad = json!({"code": 1});
    let http = MockHttp::bodies(vec![bad.clone(), bad.clone(), bad.clone(), bad.clone(), bad.clone(), bad]);
    assert_eq!(tx::search(&*http, "x", 1, None).unwrap_err(), "搜索失败");
    assert_eq!(http.requests().len(), 6);
}

#[test]
fn wy_eapi_golden_vector() {
    let params = wy::eapi(
        "/api/search/song/list/page",
        &json!({
            "keyword": "hello",
            "needCorrect": "1",
            "channel": "typing",
            "offset": 0,
            "scene": "normal",
            "total": true,
            "limit": 30
        }),
    );
    assert_eq!(
        params["params"],
        "74A595527B7A1647174ADDB4F261E92F180F42F921F98E9D338C60DB20AF499CEA90E95FB2FDA117A0B5D8175C2F21E55B8615CD6A3894BEEE6F9BBF26F363675D15CFECE9BF77D884B6234C3CD60E5132DDD6CFE285EC27BA9C8AEEDD9B3A1B90A88C42CB4A057E06AD79D95CCAB560F9334BBD63FF2592BCF559B0413D8CC7D1F1560FC9BEF8FDB7B44700B039F81AAFB520F1A9CC5FC4677D891581AD305330BC8290C737940752A06EA50E3E6FC82B8A03277E3C6D472B87F3E969B9C15B6AA3B102FBE7296AB0DB9EA5C46AD12B"
    );
}

#[test]
fn wy_search_retries_on_non_200_and_parses_privilege_fallthrough() {
    let invalid = json!({"code": 500});
    let valid = json!({
        "code": 200,
        "data": {
            "totalCount": 31,
            "resources": [
                {
                    "baseInfo": {
                        "simpleSongData": {
                            "privilege": {"maxBrLevel": "hires", "maxbr": 999000},
                            "hr": {"size": 4096},
                            "sq": {"size": 2048},
                            "h": {"size": 1024},
                            "l": {"size": 512},
                            "dt": 180000,
                            "al": {"name": "Alb", "id": 77, "picUrl": "http://p"},
                            "ar": [{"name": "甲"}, {"name": "乙"}],
                            "name": "歌",
                            "id": 99
                        }
                    }
                },
                {
                    "baseInfo": {
                        "simpleSongData": {
                            "privilege": {"maxBrLevel": "standard", "maxbr": 320000},
                            "sq": {"size": 2048},
                            "h": {"size": 1024},
                            "l": {"size": 512},
                            "dt": 1000,
                            "al": {"name": "Alb2", "id": 78, "picUrl": "http://p2"},
                            "ar": [{"name": "丙"}],
                            "name": "歌2",
                            "id": 100
                        }
                    }
                }
            ]
        }
    });
    let http = MockHttp::bodies(vec![invalid, valid]);
    let result = wy::search(&*http, "歌", 1, Some(20)).unwrap();
    let requests = http.requests();
    assert_eq!(requests.len(), 2);
    let options = &requests[1].1;
    assert_eq!(options["method"], "post");
    assert_eq!(options["credentials"], "omit");
    assert_eq!(options["cache"], "default");
    assert_eq!(options["headers"]["origin"], "https://music.163.com");
    assert_eq!(options["headers"]["User-Agent"], "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/60.0.3112.90 Safari/537.36");
    assert_eq!(
        requests[1].0,
        "http://interface.music.163.com/eapi/batch"
    );
    let expected_params = wy::eapi(
        "/api/search/song/list/page",
        &json!({
            "keyword": "歌",
            "needCorrect": "1",
            "channel": "typing",
            "offset": 0,
            "scene": "normal",
            "total": true,
            "limit": 20
        }),
    );
    assert_eq!(options["form"]["params"], expected_params["params"]);
    assert!(options["form"]["params"].as_str().unwrap().chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()));
    let list = result["list"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let first = &list[0];
    assert_eq!(first["name"], "歌");
    assert_eq!(first["singer"], "甲、乙");
    assert_eq!(first["albumName"], "Alb");
    assert_eq!(first["albumId"], 77);
    assert_eq!(first["songmid"], 99);
    assert_eq!(first["interval"], "03:00");
    assert_eq!(first["img"], "http://p");
    let types = first["types"].as_array().unwrap();
    let qualities: Vec<&str> = types.iter().map(|t| t["type"].as_str().unwrap()).collect();
    assert_eq!(qualities, vec!["128k", "320k", "flac", "flac24bit"]);
    assert_eq!(types[0]["size"], "512.00 B");
    assert_eq!(types[3]["size"], "4.00 KiB");
    assert_eq!(first["_types"]["flac24bit"]["size"], "4.00 KiB");
    let second = &list[1];
    let second_types = second["types"].as_array().unwrap();
    let second_qualities: Vec<&str> = second_types.iter().map(|t| t["type"].as_str().unwrap()).collect();
    assert_eq!(second_qualities, vec!["128k", "320k"]);
    assert_eq!(result["total"], 31);
    assert_eq!(result["allPage"], 2);
    assert_eq!(result["limit"], 20);
    assert_eq!(result["source"], "wy");
}

#[test]
fn wy_search_gives_up_after_three_failed_attempts() {
    let http = MockHttp::bodies(vec![json!({"code": 1}), json!({"code": 1}), json!({"code": 1})]);
    assert_eq!(wy::search(&*http, "x", 1, None).unwrap_err(), "try max num");
    assert_eq!(http.requests().len(), 3);
}

#[test]
fn mg_signature_golden_vector() {
    assert_eq!(
        mg::create_signature("1700000000000", "hello"),
        (
            "0004d001c8e323f5f4321aad38bfad30".to_string(),
            "963B7AA0D21511ED807EE5846EC87D20".to_string()
        )
    );
}

#[test]
fn mg_search_parses_nested_groups_formats_and_image_prefix() {
    let http = MockHttp::bodies(vec![json!({
        "code": "000000",
        "songResultData": {
            "totalCount": "25",
            "resultList": [
                [
                    {
                        "songId": "s1",
                        "copyrightId": "c1",
                        "name": "A",
                        "album": "Alb",
                        "albumId": "a1",
                        "duration": 200,
                        "singerList": [{"name": "甲"}, {"name": "乙"}],
                        "img3": "",
                        "img2": "/cover.jpg",
                        "lrcUrl": "l",
                        "mrcurl": "m",
                        "trcUrl": "t",
                        "audioFormats": [
                            {"formatType": "PQ", "asize": null, "isize": 1024},
                            {"formatType": "HQ", "asize": 2048, "isize": 1},
                            {"formatType": "SQ", "asize": 4096},
                            {"formatType": "ZQ24", "isize": 8192},
                            {"formatType": "XX", "asize": 10}
                        ]
                    },
                    {"songId": "", "copyrightId": "c2", "name": "Skip"},
                    {"songId": "s3", "copyrightId": "c1", "name": "Dup"}
                ],
                [
                    {
                        "songId": "s4",
                        "copyrightId": "c4",
                        "name": "B",
                        "img1": "https://x/y.jpg",
                        "duration": "61",
                        "audioFormats": []
                    }
                ]
            ]
        }
    })]);
    let result = mg::search(&*http, "hello", 1, Some(20)).unwrap();
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].0.contains("pageSize=20&text=hello&pageNo=1&sort=0&sid=USS"));
    assert!(requests[0].0.contains("searchSwitch=%7B%22song%22%3A1"));
    let headers = &requests[0].1["headers"];
    let timestamp = headers["timestamp"].as_str().unwrap();
    let (sign, device) = mg::create_signature(timestamp, "hello");
    assert_eq!(headers["sign"], sign);
    assert_eq!(headers["deviceId"], device);
    assert_eq!(headers["uiVersion"], "A_music_3.6.1");
    assert_eq!(headers["channel"], "0146921");
    let list = result["list"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    let first = &list[0];
    assert_eq!(first["name"], "A");
    assert_eq!(first["singer"], "甲、乙");
    assert_eq!(first["albumName"], "Alb");
    assert_eq!(first["albumId"], "a1");
    assert_eq!(first["songmid"], "s1");
    assert_eq!(first["copyrightId"], "c1");
    assert_eq!(first["interval"], "03:20");
    assert_eq!(first["img"], "http://d.musicapp.migu.cn/cover.jpg");
    assert_eq!(first["lrcUrl"], "l");
    assert_eq!(first["mrcUrl"], "m");
    assert_eq!(first["trcUrl"], "t");
    let types = first["types"].as_array().unwrap();
    let qualities: Vec<&str> = types.iter().map(|t| t["type"].as_str().unwrap()).collect();
    assert_eq!(qualities, vec!["128k", "320k", "flac", "flac24bit"]);
    assert_eq!(types[0]["size"], "1.00 KiB");
    assert_eq!(types[1]["size"], "2.00 KiB");
    assert_eq!(types[2]["size"], "4.00 KiB");
    assert_eq!(types[3]["size"], "8.00 KiB");
    let second = &list[1];
    assert_eq!(second["img"], "https://x/y.jpg");
    assert_eq!(second["interval"], "01:01");
    assert_eq!(second["singer"], "");
    assert_eq!(result["total"], 25);
    assert_eq!(result["allPage"], 2);
    assert_eq!(result["source"], "mg");
}

#[test]
fn mg_search_reports_api_info_and_does_not_retry() {
    let http = MockHttp::bodies(vec![json!({"code": "400", "info": "签名错误"})]);
    assert_eq!(mg::search(&*http, "x", 1, None).unwrap_err(), "签名错误");
    assert_eq!(http.requests().len(), 1);

    let http = MockHttp::bodies(vec![Value::Null]);
    assert_eq!(mg::search(&*http, "x", 1, None).unwrap_err(), "搜索失败");
}

#[test]
fn au_search_filters_unstreamable_dedupes_and_clamps_limit() {
    let http = MockHttp::bodies(vec![json!({
        "data": [
            {"id": 1, "title": "T1", "user": {"name": "U1"}, "is_streamable": true, "duration": 180, "artwork": {"150x150": "http://p150"}},
            {"id": 1, "title": "Dup", "is_streamable": true, "duration": 10},
            {"id": 2, "title": "T2", "is_streamable": false, "duration": 10},
            {"id": 3, "title": "T3", "is_streamable": true, "duration": 0, "artwork": {}}
        ]
    })]);
    let result = au::search(&*http, "hello", 1, Some(200)).unwrap();
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].0,
        "https://api.audius.co/v1/tracks/search?query=hello&app_name=LxSource&limit=100&offset=0"
    );
    assert_eq!(requests[0].1["headers"]["User-Agent"], "LX-Music-Mobile");
    let list = result["list"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["songmid"], 1);
    assert_eq!(list[0]["name"], "T1");
    assert_eq!(list[0]["singer"], "U1");
    assert_eq!(list[0]["interval"], "03:00");
    assert_eq!(list[0]["img"], "http://p150");
    assert_eq!(list[0]["types"], json!([{"type": "128k", "size": null}, {"type": "320k", "size": null}]));
    assert_eq!(list[1]["img"], Value::Null);
    assert_eq!(list[1]["interval"], "--/--");
    assert_eq!(list[1]["singer"], "");
    assert_eq!(result["total"], 2);
    assert_eq!(result["allPage"], 1);
    assert_eq!(result["limit"], 100);
    assert_eq!(result["source"], "au");

    let full: Vec<Value> = (0..2)
        .map(|i| json!({"id": i + 10, "title": "t", "is_streamable": true}))
        .collect();
    let http_full = MockHttp::bodies(vec![json!({"data": full})]);
    let result_full = au::search(&*http_full, "q", 2, Some(2)).unwrap();
    assert!(http_full.requests()[0].0.contains("limit=2&offset=2"));
    assert_eq!(result_full["total"], 5);
    assert_eq!(result_full["allPage"], 3);
}

#[test]
fn search_music_skips_excluded_and_disabled_sources_and_collects_in_order() {
    let router = RouterHttp::new(empty_routes());
    let http: Arc<dyn SdkHttp> = router.clone();
    let results = search_music(&http, "Song", Some("Singer"), Some("kw"), Some(10));
    let ids: Vec<&str> = results.iter().map(|r| r["source"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["kg", "tx", "wy", "mg"]);
    let requests = router.requests();
    assert_eq!(requests.len(), 4, "kw 被排除且 au 默认关闭");
    assert!(requests.iter().all(|(url, _)| !url.contains("api.audius.co")));
    let kg_url = requests.iter().find(|(u, _)| u.contains("songsearch.kugou.com")).unwrap();
    assert!(kg_url.0.contains("keyword=Song%20Singer&page=1&pagesize=10"));
    let mg_url = requests.iter().find(|(u, _)| u.contains("jadeite.migu.cn")).unwrap();
    assert!(mg_url.0.contains("text=Song%20Singer"));
    let tx_request = requests.iter().find(|(u, _)| u.contains("u.y.qq.com")).unwrap();
    assert_eq!(tx_request.1["body"]["music.search.SearchCgiService"]["param"]["query"], "Song Singer");
    assert_eq!(tx_request.1["body"]["music.search.SearchCgiService"]["param"]["num_per_page"], 10);

    let router2 = RouterHttp::new(empty_routes());
    let http2: Arc<dyn SdkHttp> = router2.clone();
    let all = search_music(&http2, "Song", None, Some("xm"), None);
    let ids2: Vec<&str> = all.iter().map(|r| r["source"].as_str().unwrap()).collect();
    assert_eq!(ids2, vec!["kw", "kg", "tx", "wy", "mg"]);
    assert_eq!(router2.requests().len(), 5);
    let kg_url2 = router2.requests().iter().find(|(u, _)| u.contains("songsearch.kugou.com")).unwrap().0.clone();
    assert!(kg_url2.contains("keyword=Song&page=1&pagesize=25"));
}

#[test]
fn search_music_filters_single_source_failures() {
    let router = RouterHttp::failing(empty_routes(), "songsearch.kugou.com");
    let http: Arc<dyn SdkHttp> = router.clone();
    let results = search_music(&http, "Song", Some("S"), None, Some(5));
    let ids: Vec<&str> = results.iter().map(|r| r["source"].as_str().unwrap()).collect();
    assert_eq!(ids, vec!["kw", "tx", "wy", "mg"]);
    assert_eq!(router.requests().len(), 5);
}

#[test]
fn find_music_for_info_runs_search_then_ranks_candidates() {
    let mut routes = empty_routes();
    routes.insert(
        "songsearch.kugou.com",
        json!({
            "error_code": 0,
            "data": {
                "total": 1,
                "lists": [{
                    "Audioid": 100,
                    "FileHash": "hash1",
                    "FileSize": 1024,
                    "HQFileSize": 0,
                    "SQFileSize": 0,
                    "ResFileSize": 0,
                    "Singers": [{"name": "Singer"}],
                    "OriSongName": "Song",
                    "AlbumName": "Album",
                    "AlbumID": "alb",
                    "Duration": 200
                }]
            }
        }),
    );
    let router = RouterHttp::new(routes);
    let http: Arc<dyn SdkHttp> = router.clone();
    let info = json!({
        "name": "Song",
        "singer": "Singer",
        "albumName": "Album",
        "interval": "03:20",
        "source": "kw"
    });
    let found = find_music_for_info(&http, &info);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["name"], "Song");
    assert_eq!(found[0]["singer"], "Singer");
    assert_eq!(found[0]["source"], "kg");
    assert_eq!(found[0]["songmid"], 100);
    assert_eq!(found[0]["interval"], "03:20");
    assert_eq!(found[0].get("fSinger"), None);
    assert_eq!(router.requests().len(), 4);
}

#[test]
fn parse_int_and_page_helpers_match_js_semantics() {
    assert_eq!(js_parse_int(Some(&json!(" 12.9"))), Some(12));
    assert_eq!(js_parse_int(Some(&json!("abc"))), None);
    assert_eq!(js_parse_int(Some(&json!(3.9))), Some(3));
    assert_eq!(js_parse_int(Some(&json!(true))), None);
    assert_eq!(all_page_value(Some(31), 20), 2);
    assert_eq!(all_page_value(Some(0), 20), 0);
    assert_eq!(all_page_value(None, 20), Value::Null);
    assert_eq!(all_page_of(Some(&json!("31")), 20), 2);
    assert_eq!(all_page_of(Some(&json!("x")), 20), Value::Null);
    assert_eq!(total_json_value(Some(&json!("42"))), 42);
    assert_eq!(total_json_value(Some(&json!(42))), 42);
    assert_eq!(template_string(None), "undefined");
    assert_eq!(template_string(Some(&Value::Null)), "null");
    assert_eq!(strict_ne_zero(Some(&json!(0))), false);
    assert_eq!(strict_ne_zero(None), true);
    assert_eq!(strict_ne_zero(Some(&json!(1))), true);
}


#[test]
fn hot_search_parses_all_sources_and_dedups_audius() {
    let mut routes = HashMap::new();
    routes.insert(
        "hotword.kuwo.cn",
        json!({"status": "ok", "tagvalue": [{"key": "A"}, {"key": "B"}]}),
    );
    routes.insert(
        "gateway.kugou.com/api/v3/search/hot_tab",
        json!({"errcode": 0, "data": {"list": [{"keywords": [{"keyword": "A&amp;B"}, {"keyword": "C"}]}]}}),
    );
    routes.insert(
        "u.y.qq.com",
        json!({"code": 0, "hotkey": {"data": {"vec_hotkey": [{"query": "Q1"}, {"query": "Q2"}]}}}),
    );
    routes.insert(
        "interface.music.163.com",
        json!({"code": 200, "data": {"itemList": [{"searchWord": "W1"}]}}),
    );
    routes.insert(
        "jadeite.migu.cn",
        json!({"code": "000000", "data": {"hotwords": [{"hotwordList": [
            {"resourceType": "song", "word": "M1"},
            {"resourceType": 1, "word": "M2"}
        ]}]}}),
    );
    routes.insert(
        "api.audius.co",
        json!({"data": [{"title": "T1"}, {"title": "T1"}, {"title": ""}, {"title": "T2"}]}),
    );
    let http = RouterHttp::new(routes);
    let kw = super::hot_search::get_list(&*http, "kw").unwrap();
    assert_eq!(kw["source"], "kw");
    assert_eq!(kw["list"], json!(["A", "B"]));
    let kg = super::hot_search::get_list(&*http, "kg").unwrap();
    assert_eq!(kg["list"], json!(["A&B", "C"]));
    let tx = super::hot_search::get_list(&*http, "tx").unwrap();
    assert_eq!(tx["list"], json!(["Q1", "Q2"]));
    let wy = super::hot_search::get_list(&*http, "wy").unwrap();
    assert_eq!(wy["list"], json!(["W1"]));
    let mg = super::hot_search::get_list(&*http, "mg").unwrap();
    assert_eq!(mg["list"], json!(["M1"]));
    let au = super::hot_search::get_list(&*http, "au").unwrap();
    assert_eq!(au["list"], json!(["T1", "T2"]));

    let empty = MockHttp::bodies(vec![json!({"status": "fail"})]);
    assert_eq!(
        super::hot_search::get_list(&*empty, "kw").unwrap_err(),
        "获取热搜词失败"
    );
    let no_request = MockHttp::bodies(vec![]);
    assert_eq!(
        super::hot_search::get_list_with_retry(&*no_request, "kw", 3).unwrap_err(),
        "try max num"
    );
    assert!(no_request.requests().is_empty());
}

#[test]
fn tip_search_parses_all_platforms_and_builds_requests() {
    let mut routes = HashMap::new();
    routes.insert(
        "tips.kuwo.cn",
        json!({"WORDITEMS": [{"RELWORD": "kw1"}, {"RELWORD": "kw2"}]}),
    );
    routes.insert(
        "searchtip.kugou.com",
        json!({"error_code": 0, "data": [{"RecordDatas": [{"HintInfo": "kg1"}]}]}),
    );
    routes.insert(
        "c.y.qq.com",
        json!({"code": 0, "data": {"song": {"itemlist": [{"name": "N", "singer": "S"}]}}}),
    );
    routes.insert(
        "music.163.com/weapi/search/suggest/web",
        json!({"code": 200, "result": {"songs": [{"name": "WY", "artists": [{"name": "A"}, {"name": "B"}]}]}}),
    );
    routes.insert(
        "music.migu.cn/v3/api/search/suggest",
        json!({"code": "000000", "data": {"songs": [{"name": "MG", "singerName": "M"}]}}),
    );
    let http = RouterHttp::new(routes);
    assert_eq!(
        super::tip_search::search(&*http, "kw", "晴天").unwrap(),
        vec!["kw1", "kw2"]
    );
    assert_eq!(
        super::tip_search::search(&*http, "kg", "晴天").unwrap(),
        vec!["kg1"]
    );
    assert_eq!(
        super::tip_search::search(&*http, "tx", "晴天").unwrap(),
        vec!["N - S"]
    );
    assert_eq!(
        super::tip_search::search(&*http, "wy", "晴天").unwrap(),
        vec!["WY - A、B"]
    );
    assert_eq!(
        super::tip_search::search(&*http, "mg", "晴天").unwrap(),
        vec!["MG - M"]
    );
    let requests = http.requests();
    assert!(requests[0].0.contains("w=%E6%99%B4%E5%A4%A9"));
    assert_eq!(requests[0].1["Referer"], "http://www.kuwo.cn/");
    assert!(requests[1].0.contains("keyword=%E6%99%B4%E5%A4%A9"));
    let wy_request = requests
        .iter()
        .find(|(url, _)| url.contains("weapi/search/suggest/web"))
        .unwrap();
    assert!(wy_request.1["form"]["params"].is_string());
    assert!(wy_request.1["form"]["encSecKey"].is_string());
    assert_eq!(wy_request.1["headers"]["referer"], "https://music.163.com/");
}

#[test]
fn create_http_fetch_retries_three_times_and_returns_envelope() {
    let http = MockHttp::bodies(vec![
        json!({"error_code": 1}),
        json!({"error_code": 1}),
        json!({"error_code": 0, "data": {"ok": 1}}),
    ]);
    let result =
        super::create_http_fetch_kg(&*http, "http://example.test/kg", &json!({})).unwrap();
    assert_eq!(result, json!({"ok": 1}));
    let requests = http.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].1["cache"], "default");

    let exhausted = MockHttp::bodies(vec![
        json!({"error_code": 1}),
        json!({"error_code": 1}),
        json!({"error_code": 1}),
        json!({"error_code": 0, "data": {}}),
    ]);
    assert_eq!(
        super::create_http_fetch_kg(&*exhausted, "http://example.test/kg", &json!({})).unwrap_err(),
        "try max num"
    );
    assert_eq!(exhausted.requests().len(), 3);

    let mg = MockHttp::bodies(vec![
        json!({"code": "1"}),
        json!({"code": "000000", "data": {"ok": 2}}),
    ]);
    let result =
        super::create_http_fetch_mg(&*mg, "http://example.test/mg", &json!({})).unwrap();
    assert_eq!(result, json!({"ok": 2}));
    assert_eq!(mg.requests().len(), 2);

    let mg_body = MockHttp::bodies(vec![json!({"returnCode": "000000", "info": "x"})]);
    let result =
        super::create_http_fetch_mg(&*mg_body, "http://example.test/mg", &json!({})).unwrap();
    assert_eq!(result, json!({"returnCode": "000000", "info": "x"}));
}

#[test]
fn kg_music_info_filters_duplicates_and_normalizes_types() {
    let http = MockHttp::bodies(vec![json!({
        "error_code": 0,
        "data": [[{
            "author_name": "A&amp;B",
            "songname": "Song &amp; X",
            "album_info": {"album_name": "Alb", "album_id": "al1"},
            "audio_info": {
                "audio_id": "aid1",
                "hash": "h1",
                "timelength": "245000",
                "filesize": "1048576",
                "filesize_320": "0",
                "filesize_flac": "2097152",
                "hash_flac": "hf1",
                "filesize_high": "0"
            }
        }]]})]);
    let list = super::music_info::kg_get_music_infos(
        &*http,
        &[json!({"hash": "h1"}), json!({"hash": "h2"})],
    )
    .unwrap();
    assert_eq!(list.len(), 1);
    let first = &list[0];
    assert_eq!(first["singer"], "A&B");
    assert_eq!(first["name"], "Song & X");
    assert_eq!(first["albumName"], "Alb");
    assert_eq!(first["albumId"], "al1");
    assert_eq!(first["songmid"], "aid1");
    assert_eq!(first["hash"], "h1");
    assert_eq!(first["interval"], "04:05");
    assert_eq!(first["types"].as_array().unwrap().len(), 2);
    assert_eq!(first["types"][0]["type"], "128k");
    assert_eq!(first["types"][0]["size"], "1.00 MiB");
    assert_eq!(first["types"][0]["hash"], "h1");
    assert_eq!(first["types"][1]["type"], "flac");
    assert_eq!(first["types"][1]["size"], "2.00 MiB");
    assert_eq!(first["types"][1]["hash"], "hf1");
    assert_eq!(first["_types"]["flac"]["hash"], "hf1");
    let requests = http.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].1["method"], "post");
    assert_eq!(requests[0].1["cache"], "default");
    assert_eq!(requests[0].1["headers"]["x-router"], "kmr.service.kugou.com");
    assert_eq!(requests[0].1["body"]["data"][0]["hash"], "h1");
    assert!(requests[0].1["body"]["clienttime"].as_u64().unwrap() > 0);

    let raw = json!([
        {"audio_info": {"audio_id": "x"}, "album_info": {}, "songname": "s", "author_name": "a"},
        {"audio_info": {"audio_id": "x"}, "album_info": {}, "songname": "s", "author_name": "a"},
        null
    ]);
    let filtered = super::music_info::kg_filter_music_info_list(raw.as_array().unwrap());
    assert_eq!(filtered.len(), 1);
}

#[test]
fn tx_music_info_matches_js_comparisons_and_image_rule() {
    let http = MockHttp::bodies(vec![json!({
        "code": 0,
        "req": {"code": 0, "data": {"track_info": {
            "id": 123,
            "mid": "txmid",
            "title": "T",
            "interval": 245,
            "file": {
                "media_mid": "mm",
                "size_128mp3": 1024,
                "size_320mp3": 0,
                "size_flac": "0",
                "size_hires": 0
            },
            "album": {"mid": "albmid", "name": "Alb"},
            "singer": [{"name": "S1"}, {"name": "S2"}]
        }}}
    })]);
    let info = super::music_info::tx_get_music_info(&*http, "txmid")
        .unwrap()
        .unwrap();
    assert_eq!(info["singer"], "S1、S2");
    assert_eq!(info["name"], "T");
    assert_eq!(info["interval"], "04:05");
    assert_eq!(info["songmid"], "txmid");
    assert_eq!(info["strMediaMid"], "mm");
    assert_eq!(info["albumMid"], "albmid");
    assert_eq!(info["img"], "https://y.gtimg.cn/music/photo_new/T002R500x500M000albmid.jpg");
    let types = info["types"].as_array().unwrap();
    assert_eq!(types.len(), 2);
    assert_eq!(types[0]["type"], "128k");
    assert_eq!(types[0]["size"], "1.00 KiB");
    assert_eq!(types[1]["type"], "flac");
    assert_eq!(types[1]["size"], "0 B");
    let requests = http.requests();
    assert_eq!(requests[0].1["body"]["req"]["param"]["song_mid"], "txmid");
    assert_eq!(requests[0].1["headers"]["User-Agent"], "Mozilla/5.0 (compatible; MSIE 9.0; Windows NT 6.1; WOW64; Trident/5.0)");

    let no_media = MockHttp::bodies(vec![json!({
        "code": 0,
        "req": {"code": 0, "data": {"track_info": {"mid": "m", "file": {"media_mid": ""}}}}
    })]);
    assert!(super::music_info::tx_get_music_info(&*no_media, "m")
        .unwrap()
        .is_none());

    let missing_album = MockHttp::bodies(vec![json!({
        "code": 0,
        "req": {"code": 0, "data": {"track_info": {
            "id": 1, "mid": "m", "title": "T", "interval": 60,
            "file": {"media_mid": "mm", "size_128mp3": 1, "size_320mp3": 1, "size_flac": 1, "size_hires": 1},
            "singer": [{"name": "S", "mid": "smid"}]
        }}}
    })]);
    let info = super::music_info::tx_get_music_info(&*missing_album, "m")
        .unwrap()
        .unwrap();
    assert_eq!(info["albumId"], "");
    assert_eq!(info["img"], "https://y.gtimg.cn/music/photo_new/T001R500x500M000smid.jpg");
}

#[test]
fn weapi_matches_original_crypto_golden_vector() {
    let object = json!({"s": "晴天", "x": "1"});
    let out = wy::weapi_with_secret(&object, "1234567890123456");
    assert_eq!(
        out.get("params").unwrap(),
        "2NgG62/WODYKruoy50JAemb+9NgBsQRz15jQLynwwixW4sobRB8Nl0bKiaxQfZLX"
    );
    assert_eq!(
        out.get("encSecKey").unwrap(),
        "3d14dddf249ba20a7ccf5024d63fb6b7eb60c8ff73b9f77eb7d8344238dfd6d35f96ed937bbcf21fa2f18e0b6befde8d43dfae412b039e999f43bac863fedb6a49e6065819dc702251a20ff888c8edbd95400c5cffd0ce6c7f9fa3a5612b2c7a61ed6178a1d028b3dbe1470e40660dfc2c3dcd81e4f90d92d88375759566c066"
    );
    let random = wy::generate_secret_key();
    assert_eq!(random.len(), 16);
    assert!(random.chars().all(|c| c.is_ascii_digit()));
}

#[test]
fn wy_and_mg_music_info_and_pics() {
    let wy_http = MockHttp::bodies(vec![
        json!({"code": 200, "songs": [{"id": 42, "al": {"picUrl": "http://wy/p.jpg"}}]}),
        json!({"code": 200, "songs": [{"id": 42, "al": {"picUrl": "http://wy/p.jpg"}}]}),
        json!({"code": 200, "songs": [{"id": 43}]}),
    ]);
    let info = super::music_info::wy_get_music_info(&*wy_http, "42").unwrap();
    assert_eq!(info["id"], 42);
    let pic = super::pic::get_pic(&*wy_http, "wy", &json!({"songmid": "42"})).unwrap();
    assert_eq!(pic, "http://wy/p.jpg");
    let empty_pic = super::pic::get_pic(&*wy_http, "wy", &json!({"songmid": "43"})).unwrap();
    assert_eq!(empty_pic, "");
    let wy_requests = wy_http.requests();
    assert_eq!(wy_requests.len(), 3);
    assert_eq!(wy_requests[0].1["headers"]["Referer"], "https://music.163.com/song?id=42");
    assert!(wy_requests[0].1["form"]["params"].is_string());
    assert_eq!(wy_requests[2].1["headers"]["Referer"], "https://music.163.com/song?id=43");

    let mg_http = MockHttp::bodies(vec![
        json!({"code": "000000", "resource": [{
            "songId": "mg1",
            "copyrightId": "c1",
            "songName": "M",
            "album": "Alb",
            "albumId": "a1",
            "artists": [{"name": "A"}, {"name": "B"}],
            "length": "03:45",
            "albumImgs": [{"img": "http://mg/p.jpg"}],
            "lrcUrl": "l",
            "mrcUrl": "m",
            "trcUrl": "t",
            "newRateFormats": [
                {"formatType": "PQ", "size": "1"},
                {"formatType": "HQ", "androidSize": "2"},
                {"formatType": "SQ", "size": null, "androidSize": "3"},
                {"formatType": "ZQ", "size": "4"},
                {"formatType": "XX", "size": "5"}
            ]
        }]}),
        json!({"code": "000000", "resource": [{
            "songId": "mg1", "songName": "M2", "albumImgs": [{"img": "http://mg/p.jpg"}]
        }]}),
    ]);
    let list = super::music_info::mg_get_music_infos(&*mg_http, &[json!("mg1")]).unwrap();
    assert_eq!(list.len(), 1);
    let first = &list[0];
    assert_eq!(first["singer"], "A、B");
    assert_eq!(first["interval"], "03:45");
    assert_eq!(first["img"], "http://mg/p.jpg");
    assert_eq!(first["lrcUrl"], "l");
    assert_eq!(first["types"].as_array().unwrap().len(), 4);
    assert_eq!(first["types"][0]["type"], "128k");
    assert_eq!(first["types"][0]["size"], "1.00 B");
    assert_eq!(first["types"][1]["size"], "2.00 B");
    assert_eq!(first["types"][2]["size"], "3.00 B");
    assert_eq!(first["types"][3]["size"], "4.00 B");
    let pic = super::pic::get_pic(&*mg_http, "mg", &json!({"songmid": "mg1"})).unwrap();
    assert_eq!(pic, "http://mg/p.jpg");
    let mg_requests = mg_http.requests();
    assert_eq!(mg_requests.len(), 2);
    assert_eq!(mg_requests[0].0, "https://c.musicapp.migu.cn/MIGUM2.0/v1.0/content/resourceinfo.do?resourceType=2");
    assert_eq!(mg_requests[0].1["form"]["resourceId"], "mg1");
}

#[test]
fn mg_v5_filter_and_chunking() {
    let raw = json!([
        {
            "songId": "s1", "copyrightId": "c1", "songName": "N1", "album": "A", "albumId": "a",
            "singerList": [{"name": "S1"}, {"name": "S2"}], "duration": 125,
            "img3": "", "img2": "http://img2", "img1": "http://img1",
            "audioFormats": [{"formatType": "HQ", "size": "2048"}]
        },
        {"songId": "s1", "songName": "dup"},
        {"songId": "", "songName": "skip"}
    ]);
    let v5 = super::music_info::mg_filter_music_info_list_v5(raw.as_array().unwrap());
    assert_eq!(v5.len(), 1);
    assert_eq!(v5[0]["singer"], "S1、S2");
    assert_eq!(v5[0]["interval"], "02:05");
    assert_eq!(v5[0]["img"], "http://img2");
    assert_eq!(v5[0]["types"][0]["type"], "320k");
    assert_eq!(v5[0]["types"][0]["size"], "2.00 KiB");

    let ids: Vec<Value> = (0..101).map(|i| json!(format!("id{i}"))).collect();
    let http = MockHttp::bodies(vec![
        json!({"code": "000000", "resource": []}),
        json!({"code": "000000", "resource": []}),
    ]);
    let list = super::music_info::mg_get_music_infos(&*http, &ids).unwrap();
    assert!(list.is_empty());
    let requests = http.requests();
    assert_eq!(requests.len(), 2);
    let first_ids = requests[0].1["form"]["resourceId"].as_str().unwrap();
    assert_eq!(first_ids.split('|').count(), 100);
    assert_eq!(requests[1].1["form"]["resourceId"], "id100");
}

#[test]
fn pic_adapters_and_detail_page_urls() {
    let kw_http = MockHttp::bodies(vec![
        Value::String("http://kw/p.jpg".to_string()),
        Value::String("not-a-url".to_string()),
    ]);
    assert_eq!(
        super::pic::get_pic(&*kw_http, "kw", &json!({"songmid": "123"})).unwrap(),
        "http://kw/p.jpg"
    );
    assert_eq!(
        super::pic::get_pic(&*kw_http, "kw", &json!({"songmid": "124"})).unwrap(),
        Value::Null
    );
    assert!(kw_http.requests()[0]
        .0
        .contains("rid=123"));

    let kg_http = MockHttp::bodies(vec![
        json!({"error_code": 0, "data": [{"info": {"imgsize": ["400"], "image": "http://img/{size}.jpg"}}]}),
        json!({"error_code": 0, "data": [{"info": {"image": "http://img/raw.jpg"}}]}),
        json!({"error_code": 1}),
    ]);
    let long_mid = "a".repeat(32);
    let kg_pic = super::pic::get_pic(
        &*kg_http,
        "kg",
        &json!({"songmid": long_mid, "audioId": "999_abc", "albumId": "al", "hash": "h", "singer": "S", "name": "N"}),
    )
    .unwrap();
    assert_eq!(kg_pic, "http://img/400.jpg");
    assert_eq!(
        super::pic::get_pic(&*kg_http, "kg", &json!({"songmid": "short", "audioId": "x"}))
            .unwrap(),
        "http://img/raw.jpg"
    );
    assert_eq!(
        super::pic::get_pic(&*kg_http, "kg", &json!({"songmid": "short"}))
            .unwrap_err(),
        "图片获取失败"
    );
    let kg_requests = kg_http.requests();
    assert_eq!(kg_requests[0].1["body"]["resource"][0]["album_audio_id"], "999");
    assert_eq!(kg_requests[0].1["body"]["resource"][0]["name"], "S - N.mp3");
    assert_eq!(kg_requests[1].1["body"]["resource"][0]["album_audio_id"], "short");
    assert_eq!(kg_requests[0].1["headers"]["KG-THash"], "expand_search_manager.cpp:852736169:451");

    let no_http = MockHttp::bodies(vec![]);
    assert_eq!(
        super::pic::get_pic(&*no_http, "tx", &json!({"albumId": "alb"})).unwrap(),
        "https://y.gtimg.cn/music/photo_new/T002R500x500M000alb.jpg"
    );
    assert_eq!(
        super::pic::get_pic(&*no_http, "au", &json!({"meta": {"picUrl": "http://au/p.jpg"}})).unwrap(),
        "http://au/p.jpg"
    );
    assert_eq!(
        super::pic::get_pic(&*no_http, "au", &json!({})).unwrap(),
        Value::Null
    );

    let info = json!({"songmid": "sm", "hash": "h", "albumId": "al", "copyrightId": "c", "id": "auid"});
    assert_eq!(
        super::pic::get_music_detail_page_url("kw", &info).unwrap(),
        "http://www.kuwo.cn/play_detail/sm"
    );
    assert_eq!(
        super::pic::get_music_detail_page_url("kg", &info).unwrap(),
        "https://www.kugou.com/song/#hash=h&album_id=al"
    );
    assert_eq!(
        super::pic::get_music_detail_page_url("tx", &info).unwrap(),
        "https://y.qq.com/n/yqq/song/sm.html"
    );
    assert_eq!(
        super::pic::get_music_detail_page_url("wy", &info).unwrap(),
        "https://music.163.com/#/song?id=sm"
    );
    assert_eq!(
        super::pic::get_music_detail_page_url("mg", &info).unwrap(),
        "http://music.migu.cn/v3/music/song/c"
    );
    assert_eq!(
        super::pic::get_music_detail_page_url("au", &info).unwrap(),
        "https://audius.co/tracks/auid"
    );
    assert!(super::pic::get_music_detail_page_url("xx", &info).is_err());
}
