//! `vr wait`: events of some kinds, or live values past a threshold.

use std::collections::BTreeMap;

use vr_core::Capabilities;
use vr_engine::{
    Condition, Event, EventKind, EventsReport, Hit, LiveReport, Meta, Op, SourceKind, Wait,
    kind_name,
};

fn meta() -> Meta {
    Meta {
        game: "synthetic".into(),
        source: SourceKind::Synthetic,
        connected: true,
        age_ms: None,
        history: true,
        session_time_s: None,
        capabilities: Capabilities::ALL,
    }
}

fn event(seq: u64, kind: EventKind) -> Event {
    Event {
        seq,
        session_time_s: seq as f64,
        timestamp_ms: 0,
        kind,
        text: String::new(),
    }
}

fn lap(seq: u64) -> Event {
    event(
        seq,
        EventKind::LapCompleted {
            lap: seq as i32,
            time_s: None,
            position: None,
        },
    )
}

fn pit(seq: u64) -> Event {
    event(seq, EventKind::PitStopDone { service_s: 8.5 })
}

fn events(last_seq: u64, events: Vec<Event>) -> EventsReport {
    EventsReport {
        meta: meta(),
        last_seq,
        events,
    }
}

fn live(values: &[(&str, f64)]) -> LiveReport {
    LiveReport {
        meta: meta(),
        values: values.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
    }
}

fn cond(s: &str) -> Condition {
    s.parse().unwrap()
}

#[test]
fn conditions_parse_every_operator() {
    for (s, key, op, value) in [
        ("fuel<3", "fuel", Op::Lt, 3.0),
        ("fuel <= 3.5", "fuel", Op::Le, 3.5),
        ("lap>12", "lap", Op::Gt, 12.0),
        (" lap >= 12 ", "lap", Op::Ge, 12.0),
        ("position=1", "position", Op::Eq, 1.0),
        ("position==1", "position", Op::Eq, 1.0),
        ("position!=1", "position", Op::Ne, 1.0),
        ("gap_ahead<-0.5", "gap_ahead", Op::Lt, -0.5),
    ] {
        let c = cond(s);
        assert_eq!((c.key.as_str(), c.op, c.value), (key, op, value), "{s}");
    }
    assert_eq!(cond("lap >= 12").to_string(), "lap>=12");
    assert_eq!(cond("lap<0.5").to_string(), "lap<0.5");
    assert_eq!(cond("lap!=2").to_string(), "lap!=2");
    assert_eq!(cond("lap==2").to_string(), "lap=2");
    assert_eq!(cond("lap<=2").to_string(), "lap<=2");
    assert_eq!(cond("lap>2").to_string(), "lap>2");
}

#[test]
fn conditions_refuse_what_is_not_one() {
    for (s, why) in [
        ("fuel", "`fuel`: no comparison (<, <=, >, >=, =, !=)"),
        ("<3", "`<3`: no value name before `<`"),
        (" >= 3", "` >= 3`: no value name before `>=`"),
        ("lap>twelve", "`lap>twelve`: `twelve` is not a number"),
        ("lap>", "`lap>`: `` is not a number"),
        ("lap>inf", "`lap>inf`: `inf` is not a finite number"),
        ("lap>NaN", "`lap>NaN`: `NaN` is not a finite number"),
        // A name `vr live` never gives: refused, not waited out.
        (
            "fuel_l<3",
            "`fuel_l<3`: no live value fuel_l (`vr live` lists them)",
        ),
    ] {
        assert_eq!(s.parse::<Condition>().unwrap_err(), why, "{s}");
    }
}

#[test]
fn conditions_hold_at_their_exact_bounds() {
    let at = |s: &str, v: f64| {
        let values: BTreeMap<String, f64> = [("lap".to_string(), v)].into();
        cond(s).holds(&values)
    };
    assert_eq!(at("lap<3", 3.0), Some(false));
    assert_eq!(at("lap<3", 2.999), Some(true));
    assert_eq!(at("lap<=3", 3.0), Some(true));
    assert_eq!(at("lap<=3", 3.001), Some(false));
    assert_eq!(at("lap>3", 3.0), Some(false));
    assert_eq!(at("lap>3", 3.001), Some(true));
    assert_eq!(at("lap>=3", 3.0), Some(true));
    assert_eq!(at("lap>=3", 2.999), Some(false));
    assert_eq!(at("lap=3", 3.0), Some(true));
    assert_eq!(at("lap=3", 3.001), Some(false));
    assert_eq!(at("lap!=3", 3.0), Some(false));
    assert_eq!(at("lap!=3", 3.001), Some(true));
    assert_eq!(
        cond("fuel<3").holds(&BTreeMap::new()),
        None,
        "not given now"
    );
}

