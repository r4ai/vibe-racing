//! What the engineer says about race events by itself, without a model: an
//! event is a fact, and the words for it are always the same. In one evening
//! of racing the agent was asked about 183 events and said nothing about 126.
//!
//! What is said is what to do: a driver at speed cannot work it out from
//! numbers.

use serde_json::Value;

use crate::expr::Values;
use crate::watch::{Group, RaceEvent, WATCH};

/// What becomes of an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    /// Said as it is.
    Say(String),
    /// A topic of `vr say`.
    Topic(&'static str),
    /// Not worth a word.
    Nothing,
    /// For the agent to think about.
    Ask,
}

/// An incident of fewer points is not news to who had it.
const INCIDENT: i64 = 4;
/// Points left before the session's limit at which the driver is warned.
pub const INCIDENTS_LEFT: i64 = 5;
/// Slower than this the car stands, is towed or lines up.
const DRIVING_KMH: f64 = 30.0;

fn is(v: &Values, key: &str) -> bool {
    v.get(key).is_some_and(|x| *x > 0.0)
}

fn text(e: &RaceEvent, key: &str) -> String {
    match e.rest.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
        None => String::new(),
    }
}

/// A lap time as it is said: 1分32秒4.
fn lap_words(t: f64) -> String {
    let tenths = (t * 10.0).round() as i64;
    let (m, rest) = (tenths / 600, tenths % 600);
    let s = format!("{}秒{}", rest / 10, rest % 10);
    if m > 0 { format!("{m}分{s}") } else { s }
}

/// A corner of the car as it is said.
fn corner_words(c: &str) -> &'static str {
    match c.to_lowercase().as_str() {
        "lf" => "左フロント",
        "rf" => "右フロント",
        "lr" => "左リア",
        "rr" => "右リア",
        _ => "タイヤ",
    }
}

fn int(e: &RaceEvent, key: &str) -> Option<i64> {
    e.rest.get(key)?.as_i64()
}

fn number(v: &Value, key: &str) -> Option<f64> {
    v.get(key)?.as_f64()
}

/// The gap to the rival changing less than this a lap is not told.
const RIVAL_TREND_S: f64 = 0.05;

/// A car this close is fought with.
const CLOSE_S: f64 = 1.5;

fn close(v: &Values, key: &str) -> bool {
    v.get(key).is_some_and(|s| *s < CLOSE_S)
}

/// Percent of the lap: the line was crossed a moment ago.
const JUST_OVER: f64 = 3.0;

fn finished(v: &Values) -> Told {
    Told::Say(match v.get("position") {
        Some(p) => format!("チェッカー。{p:.0}位だ、お疲れさま。"),
        None => "チェッカー。お疲れさま。".into(),
    })
}

