//! A session as a MoTeC log (`.ld`, with its lap beacons in `.ldx`), for
//! i2 and the other tools that read it.
//!
//! The layout follows what i2 Pro writes and what the open readers
//! (`ldparser`) take: a 1762-byte head, the event, one 124-byte header a
//! channel, chained, then each channel's values as 32-bit floats. Every
//! channel is sampled at the same rate on time, the laps one after another.

use anyhow::Result;
use vr_server::SessionStore;

use crate::lap::{self, LapData, Want};

/// Samples a second, every channel.
pub const HZ: u16 = 50;

const HEAD: usize = 1762;
const EVENT: usize = 1154;
const META: usize = 124;

/// One channel of the log.
#[derive(Debug, Clone, PartialEq)]
pub struct Channel {
    /// At most 32 bytes.
    pub name: String,
    /// At most 8 bytes.
    pub short: String,
    /// At most 12 bytes.
    pub unit: String,
    pub values: Vec<f32>,
}

/// What the log says about itself.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Head {
    pub driver: String,
    pub vehicle: String,
    pub venue: String,
    pub event: String,
    pub session: String,
    pub comment: String,
    /// Unix epoch milliseconds at the first sample.
    pub started_ms: i64,
}

/// A session's laps, ready to write.
#[derive(Debug, Clone, PartialEq)]
pub struct Log {
    pub head: Head,
    pub hz: u16,
    pub channels: Vec<Channel>,
    /// Each lap: its number and the seconds from the first sample to its
    /// end.
    pub laps: Vec<(i32, f64)>,
}

/// The name i2 knows a column by, where it has one.
pub fn name(key: &str) -> String {
    let known = match key {
        "speed_kmh" => "Ground Speed",
        "throttle_pct" => "Throttle Pos",
        "brake_pct" => "Brake Pos",
        "clutch_pct" => "Clutch Pos",
        "gear" => "Gear",
        "rpm" => "Engine RPM",
        "steer_deg" => "Steered Angle",
        "lat_g" => "G Force Lat",
        "long_g" => "G Force Long",
        "fuel_l" => "Fuel Level",
        "gps_lat_deg" => "GPS Latitude",
        "gps_long_deg" => "GPS Longitude",
        _ => key,
    };
    cut(known, 32)
}

/// The unit as i2 writes it: ASCII, degrees as `deg`.
pub fn unit(key: &str) -> String {
    let u = match crate::channels::unit(key) {
        "°" => "deg",
        "°/s" => "deg/s",
        "°C" => "C",
        u => u,
    };
    cut(u, 12)
}

/// Metres of a degree of latitude.
const M_PER_DEG: f64 = 111_320.0;

/// The line driven as GPS channels, for i2's track map: the start at 0°
/// north 0° east, a metre north a metre's worth of latitude. A lap with
/// no line driven is left as it is.
pub fn with_position(lap: &mut LapData) {
    if lap.x.len() != lap.len() || lap.y.len() != lap.len() {
        return;
    }
    let deg = |v: &[f64]| v.iter().map(|m| m / M_PER_DEG).collect();
    let (lat, long) = (deg(&lap.y), deg(&lap.x));
    lap.channels.insert("gps_lat_deg".into(), lat);
    lap.channels.insert("gps_long_deg".into(), long);
}

/// The first `bytes` of the ASCII in `s`.
fn cut(s: &str, bytes: usize) -> String {
    s.chars()
        .filter(char::is_ascii)
        .take(bytes)
        .collect::<String>()
}

/// The value at `t` seconds of a lap: between the rows around it, or the
/// row before for a channel that steps (the gear). A gap holds the last
/// value the game told.
fn at(time: &[f64], values: &[f64], t: f64, steps: bool) -> f64 {
    let i = time.partition_point(|&x| x <= t);
    let before = i.checked_sub(1).map(|j| values[j]);
    let after = values.get(i).copied();
    match (before, after) {
        (Some(a), Some(b)) if !steps && a.is_finite() && b.is_finite() => {
            // `t0 <= t < t1`: the row before is at or before `t`.
            let (t0, t1) = (time[i - 1], time[i]);
            a + (b - a) * (t - t0) / (t1 - t0)
        }
        (Some(a), _) if a.is_finite() => a,
        (_, Some(b)) => b,
        _ => f64::NAN,
    }
}