#[test]
fn only_events_after_the_first_look_count() {
    let mut w = Wait::new(vec!["pit_stop_done".into()], vec![]);
    assert!(!w.is_empty());
    assert_eq!(w.since(), None);
    // A pit stop from before the wait is old news.
    assert_eq!(w.check(&events(4, vec![pit(4)]), &live(&[])), None);
    assert_eq!(w.since(), Some(4));
    // Other kinds pass by.
    assert_eq!(w.check(&events(5, vec![pit(4), lap(5)]), &live(&[])), None);
    assert_eq!(w.since(), Some(5));
    // The one asked for, newer than the last look.
    let hit = w.check(&events(7, vec![lap(6), pit(7)]), &live(&[]));
    assert_eq!(hit, Some(Hit::Event { event: pit(7) }));
    assert_eq!(w.since(), Some(7));
}

#[test]
fn the_first_matching_event_and_a_seq_going_back_is_ignored() {
    let mut w = Wait::new(vec!["lap_completed".into(), "pit_stop_done".into()], vec![]);
    assert_eq!(w.check(&events(3, vec![]), &live(&[])), None);
    let hit = w.check(&events(6, vec![lap(3), pit(5), lap(6)]), &live(&[]));
    assert_eq!(hit, Some(Hit::Event { event: pit(5) }), "seq 3 was seen");
    // A report older than what was seen (another server) moves nothing back.
    assert_eq!(w.check(&events(2, vec![]), &live(&[])), None);
    assert_eq!(w.since(), Some(6));
}

#[test]
fn a_condition_ends_the_wait_even_at_once() {
    let mut w = Wait::new(vec![], vec![cond("fuel<3"), cond("lap>=12")]);
    assert_eq!(w.check(&events(0, vec![]), &live(&[("fuel", 5.0)])), None);
    assert_eq!(w.check(&events(0, vec![]), &live(&[])), None, "unknown");
    let hit = w.check(&events(0, vec![]), &live(&[("fuel", 4.0), ("lap", 12.0)]));
    assert_eq!(
        hit,
        Some(Hit::Value {
            condition: "lap>=12".into(),
            key: "lap".into(),
            value: 12.0
        })
    );
    // Already true at the first look: no need to wait.
    let mut w = Wait::new(vec!["flag_raised".into()], vec![cond("fuel<3")]);
    let hit = w.check(&events(9, vec![pit(9)]), &live(&[("fuel", 2.5)]));
    assert!(
        matches!(hit, Some(Hit::Value { value: 2.5, .. })),
        "{hit:?}"
    );
    assert!(Wait::default().is_empty());
    assert!(!Wait::new(vec![], vec![cond("lap<1")]).is_empty());
}

#[test]
fn kinds_are_named_as_json_names_them() {
    assert_eq!(kind_name(&pit(1)), "pit_stop_done");
    assert_eq!(kind_name(&lap(1)), "lap_completed");
}

#[test]
fn the_report_in_one_line() {
    use vr_engine::WaitReport;
    let report = |hit| WaitReport {
        meta: meta(),
        hit,
        timed_out: false,
        waited_s: 12.4,
    };
    let value = Hit::Value {
        condition: "fuel<3".into(),
        key: "fuel".into(),
        value: 2.5,
    };
    assert_eq!(report(Some(value)).to_text(), "fuel<3: fuel=2.5\n");
    assert_eq!(report(None).to_text(), "timed out after 12 s\n");
    let e = pit(3);
    let line = report(Some(Hit::Event { event: e.clone() })).to_text();
    assert_eq!(line, format!("{}\n", vr_engine::render::event_to_text(&e)));
}