/// What to make of one event, with the race as it is now.
pub fn tell(e: &RaceEvent, v: &Values) -> Told {
    if e.kind == WATCH {
        return Told::Ask;
    }
    let driving = v.get("speed").is_none_or(|s| *s >= DRIVING_KMH);
    let say = |s: &str| Told::Say(s.to_string());
    match e.kind.as_str() {
        "flag_raised" => match e.flag.as_deref().unwrap_or_default() {
            // What is to be acted on at once is said twice, as on a real radio:
            // once may be lost in the engine noise.
            "yellow" => say("イエロー、イエロー。"),
            "yellow_waving" => say("イエロー、イエロー。近くだ、抑えて。"),
            "caution" => say("コーション、コーション。追い抜き禁止。"),
            "red" => say("レッドフラッグ、レッドフラッグ。減速。"),
            "blue" => say("ブルーフラッグ、後ろに譲ろう。"),
            "white" if close(v, "gap_behind") => say("ファイナルラップ。後ろを抑えよう。"),
            "white" if close(v, "gap_ahead") => say("ファイナルラップ。前を狙おう。"),
            "white" => say("ファイナルラップ。"),
            // Out for the leader; told once the driver is over the line too.
            // Not over the line yet: nothing, as for any flag not told.
            "checkered" if v.get("lap_pct").is_none_or(|p| *p < JUST_OVER) => finished(v),
            "black" => {
                say("ブラックフラッグ、ブラックフラッグ。ペナルティだ、ピットで消化しよう。")
            }
            "repair" => say("ミートボールフラッグ。修理だ、ボックス、ボックス。"),
            "disqualify" => say("失格だ。"),
            "debris" => say("デブリに注意。"),
            "slow_car" => say("前に遅い車、注意。"),
            "black_white" => say("白黒旗、走り方の警告だ。"),
            "green" if is(v, "racing") => say("グリーン。"),
            _ => Told::Nothing,
        },
        "flag_cleared" => say("イエロー解除。"),
        "position_changed" => {
            let (Some(from), Some(to)) = (int(e, "from"), int(e, "to")) else {
                return Told::Nothing;
            };
            // Places lost in the pits are no news.
            if is(v, "on_pit") || !driving {
                return Told::Nothing;
            }
            Told::Say(if to < from {
                format!("{to}番手に上がった。")
            } else {
                format!("{to}番手に落ちた。")
            })
        }
        "lap_completed" if is(v, "chequered") => finished(v),
        "lap_completed" | "personal_best" => Told::Topic("lap"),
        "pit_entry" => {
            let me = e.rest.get("is_player").and_then(Value::as_bool);
            if me != Some(false) || !is(v, "racing") {
                return Told::Nothing;
            }
            let who = if e.rest.get("is_leader") == Some(&Value::Bool(true)) {
                "トップの"
            } else {
                ""
            };
            Told::Say(format!("{who}{}号車がピットイン。", text(e, "number")))
        }
        "tyre_change" if is(v, "racing") => {
            let who = if e.rest.get("is_leader") == Some(&Value::Bool(true)) {
                "トップの"
            } else {
                ""
            };
            Told::Say(format!(
                "{who}{}号車がタイヤを{}に替えた。",
                text(e, "number"),
                text(e, "to")
            ))
        }
        // The player's own lead is told as a place.
        "leader_changed" if e.rest.get("is_player") == Some(&Value::Bool(false)) => {
            let class = e
                .rest
                .get("class_name")
                .and_then(Value::as_str)
                .map(|c| format!("{c}の"))
                .unwrap_or_default();
            Told::Say(format!(
                "{class}トップが{}号車に替わった。",
                text(e, "number")
            ))
        }
        // Near the points that end the session: that first, before the damage
        // of a crash that brought it there (asked about when the driver asks).
        "incident"
            if int(e, "limit")
                .zip(int(e, "total"))
                .is_some_and(|(l, t)| l - t > 0 && l - t <= INCIDENTS_LEFT) =>
        {
            let (l, t) = (int(e, "limit").unwrap_or(0), int(e, "total").unwrap_or(0));
            Told::Say(format!("インシデント{t}、失格まであと{}。慎重に。", l - t))
        }
        // What has become of the car, not how many points it was.
        "incident" if int(e, "added").is_some_and(|n| n >= INCIDENT) => Told::Topic("damage"),
        "damage" => match text(e, "warning").as_str() {
            "damage" => Told::Topic("damage"),
            // Low while the engine starts or the car is towed.
            _ if !driving || !is(v, "on_track") => Told::Nothing,
            "water_temp" => say("水温が高い、前から離れて冷やそう。"),
            "oil_temp" => say("油温が高い、少し抑えよう。"),
            "oil_pressure" => say("油圧が低い、止めた方がいい。"),
            "fuel_pressure" => say("燃圧が低い、ガス欠に注意。"),
            _ => Told::Ask,
        },
        "part_damage" => {
            let part = part_name(&text(e, "part"));
            let also = e
                .rest
                .get("also")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            let more = if also > 0 {
                format!("ほかにも{also}か所。")
            } else {
                String::new()
            };
            match text(e, "level").as_str() {
                "minor" => Told::Say(format!("{part}に軽いダメージ。{more}")),
                "major" => Told::Say(format!("{part}に大きなダメージ。{more}")),
                "destroyed" => Told::Say(format!("{part}が壊れた。{more}")),
                _ => Told::Nothing,
            }
        }
        "engine_stalled" => say("エンジンストール、かけ直そう。"),
        "lock_up" if driving => {
            let axle = if text(e, "axle") == "rear" {
                "リア"
            } else {
                "フロント"
            };
            Told::Say(match e.rest.get("corner").and_then(Value::as_str) {
                Some(c) => format!("{c}で{axle}がロックしてる。"),
                None => format!("{axle}がロックしてる。"),
            })
        }
        "wheel_spin" if driving => {
            let axle = if text(e, "axle") == "rear" {
                "リア"
            } else {
                "フロント"
            };
            Told::Say(match e.rest.get("corner").and_then(Value::as_str) {
                Some(c) => format!("{c}の立ち上がりで{axle}が空転してる、アクセルを丁寧に。"),
                None => format!("{axle}が空転してる、アクセルを丁寧に。"),
            })
        }
        "tyre_pressure_loss" => {
            let at = match text(e, "corner").as_str() {
                "lf" => "左前",
                "rf" => "右前",
                "lr" => "左後ろ",
                _ => "右後ろ",
            };
            Told::Say(format!("{at}の空気圧が下がってる、パンクかもしれない。"))
        }
        "fuel_low" => Told::Topic("fuel"),
        "fuel_check" => match text(e, "state").as_str() {
            "ok" => say("燃料は大丈夫、最後まで持つ。"),
            "tight" => say("燃料はぎりぎりだ、少し抑えていこう。"),
            "save" => {
                let Some(t) = e.rest.get("target_per_lap_l").and_then(Value::as_f64) else {
                    return Told::Topic("fuel");
                };
                // Rounded down: a target over what reaches is no target.
                let t = (t * 10.0 + 1e-9).floor() / 10.0;
                Told::Say(match int(e, "stops") {
                    Some(1) => {
                        format!("燃料が厳しい。1周{t:.1}リッターに抑えればピット無しで届く。")
                    }
                    _ => format!("燃料が厳しい。1周{t:.1}リッターに抑えればピットを1回減らせる。"),
                })
            }
            // What to do about it: when to stop and how much.
            "stop" => Told::Topic("fuel"),
            _ => Told::Nothing,
        },
        "weather_changed" => Told::Topic("weather"),
        "adjustment" => {
            let name = match text(e, "control").as_str() {
                "brake_bias" => "ブレーキバイアス".to_string(),
                "traction_control" => "トラコン".into(),
                "abs" => "ABS".into(),
                other => other.replace('_', " "),
            };
            match e.rest.get("to").and_then(Value::as_f64) {
                Some(to) => Told::Say(format!("{name} {to}。")),
                None => Told::Nothing,
            }
        }
        "strategy" => match &e.advice {
            Some(a) => advice(&a.call, &Value::Object(a.rest.clone())),
            // What the engineer looked out for itself.
            None => Told::Ask,
        },
        "stopped_ahead" => match e.rest.get("ahead_m").and_then(Value::as_f64) {
            // Rounded down to tens: never further than it is.
            Some(m) if m >= 100.0 => Told::Say(format!(
                "前方{:.0}メートル、止まった車。",
                (m / 10.0).floor() * 10.0
            )),
            _ => say("すぐ前に止まった車、注意。"),
        },
        "incident_ahead" => {
            let what = if e.rest.get("kind").and_then(Value::as_str) == Some("slow") {
                "スロー"
            } else {
                "コースアウト"
            };
            let at = e
                .rest
                .get("corner")
                .and_then(Value::as_str)
                .map(|c| format!("{c}で"))
                .unwrap_or_default();
            let n = e.rest.get("number").and_then(Value::as_str).unwrap_or("");
            match e.rest.get("ahead_m").and_then(Value::as_f64) {
                Some(m) if m >= 100.0 => Told::Say(format!(
                    "前方{:.0}メートル、{at}{n}号車が{what}。",
                    (m / 10.0).floor() * 10.0
                )),
                _ => Told::Say(format!("すぐ前、{at}{n}号車が{what}、注意。")),
            }
        }
        // `flag` is the event's own field, as for the flags.
        "pace" => match e.flag.as_deref().unwrap_or_default() {
            "free pass" => say("フリーパスだ、周回が戻る。"),
            "waved around" => say("ウェーブアラウンド。ペースカーを抜いて列の後ろに付こう。"),
            "end of line" => say("列の最後尾に回された。"),
            _ => Told::Nothing,
        },
        "pace_order" => {
            let (Some(line), Some(lines)) = (int(e, "line"), int(e, "lines")) else {
                return Told::Nothing;
            };
            let column = match (lines, line) {
                (..=1, _) => String::new(),
                (2, 1) => "、イン側の列".into(),
                (2, _) => "、アウト側の列".into(),
                (_, n) => format!("、{n}列目"),
            };
            Told::Say(match e.rest.get("number").and_then(Value::as_str) {
                Some(n) => format!("隊列は{n}号車の後ろ{column}。"),
                None => format!("隊列の先頭、ペースカーの後ろ{column}。"),
            })
        }
        "retired" if e.rest.get("is_player").and_then(Value::as_bool) != Some(true) => {
            Told::Say(format!("{}号車がリタイア。", text(e, "number")))
        }
        "driver_changed" if e.rest.get("is_player").and_then(Value::as_bool) == Some(false) => {
            Told::Say(format!("{}号車がドライバー交代。", text(e, "number")))
        }
        "fastest_lap" => {
            let time = e.rest.get("time_s").and_then(Value::as_f64);
            if e.rest.get("is_player").and_then(Value::as_bool) == Some(true) {
                return Told::Say(match time {
                    Some(t) => format!("ファステストラップ、{}。", lap_words(t)),
                    None => "ファステストラップ。".into(),
                });
            }
            // Others' only in a race: in practice the best moves all the time.
            if !is(v, "racing") {
                return Told::Nothing;
            }
            Told::Say(format!("{}号車がファステストラップ。", text(e, "number")))
        }
        "penalty" => match e.rest.get("added_s").and_then(Value::as_f64) {
            Some(s) if s >= 1.0 => Told::Say(format!("ペナルティ、{s:.0}秒加算。")),
            _ => say("ペナルティが出た。"),
        },
        "penalty_to_serve" => {
            let secs = e.rest.get("seconds").and_then(Value::as_f64);
            let what = match (text(e, "kind").as_str(), secs) {
                ("drive_through", _) => "ドライブスルー".to_string(),
                ("stop_go", Some(s)) => format!("{s:.0}秒のストップアンドゴー"),
                ("stop_go", None) => "ストップアンドゴー".into(),
                ("time", Some(s)) => format!("{s:.0}秒のタイム"),
                ("slow_down", _) => "スローダウン".into(),
                _ => "".into(),
            };
            match text(e, "state").as_str() {
                "new" if text(e, "kind") == "slow_down" => match secs {
                    Some(s) => Told::Say(format!("スローダウンペナルティ、{s:.1}秒返そう。")),
                    None => say("スローダウンペナルティ、ポジションを返そう。"),
                },
                // Served at the next stop or after the flag: nothing to do now.
                "new" if text(e, "kind") == "time" => {
                    Told::Say(format!("{what}ペナルティが出た。"))
                }
                "new" => Told::Say(match int(e, "laps_left") {
                    Some(n) => format!("{what}ペナルティ。{n}周以内にピットで消化しよう。"),
                    None => format!("{what}ペナルティ。ピットで消化しよう。"),
                }),
                "last_lap" => {
                    Told::Say(format!("{what}の消化はこの周が最後。ボックス、ボックス。"))
                }
                "served" => say("ペナルティ消化、よし。"),
                "cleared" => say("ペナルティが取り消された。"),
                _ => Told::Nothing,
            }
        }
        "lap_invalidated" if driving => say("この周はトラックリミットで無効。"),
        "tyre_temp" if driving => {
            let corner = corner_words(&text(e, "corner"));
            match text(e, "state").as_str() {
                "hot" => Told::Say(format!("{corner}が熱い、少しいたわろう。")),
                "cold" => Told::Say(format!("{corner}が冷えてる、温めていこう。")),
                _ => Told::Nothing,
            }
        }
        "tyre_wear" => match e.rest.get("tread_pct").and_then(Value::as_f64) {
            Some(p) => Told::Say(format!(
                "{}の残り溝{p:.0}パーセント。",
                corner_words(&text(e, "corner"))
            )),
            None => Told::Nothing,
        },
        "brake_temp" if driving => Told::Say(format!(
            "{}のブレーキが熱い、踏み方を抑えよう。",
            corner_words(&text(e, "corner"))
        )),
        "pit_window" => match e.rest.get("open").and_then(Value::as_bool) {
            Some(true) => say("ピットウィンドウ、オープン。"),
            Some(false) => say("ピットウィンドウ、クローズ。"),
            None => Told::Nothing,
        },
        "mandatory_stop" => match text(e, "kind").as_str() {
            "closing" => match e.rest.get("time_left_s").and_then(Value::as_f64) {
                // Minutes left, rounded up: never less time than said.
                Some(s) if s >= 60.0 => Told::Say(format!(
                    "義務ピットがまだだ、窓が閉まるまであと{:.0}分。ボックスしよう。",
                    (s / 60.0).ceil()
                )),
                Some(_) => say("義務ピットがまだだ、窓が閉まる。ボックス、ボックス。"),
                None => say("義務ピットがまだだ、この周が最後。ボックス、ボックス。"),
            },
            "missed" => say("義務ピットを逃した、ペナルティが来る。"),
            _ => Told::Nothing,
        },
        "track_temp" => {
            let (Some(from), Some(to)) = (
                e.rest.get("from_c").and_then(Value::as_f64),
                e.rest.get("to_c").and_then(Value::as_f64),
            ) else {
                return Told::Nothing;
            };
            Told::Say(format!(
                "路面温度が{to:.0}度に{}。",
                if to > from {
                    "上がった"
                } else {
                    "下がった"
                }
            ))
        }
        "race_progress" => match text(e, "label").as_str() {
            "half time" => say("レース折り返し。"),
            "half distance" => say("レース折り返し。"),
            "10 minutes left" => say("残り10分。"),
            "5 minutes left" => say("残り5分。"),
            "2 minutes left" => say("残り2分。"),
            "5 laps left" => say("残り5周。"),
            "2 laps left" => say("残り2周。"),
            _ => Told::Nothing,
        },
        "traffic" if driving => match text(e, "kind").as_str() {
            "faster_class" => Told::Say(format!("後ろから速いクラス、{}号車。", text(e, "number"))),
            "being_lapped" => say("後ろからトップが来る、ブルーだ。"),
            "lapping" => Told::Say(format!("前に周回遅れ、{}号車。", text(e, "number"))),
            "slower_class" if e.rest.get("battling") == Some(&Value::Bool(true)) => {
                Told::Say(format!(
                    "前に遅いクラス、{}号車がバトル中。抜き方に注意。",
                    text(e, "number")
                ))
            }
            "slower_class" => Told::Say(format!("前に遅いクラス、{}号車。", text(e, "number"))),
            _ => Told::Nothing,
        },
        "session_clock" if driving => match text(e, "kind").as_str() {
            "last_lap" => say("これがラストラップ、決めよう。"),
            "one_more" => say("このあともう1周いける。"),
            _ => Told::Nothing,
        },
        // The count is in the game's unit (uses, seconds, percent): said as
        // a number only.
        "push_to_pass" if driving => match int(e, "left") {
            Some(0) => say("プッシュ・トゥ・パス、もう残ってない。"),
            Some(n) => Told::Say(format!("プッシュ・トゥ・パス、残り{n}。")),
            None => Told::Nothing,
        },
        // Queued calls can wait: not said once the car shows DRS gone.
        "drs_available" if driving && v.get("drs_available").is_none_or(|on| *on > 0.0) => {
            say("DRS使える。")
        }
        "battery" if driving => match e.rest.get("pct").and_then(Value::as_f64) {
            Some(pct) => {
                let laps = e.rest.get("laps_left").and_then(Value::as_f64);
                Told::Say(match e.rest.get("used_pct").and_then(Value::as_f64) {
                    // Whole laps, rounded down: never more than there is.
                    Some(used) if laps.is_some_and(|n| n >= 1.0) => format!(
                        "バッテリー残り{pct:.0}%、1周{used:.0}%使ってる、あと{:.0}周分。",
                        laps.unwrap_or_default().floor()
                    ),
                    Some(used) if laps.is_some() => {
                        format!("バッテリー残り{pct:.0}%、1周{used:.0}%使ってる、1周もたない。")
                    }
                    Some(used) => format!("バッテリー残り{pct:.0}%、1周{used:.0}%使ってる。"),
                    None => format!("バッテリー残り{pct:.0}%。"),
                })
            }
            None => Told::Nothing,
        },
        "race_start" => match (int(e, "from"), int(e, "to")) {
            (Some(from), Some(to)) if from > to => {
                Told::Say(format!("いいスタート、{}つ上げてP{to}。", from - to))
            }
            (Some(from), Some(to)) if from < to => Told::Say(format!(
                "スタートで{}つ落としてP{to}、取り返そう。",
                to - from
            )),
            (Some(_), Some(to)) => Told::Say(format!("スタートはポジションキープ、P{to}。")),
            _ => Told::Nothing,
        },
        // The order to go is said three times, as the crew would.
        "pit_stop_done" => say("ゴー、ゴー、ゴー。"),
        "pit_limiter_off" if !is(v, "on_pit") => say("ピット入口、リミッター、リミッター。"),
        // Moving, by what it is: no need to ask the speed. The limiter left
        // off is the likeliest cause: said first.
        "pit_speeding" if e.rest.get("limiter_on") == Some(&Value::Bool(false)) => {
            say("ピットレーン速度超過、リミッター入れて。")
        }
        "pit_speeding" => match e.rest.get("limit_kmh").and_then(Value::as_f64) {
            Some(limit) => Told::Say(format!(
                "ピットレーン速度超過、{limit:.0}キロまで落として。"
            )),
            None => say("ピットレーン速度超過、落として。"),
        },
        "rival" if driving => {
            let Some(gap) = e.rest.get("gap_s").and_then(Value::as_f64) else {
                return Told::Nothing;
            };
            // The engine keeps the side of a dead heat: -0.0 is behind.
            let ahead = gap.is_sign_positive();
            let laps = int(e, "laps").unwrap_or(0);
            let mut s = format!("ライバルの{}号車、", text(e, "number"));
            s.push_str(&match (ahead, laps) {
                (true, 0) => format!("前に{:.1}秒", gap.abs()),
                (false, 0) => format!("後ろ{:.1}秒", gap.abs()),
                (true, n) => format!("{n}周前"),
                (false, n) => format!("{n}周後ろ"),
            });
            // A gap that hardly moves is not worth the words.
            let trend = e.rest.get("trend_s_per_lap").and_then(Value::as_f64);
            if let Some(t) = trend.filter(|t| t.abs() >= RIVAL_TREND_S && laps == 0) {
                let by = t.abs();
                s.push_str(&match (ahead, t.is_sign_negative()) {
                    (true, true) => format!("、1周{by:.1}秒詰めてる"),
                    (true, false) => format!("、1周{by:.1}秒離されてる"),
                    (false, true) => format!("、1周{by:.1}秒詰められてる"),
                    (false, false) => format!("、1周{by:.1}秒広げてる"),
                });
            }
            s.push('。');
            Told::Say(s)
        }
        "gap_trend" if driving => {
            let (Some(gap), Some(trend)) = (
                e.rest.get("gap_s").and_then(Value::as_f64),
                e.rest.get("trend_s_per_lap").and_then(Value::as_f64),
            ) else {
                return Told::Nothing;
            };
            let n = text(e, "number");
            let by = trend.abs();
            match text(e, "kind").as_str() {
                "catching" => {
                    Told::Say(format!("前の{n}号車まで{gap:.1}秒、1周{by:.1}秒詰めてる。"))
                }
                "caught" => Told::Say(format!(
                    "後ろの{n}号車、{gap:.1}秒差で1周{by:.1}秒詰めてきてる。"
                )),
                "pulling_away" => {
                    Told::Say(format!("後ろとの差{gap:.1}秒、1周{by:.1}秒ずつ広げてる。"))
                }
                _ => Told::Nothing,
            }
        }
        _ => Told::Nothing,
    }
}

