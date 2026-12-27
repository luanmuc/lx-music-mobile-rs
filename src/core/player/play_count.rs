//! 对应原 `src/core/player/playCount.ts`：听歌统计纯内存状态机（文件读写在平台层注入）。
//! 真实时间差累计时长、跨暂停保留不足 1 秒余数、按曲目变化计次数、跨天归零。

use chrono::{Datelike, Local, TimeZone, Weekday};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::utils::js::value_to_number;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlayCountData {
    pub played_count: i64,
    pub play_time: i64,
    pub day_time: i64,
    pub date: String,
    pub day_count: i64,
}

fn clamp_num(v: Option<&Value>) -> i64 {
    let n = match v {
        Some(Value::Number(num)) => num.as_f64().unwrap_or(f64::NAN),
        Some(other) => value_to_number(Some(other)),
        None => f64::NAN,
    };
    if n.is_finite() && n > 0.0 {
        n.floor() as i64
    } else {
        0
    }
}

/// JS `new Date(ms).toDateString()` 的本地日期串（如 `Sun Dec 27 2026`）。
pub fn js_date_string(ms: i64) -> String {
    let Some(dt) = Local.timestamp_millis_opt(ms).single() else {
        return String::new();
    };
    let weekday = match dt.weekday() {
        Weekday::Mon => "Mon",
        Weekday::Tue => "Tue",
        Weekday::Wed => "Wed",
        Weekday::Thu => "Thu",
        Weekday::Fri => "Fri",
        Weekday::Sat => "Sat",
        Weekday::Sun => "Sun",
    };
    let month = match dt.month() {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    format!("{weekday} {month} {:02} {}", dt.day(), dt.year())
}

#[derive(Debug, Clone)]
pub struct PlayCountTracker {
    pub data: PlayCountData,
    playing_since: Option<i64>,
    carry_ms: i64,
    last_track_key: Option<String>,
    inited: bool,
}

impl Default for PlayCountTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayCountTracker {
    pub fn new() -> Self {
        Self {
            data: PlayCountData::default(),
            playing_since: None,
            carry_ms: 0,
            last_track_key: None,
            inited: false,
        }
    }

    /// 返回是否发生了需要落盘的修改。
    pub fn ensure_date(&mut self, now_ms: i64) -> bool {
        let today = js_date_string(now_ms);
        if self.data.date != today {
            self.data.date = today;
            self.data.day_count = 0;
            self.data.day_time = 0;
            true
        } else {
            false
        }
    }

    /// 对应 `initPlayCount` 的读档归一化（文件不存在传 None 保持默认值）。
    pub fn init_from_saved(&mut self, saved: Option<&Value>, now_ms: i64) -> bool {
        let mut changed = false;
        if let Some(Value::Object(obj)) = saved {
            self.data = PlayCountData {
                played_count: clamp_num(obj.get("playedCount")),
                play_time: clamp_num(obj.get("playTime")),
                day_time: clamp_num(obj.get("dayTime")),
                day_count: clamp_num(obj.get("dayCount")),
                date: obj
                    .get("date")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            };
        }
        if self.ensure_date(now_ms) {
            changed = true;
        }
        self.inited = true;
        changed
    }

    pub fn flush(&mut self, now_ms: i64) -> bool {
        let Some(mut since) = self.playing_since else {
            return false;
        };
        let mut changed = self.ensure_date(now_ms);
        let sec = ((now_ms - since) as f64 / 1000.0).floor() as i64;
        if sec <= 0 {
            return changed;
        }
        self.data.play_time += sec;
        self.data.day_time += sec;
        since += sec * 1000;
        self.playing_since = Some(since);
        changed = true;
        changed
    }

    /// 对应 `syncPlayState`（曲目 key 为 `source:id`；无曲目传 None）。
    pub fn sync_play_state(&mut self, playing: bool, track_key: Option<&str>, now_ms: i64) -> bool {
        if !self.inited {
            return false;
        }
        let mut changed = false;
        if playing {
            if self.ensure_date(now_ms) {
                changed = true;
            }
            if let Some(key) = track_key {
                if self.last_track_key.as_deref() != Some(key) {
                    self.last_track_key = Some(key.to_string());
                    self.data.played_count += 1;
                    self.data.day_count += 1;
                    changed = true;
                }
            }
            if self.playing_since.is_none() {
                self.playing_since = Some(now_ms - self.carry_ms);
                self.carry_ms = 0;
            } else if self.flush(now_ms) {
                changed = true;
            }
        } else {
            if self.flush(now_ms) {
                changed = true;
            }
            if let Some(since) = self.playing_since {
                let rest = now_ms - since;
                self.carry_ms = if rest > 0 && rest < 1000 { rest } else { 0 };
                changed = true;
            }
            self.playing_since = None;
        }
        changed
    }

    pub fn get(&self) -> &PlayCountData {
        &self.data
    }

    pub fn inited(&self) -> bool {
        self.inited
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn clamps_and_tracks_real_time_across_pause() {
        let mut tracker = PlayCountTracker::new();
        let now = 1_700_000_000_000i64;
        tracker.init_from_saved(
            Some(&json!({"playedCount": "3", "playTime": 12.9, "dayCount": -2, "dayTime": null, "date": "old"})),
            now,
        );
        assert_eq!(tracker.get().played_count, 3);
        assert_eq!(tracker.get().play_time, 12);
        assert_eq!(tracker.get().day_count, 0);
        assert_eq!(tracker.get().day_time, 0);
        assert!(!tracker.get().date.is_empty());

        assert!(tracker.sync_play_state(true, Some("kw:1"), now));
        assert_eq!(tracker.get().played_count, 4);
        assert_eq!(tracker.get().day_count, 1);
        // pause at +1500ms: adds 1s, keeps 500ms carry
        assert!(tracker.sync_play_state(false, Some("kw:1"), now + 1500));
        assert_eq!(tracker.get().play_time, 13);
        assert_eq!(tracker.get().day_time, 1);
        // resume at +5s (paused 3.5s): same track no new count, carry 500ms
        assert!(!tracker.sync_play_state(true, Some("kw:1"), now + 5000));
        assert_eq!(tracker.get().played_count, 4);
        // after 2s playing: total elapsed 1500+2000? since = 4500, now=7000 => floor(2.5)=2
        assert!(tracker.sync_play_state(true, Some("kw:1"), now + 7000));
        assert_eq!(tracker.get().play_time, 15);
        // track change increments
        assert!(tracker.sync_play_state(true, Some("kw:2"), now + 7000));
        assert_eq!(tracker.get().played_count, 5);
    }

    #[test]
    fn resets_day_on_new_date() {
        let mut tracker = PlayCountTracker::new();
        let day = 86_400_000i64;
        // align to local noon to avoid timezone boundary surprises
        let now = 1_700_006_400_000i64;
        tracker.init_from_saved(None, now);
        tracker.sync_play_state(true, Some("a:1"), now);
        tracker.sync_play_state(true, Some("a:1"), now + 3000);
        tracker.sync_play_state(false, Some("a:1"), now + 3000);
        assert!(tracker.get().day_count >= 1);
        tracker.sync_play_state(true, Some("a:2"), now + day);
        assert_eq!(tracker.get().day_count, 1);
        assert!(tracker.get().play_time >= 3);
        assert_eq!(js_date_string(now).len(), 15);
    }
}