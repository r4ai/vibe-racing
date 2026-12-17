//! The kept sessions as a library: one line each with what a driver sorts
//! and filters by, and the size each takes on disk.

use std::path::Path;

use serde::Serialize;
use vr_core::SessionKind;
use vr_engine::SessionRecord;
use vr_server::SessionStore;

/// One session of the library.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub id: String,
    pub game: String,
    pub started_ms: i64,
    pub duration_s: f64,
    pub kind: SessionKind,
    pub track: Option<String>,
    pub car: Option<String>,
    pub laps: usize,
    /// The fastest lap that counts for pace ([`crate::sheet::counts`]), as
    /// the analysis heads it; the game's best where none counts.
    pub best_lap_s: Option<f64>,
    /// Mean of the laps that count for pace, the same laps.
    pub clean_lap_s: Option<f64>,
    pub note: Option<String>,
    pub tags: Vec<String>,
    /// Every frame of the player's car is kept, not only a trace per lap.
    pub has_lake: bool,
    /// The session's files on disk: record, laps and lake.
    pub bytes: u64,
    /// The air and the track at the end of the run, °C: runs alike to
    /// compare.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub air_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_c: Option<f64>,
}

impl Entry {
    pub fn of(store: &SessionStore, r: &SessionRecord) -> Self {
        let lake = vr_server::lake::folder(store.dir(), &r.id);
        Self {
            id: r.id.clone(),
            game: r.game.clone(),
            started_ms: r.started_ms,
            duration_s: r.duration_s,
            kind: r.kind,
            track: r.track.clone(),
            car: r.car.clone(),
            laps: r.laps_completed,
            best_lap_s: best(r),
            clean_lap_s: clean_mean(r),
            note: r.note.clone(),
            tags: r.tags.clone(),
            has_lake: lake.join("telemetry").is_dir(),
            bytes: size(store, &r.id),
            air_c: r.weather.as_ref().and_then(|w| w.air_temp_c),
            track_c: r.weather.as_ref().and_then(|w| w.track_temp_c),
        }
    }
}

/// The air and the track of a run, `22/31` (°C), `--` for one not told.
pub fn temps(e: &Entry) -> String {
    let c = |t: Option<f64>| t.map_or("--".into(), |t| format!("{t:.0}"));
    format!("{}/{}", c(e.air_c), c(e.track_c))
}

/// The fastest lap that counts for pace, else the game's best.
fn best(r: &SessionRecord) -> Option<f64> {
    crate::race::best_lap(r).or(r.best_lap_s())
}

/// Mean of the laps that count for pace.
fn clean_mean(r: &SessionRecord) -> Option<f64> {
    let t: Vec<f64> = r
        .laps
        .iter()
        .zip(crate::sheet::counts(r))
        .filter(|(_, c)| *c)
        .filter_map(|(l, _)| l.time_s)
        .collect();
    (!t.is_empty()).then(|| t.iter().sum::<f64>() / t.len() as f64)
}

/// What a person narrows the library to. Empty fields keep everything.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    /// A part of the track's name, any case.
    pub track: Option<String>,
    /// A part of the car's name, any case.
    pub car: Option<String>,
    /// Sessions with every one of these tags.
    pub tags: Vec<String>,
    /// A part of the id, track, car, note or a tag, any case.
    pub text: Option<String>,
}

impl Filter {
    pub fn keeps(&self, e: &Entry) -> bool {
        let has = |field: Option<&str>, part: &Option<String>| match part {
            None => true,
            Some(p) => field.is_some_and(|f| f.to_lowercase().contains(&p.to_lowercase())),
        };
        let text = self.text.as_ref().is_none_or(|t| {
            let t = t.to_lowercase();
            [
                Some(e.id.as_str()),
                e.track.as_deref(),
                e.car.as_deref(),
                e.note.as_deref(),
            ]
            .into_iter()
            .flatten()
            .chain(e.tags.iter().map(String::as_str))
            .any(|f| f.to_lowercase().contains(&t))
        });
        has(e.track.as_deref(), &self.track)
            && has(e.car.as_deref(), &self.car)
            && self
                .tags
                .iter()
                .all(|t| e.tags.iter().any(|h| h.eq_ignore_ascii_case(t.trim())))
            && text
    }
}