/// How far the pit box is, said on the way in: the marks and their words.
pub const STALL_MARKS: [(f64, &str); 3] = [
    (100.0, "ピット枠まで100。"),
    (50.0, "50。"),
    (20.0, "ここだ。"),
];

/// Counts down to the pit box on pit road, once per visit.
#[derive(Debug, Default)]
pub struct StallCall {
    /// Marks passed on this visit.
    told: usize,
}

impl StallCall {
    pub fn check(&mut self, v: &Values) -> Option<&'static str> {
        let Some(m) = v.get("to_stall").copied().filter(|_| is(v, "on_pit")) else {
            self.told = 0;
            return None;
        };
        // Stopped, or driven past: nothing more to count.
        if m < 0.0 || is(v, "in_stall") {
            self.told = STALL_MARKS.len();
            return None;
        }
        let due = STALL_MARKS.iter().take_while(|(at, _)| m <= *at).count();
        if due <= self.told {
            return None;
        }
        self.told = due;
        Some(STALL_MARKS[due - 1].1)
    }
}

/// The strategy is worked out by `vr`: only the words are missing.
fn advice(call: &str, a: &Value) -> Told {
    let car = || {
        a.pointer("/car/number")
            .and_then(Value::as_str)
            .map(|n| format!("{n}号車"))
            .unwrap_or_else(|| "車".into())
    };
    let count = |key: &str| number(a, key).unwrap_or(0.0);
    Told::Say(match call {
        "fuel_stop" => format!("燃料のため、{:.0}周目までにピット。", count("by_lap")),
        // Told ahead; the box call itself comes before pit road (`BoxCall`).
        "box_this_lap" => "この周ボックスだ。入口の手前でもう一度呼ぶ。".into(),
        "stay_out" => match number(a, "next") {
            Some(n) => {
                format!("ステイアウト、ステイアウト。この周は入らない、ピットは{n:.0}周目。")
            }
            None => "ステイアウト、ステイアウト。この周は入らない。".into(),
        },
        "window_open" => format!("{:.0}周目までならいつ入ってもいい。", count("until_lap")),
        "undercut_threat" => format!("後ろの{}に先に入られると抜かれる、先に入ろう。", car()),
        "answer" => format!(
            "後ろの{}がピット。{:.0}周以内に入ろう。",
            car(),
            count("within_laps")
        ),
        "undercut_chance" => format!("今入れば前の{}を抜ける、ピットに入ろう。", car()),
        "overcut_chance" => format!(
            "前の{}がピット。あと{:.0}周引っ張れば前に出る。",
            car(),
            count("laps")
        ),
        "cheap_stop" => "コーション中だ、今ピットに入ると得。".into(),
        "plan" => {
            let stops: Vec<String> = a
                .get("stops")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(Value::to_string)
                .collect();
            if stops.is_empty() {
                "ピット無しで完走する。".into()
            } else {
                format!("ピットは{}周目だ。", stops.join("周目と"))
            }
        }
        _ => return Told::Ask,
    })
}

/// Where the box call is made: this much of the lap before pit road begins,
/// and no later than this.
const BOX_FROM_PCT: f64 = 12.0;
const BOX_TO_PCT: f64 = 2.0;
/// Where pit road begins is not known yet: half way round, so that it is
/// never too late; the words say when to come in, not that it is now.
const BOX_LAP_PCT: f64 = 50.0;

/// The call to come in, made where the driver can act on it: on the way to
/// pit road on the lap of the stop, once.
#[derive(Debug, Default)]
pub struct BoxCall {
    told_lap: Option<f64>,
}

impl BoxCall {
    pub fn check(&mut self, v: &Values) -> Option<&'static str> {
        let stop_now = v.get("stop_in").is_some_and(|s| s.abs() < 0.5);
        if !(stop_now && is(v, "racing") && is(v, "on_track")) || is(v, "on_pit") {
            return None;
        }
        let lap = *v.get("lap")?;
        let (near, text) = match v.get("to_pit") {
            Some(d) => (
                (BOX_TO_PCT..=BOX_FROM_PCT).contains(d),
                "ボックス、ボックス。",
            ),
            None => (
                v.get("lap_pct").is_some_and(|p| *p >= BOX_LAP_PCT),
                "ボックス、ボックス。この周の終わりに入る。",
            ),
        };
        if !near || self.told_lap == Some(lap) {
            return None;
        }
        self.told_lap = Some(lap);
        Some(text)
    }
}

/// Closer than this, the car is fought with at every corner.
const BATTLE_S: f64 = 1.0;

/// What the agent is to know of the moment a call comes in: wheel to wheel,
/// the driver has room for a few words only.
pub fn pressure(v: &Values) -> Option<String> {
    if !(is(v, "racing") && is(v, "on_track")) || is(v, "on_pit") {
        return None;
    }
    let near = |k: &str| v.get(k).copied().filter(|s| (0.0..BATTLE_S).contains(s));
    let mut fight = Vec::new();
    if is(v, "alongside") {
        fight.push("横に車".to_string());
    }
    if let Some(s) = near("gap_ahead") {
        fight.push(format!("前と{s:.1}秒"));
    }
    if let Some(s) = near("gap_behind") {
        fight.push(format!("後ろと{s:.1}秒"));
    }
    (!fight.is_empty()).then(|| {
        format!(
            "いま接近戦（{}）。1 文、30 字までで、すぐ動ける一言だけ。命令は 2 回繰り返していい。",
            fight.join("・")
        )
    })
}