/// The laps one after another, sampled at `hz`: each column, then the
/// lap's distance, number and time. A value the game never told is 0.
pub fn sample(laps: &[LapData], hz: u16) -> (Vec<Channel>, Vec<(i32, f64)>) {
    let step = 1.0 / f64::from(hz.max(1));
    let mut keys: Vec<&str> = laps
        .iter()
        .flat_map(|l| l.channels.keys().map(String::as_str))
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let mut columns: Vec<Vec<f32>> = vec![Vec::new(); keys.len() + 3];
    let mut ends = Vec::with_capacity(laps.len());
    for l in laps {
        let end = l.time.last().copied().unwrap_or(0.0);
        let count = (end / step).ceil() as usize;
        for (k, key) in keys.iter().enumerate() {
            let mut held = columns[k].last().copied().unwrap_or(0.0);
            let values = l.channels.get(*key);
            for s in 0..count {
                let v = values.map_or(f64::NAN, |v| {
                    at(&l.time, v, s as f64 * step, *key == "gear")
                });
                if v.is_finite() {
                    held = v as f32;
                }
                columns[k].push(held);
            }
        }
        let n = keys.len();
        for s in 0..count {
            let t = s as f64 * step;
            columns[n].push(at(&l.time, &l.distance, t, false) as f32);
            columns[n + 1].push(l.lap as f32);
            columns[n + 2].push(t as f32);
        }
        let done = columns[n].len() as f64 * step;
        ends.push((l.lap, done));
    }
    let mut channels: Vec<Channel> = keys
        .iter()
        .zip(&mut columns)
        .map(|(key, values)| Channel {
            name: name(key),
            short: cut(key, 8),
            unit: unit(key),
            values: std::mem::take(values),
        })
        .collect();
    let n = keys.len();
    for (i, (title, short, unit)) in [
        ("Lap Distance", "LapDist", "m"),
        ("Lap Number", "Lap", ""),
        ("Lap Time", "LapTime", "s"),
    ]
    .into_iter()
    .enumerate()
    {
        channels.push(Channel {
            name: title.to_string(),
            short: short.to_string(),
            unit: unit.to_string(),
            values: std::mem::take(&mut columns[n + i]),
        });
    }
    (channels, ends)
}

/// A kept session's laps as a log.
pub fn session(store: &SessionStore, id: &str, hz: u16) -> Result<Log> {
    let record = store.find(id)?;
    // A lap the lake has a moment of (the line just crossed as the
    // session ended) but no stretch of is left out.
    let mut laps: Vec<LapData> = lap::laps(store, &record.id)?
        .into_iter()
        .filter_map(|n| lap::load(store, &record.id, n, &Want::default()).ok())
        .collect();
    anyhow::ensure!(!laps.is_empty(), "{} has no lap to write", record.id);
    laps.iter_mut().for_each(with_position);
    let (channels, mut ends) = sample(&laps, hz);
    // A lap the session ended in has its samples but no beacon: it was
    // never finished, nor the fastest.
    ends.retain(|(n, _)| {
        record
            .laps
            .iter()
            .any(|l| l.lap == *n && l.time_s.is_some())
    });
    let head = Head {
        driver: record
            .player
            .as_ref()
            .map(|p| p.car.driver.clone())
            .unwrap_or_default(),
        vehicle: record.car.clone().unwrap_or_default(),
        venue: record.track.clone().unwrap_or_default(),
        event: record.game.clone(),
        session: format!("{:?}", record.kind),
        comment: record.id.clone(),
        started_ms: record.started_ms,
    };
    Ok(Log {
        head,
        hz,
        channels,
        laps: ends,
    })
}

/// `s` in a field of `len` bytes, the rest zero.
fn field(out: &mut Vec<u8>, s: &str, len: usize) {
    let bytes = cut(s, len);
    out.extend_from_slice(bytes.as_bytes());
    out.resize(out.len() + len - bytes.len(), 0);
}

