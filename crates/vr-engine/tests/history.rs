//! The live values of the last minutes: what just happened, at once.

use std::time::Duration;

use vr_core::{Capabilities, Poll, TelemetrySource};
use vr_engine::*;
use vr_replay::{SynthConfig, SynthSource};

/// The synthetic race fed until session time `until`, at 60 frames a second.
fn driven(until: f64) -> RaceState {
    let mut st = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    let mut src = SynthSource::new(
        SynthConfig {
            dt: 1.0 / 60.0,
            ..Default::default()
        },
        0.0,
    );
    while let Ok(Poll::Frame(f)) = src.poll(Duration::ZERO) {
        if f.session.time_s > until {
            break;
        }
        st.ingest(*f);
    }
    st
}

fn history(st: &RaceState, p: LiveHistoryParams) -> LiveHistoryReport {
    st.live_history(&p).unwrap()
}

#[test]
fn twenty_rows_a_second_of_every_value() {
    let st = driven(30.0);
    let r = history(&st, LiveHistoryParams::default());
    assert_eq!((r.hz, r.kept_s), (HISTORY_HZ, HISTORY_S));
    // Ten seconds by default, a row every 1/20 s, both ends included.
    let span = r.t.last().unwrap() - r.t.first().unwrap();
    assert!((span - HISTORY_DEFAULT_S).abs() <= 0.05 + 1e-9, "{span}");
    assert!((200..=202).contains(&r.t.len()), "{}", r.t.len());
    // The rows kept, then the moment itself, which may come sooner.
    let kept = &r.t[..r.t.len() - 1];
    for w in kept.windows(2) {
        assert!(w[1] - w[0] >= 1.0 / HISTORY_HZ - 1e-9, "{w:?}");
        assert!(w[1] - w[0] < 1.0 / HISTORY_HZ + 1.0 / 60.0 + 1e-9, "{w:?}");
    }
    let last = &r.t[r.t.len() - 2..];
    assert!(last[1] > last[0] && last[1] - last[0] < 1.0 / HISTORY_HZ + 1e-9);
    // The newest row is the moment the live values tell.
    let now = st.live().unwrap().values;
    let speed = &r.values["speed"];
    assert_eq!(speed.len(), r.t.len());
    assert_eq!(speed.last().unwrap().unwrap(), now["speed"]);
    assert_eq!(*r.t.last().unwrap(), r.meta.session_time_s.unwrap());
    assert!(r.values.contains_key("throttle") && r.values.contains_key("lap_pct"));
}

#[test]
fn keys_period_and_spacing_are_chosen() {
    let st = driven(60.0);
    let r = history(
        &st,
        LiveHistoryParams {
            seconds: Some(5.0),
            keys: Some(" speed , brake".into()),
            every: Some(1.0),
        },
    );
    assert_eq!(
        r.values.keys().map(String::as_str).collect::<Vec<_>>(),
        ["speed", "brake"].iter().copied().rev().collect::<Vec<_>>(),
        "sorted by name"
    );
    // One a second back from now over five seconds: the newest is now, the
    // others on the 1/20 s grid at least a second apart.
    assert_eq!(r.t.last(), r.meta.session_time_s.as_ref());
    assert!((5..=6).contains(&r.t.len()), "{:?}", r.t);
    for w in r.t.windows(2) {
        assert!(
            w[1] - w[0] >= 1.0 - 1e-9 && w[1] - w[0] < 1.0 + 1.0 / HISTORY_HZ,
            "{w:?}"
        );
    }
    // More than is kept: all that is kept.
    let all = history(
        &st,
        LiveHistoryParams {
            seconds: Some(1000.0),
            keys: Some("speed".into()),
            every: None,
        },
    );
    let first = *all.t.first().unwrap();
    assert!(first > 0.0, "the start is long gone at 60 s? {first}");
    assert!(all.t.last().unwrap() - first <= 60.0);
    let long = driven(150.0);
    let all = history(
        &long,
        LiveHistoryParams {
            seconds: Some(1000.0),
            keys: Some("speed".into()),
            every: None,
        },
    );
    let span = all.t.last().unwrap() - all.t.first().unwrap();
    assert!(span <= HISTORY_S && span > HISTORY_S - 0.1, "{span}");
}

#[test]
fn unknown_keys_and_bad_periods_are_refused() {
    let st = driven(5.0);
    let err = st
        .live_history(&LiveHistoryParams {
            keys: Some("speed,warp".into()),
            ..Default::default()
        })
        .unwrap_err();
    assert!(
        matches!(&err, ApiError::NotFound(m) if m.contains("warp")),
        "{err}"
    );
    for s in [0.0, -1.0, f64::NAN] {
        let err = st
            .live_history(&LiveHistoryParams {
                seconds: Some(s),
                ..Default::default()
            })
            .unwrap_err();
        assert!(matches!(err, ApiError::Other(_)), "{s}");
    }
}

#[test]
fn time_going_back_starts_over_and_nothing_is_empty() {
    let st = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    let r = history(&st, LiveHistoryParams::default());
    assert!(r.t.is_empty() && r.values.is_empty());

    let mut st = driven(20.0);
    // The same race again from the start: a restart.
    let mut src = SynthSource::new(
        SynthConfig {
            dt: 1.0 / 60.0,
            ..Default::default()
        },
        0.0,
    );
    while let Ok(Poll::Frame(f)) = src.poll(Duration::ZERO) {
        if f.session.time_s > 3.0 {
            break;
        }
        st.ingest(*f);
    }
    let r = history(&st, LiveHistoryParams::default());
    assert!(*r.t.first().unwrap() < 0.1, "{:?}", &r.t[..3]);
    assert!(*r.t.last().unwrap() <= 3.0);
}