/// Several events of one moment: places gained one by one are one change, and
/// the same is not said twice.
pub fn merge(events: &[RaceEvent]) -> Vec<RaceEvent> {
    let mut out: Vec<RaceEvent> = Vec::new();
    for e in events {
        let same = out.iter_mut().find(|o| o.kind == e.kind);
        match (e.kind.as_str(), same) {
            ("position_changed", Some(o)) => {
                let from = o.rest.get("from").cloned();
                *o = e.clone();
                if let Some(from) = from {
                    o.rest.insert("from".into(), from);
                }
            }
            ("incident", Some(o)) => {
                let added = int(o, "added").unwrap_or(0) + int(e, "added").unwrap_or(0);
                *o = e.clone();
                o.rest.insert("added".into(), added.into());
            }
            _ => out.push(e.clone()),
        }
    }
    // Back where it was.
    out.retain(|e| e.kind != "position_changed" || e.rest.get("from") != e.rest.get("to"));
    out
}

/// Whether a condition only looks at the cars beside: the spotter's work.
pub fn spotters<'a>(keys: impl IntoIterator<Item = &'a str>) -> bool {
    let mut keys = keys.into_iter().peekable();
    keys.peek().is_some() && keys.all(|k| matches!(k, "alongside" | "left" | "right"))
}

/// What an event is about, for the log of the window.
pub fn about(e: &RaceEvent) -> String {
    match e.group() {
        Some(g) if e.kind != WATCH => g.label().to_string(),
        _ => Group::Strategy.label().to_string(),
    }
}