fn u16le(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn u32le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn zeros(out: &mut Vec<u8>, n: usize) {
    out.resize(out.len() + n, 0);
}

/// The `.ld` file.
pub fn write(log: &Log) -> Vec<u8> {
    let h = &log.head;
    let meta = HEAD + EVENT;
    let data = meta + META * log.channels.len();
    let mut out = Vec::new();
    let (y, mo, d, hh, mi, ss) = vr_engine::civil(h.started_ms);
    u32le(&mut out, 0x40);
    zeros(&mut out, 4);
    u32le(&mut out, meta as u32);
    u32le(&mut out, data as u32);
    zeros(&mut out, 20);
    u32le(&mut out, HEAD as u32);
    zeros(&mut out, 24);
    u16le(&mut out, 1);
    u16le(&mut out, 0x4240);
    u16le(&mut out, 0xf);
    u32le(&mut out, 0x1f44);
    field(&mut out, "ADL", 8);
    u16le(&mut out, 420);
    u16le(&mut out, 0xadb0);
    u32le(&mut out, log.channels.len() as u32);
    zeros(&mut out, 4);
    field(&mut out, &format!("{d:02}/{mo:02}/{y:04}"), 16);
    zeros(&mut out, 16);
    field(&mut out, &format!("{hh:02}:{mi:02}:{ss:02}"), 16);
    zeros(&mut out, 16);
    field(&mut out, &h.driver, 64);
    field(&mut out, &h.vehicle, 64);
    zeros(&mut out, 64);
    field(&mut out, &h.venue, 64);
    zeros(&mut out, 64 + 1024);
    u32le(&mut out, 0xc81a4);
    zeros(&mut out, 66);
    field(&mut out, &h.comment, 64);
    zeros(&mut out, 126);
    debug_assert_eq!(out.len(), HEAD);
    field(&mut out, &h.event, 64);
    field(&mut out, &h.session, 64);
    field(&mut out, &h.comment, 1024);
    u16le(&mut out, 0);
    debug_assert_eq!(out.len(), meta);
    let mut at = data;
    let n = log.channels.len();
    for (i, c) in log.channels.iter().enumerate() {
        let here = meta + META * i;
        u32le(&mut out, if i == 0 { 0 } else { (here - META) as u32 });
        u32le(&mut out, if i + 1 == n { 0 } else { (here + META) as u32 });
        u32le(&mut out, at as u32);
        u32le(&mut out, c.values.len() as u32);
        u16le(&mut out, 0x2ee1 + i as u16);
        u16le(&mut out, 0x07);
        u16le(&mut out, 4);
        u16le(&mut out, log.hz);
        for v in [0u16, 1, 1, 0] {
            u16le(&mut out, v);
        }
        field(&mut out, &c.name, 32);
        field(&mut out, &c.short, 8);
        field(&mut out, &c.unit, 12);
        zeros(&mut out, 40);
        at += c.values.len() * 4;
    }
    for c in &log.channels {
        for v in &c.values {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out
}

/// The `.ldx` beside it: a beacon at the end of each lap, so i2 splits the
/// laps.
pub fn ldx(log: &Log) -> String {
    let mut markers = String::new();
    for (i, (_, end)) in log.laps.iter().enumerate() {
        markers.push_str(&format!(
            "     <Marker Version=\"100\" ClassName=\"BCN\" Name=\"Manual.{}\" Flags=\"77\" Time=\"{:.3}\"/>\n",
            i + 1,
            end * 1e6
        ));
    }
    let fastest = log
        .laps
        .iter()
        .scan(0.0, |start, &(n, end)| {
            let t = end - *start;
            *start = end;
            Some((n, t))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1));
    let details = fastest.map_or(String::new(), |(n, t)| {
        format!(
            "   <String Id=\"Fastest Time\" Value=\"{}:{:06.3}\"/>\n   <String Id=\"Fastest Lap\" Value=\"{n}\"/>\n",
            (t / 60.0).floor() as i64,
            t % 60.0
        )
    });
    format!(
        "<?xml version=\"1.0\"?>\n<LDXFile Locale=\"English_United States.1252\" DefaultLocale=\"C\" Version=\"1.6\">\n <Layers>\n  <Layer>\n   <MarkerBlock>\n    <MarkerGroup Name=\"Beacons\" Index=\"3\">\n{markers}    </MarkerGroup>\n   </MarkerBlock>\n   <RangeBlock/>\n  </Layer>\n  <Details>\n   <String Id=\"Total Laps\" Value=\"{}\"/>\n{details}  </Details>\n </Layers>\n</LDXFile>\n",
        log.laps.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn lap(n: i32, time: Vec<f64>, speed: Vec<f64>, gear: Vec<f64>) -> LapData {
        let distance = time.iter().map(|t| t * 10.0).collect();
        LapData {
            session: "s".into(),
            lap: n,
            time_s: time.last().copied(),
            length_m: 100.0,
            source: lap::Source::Lake,
            distance,
            time,
            channels: BTreeMap::from([("gear".into(), gear), ("speed_kmh".into(), speed)]),
            x: vec![],
            y: vec![],
        }
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    fn u16_at(b: &[u8], at: usize) -> u16 {
        u16::from_le_bytes(b[at..at + 2].try_into().unwrap())
    }

    fn text(b: &[u8]) -> String {
        String::from_utf8(b.iter().take_while(|&&c| c != 0).copied().collect()).unwrap()
    }

    #[test]
    fn names_and_units_are_the_ones_i2_knows() {
        let known = [
            ("speed_kmh", "Ground Speed"),
            ("throttle_pct", "Throttle Pos"),
            ("brake_pct", "Brake Pos"),
            ("clutch_pct", "Clutch Pos"),
            ("gear", "Gear"),
            ("rpm", "Engine RPM"),
            ("steer_deg", "Steered Angle"),
            ("lat_g", "G Force Lat"),
            ("long_g", "G Force Long"),
            ("fuel_l", "Fuel Level"),
            ("gps_lat_deg", "GPS Latitude"),
            ("gps_long_deg", "GPS Longitude"),
        ];
        for (key, i2) in known {
            assert_eq!(name(key), i2);
        }
        assert_eq!(name("lf_temp_m_c"), "lf_temp_m_c");
        assert_eq!(name(&"x".repeat(40)).len(), 32);
        assert_eq!(unit("steer_deg"), "deg");
        assert_eq!(unit("yaw_dps"), "deg/s");
        assert_eq!(unit("lf_temp_m_c"), "C");
        assert_eq!(unit("speed_kmh"), "km/h");
        assert_eq!(cut("速度abc", 2), "ab");
    }

    #[test]
    fn the_line_driven_becomes_gps() {
        let mut l = lap(1, vec![0.0, 1.0], vec![0.0, 1.0], vec![1.0, 1.0]);
        let before = l.clone();
        with_position(&mut l);
        assert_eq!(l, before, "no line driven");
        l.x = vec![0.0, 111_320.0];
        l.y = vec![-55_660.0, 0.0];
        with_position(&mut l);
        assert_eq!(l.channels["gps_long_deg"], [0.0, 1.0]);
        assert_eq!(l.channels["gps_lat_deg"], [-0.5, 0.0]);
        let mut short = before.clone();
        short.x = vec![0.0];
        short.y = vec![0.0, 1.0];
        with_position(&mut short);
        assert!(!short.channels.contains_key("gps_lat_deg"));
        short.x = vec![0.0, 1.0];
        short.y = vec![0.0];
        with_position(&mut short);
        assert!(!short.channels.contains_key("gps_lat_deg"));
    }

    #[test]
    fn values_are_read_between_rows_and_gears_step() {
        let time = [0.0, 1.0, 2.0];
        assert_eq!(at(&time, &[0.0, 10.0, 20.0], 0.5, false), 5.0);
        // Off zero on both axes: 2 to 6 over 1 s to 3 s.
        assert_eq!(at(&[1.0, 3.0], &[2.0, 6.0], 2.0, false), 4.0);
        assert_eq!(at(&time, &[0.0, 10.0, 20.0], 1.0, false), 10.0);
        assert_eq!(at(&time, &[2.0, 3.0, 3.0], 0.9, true), 2.0);
        assert_eq!(at(&time, &[0.0, f64::NAN, 20.0], 1.5, false), 20.0);
        assert_eq!(at(&time, &[4.0, f64::NAN, 20.0], 0.5, false), 4.0);
        assert_eq!(at(&time, &[0.0, 10.0, 20.0], 3.0, false), 20.0);
        assert_eq!(at(&[1.0, 1.0], &[3.0, 5.0], 1.0, false), 5.0);
        assert!(at(&time, &[f64::NAN; 3], 0.5, false).is_nan());
    }

    #[test]
    fn laps_follow_each_other_at_the_rate() {
        let mut a = lap(1, vec![0.0, 1.0], vec![0.0, 100.0], vec![1.0, 2.0]);
        // Three columns: the lap's own channels are past them.
        a.channels.insert("rpm".into(), vec![5000.0, 7000.0]);
        let mut b = lap(2, vec![0.0, 0.5], vec![f64::NAN, 50.0], vec![3.0, 3.0]);
        // A channel lap 2 does not have holds lap 1's last value.
        b.channels.remove("gear");
        let (mut ch, ends) = sample(&[a, b], 4);
        let rpm = ch.remove(1);
        assert_eq!(rpm.name, "Engine RPM");
        assert_eq!(
            rpm.values,
            vec![5000.0, 5500.0, 6000.0, 6500.0, 6500.0, 6500.0]
        );
        let names: Vec<&str> = ch.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Gear",
                "Ground Speed",
                "Lap Distance",
                "Lap Number",
                "Lap Time"
            ]
        );
        assert_eq!(ends, vec![(1, 1.0), (2, 1.5)]);
        assert_eq!(ch[0].values, vec![1.0; 6]);
        assert_eq!(ch[1].values, vec![0.0, 25.0, 50.0, 75.0, 50.0, 50.0]);
        assert_eq!(ch[2].values, vec![0.0, 2.5, 5.0, 7.5, 0.0, 2.5]);
        assert_eq!(ch[3].values, vec![1.0, 1.0, 1.0, 1.0, 2.0, 2.0]);
        assert_eq!(ch[4].values, vec![0.0, 0.25, 0.5, 0.75, 0.0, 0.25]);
        assert_eq!(ch[1].short, "speed_km");
        assert_eq!(ch[1].unit, "km/h");
    }

    fn log() -> Log {
        Log {
            head: Head {
                driver: "Driver".into(),
                vehicle: "Car".into(),
                venue: "Track".into(),
                event: "synthetic".into(),
                session: "Race".into(),
                comment: "id".into(),
                started_ms: 1_795_334_860_000,
            },
            hz: 50,
            channels: vec![
                Channel {
                    name: "Ground Speed".into(),
                    short: "speed".into(),
                    unit: "km/h".into(),
                    values: vec![1.5, 2.5],
                },
                Channel {
                    name: "Gear".into(),
                    short: "gear".into(),
                    unit: String::new(),
                    values: vec![3.0, 4.0, 5.0],
                },
            ],
            laps: vec![(1, 90.5), (2, 180.0)],
        }
    }

    #[test]
    fn the_file_reads_back() {
        let b = write(&log());
        let (meta, data) = (HEAD + EVENT, HEAD + EVENT + 2 * META);
        assert_eq!(b.len(), data + 5 * 4);
        assert_eq!(u32_at(&b, 0), 0x40);
        assert_eq!(u32_at(&b, 8) as usize, meta);
        assert_eq!(u32_at(&b, 12) as usize, data);
        assert_eq!(u32_at(&b, 36) as usize, HEAD);
        assert_eq!(text(&b[74..82]), "ADL");
        assert_eq!(u32_at(&b, 86), 2);
        assert_eq!(text(&b[94..110]), "22/11/2026");
        assert_eq!(text(&b[126..142]), "08:07:40");
        assert_eq!(text(&b[158..222]), "Driver");
        assert_eq!(text(&b[222..286]), "Car");
        assert_eq!(text(&b[350..414]), "Track");
        assert_eq!(u32_at(&b, 1502), 0xc81a4);
        assert_eq!(text(&b[1572..1636]), "id");
        assert_eq!(text(&b[HEAD..HEAD + 64]), "synthetic");
        assert_eq!(text(&b[HEAD + 64..HEAD + 128]), "Race");
        let second = meta + META;
        assert_eq!(u32_at(&b, meta), 0);
        assert_eq!(u32_at(&b, meta + 4) as usize, second);
        assert_eq!(u32_at(&b, second) as usize, meta);
        assert_eq!(u32_at(&b, second + 4), 0);
        assert_eq!(u32_at(&b, meta + 8) as usize, data);
        assert_eq!(u32_at(&b, second + 8) as usize, data + 8);
        assert_eq!(u32_at(&b, second + 12), 3);
        assert_eq!(u16_at(&b, second + 16), 0x2ee2);
        assert_eq!(u16_at(&b, second + 18), 7);
        assert_eq!(u16_at(&b, second + 20), 4);
        assert_eq!(u16_at(&b, second + 22), 50);
        assert_eq!(
            [24, 26, 28, 30].map(|o| u16_at(&b, second + o)),
            [0, 1, 1, 0]
        );
        assert_eq!(text(&b[second + 32..second + 64]), "Gear");
        assert_eq!(text(&b[meta + 64..meta + 72]), "speed");
        assert_eq!(text(&b[meta + 72..meta + 84]), "km/h");
        let f = |at: usize| f32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        assert_eq!(f(data), 1.5);
        assert_eq!(f(data + 8), 3.0);
        assert_eq!(f(data + 16), 5.0);
    }

    #[test]
    fn beacons_end_each_lap() {
        let x = ldx(&log());
        assert!(x.contains("Name=\"Manual.1\" Flags=\"77\" Time=\"90500000.000\""));
        assert!(x.contains("Name=\"Manual.2\" Flags=\"77\" Time=\"180000000.000\""));
        assert!(x.contains("<String Id=\"Total Laps\" Value=\"2\"/>"));
        assert!(x.contains("<String Id=\"Fastest Time\" Value=\"1:29.500\"/>"));
        assert!(x.contains("<String Id=\"Fastest Lap\" Value=\"2\"/>"));
        let mut empty = log();
        empty.laps.clear();
        assert!(!ldx(&empty).contains("Fastest"));
    }
}
