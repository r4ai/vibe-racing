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