/// The sessions, newest first, that the filter keeps.
pub fn list(store: &SessionStore, filter: &Filter) -> Vec<Entry> {
    store
        .list()
        .iter()
        .map(|r| Entry::of(store, r))
        .filter(|e| filter.keeps(e))
        .collect()
}

/// Bytes of everything kept of a session.
pub fn size(store: &SessionStore, id: &str) -> u64 {
    let dir = store.dir();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            // `<id>.json.zst`, `<id>.json`, `<id>.laps/`, `<id>.lake/`.
            name.strip_prefix(id)
                .is_some_and(|rest| matches!(rest, ".json" | ".json.zst" | ".laps" | ".lake"))
        })
        .map(|e| bytes(&e.path()))
        .sum()
}

fn bytes(path: &Path) -> u64 {
    match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => std::fs::read_dir(path)
            .map(|d| d.flatten().map(|e| bytes(&e.path())).sum())
            .unwrap_or(0),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

/// The tags in use, each with how many sessions have it; most used first.
pub fn tags(entries: &[Entry]) -> Vec<(String, usize)> {
    let mut count: std::collections::BTreeMap<&str, usize> = Default::default();
    for e in entries {
        for t in &e.tags {
            *count.entry(t.as_str()).or_default() += 1;
        }
    }
    let mut out: Vec<(String, usize)> = count.into_iter().map(|(t, n)| (t.into(), n)).collect();
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    out
}

/// The sessions that hold the best lap of their track and car: a driver
/// looks for the record to beat. A session without a track or car has no
/// pair to be best in.
pub fn personal_bests(entries: &[Entry]) -> Vec<&str> {
    let timed = || {
        entries
            .iter()
            .filter_map(|e| match (&e.track, &e.car, e.best_lap_s) {
                (Some(track), Some(car), Some(t)) => Some(((track, car), t, e.id.as_str())),
                _ => None,
            })
    };
    // Each that no other of its pair beats: a tie holds the record too.
    timed()
        .filter(|(pair, t, _)| timed().all(|(p, o, _)| p != *pair || o >= *t))
        .map(|(_, _, id)| id)
        .collect()
}

/// The kind of a session in the words of a Japanese paddock.
pub fn kind_label(kind: SessionKind) -> &'static str {
    match kind {
        SessionKind::Practice => "練習",
        SessionKind::Qualify => "予選",
        SessionKind::Warmup => "ウォームアップ",
        SessionKind::Race => "決勝",
        SessionKind::Other => "その他",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_reads_the_laps_as_the_analysis_does() {
        use crate::race::tests::{lap, record};
        let mut r = record();
        r.laps = (1..=4).map(|n| lap(n, 90.0 * f64::from(n))).collect();
        for (l, t) in r.laps.iter_mut().zip([88.0, 91.0, 90.0, 95.0]) {
            l.time_s = Some(t);
            (l.pit, l.caution, l.invalid) = (false, false, false);
        }
        // Lap 1 is the first: quickest, but not the best, nor in the mean.
        assert_eq!(best(&r), Some(90.0));
        assert_eq!(clean_mean(&r), Some(92.0));
        // Nothing counts: the game's best, and no mean.
        r.laps.truncate(1);
        assert_eq!(best(&r), Some(88.0));
        assert_eq!(clean_mean(&r), None);
    }

    fn entry(id: &str, track: &str, car: &str, tags: &[&str], note: Option<&str>) -> Entry {
        Entry {
            id: id.into(),
            game: "iracing".into(),
            started_ms: 0,
            duration_s: 0.0,
            kind: SessionKind::Practice,
            track: Some(track.into()),
            car: Some(car.into()),
            laps: 0,
            best_lap_s: None,
            clean_lap_s: None,
            note: note.map(Into::into),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            has_lake: false,
            bytes: 0,
            air_c: None,
            track_c: None,
        }
    }

    #[test]
    fn a_run_tells_its_air_and_track() {
        let mut e = entry("a", "spa", "gt3", &[], None);
        assert_eq!(temps(&e), "--/--");
        (e.air_c, e.track_c) = (Some(21.6), Some(30.4));
        assert_eq!(temps(&e), "22/30");
    }

    #[test]
    fn the_best_of_each_track_and_car_is_marked() {
        let timed = |id, track, car, t: Option<f64>| Entry {
            best_lap_s: t,
            ..entry(id, track, car, &[], None)
        };
        let all = [
            timed("a", "spa", "gt3", Some(140.0)),
            timed("b", "spa", "gt3", Some(139.5)),
            timed("c", "spa", "gt3", Some(139.5)),
            timed("d", "spa", "gt4", Some(150.0)),
            timed("e", "monza", "gt3", None),
            Entry {
                car: None,
                ..timed("f", "spa", "gt3", Some(100.0))
            },
        ];
        assert_eq!(personal_bests(&all), ["b", "c", "d"], "a tie is a best too");
    }

    #[test]
    fn kinds_read_in_japanese() {
        let all = [
            SessionKind::Practice,
            SessionKind::Qualify,
            SessionKind::Warmup,
            SessionKind::Race,
            SessionKind::Other,
        ];
        assert_eq!(
            all.map(kind_label),
            ["練習", "予選", "ウォームアップ", "決勝", "その他"]
        );
    }

    #[test]
    fn a_filter_keeps_what_matches_every_field_it_has() {
        let a = entry(
            "a",
            "Suzuka GP",
            "Porsche 911 GT3 R",
            &["wet", "quali"],
            None,
        );
        let b = entry("b", "Spa", "BMW M4 GT3", &["wet"], Some("new dampers"));
        let keep = |f: Filter| -> Vec<String> {
            [&a, &b]
                .into_iter()
                .filter(|e| f.keeps(e))
                .map(|e| e.id.clone())
                .collect()
        };
        assert_eq!(keep(Filter::default()), ["a", "b"]);
        let track = Filter {
            track: Some("suzuka".into()),
            ..Default::default()
        };
        assert_eq!(keep(track), ["a"]);
        let tags = Filter {
            tags: vec!["WET".into(), "quali".into()],
            ..Default::default()
        };
        assert_eq!(keep(tags), ["a"]);
        let text = Filter {
            text: Some("Damper".into()),
            ..Default::default()
        };
        assert_eq!(keep(text), ["b"]);
        let both = Filter {
            car: Some("gt3".into()),
            text: Some("quali".into()),
            ..Default::default()
        };
        assert_eq!(keep(both), ["a"]);
        assert_eq!(tags_of(&[a, b]), [("wet".into(), 2), ("quali".into(), 1)]);
    }

    fn tags_of(e: &[Entry]) -> Vec<(String, usize)> {
        tags(e)
    }

    #[test]
    fn the_size_counts_only_the_files_of_the_session() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::new(dir.path());
        let id = "20260101-000000-race-a";
        std::fs::write(dir.path().join(format!("{id}.json.zst")), [0u8; 10]).unwrap();
        let laps = dir.path().join(format!("{id}.laps"));
        std::fs::create_dir_all(&laps).unwrap();
        std::fs::write(laps.join("001_90000ms.json.zst"), [0u8; 100]).unwrap();
        let lake = dir.path().join(format!("{id}.lake")).join("telemetry");
        std::fs::create_dir_all(&lake).unwrap();
        std::fs::write(lake.join("run-1.parquet"), [0u8; 1000]).unwrap();
        // Another session whose id starts the same.
        std::fs::write(dir.path().join(format!("{id}-2.json.zst")), [0u8; 7]).unwrap();
        assert_eq!(size(&store, id), 1110);
        assert_eq!(size(&store, "nothing"), 0);
    }
}