/// One frame of the synthetic race, to be fed at chosen times.
fn template() -> vr_core::Frame {
    let mut src = SynthSource::new(SynthConfig::default(), 0.0);
    match src.poll(Duration::ZERO) {
        Ok(Poll::Frame(f)) => *f,
        _ => panic!("no frame"),
    }
}

/// A state fed `template` at each time, with the speed in m/s equal to
/// the time (so each row tells which moment it is).
fn fed(times: &[f64]) -> RaceState {
    let base = template();
    let mut st = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    for &t in times {
        st.ingest(at(&base, t));
    }
    st
}

fn at(base: &vr_core::Frame, t: f64) -> vr_core::Frame {
    let mut f = base.clone();
    f.session.time_s = t;
    if let Some(p) = f.player.as_mut() {
        p.speed_mps = Some(t);
    }
    f
}

fn all(st: &RaceState) -> Vec<f64> {
    history(
        st,
        LiveHistoryParams {
            seconds: Some(1000.0),
            ..Default::default()
        },
    )
    .t
}

#[test]
fn a_row_is_kept_once_a_twentieth_of_a_second_has_passed() {
    let step = 1.0 / HISTORY_HZ - 1e-9;
    // Exactly the step: kept. Just under it: not (the moment itself is
    // still the newest row of the report).
    let st = fed(&[0.0, step, step + step * 0.5]);
    assert_eq!(all(&st), [0.0, step, step + step * 0.5]);
    let st = fed(&[0.0, step, step + step * 0.5, 2.0 * step + 1e-6]);
    assert_eq!(all(&st), [0.0, step, 2.0 * step + 1e-6]);
    // The same moment again neither starts over nor adds a row.
    let st = fed(&[0.0, 0.0625, 0.125, 0.125]);
    assert_eq!(all(&st), [0.0, 0.0625, 0.125]);
    // A step back starts over.
    let st = fed(&[0.0, 0.0625, 0.125, 0.0625]);
    assert_eq!(all(&st), [0.0625]);
}

#[test]
fn rows_exactly_two_minutes_old_are_kept() {
    let st = fed(&[0.0, HISTORY_S]);
    assert_eq!(all(&st), [0.0, HISTORY_S]);
    let st = fed(&[0.0, 0.0625, HISTORY_S + 0.0625]);
    assert_eq!(all(&st), [0.0625, HISTORY_S + 0.0625]);
}

#[test]
fn a_new_session_starts_the_history_over() {
    let base = template();
    let mut st = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    for t in [0.0, 0.0625, 0.125] {
        st.ingest(at(&base, t));
    }
    let mut next = at(&base, 0.1875);
    next.session.session_num += 1;
    st.ingest(next);
    assert_eq!(all(&st), [0.1875]);
}

#[test]
fn the_period_and_the_spacing_include_their_ends() {
    // Every 1/16 s: each frame is a row and every time is exact.
    let times: Vec<f64> = (0..9).map(|i| f64::from(i) * 0.0625).collect();
    let st = fed(&times);
    let r = history(
        &st,
        LiveHistoryParams {
            seconds: Some(0.125),
            keys: Some("speed".into()),
            every: None,
        },
    );
    assert_eq!(r.t, [0.375, 0.4375, 0.5]);
    // km/h of the speed set to the time in m/s.
    assert_eq!(r.values["speed"], [Some(1.35), Some(1.575), Some(1.8)]);
    let r = history(
        &st,
        LiveHistoryParams {
            seconds: Some(0.5),
            keys: Some("speed".into()),
            every: Some(0.125),
        },
    );
    assert_eq!(r.t, [0.0, 0.125, 0.25, 0.375, 0.5]);
}

#[test]
fn the_text_is_a_table_of_a_few_values() {
    let r = LiveHistoryReport {
        meta: RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL).meta(),
        hz: HISTORY_HZ,
        kept_s: HISTORY_S,
        t: vec![10.0, 10.5],
        values: [("speed".to_string(), vec![None, Some(120.5)])]
            .into_iter()
            .collect(),
    };
    let text = r.to_text();
    let lines: Vec<&str> = text.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "last 0.5s, 2 rows (session time 10.00-10.50s)",
            "ago_s speed",
            "-0.50 --",
            "0.00 120.5",
        ]
    );
}

#[test]
fn the_text_sums_up_many_values() {
    let col = |a: f64, b: f64| vec![Some(a), Some(b)];
    let r = LiveHistoryReport {
        meta: RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL).meta(),
        hz: HISTORY_HZ,
        kept_s: HISTORY_S,
        t: vec![10.0, 10.5],
        values: [
            ("speed", col(100.0, 120.5)),
            ("throttle", col(80.0, 80.0)),
            ("brake", vec![None, Some(0.0)]),
            ("gear", col(3.0, 4.0)),
            ("rpm", col(7000.0, 7500.0)),
            ("lap", col(2.0, 2.0)),
            ("lap_pct", col(10.0, 12.0)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect(),
    };
    let text = r.to_text();
    let lines: Vec<&str> = text.lines().skip(2).collect();
    assert_eq!(
        lines,
        [
            "speed 100 -> 120.5 (min 100 max 120.5) | km/h",
            "throttle 80 | 0-100",
            "brake 0 | 0-100",
            "gear 3 -> 4 (min 3 max 4) | -1 reverse, 0 neutral",
            "rpm 7000 -> 7500 (min 7000 max 7500)",
            "lap 2 | lap the car is on",
            "lap_pct 10 -> 12 (min 10 max 12) | progress around the lap, 0-100",
        ]
    );
}