/// A part of the car as the engine names it (`LF suspension`), for the
/// radio.
fn part_name(part: &str) -> String {
    let (corner, rest) = match part.split_once(' ') {
        Some((c @ ("LF" | "RF" | "LR" | "RR"), rest)) => (Some(c), rest),
        _ => (None, part),
    };
    let what = match rest {
        "front" => "フロント",
        "rear" => "リア",
        "left" => "左側",
        "right" => "右側",
        "aero" => "エアロ",
        "suspension" => "サスペンション",
        "brake" => "ブレーキ",
        "engine" => "エンジン",
        other => other,
    };
    let corner = corner.map(|c| match c {
        "LF" => "左前の",
        "RF" => "右前の",
        "LR" => "左後ろの",
        _ => "右後ろの",
    });
    format!("{}{what}", corner.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(json: &str) -> RaceEvent {
        RaceEvent::parse(json).unwrap_or_else(|| panic!("{json}"))
    }

    fn values(v: &[(&str, f64)]) -> Values {
        v.iter().map(|(k, x)| (k.to_string(), *x)).collect()
    }

    fn racing() -> Values {
        values(&[
            ("racing", 1.0),
            ("on_track", 1.0),
            ("speed", 180.0),
            ("gap_ahead", 0.62),
            ("gap_behind", 1.24),
            ("position", 4.0),
        ])
    }

    fn said(json: &str, v: &Values) -> String {
        match tell(&event(json), v) {
            Told::Say(s) => s,
            other => panic!("{json}: {other:?}"),
        }
    }

    fn flag(name: &str) -> String {
        format!(r#"{{"type":"flag_raised","text":"t","flag":"{name}"}}"#)
    }

    #[test]
    fn the_field_is_told_in_few_words() {
        let v = racing();
        let stopped =
            |m: f64| format!(r#"{{"type":"stopped_ahead","text":"t","number":"7","ahead_m":{m}}}"#);
        assert_eq!(said(&stopped(499.9), &v), "前方490メートル、止まった車。");
        assert_eq!(said(&stopped(100.0), &v), "前方100メートル、止まった車。");
        assert_eq!(said(&stopped(99.9), &v), "すぐ前に止まった車、注意。");
        let trouble = |kind: &str, m: f64, corner: &str| {
            format!(
                r#"{{"type":"incident_ahead","text":"t","number":"7","kind":"{kind}","ahead_m":{m}{corner}}}"#
            )
        };
        assert_eq!(
            said(&trouble("off_track", 289.0, r#","corner":"スプーン""#), &v),
            "前方280メートル、スプーンで7号車がコースアウト。"
        );
        assert_eq!(
            said(&trouble("slow", 100.0, ""), &v),
            "前方100メートル、7号車がスロー。"
        );
        assert_eq!(
            said(&trouble("slow", 99.9, r#","corner":"130R""#), &v),
            "すぐ前、130Rで7号車がスロー、注意。"
        );
        let pace = |f: &str| format!(r#"{{"type":"pace","text":"t","flag":"{f}"}}"#);
        assert_eq!(said(&pace("free pass"), &v), "フリーパスだ、周回が戻る。");
        assert_eq!(
            said(&pace("waved around"), &v),
            "ウェーブアラウンド。ペースカーを抜いて列の後ろに付こう。"
        );
        assert_eq!(said(&pace("end of line"), &v), "列の最後尾に回された。");
        assert_eq!(tell(&event(&pace("other")), &v), Told::Nothing);
        let out =
            |me: bool| format!(r#"{{"type":"retired","text":"t","number":"7","is_player":{me}}}"#);
        assert_eq!(said(&out(false), &v), "7号車がリタイア。");
        assert_eq!(tell(&event(&out(true)), &v), Told::Nothing);
        let swap = |me: bool| {
            format!(r#"{{"type":"driver_changed","text":"t","number":"7","is_player":{me}}}"#)
        };
        assert_eq!(said(&swap(false), &v), "7号車がドライバー交代。");
        assert_eq!(tell(&event(&swap(true)), &v), Told::Nothing);
        let off = r#"{"type":"off_track","text":"t","lap":3}"#;
        assert_eq!(tell(&event(off), &v), Told::Nothing);
        assert_eq!(event(&stopped(300.0)).group(), Some(Group::Flag));
        assert!(event(&stopped(300.0)).urgent());
        assert_eq!(event(&out(false)).group(), Some(Group::Position));
        assert_eq!(event(&swap(false)).group(), Some(Group::Pit));
        assert_eq!(event(off).group(), Some(Group::Incident));
    }

    #[test]
    fn the_pit_box_is_counted_down_once() {
        let mut c = StallCall::default();
        let at = |m: f64| values(&[("on_pit", 1.0), ("to_stall", m)]);
        assert_eq!(c.check(&at(150.0)), None);
        assert_eq!(c.check(&at(100.0)), Some("ピット枠まで100。"));
        assert_eq!(c.check(&at(99.0)), None);
        assert_eq!(c.check(&at(50.0)), Some("50。"));
        // Too quick to say each: the nearest.
        let mut quick = StallCall::default();
        assert_eq!(quick.check(&at(40.0)), Some("50。"));
        assert_eq!(quick.check(&at(19.0)), Some("ここだ。"));
        assert_eq!(c.check(&at(20.0)), Some("ここだ。"));
        assert_eq!(c.check(&at(5.0)), None);
        // At the box itself: still told.
        assert_eq!(StallCall::default().check(&at(0.0)), Some("ここだ。"));
        // Past it, or stopped in it: nothing until the next visit.
        let mut past = StallCall::default();
        assert_eq!(past.check(&at(-1.0)), None);
        assert_eq!(past.check(&at(10.0)), None);
        let mut stall = values(&[("on_pit", 1.0), ("to_stall", 30.0), ("in_stall", 1.0)]);
        let mut parked = StallCall::default();
        assert_eq!(parked.check(&stall), None);
        stall.insert("in_stall".into(), 0.0);
        assert_eq!(parked.check(&stall), None);
        // Off pit road: the next visit counts again.
        assert_eq!(c.check(&values(&[("to_stall", 50.0)])), None);
        assert_eq!(c.check(&at(100.0)), Some("ピット枠まで100。"));
    }

    #[test]
    fn flags_are_said_as_they_are() {
        let v = racing();
        for (name, want) in [
            ("yellow", "イエロー、イエロー。"),
            ("yellow_waving", "イエロー、イエロー。近くだ、抑えて。"),
            ("caution", "コーション、コーション。追い抜き禁止。"),
            ("red", "レッドフラッグ、レッドフラッグ。減速。"),
            ("blue", "ブルーフラッグ、後ろに譲ろう。"),
            ("white", "ファイナルラップ。後ろを抑えよう。"),
            ("checkered", "チェッカー。4位だ、お疲れさま。"),
            (
                "black",
                "ブラックフラッグ、ブラックフラッグ。ペナルティだ、ピットで消化しよう。",
            ),
            (
                "repair",
                "ミートボールフラッグ。修理だ、ボックス、ボックス。",
            ),
            ("disqualify", "失格だ。"),
            ("debris", "デブリに注意。"),
            ("slow_car", "前に遅い車、注意。"),
            ("black_white", "白黒旗、走り方の警告だ。"),
            ("green", "グリーン。"),
        ] {
            assert_eq!(said(&flag(name), &v), want);
        }
        for (ahead, behind, want) in [
            (1.49, 1.5, "ファイナルラップ。前を狙おう。"),
            (1.5, 1.5, "ファイナルラップ。"),
        ] {
            let near = values(&[("gap_ahead", ahead), ("gap_behind", behind)]);
            assert_eq!(said(&flag("white"), &near), want);
        }
        // The green flag of a session that has not begun.
        assert_eq!(tell(&event(&flag("green")), &Values::new()), Told::Nothing);
        assert_eq!(tell(&event(&flag("one_lap_to_green")), &v), Told::Nothing);
        assert_eq!(
            said(&flag("checkered"), &Values::new()),
            "チェッカー。お疲れさま。"
        );
        // Out before the driver is over the line: told when the lap ends.
        let mut short = v.clone();
        short.insert("lap_pct".into(), 3.0);
        assert_eq!(tell(&event(&flag("checkered")), &short), Told::Nothing);
        short.insert("lap_pct".into(), 2.9);
        assert_eq!(
            said(&flag("checkered"), &short),
            "チェッカー。4位だ、お疲れさま。"
        );
        let lap = r#"{"type":"lap_completed","text":"t","lap":9}"#;
        assert_eq!(tell(&event(lap), &v), Told::Topic("lap"));
        short.insert("chequered".into(), 1.0);
        assert_eq!(said(lap, &short), "チェッカー。4位だ、お疲れさま。");
        let cleared = r#"{"type":"flag_cleared","text":"t","flag":"yellow"}"#;
        assert_eq!(said(cleared, &v), "イエロー解除。");
    }

    #[test]
    fn places_are_news_while_driving() {
        let moved = |from: i32, to: i32| {
            format!(r#"{{"type":"position_changed","text":"t","from":{from},"to":{to}}}"#)
        };
        assert_eq!(said(&moved(5, 4), &racing()), "4番手に上がった。");
        assert_eq!(said(&moved(5, 6), &racing()), "6番手に落ちた。");
        for (key, x) in [("on_pit", 1.0), ("speed", 29.9)] {
            let mut v = racing();
            v.insert(key.into(), x);
            assert_eq!(tell(&event(&moved(5, 6)), &v), Told::Nothing, "{key}");
        }
        let mut v = racing();
        v.insert("speed".into(), 30.0);
        assert_eq!(said(&moved(5, 6), &v), "6番手に落ちた。");
        let odd = r#"{"type":"position_changed","text":"t"}"#;
        assert_eq!(tell(&event(odd), &v), Told::Nothing);
    }

    #[test]
    fn small_matters_are_not_told() {
        let v = racing();
        let incident =
            |n: i32| format!(r#"{{"type":"incident","text":"t","added":{n},"total":9}}"#);
        assert_eq!(tell(&event(&incident(3)), &v), Told::Nothing);
        assert_eq!(tell(&event(&incident(4)), &v), Told::Topic("damage"));
        let near = |total: i32| {
            format!(r#"{{"type":"incident","text":"t","added":1,"total":{total},"limit":17}}"#)
        };
        assert_eq!(
            said(&near(12), &v),
            "インシデント12、失格まであと5。慎重に。"
        );
        assert_eq!(
            said(&near(16), &v),
            "インシデント16、失格まであと1。慎重に。"
        );
        assert_eq!(tell(&event(&near(11)), &v), Told::Nothing, "6 left");
        assert_eq!(tell(&event(&near(17)), &v), Told::Nothing, "already out");
        for kind in ["phase_changed", "session_changed", "pit_exit", "later"] {
            let e = event(&format!(r#"{{"type":"{kind}","text":"t"}}"#));
            assert_eq!(tell(&e, &v), Told::Nothing, "{kind}");
        }
        let pit = |me: bool| {
            format!(r#"{{"type":"pit_entry","text":"t","number":"16","is_player":{me}}}"#)
        };
        assert_eq!(said(&pit(false), &v), "16号車がピットイン。");
        assert_eq!(tell(&event(&pit(true)), &v), Told::Nothing);
        // Everybody comes in after the race.
        assert_eq!(tell(&event(&pit(false)), &Values::new()), Told::Nothing);
    }

    #[test]
    fn warnings_count_while_driving() {
        let part = |p: &str, l: &str, also: &str| {
            format!(
                r#"{{"type":"part_damage","text":"t","part":"{p}","level":"{l}","pct":50.0{also}}}"#
            )
        };
        assert_eq!(
            said(&part("front", "minor", ""), &racing()),
            "フロントに軽いダメージ。"
        );
        assert_eq!(
            said(
                &part("RF suspension", "major", r#","also":["front","aero"]"#),
                &racing()
            ),
            "右前のサスペンションに大きなダメージ。ほかにも2か所。"
        );
        assert_eq!(
            said(&part("engine", "destroyed", ""), &racing()),
            "エンジンが壊れた。"
        );
        // Heavy damage does not wait for its turn; a scratch does.
        assert!(event(&part("engine", "destroyed", "")).urgent());
        assert!(event(&part("front", "major", "")).urgent());
        assert!(!event(&part("front", "minor", "")).urgent());
        assert_eq!(
            said(&part("LR brake", "minor", ""), &racing()),
            "左後ろのブレーキに軽いダメージ。"
        );
        assert_eq!(
            said(&part("LF suspension", "minor", ""), &racing()),
            "左前のサスペンションに軽いダメージ。"
        );
        assert_eq!(
            said(&part("RR brake", "minor", ""), &racing()),
            "右後ろのブレーキに軽いダメージ。"
        );
        assert_eq!(
            said(&part("rear", "minor", ""), &racing()),
            "リアに軽いダメージ。"
        );
        assert_eq!(
            said(&part("left", "minor", ""), &racing()),
            "左側に軽いダメージ。"
        );
        assert_eq!(
            said(&part("right", "minor", ""), &racing()),
            "右側に軽いダメージ。"
        );
        assert_eq!(
            said(&part("aero", "minor", ""), &racing()),
            "エアロに軽いダメージ。"
        );
        assert_eq!(
            said(&part("wing", "minor", ""), &racing()),
            "wingに軽いダメージ。"
        );
        assert_eq!(
            tell(&event(&part("front", "scratch", "")), &racing()),
            Told::Nothing
        );
        let lock = |axle: &str, corner: &str| {
            format!(r#"{{"type":"lock_up","text":"t","wheel":"lf","axle":"{axle}"{corner}}}"#)
        };
        assert_eq!(
            said(&lock("front", r#","corner":"ヘアピン""#), &racing()),
            "ヘアピンでフロントがロックしてる。"
        );
        assert_eq!(said(&lock("rear", ""), &racing()), "リアがロックしてる。");
        assert_eq!(
            tell(&event(&lock("rear", "")), &values(&[("speed", 0.0)])),
            Told::Nothing
        );
        let spin = |axle: &str, corner: &str| {
            format!(r#"{{"type":"wheel_spin","text":"t","wheel":"lr","axle":"{axle}"{corner}}}"#)
        };
        assert_eq!(
            said(&spin("rear", r#","corner":"ヘアピン""#), &racing()),
            "ヘアピンの立ち上がりでリアが空転してる、アクセルを丁寧に。"
        );
        assert_eq!(
            said(&spin("front", ""), &racing()),
            "フロントが空転してる、アクセルを丁寧に。"
        );
        assert_eq!(
            tell(&event(&spin("rear", "")), &values(&[("speed", 0.0)])),
            Told::Nothing
        );
        for (c, want) in [
            ("lf", "左前"),
            ("rf", "右前"),
            ("lr", "左後ろ"),
            ("rr", "右後ろ"),
        ] {
            let air = format!(
                r#"{{"type":"tyre_pressure_loss","text":"t","corner":"{c}","kpa":150.0,"from_kpa":185.0}}"#
            );
            assert_eq!(
                said(&air, &racing()),
                format!("{want}の空気圧が下がってる、パンクかもしれない。")
            );
        }
        assert_eq!(
            said(r#"{"type":"engine_stalled","text":"t"}"#, &racing()),
            "エンジンストール、かけ直そう。"
        );
        let warning = |w: &str| format!(r#"{{"type":"damage","text":"t","warning":"{w}"}}"#);
        let v = racing();
        for v in [&v, &Values::new()] {
            assert_eq!(tell(&event(&warning("damage")), v), Told::Topic("damage"));
        }
        for (w, want) in [
            ("water_temp", "水温が高い、前から離れて冷やそう。"),
            ("oil_temp", "油温が高い、少し抑えよう。"),
            ("oil_pressure", "油圧が低い、止めた方がいい。"),
            ("fuel_pressure", "燃圧が低い、ガス欠に注意。"),
        ] {
            assert_eq!(said(&warning(w), &v), want);
        }
        assert_eq!(tell(&event(&warning("other")), &v), Told::Ask);
        // Towed back to the pits.
        let mut towed = racing();
        towed.insert("speed".into(), 0.0);
        assert_eq!(
            tell(&event(&warning("oil_pressure")), &towed),
            Told::Nothing
        );
        let mut out = racing();
        out.insert("on_track".into(), 0.0);
        assert_eq!(tell(&event(&warning("oil_pressure")), &out), Told::Nothing);
    }

    #[test]
    fn fuel_weather_laps_and_settings() {
        let v = racing();
        let fuel = r#"{"type":"fuel_low","text":"t","laps":2.46}"#;
        assert_eq!(tell(&event(fuel), &v), Told::Topic("fuel"));
        for (kind, topic) in [
            ("lap_completed", "lap"),
            ("personal_best", "lap"),
            ("weather_changed", "weather"),
        ] {
            let e = event(&format!(r#"{{"type":"{kind}","text":"t","lap":3}}"#));
            assert_eq!(tell(&e, &v), Told::Topic(topic));
            assert!(crate::directive::TELL_TOPICS.contains(&topic));
        }
        let set = |c: &str| {
            format!(r#"{{"type":"adjustment","text":"t","control":"{c}","from":54.0,"to":54.5}}"#)
        };
        assert_eq!(said(&set("brake_bias"), &v), "ブレーキバイアス 54.5。");
        assert_eq!(said(&set("traction_control"), &v), "トラコン 54.5。");
        assert_eq!(said(&set("abs"), &v), "ABS 54.5。");
        assert_eq!(said(&set("weight_jacker"), &v), "weight jacker 54.5。");
        let odd = r#"{"type":"adjustment","text":"t","control":"abs"}"#;
        assert_eq!(tell(&event(odd), &v), Told::Nothing);
    }

    #[test]
    fn strategy_is_put_into_words() {
        let v = racing();
        let a = |json: &str| format!(r#"{{"type":"strategy","text":"t","advice":{json}}}"#);
        let car = r#""car":{"number":"16"},"gap_s":1.24,"gain_s":0.8"#;
        for (json, want) in [
            (
                r#"{"call":"fuel_stop","by_lap":12}"#.to_string(),
                "燃料のため、12周目までにピット。",
            ),
            (
                r#"{"call":"box_this_lap","lap":8}"#.into(),
                "この周ボックスだ。入口の手前でもう一度呼ぶ。",
            ),
            (
                r#"{"call":"stay_out","next":15}"#.into(),
                "ステイアウト、ステイアウト。この周は入らない、ピットは15周目。",
            ),
            (
                r#"{"call":"stay_out","next":null}"#.into(),
                "ステイアウト、ステイアウト。この周は入らない。",
            ),
            (
                r#"{"call":"window_open","until_lap":9}"#.into(),
                "9周目までならいつ入ってもいい。",
            ),
            (
                format!(r#"{{"call":"undercut_threat",{car}}}"#),
                "後ろの16号車に先に入られると抜かれる、先に入ろう。",
            ),
            (
                r#"{"call":"answer","car":{"number":"16"},"within_laps":2}"#.into(),
                "後ろの16号車がピット。2周以内に入ろう。",
            ),
            (
                format!(r#"{{"call":"undercut_chance",{car}}}"#),
                "今入れば前の16号車を抜ける、ピットに入ろう。",
            ),
            (
                r#"{"call":"overcut_chance","car":{"number":"16"},"laps":3}"#.into(),
                "前の16号車がピット。あと3周引っ張れば前に出る。",
            ),
            (
                r#"{"call":"cheap_stop"}"#.into(),
                "コーション中だ、今ピットに入ると得。",
            ),
            (
                r#"{"call":"plan","stops":[]}"#.into(),
                "ピット無しで完走する。",
            ),
            (
                r#"{"call":"plan","stops":[8,16]}"#.into(),
                "ピットは8周目と16周目だ。",
            ),
        ] {
            assert_eq!(said(&a(&json), &v), want);
        }
        assert_eq!(tell(&event(&a(r#"{"call":"new"}"#)), &v), Told::Ask);
        assert_eq!(tell(&RaceEvent::planned("t".into()), &v), Told::Ask);
        assert_eq!(tell(&RaceEvent::watch("t".into()), &v), Told::Ask);
    }

    #[test]
    fn the_box_call_comes_once_on_the_way_to_pit_road() {
        let at = |stop_in: f64, to_pit: Option<f64>, lap_pct: f64, lap: f64| {
            let mut v = racing();
            v.insert("stop_in".into(), stop_in);
            v.insert("lap".into(), lap);
            v.insert("lap_pct".into(), lap_pct);
            if let Some(d) = to_pit {
                v.insert("to_pit".into(), d);
            }
            v
        };
        let mut b = BoxCall::default();
        // Not the lap of the stop, or too far from pit road.
        assert_eq!(b.check(&at(1.0, Some(5.0), 90.0, 7.0)), None);
        assert_eq!(b.check(&at(0.5, Some(5.0), 90.0, 7.0)), None);
        assert_eq!(b.check(&at(0.0, Some(12.1), 80.0, 8.0)), None);
        // Too late to act on.
        assert_eq!(b.check(&at(0.0, Some(1.9), 90.0, 8.0)), None);
        assert_eq!(
            b.check(&at(0.0, Some(12.0), 80.0, 8.0)),
            Some("ボックス、ボックス。")
        );
        // Once a lap.
        assert_eq!(b.check(&at(0.0, Some(2.0), 90.0, 8.0)), None);
        assert_eq!(
            b.check(&at(0.0, Some(2.0), 90.0, 9.0)),
            Some("ボックス、ボックス。")
        );
        // Where pit road begins is not known: half way round, saying when.
        let mut b = BoxCall::default();
        assert_eq!(b.check(&at(0.0, None, 49.9, 8.0)), None);
        assert_eq!(
            b.check(&at(0.0, None, 50.0, 8.0)),
            Some("ボックス、ボックス。この周の終わりに入る。")
        );
        // In the pits already, or not racing.
        let mut b = BoxCall::default();
        let mut pitting = at(0.0, Some(5.0), 90.0, 8.0);
        pitting.insert("on_pit".into(), 1.0);
        assert_eq!(b.check(&pitting), None);
        let mut slow = at(0.0, Some(5.0), 90.0, 8.0);
        slow.insert("racing".into(), 0.0);
        assert_eq!(b.check(&slow), None);
        let mut stop = at(0.0, Some(5.0), 90.0, 8.0);
        stop.remove("stop_in");
        assert_eq!(b.check(&stop), None);
    }

    #[test]
    fn wheel_to_wheel_the_answers_are_short() {
        let mut v = racing();
        // 0.62 ahead, 1.24 behind.
        assert_eq!(
            pressure(&v).as_deref(),
            Some(
                "いま接近戦（前と0.6秒）。1 文、30 字までで、すぐ動ける一言だけ。命令は 2 回繰り返していい。"
            )
        );
        v.insert("gap_ahead".into(), 1.0);
        v.insert("gap_behind".into(), 0.99);
        v.insert("alongside".into(), 1.0);
        assert_eq!(
            pressure(&v).as_deref(),
            Some(
                "いま接近戦（横に車・後ろと1.0秒）。1 文、30 字までで、すぐ動ける一言だけ。命令は 2 回繰り返していい。"
            )
        );
        v.insert("gap_behind".into(), 1.0);
        v.insert("alongside".into(), 0.0);
        assert_eq!(pressure(&v), None);
        // Not in the pits, nor outside the race.
        let mut pits = racing();
        pits.insert("on_pit".into(), 1.0);
        assert_eq!(pressure(&pits), None);
        let mut slow = racing();
        slow.insert("racing".into(), 0.0);
        assert_eq!(pressure(&slow), None);
    }

    #[test]
    fn what_belongs_together_is_told_once() {
        let moved = |from: i32, to: i32| {
            event(&format!(
                r#"{{"type":"position_changed","text":"t","from":{from},"to":{to}}}"#
            ))
        };
        let m = merge(&[moved(5, 7), moved(7, 9), moved(9, 10)]);
        assert_eq!(m.len(), 1);
        assert_eq!(
            said(
                r#"{"type":"position_changed","text":"t","from":5,"to":10}"#,
                &racing()
            ),
            match tell(&m[0], &racing()) {
                Told::Say(s) => s,
                o => panic!("{o:?}"),
            }
        );
        // There and back again.
        assert!(merge(&[moved(5, 6), moved(6, 5)]).is_empty());
        let hit = |n: i32, t: i32| {
            event(&format!(
                r#"{{"type":"incident","text":"t","added":{n},"total":{t}}}"#
            ))
        };
        let m = merge(&[hit(2, 2), hit(2, 4)]);
        assert_eq!(m.len(), 1);
        assert_eq!(tell(&m[0], &racing()), Told::Topic("damage"));
        let y = event(&flag("yellow"));
        assert_eq!(merge(&[y.clone(), hit(1, 1)]).len(), 2);
        assert_eq!(about(&y), "旗");
        assert_eq!(about(&RaceEvent::watch("t".into())), "作戦");
    }

    #[test]
    fn conditions_of_the_spotter() {
        assert!(spotters(["alongside"]));
        assert!(spotters(["left", "right"]));
        assert!(!spotters(["alongside", "lap"]));
        assert!(!spotters([]));
    }

    #[test]
    fn what_crew_chief_calls_is_called_too() {
        let v = racing();
        let fl = |me: bool, t: f64| {
            format!(
                r#"{{"type":"fastest_lap","text":"t","number":"7","time_s":{t},"is_player":{me}}}"#
            )
        };
        assert_eq!(said(&fl(true, 92.44), &v), "ファステストラップ、1分32秒4。");
        assert_eq!(said(&fl(true, 59.96), &v), "ファステストラップ、1分0秒0。");
        assert_eq!(said(&fl(true, 41.25), &v), "ファステストラップ、41秒3。");
        assert_eq!(
            said(r#"{"type":"fastest_lap","text":"t","is_player":true}"#, &v),
            "ファステストラップ。"
        );
        assert_eq!(said(&fl(false, 90.0), &v), "7号車がファステストラップ。");
        let practice = values(&[("on_track", 1.0), ("speed", 180.0)]);
        assert_eq!(tell(&event(&fl(false, 90.0)), &practice), Told::Nothing);

        let pen = |s: f64| format!(r#"{{"type":"penalty","text":"t","added_s":{s}}}"#);
        assert_eq!(said(&pen(5.0), &v), "ペナルティ、5秒加算。");
        assert_eq!(said(&pen(0.5), &v), "ペナルティが出た。");
        let inv = r#"{"type":"lap_invalidated","text":"t","lap":4}"#;
        assert_eq!(said(inv, &v), "この周はトラックリミットで無効。");
        let parked = values(&[("speed", 0.0)]);
        assert_eq!(tell(&event(inv), &parked), Told::Nothing);

        let temp = |c: &str, st: &str| {
            format!(
                r#"{{"type":"tyre_temp","text":"t","corner":"{c}","temp_c":111,"state":"{st}"}}"#
            )
        };
        assert_eq!(
            said(&temp("lf", "hot"), &v),
            "左フロントが熱い、少しいたわろう。"
        );
        assert_eq!(
            said(&temp("RR", "cold"), &v),
            "右リアが冷えてる、温めていこう。"
        );
        assert_eq!(tell(&event(&temp("lr", "odd")), &v), Told::Nothing);
        assert_eq!(tell(&event(&temp("lf", "hot")), &parked), Told::Nothing);
        let wear = r#"{"type":"tyre_wear","text":"t","corner":"rf","tread_pct":29.6}"#;
        assert_eq!(said(wear, &v), "右フロントの残り溝30パーセント。");
        let no_wear = r#"{"type":"tyre_wear","text":"t","corner":"rf"}"#;
        assert_eq!(tell(&event(no_wear), &v), Told::Nothing);
        let brakes = r#"{"type":"brake_temp","text":"t","corner":"lr","temp_c":960}"#;
        assert_eq!(
            said(brakes, &v),
            "左リアのブレーキが熱い、踏み方を抑えよう。"
        );
        let odd = r#"{"type":"brake_temp","text":"t","corner":"x","temp_c":960}"#;
        assert_eq!(said(odd, &v), "タイヤのブレーキが熱い、踏み方を抑えよう。");
        // Brakes glow on the way into the pits too: only while driving.
        assert_eq!(tell(&event(brakes), &parked), Told::Nothing);
        let at = |kmh: f64| values(&[("speed", kmh)]);
        assert!(matches!(
            tell(&event(brakes), &at(DRIVING_KMH)),
            Told::Say(_)
        ));
        assert_eq!(tell(&event(brakes), &at(DRIVING_KMH - 0.1)), Told::Nothing);

        let window = |o: &str| format!(r#"{{"type":"pit_window","text":"t","open":{o}}}"#);
        assert_eq!(said(&window("true"), &v), "ピットウィンドウ、オープン。");
        assert_eq!(said(&window("false"), &v), "ピットウィンドウ、クローズ。");
        assert_eq!(tell(&event(&window("null")), &v), Told::Nothing);
        let track = |a: f64, b: f64| {
            format!(r#"{{"type":"track_temp","text":"t","from_c":{a},"to_c":{b}}}"#)
        };
        assert_eq!(said(&track(30.0, 33.4), &v), "路面温度が33度に上がった。");
        assert_eq!(said(&track(33.0, 30.0), &v), "路面温度が30度に下がった。");
        assert_eq!(
            tell(&event(r#"{"type":"track_temp","text":"t","to_c":30}"#), &v),
            Told::Nothing
        );
        let left = |l: &str| format!(r#"{{"type":"race_progress","text":"t","label":"{l}"}}"#);
        for (label, words) in [
            ("half time", "レース折り返し。"),
            ("half distance", "レース折り返し。"),
            ("10 minutes left", "残り10分。"),
            ("5 minutes left", "残り5分。"),
            ("2 minutes left", "残り2分。"),
            ("5 laps left", "残り5周。"),
            ("2 laps left", "残り2周。"),
        ] {
            assert_eq!(said(&left(label), &v), words);
        }
        assert_eq!(tell(&event(&left("soon")), &v), Told::Nothing);

        let traffic = |k: &str| {
            format!(r#"{{"type":"traffic","text":"t","number":"51","kind":"{k}","gap_s":1.2}}"#)
        };
        assert_eq!(
            said(&traffic("faster_class"), &v),
            "後ろから速いクラス、51号車。"
        );
        assert_eq!(
            said(&traffic("being_lapped"), &v),
            "後ろからトップが来る、ブルーだ。"
        );
        assert_eq!(said(&traffic("lapping"), &v), "前に周回遅れ、51号車。");
        assert_eq!(tell(&event(&traffic("other")), &v), Told::Nothing);
        assert_eq!(tell(&event(&traffic("lapping")), &parked), Told::Nothing);

        let gap = |k: &str| {
            format!(
                r#"{{"type":"gap_trend","text":"t","number":"7","kind":"{k}","gap_s":1.24,"trend_s_per_lap":-0.31}}"#
            )
        };
        assert_eq!(
            said(&gap("catching"), &v),
            "前の7号車まで1.2秒、1周0.3秒詰めてる。"
        );
        assert_eq!(
            said(&gap("caught"), &v),
            "後ろの7号車、1.2秒差で1周0.3秒詰めてきてる。"
        );
        let away = r#"{"type":"gap_trend","text":"t","number":"7","kind":"pulling_away","gap_s":2.06,"trend_s_per_lap":0.27}"#;
        assert_eq!(said(away, &v), "後ろとの差2.1秒、1周0.3秒ずつ広げてる。");
        assert_eq!(tell(&event(&gap("other")), &v), Told::Nothing);
        assert_eq!(tell(&event(&gap("catching")), &parked), Told::Nothing);
        let no_trend =
            r#"{"type":"gap_trend","text":"t","number":"7","kind":"caught","gap_s":1.0}"#;
        assert_eq!(tell(&event(no_trend), &v), Told::Nothing);

        let clock = |k: &str| {
            format!(
                r#"{{"type":"session_clock","text":"t","kind":"{k}","time_left_s":80.0,"lap_s":90.0}}"#
            )
        };
        assert_eq!(
            said(&clock("last_lap"), &v),
            "これがラストラップ、決めよう。"
        );
        assert_eq!(said(&clock("one_more"), &v), "このあともう1周いける。");
        assert_eq!(tell(&event(&clock("other")), &v), Told::Nothing);
        assert_eq!(tell(&event(&clock("last_lap")), &parked), Told::Nothing);

        let fast = r#"{"type":"pit_speeding","text":"t","speed_kmh":74.2,"limit_kmh":72.0}"#;
        assert_eq!(
            said(fast, &parked),
            "ピットレーン速度超過、72キロまで落として。"
        );
        let no_limit = r#"{"type":"pit_speeding","text":"t"}"#;
        assert_eq!(said(no_limit, &v), "ピットレーン速度超過、落として。");
        let off = r#"{"type":"pit_speeding","text":"t","limit_kmh":72.0,"limiter_on":false}"#;
        assert_eq!(said(off, &v), "ピットレーン速度超過、リミッター入れて。");
        let on = r#"{"type":"pit_speeding","text":"t","limit_kmh":72.0,"limiter_on":true}"#;
        assert_eq!(said(on, &v), "ピットレーン速度超過、72キロまで落として。");

        let start = |from: u32, to: u32| {
            format!(r#"{{"type":"race_start","text":"t","from":{from},"to":{to}}}"#)
        };
        assert_eq!(said(&start(8, 5), &v), "いいスタート、3つ上げてP5。");
        assert_eq!(
            said(&start(4, 6), &v),
            "スタートで2つ落としてP6、取り返そう。"
        );
        assert_eq!(said(&start(4, 4), &v), "スタートはポジションキープ、P4。");
        assert_eq!(
            tell(&event(r#"{"type":"race_start","text":"t"}"#), &v),
            Told::Nothing
        );

        let p2p = |left: i32| format!(r#"{{"type":"push_to_pass","text":"t","left":{left}}}"#);
        assert_eq!(said(&p2p(3), &v), "プッシュ・トゥ・パス、残り3。");
        assert_eq!(said(&p2p(0), &v), "プッシュ・トゥ・パス、もう残ってない。");
        assert_eq!(tell(&event(&p2p(3)), &parked), Told::Nothing);
        assert_eq!(
            tell(&event(r#"{"type":"push_to_pass","text":"t"}"#), &v),
            Told::Nothing
        );

        let rival = |gap: f64, laps: i32, trend: f64| {
            format!(
                r#"{{"type":"rival","text":"t","number":"12","gap_s":{gap},"laps":{laps},"trend_s_per_lap":{trend}}}"#
            )
        };
        for ((gap, laps, trend), want) in [
            (
                (2.34, 0, -0.21),
                "ライバルの12号車、前に2.3秒、1周0.2秒詰めてる。",
            ),
            (
                (2.34, 0, 0.31),
                "ライバルの12号車、前に2.3秒、1周0.3秒離されてる。",
            ),
            (
                (-1.5, 0, -0.05),
                "ライバルの12号車、後ろ1.5秒、1周0.1秒詰められてる。",
            ),
            (
                (-1.5, 0, 0.06),
                "ライバルの12号車、後ろ1.5秒、1周0.1秒広げてる。",
            ),
            ((-1.5, 0, 0.049), "ライバルの12号車、後ろ1.5秒。"),
            ((95.0, 1, -0.5), "ライバルの12号車、1周前。"),
            ((-95.0, 2, 0.5), "ライバルの12号車、2周後ろ。"),
        ] {
            assert_eq!(said(&rival(gap, laps, trend), &v), want);
        }
        assert_eq!(
            said(
                r#"{"type":"rival","text":"t","number":"12","gap_s":0.8}"#,
                &v
            ),
            "ライバルの12号車、前に0.8秒。"
        );
        assert_eq!(tell(&event(&rival(1.0, 0, 0.0)), &parked), Told::Nothing);
        assert_eq!(
            tell(&event(r#"{"type":"rival","text":"t","number":"12"}"#), &v),
            Told::Nothing
        );

        let battery = r#"{"type":"battery","text":"t","pct":19.6,"used_pct":5.2}"#;
        assert_eq!(said(battery, &v), "バッテリー残り20%、1周5%使ってる。");
        let laps = |n: f64| {
            format!(r#"{{"type":"battery","text":"t","pct":19.6,"used_pct":5.2,"laps_left":{n}}}"#)
        };
        assert_eq!(
            said(&laps(3.7), &v),
            "バッテリー残り20%、1周5%使ってる、あと3周分。"
        );
        assert_eq!(
            said(&laps(1.0), &v),
            "バッテリー残り20%、1周5%使ってる、あと1周分。"
        );
        assert_eq!(
            said(&laps(0.9), &v),
            "バッテリー残り20%、1周5%使ってる、1周もたない。"
        );
        assert_eq!(
            said(r#"{"type":"battery","text":"t","pct":9.0}"#, &v),
            "バッテリー残り9%。"
        );
        assert_eq!(tell(&event(battery), &parked), Told::Nothing);
        assert_eq!(
            tell(&event(r#"{"type":"battery","text":"t"}"#), &v),
            Told::Nothing
        );

        let drs = r#"{"type":"drs_available","text":"t"}"#;
        assert_eq!(said(drs, &v), "DRS使える。");
        assert_eq!(tell(&event(drs), &parked), Told::Nothing);
        let mut gone = v.clone();
        gone.insert("drs_available".into(), 0.0);
        assert_eq!(tell(&event(drs), &gone), Told::Nothing, "passed the zone");
        gone.insert("drs_available".into(), 1.0);
        assert_eq!(said(drs, &gone), "DRS使える。");

        for (kind, group) in [
            ("drs_available", Group::Adjustment),
            ("battery", Group::Fuel),
            ("rival", Group::Position),
            ("push_to_pass", Group::Adjustment),
            ("race_start", Group::Position),
            ("pit_speeding", Group::Pit),
            ("session_clock", Group::Session),
            ("gap_trend", Group::Position),
            ("fastest_lap", Group::Lap),
            ("penalty", Group::Incident),
            ("lap_invalidated", Group::Incident),
            ("tyre_temp", Group::Incident),
            ("tyre_wear", Group::Incident),
            ("brake_temp", Group::Incident),
            ("pit_window", Group::Pit),
            ("track_temp", Group::Weather),
            ("race_progress", Group::Session),
            ("traffic", Group::Flag),
        ] {
            assert_eq!(Group::of(kind), Some(group), "{kind}");
        }
    }

    #[test]
    fn a_mandatory_stop_not_made_is_an_order() {
        let v = racing();
        let closing = |rest: &str| {
            format!(r#"{{"type":"mandatory_stop","text":"t","kind":"closing"{rest}}}"#)
        };
        assert_eq!(
            said(&closing(r#","laps_left":1"#), &v),
            "義務ピットがまだだ、この周が最後。ボックス、ボックス。"
        );
        assert_eq!(
            said(&closing(r#","time_left_s":120.0"#), &v),
            "義務ピットがまだだ、窓が閉まるまであと2分。ボックスしよう。"
        );
        assert_eq!(
            said(&closing(r#","time_left_s":60.5"#), &v),
            "義務ピットがまだだ、窓が閉まるまであと2分。ボックスしよう。"
        );
        assert_eq!(
            said(&closing(r#","time_left_s":60.0"#), &v),
            "義務ピットがまだだ、窓が閉まるまであと1分。ボックスしよう。"
        );
        assert_eq!(
            said(&closing(r#","time_left_s":59.9"#), &v),
            "義務ピットがまだだ、窓が閉まる。ボックス、ボックス。"
        );
        let missed = r#"{"type":"mandatory_stop","text":"t","kind":"missed"}"#;
        assert_eq!(said(missed, &v), "義務ピットを逃した、ペナルティが来る。");
        let other = r#"{"type":"mandatory_stop","text":"t","kind":"other"}"#;
        assert_eq!(tell(&event(other), &v), Told::Nothing);
        assert_eq!(Group::of("mandatory_stop"), Some(Group::Pit));
        assert!(event(&closing(r#","laps_left":1"#)).urgent());
        assert!(event(missed).urgent());
    }

    #[test]
    fn the_fuel_at_half_distance() {
        let v = racing();
        let check = |state: &str, rest: &str| {
            format!(
                r#"{{"type":"fuel_check","text":"t","state":"{state}","per_lap_l":2.5,"to_finish_l":1.0{rest}}}"#
            )
        };
        assert_eq!(said(&check("ok", ""), &v), "燃料は大丈夫、最後まで持つ。");
        assert_eq!(
            said(&check("tight", ""), &v),
            "燃料はぎりぎりだ、少し抑えていこう。"
        );
        assert_eq!(
            said(&check("save", r#","stops":1,"target_per_lap_l":2.29"#), &v),
            "燃料が厳しい。1周2.2リッターに抑えればピット無しで届く。"
        );
        assert_eq!(
            said(&check("save", r#","stops":2,"target_per_lap_l":2.3"#), &v),
            "燃料が厳しい。1周2.3リッターに抑えればピットを1回減らせる。"
        );
        assert_eq!(tell(&event(&check("save", "")), &v), Told::Topic("fuel"));
        assert_eq!(tell(&event(&check("stop", "")), &v), Told::Topic("fuel"));
        assert_eq!(tell(&event(&check("other", "")), &v), Told::Nothing);
        assert_eq!(Group::of("fuel_check"), Some(Group::Fuel));
    }

    #[test]
    fn a_penalty_to_serve_is_told_with_what_to_do() {
        let v = racing();
        let pen = |kind: &str, state: &str, rest: &str| {
            format!(
                r#"{{"type":"penalty_to_serve","text":"t","kind":"{kind}","state":"{state}"{rest}}}"#
            )
        };
        assert_eq!(
            said(&pen("drive_through", "new", r#","laps_left":3"#), &v),
            "ドライブスルーペナルティ。3周以内にピットで消化しよう。"
        );
        assert_eq!(
            said(&pen("stop_go", "new", r#","seconds":10.0"#), &v),
            "10秒のストップアンドゴーペナルティ。ピットで消化しよう。"
        );
        assert_eq!(
            said(&pen("stop_go", "new", ""), &v),
            "ストップアンドゴーペナルティ。ピットで消化しよう。"
        );
        assert_eq!(
            said(&pen("time", "new", r#","seconds":5.0"#), &v),
            "5秒のタイムペナルティが出た。"
        );
        assert_eq!(
            said(&pen("slow_down", "new", r#","seconds":1.24"#), &v),
            "スローダウンペナルティ、1.2秒返そう。"
        );
        assert_eq!(
            said(&pen("slow_down", "new", ""), &v),
            "スローダウンペナルティ、ポジションを返そう。"
        );
        assert_eq!(
            said(&pen("drive_through", "last_lap", ""), &v),
            "ドライブスルーの消化はこの周が最後。ボックス、ボックス。"
        );
        assert_eq!(
            said(&pen("drive_through", "served", ""), &v),
            "ペナルティ消化、よし。"
        );
        assert_eq!(
            said(&pen("slow_down", "last_lap", ""), &v),
            "スローダウンの消化はこの周が最後。ボックス、ボックス。"
        );
        assert_eq!(
            said(&pen("stop_go", "cleared", ""), &v),
            "ペナルティが取り消された。"
        );
        assert_eq!(
            tell(&event(&pen("stop_go", "other", "")), &v),
            Told::Nothing
        );
        assert_eq!(Group::of("penalty_to_serve"), Some(Group::Incident));
        assert!(event(&pen("stop_go", "new", "")).urgent());
        assert!(event(&pen("stop_go", "last_lap", "")).urgent());
        assert!(!event(&pen("stop_go", "served", "")).urgent());
    }

    #[test]
    fn the_place_behind_the_pace_car() {
        let v = racing();
        let order = |line: i32, lines: i32, number: Option<&str>| {
            let follow = number
                .map(|n| format!(r#","number":"{n}""#))
                .unwrap_or_default();
            format!(
                r#"{{"type":"pace_order","text":"t","line":{line},"row":3,"lines":{lines}{follow}}}"#
            )
        };
        assert_eq!(
            said(&order(1, 2, Some("12")), &v),
            "隊列は12号車の後ろ、イン側の列。"
        );
        assert_eq!(
            said(&order(2, 2, Some("7")), &v),
            "隊列は7号車の後ろ、アウト側の列。"
        );
        assert_eq!(said(&order(1, 1, Some("7")), &v), "隊列は7号車の後ろ。");
        assert_eq!(
            said(&order(3, 3, Some("7")), &v),
            "隊列は7号車の後ろ、3列目。"
        );
        assert_eq!(
            said(&order(2, 2, None), &v),
            "隊列の先頭、ペースカーの後ろ、アウト側の列。"
        );
        assert_eq!(
            tell(&event(r#"{"type":"pace_order","text":"t"}"#), &v),
            Told::Nothing
        );
        assert_eq!(Group::of("pace_order"), Some(Group::Flag));
    }

    #[test]
    fn news_of_the_others() {
        let v = racing();
        let pit = |leader: bool| {
            format!(
                r#"{{"type":"pit_entry","text":"t","number":"7","is_player":false,"is_leader":{leader}}}"#
            )
        };
        assert_eq!(said(&pit(true), &v), "トップの7号車がピットイン。");
        assert_eq!(said(&pit(false), &v), "7号車がピットイン。");
        let tyres = |leader: bool| {
            format!(
                r#"{{"type":"tyre_change","text":"t","number":"7","from":"soft","to":"wet","is_leader":{leader}}}"#
            )
        };
        assert_eq!(
            said(&tyres(true), &v),
            "トップの7号車がタイヤをwetに替えた。"
        );
        assert_eq!(said(&tyres(false), &v), "7号車がタイヤをwetに替えた。");
        let mut practice = v.clone();
        practice.insert("racing".into(), 0.0);
        assert_eq!(tell(&event(&tyres(false)), &practice), Told::Nothing);
        let leader = |me: bool, class: &str| {
            format!(
                r#"{{"type":"leader_changed","text":"t","number":"7","is_player":{me}{class}}}"#
            )
        };
        assert_eq!(said(&leader(false, ""), &v), "トップが7号車に替わった。");
        assert_eq!(
            said(&leader(false, r#","class_name":"GT3""#), &v),
            "GT3のトップが7号車に替わった。"
        );
        assert_eq!(tell(&event(&leader(true, "")), &v), Told::Nothing);
        assert_eq!(Group::of("tyre_change"), Some(Group::Pit));
        assert_eq!(Group::of("leader_changed"), Some(Group::Position));
    }

    #[test]
    fn a_slower_class_ahead() {
        let v = racing();
        let slow = |battling: bool| {
            format!(
                r#"{{"type":"traffic","text":"t","number":"55","kind":"slower_class","gap_s":2.0,"battling":{battling}}}"#
            )
        };
        assert_eq!(said(&slow(false), &v), "前に遅いクラス、55号車。");
        assert_eq!(
            said(&slow(true), &v),
            "前に遅いクラス、55号車がバトル中。抜き方に注意。"
        );
        assert_eq!(
            said(
                r#"{"type":"traffic","text":"t","number":"55","kind":"slower_class","gap_s":2.0}"#,
                &v
            ),
            "前に遅いクラス、55号車。"
        );
    }

    #[test]
    fn go_and_the_limiter() {
        let v = racing();
        let done = r#"{"type":"pit_stop_done","text":"t","service_s":8.2}"#;
        assert_eq!(said(done, &v), "ゴー、ゴー、ゴー。");
        let limiter = r#"{"type":"pit_limiter_off","text":"t","to_pit_pct":4.0}"#;
        assert_eq!(said(limiter, &v), "ピット入口、リミッター、リミッター。");
        let mut in_lane = v.clone();
        in_lane.insert("on_pit".into(), 1.0);
        assert_eq!(tell(&event(limiter), &in_lane), Told::Nothing, "too late");
        for k in [done, limiter] {
            assert_eq!(event(k).group(), Some(Group::Pit));
            assert!(event(k).urgent());
        }
    }
}
