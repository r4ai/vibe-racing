use vr_core::Capabilities;
use vr_engine::{RaceState, SourceKind};
use vr_replay::{SynthConfig, synth_frames};
use vr_server::lake::Writer;

use super::*;

const ID: &str = "20261210-090000-race-demo-raceway";

/// A demo race of `laps` laps kept in `dir` as `vr serve` keeps it.
fn keep(dir: &std::path::Path, laps: i32) {
    keep_as(dir, ID, laps, 1_797_000_000_000);
}

fn keep_as(dir: &std::path::Path, id: &str, laps: i32, epoch_ms: i64) {
    let cfg = SynthConfig {
        laps,
        cars: 2,
        epoch_ms,
        ..SynthConfig::demo()
    };
    let mut state = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    let mut lake = Writer::new().unwrap();
    for f in synth_frames(cfg, Some(f64::from(laps) * 91.0)) {
        lake.push(&f);
        state.ingest(f);
    }
    lake.flush(dir, id).unwrap();
    let mut r = SessionRecord::of(&state).unwrap();
    r.id = id.into();
    SessionStore::new(dir).save(r).unwrap();
}

/// Does what the tasks of the last messages would do, here and now.
fn settle(app: &mut App) {
    for k in app.pending() {
        let r = load_lap(&app.store, &k);
        let _ = app.update(Message::Loaded(k, r));
    }
}

fn key(lap: i32) -> Key {
    Key {
        session: ID.into(),
        lap,
    }
}

fn close(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
}

#[test]
fn sessions_are_chosen_on_their_own_screen() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    assert_eq!(app.screen, Screen::Library);
    let _ = app.update(Message::Screen(Screen::Analysis));
    assert_eq!(app.screen, Screen::Library, "nothing open yet");
    keep(dir.path(), 3);
    keep_as(
        dir.path(),
        "20261211-090000-race-demo-raceway",
        3,
        1_797_100_000_000,
    );
    let _ = app.update(Message::Library(load_library(&app.store)));
    // The newest opens straight away, on the analysis.
    assert_eq!(
        app.opening.as_deref(),
        Some("20261211-090000-race-demo-raceway")
    );
    assert_eq!(app.screen, Screen::Analysis);
    let _ = app.update(Message::Screen(Screen::Library));
    assert_eq!(app.screen, Screen::Library);
    let _ = app.update(Message::Screen(Screen::Analysis));
    assert_eq!(app.screen, Screen::Analysis, "back to the session opening");
    let ids =
        |app: &App| -> Vec<String> { app.shown_sessions().iter().map(|e| e.id.clone()).collect() };
    assert_eq!(ids(&app), ["20261211-090000-race-demo-raceway", ID]);
    let _ = app.update(Message::Filter("1210".into()));
    assert_eq!(ids(&app), [ID]);
    let _ = app.update(Message::Filter("DEMO".into()));
    assert_eq!(ids(&app).len(), 2, "any case, the track too");
    let _ = app.update(Message::Filter("wet".into()));
    assert!(ids(&app).is_empty());
    // The panels beside the analysis give their room and take it back.
    assert_eq!(app.panels, (true, true));
    let _ = app.update(Message::Panel(Panel::Laps));
    assert_eq!(app.panels, (false, true));
    let _ = app.update(Message::Panel(Panel::Side));
    assert_eq!(app.panels, (false, false));
    let _ = app.update(Message::Panel(Panel::Laps));
    assert_eq!(app.panels, (true, false));
}

#[test]
fn sessions_list_by_track_with_the_fastest_first() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    let e = |id: &str, track: &str, best: Option<f64>| Entry {
        id: id.into(),
        game: "demo".into(),
        started_ms: 0,
        duration_s: 0.0,
        kind: vr_core::SessionKind::Practice,
        track: Some(track.into()),
        car: Some("gt3".into()),
        laps: 0,
        best_lap_s: best,
        clean_lap_s: None,
        note: None,
        tags: Vec::new(),
        has_lake: false,
        bytes: 0,
        air_c: None,
        track_c: None,
    };
    app.library = Some(vec![
        e("new", "spa", None),
        e("mid", "monza", Some(110.0)),
        e("old", "spa", Some(140.0)),
        e("older", "spa", Some(139.0)),
        e("oldest", "spa", Some(139.0)),
        e("first", "monza", Some(109.0)),
    ]);
    let ids =
        |app: &App| -> Vec<String> { app.shown_sessions().iter().map(|e| e.id.clone()).collect() };
    assert_eq!(ids(&app), ["new", "mid", "old", "older", "oldest", "first"]);
    let _ = app.update(Message::Order(Order::Track));
    assert_eq!(ids(&app), ["first", "mid", "older", "oldest", "old", "new"]);
    let _ = app.update(Message::Order(Order::Newest));
    assert_eq!(ids(&app)[0], "new");
}

#[test]
fn presets_name_their_channels() {
    assert_eq!(Preset::Driver.channels(), vr_lab::channels::DEFAULT);
    assert_eq!(
        Preset::Tyres.channels(),
        [
            "speed_kmh",
            "lf_temp_m_c",
            "rf_temp_m_c",
            "lr_temp_m_c",
            "rr_temp_m_c"
        ]
    );
    assert_eq!(
        Preset::Suspension.channels(),
        [
            "speed_kmh",
            "lf_ride_mm",
            "rr_ride_mm",
            "lf_shock_mps",
            "rr_shock_mps"
        ]
    );
    assert_eq!(
        Preset::Engine.channels(),
        ["speed_kmh", "rpm", "gear", "throttle_pct", "water_temp_c"]
    );
    assert_eq!(err("no such session"), "no such session");
    assert!(same_length(4600.0, 4600.5) && same_length(4600.5, 4600.0));
    assert!(!same_length(4600.0, 4601.0) && !same_length(4601.0, 4600.0));
}

#[test]
fn the_brake_tab_shows_a_stop_and_opens_from_an_answer() {
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 5);
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(Ok(open_session(&app.store, ID).unwrap())));
    settle(&mut app);
    let _ = app.update(Message::ShowStop(Vec::new(), Some("T5".into())));
    assert_eq!(app.mode, Mode::Board, "no laps: nothing opens");
    let _ = app.update(Message::ShowStop(vec![key(3), key(2)], Some("T5".into())));
    assert_eq!(app.mode, Mode::Brakes);
    settle(&mut app);
    assert_eq!(app.picked, [key(3), key(2)]);
    let v = app.view.as_ref().unwrap();
    let names: Vec<&str> = v.brakes.iter().map(|(z, _)| z.corner.as_str()).collect();
    assert!(names.len() >= 8, "{names:?}");
    let t5 = names.iter().position(|n| *n == "T5").unwrap();
    assert_eq!(app.stop(), Some(t5));
    let (z, plot) = &v.brakes[t5];
    assert_eq!(z.laps.iter().map(|l| l.lap).collect::<Vec<_>>(), [3, 2]);
    // The plot runs from just before each lap's brake point.
    assert!((plot.grid[0] + PLOT_BEFORE).abs() < 1e-9);
    assert!((plot.grid[1] - plot.grid[0] - PLOT_DT).abs() < 1e-9);
    // To half a second past the longest press.
    let press = z
        .laps
        .iter()
        .filter_map(|l| l.shape.as_ref())
        .map(|s| s.to_peak_s + s.hold_s + s.release_s)
        .fold(0.0, f64::max);
    assert!(press > 1.0, "{press}");
    let n = ((PLOT_BEFORE + press + 0.5) / PLOT_DT).round() as usize + 1;
    assert_eq!(plot.grid.len(), n);
    let zero = (PLOT_BEFORE / PLOT_DT).round() as usize;
    assert_eq!((plot.brake.len(), plot.decel.len()), (2, 2));
    assert!(
        plot.brake[0][zero] >= vr_lab::stats::PEDAL_ON_PCT,
        "{}",
        plot.brake[0][zero]
    );
    assert!(plot.brake[0][0] < vr_lab::stats::PEDAL_ON_PCT);
    assert!(plot.decel[0][zero + 10] > 0.5, "deceleration is positive");
    assert_eq!(plot.grid.len(), plot.brake[1].len());
    // Over the track: the metres of the stop, with some before it, a
    // value a metre; the deceleration the long G turned over.
    let along = plot.along.as_deref().unwrap();
    assert!(along.along.is_none());
    // From a little before the earliest brake point.
    let onset = z
        .laps
        .iter()
        .filter_map(|l| Some(l.shape.as_ref()?.onset_m))
        .fold(f64::MAX, f64::min);
    assert!(onset > z.from_m + 1.0, "{onset} {}", z.from_m);
    assert_eq!(along.grid.first(), Some(&(onset - ALONG_BEFORE_M).ceil()));
    assert_eq!(along.grid.last(), Some(&z.to_m.floor()));
    assert!(along.grid.windows(2).all(|w| w[1] - w[0] == 1.0));
    assert_eq!((along.brake.len(), along.decel.len()), (2, 2));
    assert!(
        along
            .brake
            .iter()
            .chain(&along.decel)
            .all(|l| l.len() == along.grid.len())
    );
    let peak = |v: &[f64]| v.iter().copied().fold(f64::MIN, f64::max);
    assert!(peak(&along.brake[0]) > 90.0, "{}", peak(&along.brake[0]));
    assert!(peak(&along.decel[0]) > 1.0, "decelerating is positive");
    assert!(
        along.brake[0][0] < vr_lab::stats::PEDAL_ON_PCT,
        "off before"
    );
    // Switched to it, the pointer read on the time goes.
    app.brake_cursor = Some(0.5);
    let _ = app.update(Message::CornerAlong(true));
    assert!(app.corner_along);
    assert_eq!(app.brake_cursor, None);
    let _ = app.update(Message::CornerAlong(false));
    assert!(!app.corner_along);
    let v = app.view.as_ref().unwrap();
    // A corner it cannot find shows the stop lost most in.
    let worst = pick_stop(&v.brakes, &v.rows, None).unwrap();
    assert_eq!(pick_stop(&v.brakes, &v.rows, Some("nope")), Some(worst));
    let loss = |i: usize| corner_loss(&v.rows, &v.brakes[i].0.corner).unwrap();
    assert!((0..v.brakes.len()).all(|i| loss(i) <= loss(worst)));
    assert_eq!(pick_stop(&[], &[], None), None);
    // A corner loses what the graphs say it does: one stretch, one number.
    let (z, _) = &v.brakes[worst];
    let row = v.rows.iter().find(|r| r.segment.name == z.corner).unwrap();
    assert_eq!(loss(worst), row.laps[1].delta_s);
    assert_eq!(corner_loss(&[], &z.corner), None);
    assert_eq!(
        corner_head(z, &v.rows, &v.names),
        format!(
            "{:.0}〜{:.0} m · 最低 {:.0} km/h · {} {}",
            row.segment.from_m,
            row.segment.to_m,
            row.laps[0].min_kmh.unwrap(),
            v.names[1],
            signed(loss(worst))
        )
    );
    // A stretch read without the speed: the stop's slowest point.
    let mut blind = v.rows.clone();
    for r in &mut blind {
        r.laps[0].min_kmh = None;
    }
    assert!(
        corner_head(z, &blind, &v.names).contains(&format!("最低 {:.0} km/h", z.min_kmh.unwrap()))
    );
    assert_eq!(
        corner_head(z, &[], &v.names),
        format!(
            "{:.0}〜{:.0} m · 最低 {:.0} km/h",
            z.from_m,
            z.to_m,
            z.min_kmh.unwrap()
        )
    );
    let (e, eplot) = exit_of(z, &v.exits).unwrap();
    assert_eq!((e.corner.as_str(), e.from_m), (z.corner.as_str(), z.to_m));
    // The exit plot runs to a second past the latest full throttle.
    let full = e
        .laps
        .iter()
        .filter_map(|l| l.shape.as_ref()?.to_full_s)
        .fold(0.0, f64::max);
    assert!(full > 0.0);
    let n = ((PLOT_BEFORE + full + 1.0) / PLOT_DT).round() as usize + 1;
    assert_eq!(eplot.grid.len(), n);
    assert!((eplot.grid[0] + PLOT_BEFORE).abs() < 1e-9);
    assert!(eplot.brake.iter().all(|t| t.len() == n));
    assert!((eplot.grid[n - 1] - ((n - 1) as f64 * PLOT_DT - PLOT_BEFORE)).abs() < 1e-9);
    let out = eplot.along.as_deref().unwrap();
    let pickup = e
        .laps
        .iter()
        .filter_map(|l| Some(l.shape.as_ref()?.pickup_m))
        .fold(f64::MAX, f64::min);
    assert_eq!(out.grid.first(), Some(&(pickup - ALONG_BEFORE_M).ceil()));
    assert_eq!(out.grid.last(), Some(&e.to_m.floor()));
    assert!(out.decel[0].iter().all(|k| *k > 30.0), "the speed, in km/h");
    assert!(peak(&out.brake[0]) > 90.0, "full throttle out of it");
    // The exit after a stop is the one that starts where the stop ends,
    // in the same corner: one of the corner's elsewhere is not it.
    let mut elsewhere = v.exits.clone();
    for (x, _) in &mut elsewhere {
        if x.corner == z.corner {
            x.from_m += 1.0;
        }
    }
    assert!(exit_of(z, &elsewhere).is_none());
    let mut other = v.exits.clone();
    for (x, _) in &mut other {
        if x.from_m == z.to_m {
            x.corner = "elsewhere".into();
        }
    }
    assert!(exit_of(z, &other).is_none());
    // How the car turns, in the same corners.
    let b = v.balance.as_ref().unwrap();
    assert_eq!(b.corners.len(), v.brakes.len());
    assert_eq!(b.corners[worst].corner, z.corner);
    // And the line through it, each lap's laid on the reference's.
    let line = line_of(z, &v.lines).unwrap();
    assert_eq!(line.corner, z.corner);
    assert!(v.lines.len() > 1);
    assert_eq!(line.laps.len(), 2);
    assert_eq!(line.drawn.len(), 2);
    assert!(line.drawn[1].0.len() > 10, "{line:?}");
    assert!(line_of(z, &[]).is_none());
    assert_eq!(eplot.brake.len(), 2, "the throttle of each lap");
    assert!(
        eplot.brake[0][zero] >= vr_lab::stats::PEDAL_ON_PCT,
        "back on at 0 s"
    );
    assert!(eplot.brake[0][0] < vr_lab::stats::PEDAL_ON_PCT);
    assert!(eplot.decel[0][zero] > 30.0, "the speed");
    // A stop picked wins over the corner; the pointer moves on hover
    // alone.
    let _ = app.update(Message::BrakeZone(0));
    assert_eq!((app.stop(), app.brake_corner.as_deref()), (Some(0), None));
    let _ = app.update(Message::BrakeGraph(Interaction::Hover(Some(0.4))));
    let _ = app.update(Message::BrakeGraph(Interaction::Reset));
    assert_eq!(app.brake_cursor, Some(0.4));
    let _ = app.update(Message::BrakeZone(1));
    assert_eq!(app.brake_cursor, None);
    // A stop that is no more is let go of when the laps change.
    let _ = app.update(Message::BrakeZone(999));
    let _ = app.update(Message::Pair(app.pair));
    assert_eq!(app.stop(), Some(worst));
    assert!(
        app.suggestions()
            .iter()
            .any(|q| q.contains("ブレーキバランス"))
    );
}

#[test]
fn a_pick_moves_the_window_only_when_zoomed() {
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 5);
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let record = open_session(&app.store, ID).unwrap();
    let _ = app.update(Message::Opened(Ok(record.clone())));

    // A lap is read once, however often it is asked for.
    let first = app.picked[0].clone();
    assert_eq!(app.load(first.clone()).units(), 0, "already being read");
    settle(&mut app);
    assert_eq!(app.load(first).units(), 0, "already read");
    let other = record
        .laps
        .iter()
        .map(|l| key(l.lap))
        .find(|k| !app.picked.contains(k))
        .unwrap();
    assert_eq!(app.load(other.clone()).units(), 1);
    assert_eq!(app.load(other).units(), 0);
    settle(&mut app);

    let l = app.length();
    assert!(l > 4000.0, "{l}");
    assert!(!app.zoomed());
    let _ = app.update(Message::Pick(1000.0));
    assert_eq!((app.cursor, app.window), (Some(1000.0), (0.0, l)));
    // Within 2 % of the lap is the whole lap.
    app.window = (0.0, l * 0.98);
    assert!(!app.zoomed());
    app.window = (l * 0.01, l);
    assert!(!app.zoomed());
    app.window = (l * 0.5, l * 0.6);
    assert!(app.zoomed());
    app.window = (1000.0, 1200.0);
    let _ = app.update(Message::Pick(2000.0));
    assert_eq!(app.window, (1900.0, 2100.0), "centred on the pick");

    // A zoom keeps the point under the pointer where it is.
    app.window = (1000.0, 2000.0);
    let _ = app.update(Message::Graph(Interaction::Zoom {
        at: 1500.0,
        factor: 0.5,
    }));
    assert_eq!(app.window, (1250.0, 1750.0));
    // The rows of a window: from the first at or after its start.
    let g = app.view.as_ref().unwrap().overlay.grid.clone();
    app.window = (g[10], g[20]);
    assert_eq!(app.window_rows(app.view.as_ref().unwrap()), 10..21);
    app.window = (g[10], g[10]);
    assert!(
        app.window_times().iter().all(Option::is_none),
        "one row: no time"
    );

    // Taking one expression away leaves the others.
    for text in ["p = throttle_pct - brake_pct", "q = 2 * brake_pct"] {
        let _ = app.update(Message::MathInput(text.into()));
        let _ = app.update(Message::AddMath);
    }
    let _ = app.update(Message::RemoveMath("q".into()));
    assert_eq!(
        app.math.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
        ["p"]
    );
    assert!(app.channels.iter().any(|c| c == "p"));
    // Its strip's name takes the expression away too, then it comes back.
    let at = app.channels.iter().position(|c| c == "p").unwrap();
    let _ = app.update(Message::Graph(Interaction::Remove(at)));
    assert!(app.math.is_empty() && !app.channels.iter().any(|c| c == "p"));
    let _ = app.update(Message::MathInput("p = throttle_pct - brake_pct".into()));
    let _ = app.update(Message::AddMath);
    assert!(app.channels.iter().any(|c| c == "p"));
    assert!(!app.channels.iter().any(|c| c == "q"));
}

#[test]
fn the_studio_follows_what_the_engineer_does() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    assert_eq!(app.title(), "vr studio");
    let _ = app.update(Message::Library(Ok(Vec::new())));
    assert_eq!(app.library.as_ref().map(Vec::len), Some(0));
    assert!(app.opening.is_none(), "nothing to open");

    keep(dir.path(), 8);
    let _ = app.update(Message::Library(load_library(&app.store)));
    assert_eq!(app.opening.as_deref(), Some(ID), "the newest opens");
    let record = open_session(&app.store, ID).unwrap();
    // The laps that count for pace, by the rule of every screen.
    let mut clean: Vec<_> = record
        .laps
        .iter()
        .zip(vr_lab::sheet::counts(&record))
        .filter_map(|(l, counts)| counts.then_some(l))
        .collect();
    clean.sort_by(|a, b| a.time_s.unwrap().total_cmp(&b.time_s.unwrap()));
    assert!(clean.len() >= 5, "{clean:?}");
    let _ = app.update(Message::Opened(Ok(record.clone())));
    assert!(app.opening.is_none());
    assert_eq!(app.laps.len(), record.laps.len());
    // The first lap is marked so; the best is the quickest that counts.
    assert_eq!(
        app.laps.iter().map(|l| l.first).collect::<Vec<_>>(),
        (0..app.laps.len()).map(|k| k == 0).collect::<Vec<_>>()
    );
    assert_eq!(app.best_s(), clean[0].time_s);
    assert_eq!(
        app.picked,
        [key(clean[0].lap), key(clean[1].lap)],
        "the best lap against the next best"
    );
    assert!(app.view.is_none(), "nothing read yet");
    assert_eq!(app.pending().len(), 2);
    settle(&mut app);
    assert!(app.pending().is_empty());
    assert!(app.title().contains("Demo Raceway"), "{}", app.title());

    let v = app.view.clone().unwrap();
    assert_eq!(v.keys, app.picked);
    assert_eq!(
        v.names,
        [format!("L{}", clean[0].lap), format!("L{}", clean[1].lap)]
    );
    let length = v.length;
    assert!((length - 4602.0).abs() < 5.0, "{length}");
    assert_eq!(app.window, (0.0, length));
    assert_eq!(v.delta.len(), 2);
    assert!(v.delta[0].iter().all(|d| *d == 0.0));
    assert!(
        v.marks
            .iter()
            .all(|(n, _)| vr_lab::compare::straight_into(n).is_none() && n != "ホームストレート")
    );
    assert_eq!(v.marks[0].0, "T1");
    let t1 = v
        .rows
        .iter()
        .find(|r| r.segment.name == "T1")
        .unwrap()
        .clone();
    assert_eq!(v.marks[0].1, t1.segment.from_m);
    assert_eq!(
        v.labels[0],
        (
            "T1".to_string(),
            (t1.segment.from_m + t1.segment.to_m) / 2.0
        )
    );
    assert_eq!(v.stretches.len(), v.rows.len());
    for ((from, to, c), r) in v.stretches.iter().zip(&v.rows) {
        let d = r.laps[1].delta_s;
        assert_eq!((*from, *to), (r.segment.from_m, r.segment.to_m));
        let strength = (d.abs() / 0.05).clamp(0.25, 1.0) as f32;
        assert_eq!(
            *c,
            Color {
                a: strength,
                ..palette::gain(d)
            }
        );
    }
    assert!(v.ideal.is_some());
    assert_eq!(v.line.distance, app.data[&app.picked[0]].distance);

    // Zooming, panning, picking on the map and a corner of the table.
    let _ = app.update(Message::Graph(Interaction::Zoom {
        at: 1000.0,
        factor: 0.5,
    }));
    assert!(
        close(app.window, (500.0, 500.0 + length / 2.0)),
        "{:?}",
        app.window
    );
    let _ = app.update(Message::Graph(Interaction::Pan(100.0)));
    assert!(close(app.window, (600.0, 600.0 + length / 2.0)));
    let _ = app.update(Message::Graph(Interaction::Pan(1e6)));
    assert!(close(app.window, (length / 2.0, length)), "held at the end");
    let _ = app.update(Message::Graph(Interaction::Zoom {
        at: 2000.0,
        factor: 1e-6,
    }));
    assert!(
        (app.window.1 - app.window.0 - 20.0).abs() < 1e-6,
        "20 m at least"
    );
    let _ = app.update(Message::Pick(3000.0));
    assert!(close(app.window, (2990.0, 3010.0)), "{:?}", app.window);
    assert_eq!(app.cursor, Some(3000.0));
    let _ = app.update(Message::Graph(Interaction::Hover(Some(12.0))));
    assert_eq!(app.cursor, Some(12.0));
    let _ = app.update(Message::Graph(Interaction::Hover(None)));
    assert_eq!(app.cursor, None);
    let _ = app.update(Message::Graph(Interaction::Reset));
    assert_eq!(app.window, (0.0, length));
    let _ = app.update(Message::Pick(3000.0));
    assert_eq!(app.window, (0.0, length), "the whole lap stays");
    // A strip's name takes it off; a place past the channels does nothing.
    let kept = app.channels.clone();
    let last = kept.last().unwrap().clone();
    let _ = app.update(Message::Graph(Interaction::Remove(kept.len() - 1)));
    assert_eq!(app.channels, kept[..kept.len() - 1]);
    let _ = app.update(Message::Graph(Interaction::Remove(99)));
    assert_eq!(app.channels, kept[..kept.len() - 1]);
    // The set picked last comes back whole.
    assert_eq!((app.preset, app.last_preset), (None, Preset::Driver));
    let _ = app.update(Message::Preset(app.last_preset));
    assert_eq!(app.channels, kept);
    assert_eq!(app.preset, Some(Preset::Driver));
    let _ = app.update(Message::Graph(Interaction::Remove(kept.len() - 1)));
    let _ = app.update(Message::AddChannel(last));
    assert_eq!(app.channels, kept);
    let t1_index = app
        .view
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .position(|r| r.segment.name == "T1")
        .unwrap();
    let _ = app.update(Message::Segment(t1_index));

    // The stretches by time lost, the most first and gains last, unless
    // asked round the lap.
    let rows = app.view.as_ref().unwrap().rows.len();
    assert!(app.by_loss, "by loss first: what to work on");
    let _ = app.update(Message::TimeAxis(true));
    assert!(app.time_axis);
    let _ = app.update(Message::TimeAxis(false));
    assert!(!app.time_axis);
    let _ = app.update(Message::ByLoss(false));
    assert_eq!(app.stretch_order(), (0..rows).collect::<Vec<_>>());
    let _ = app.update(Message::ByLoss(true));
    let lost: Vec<f64> = app
        .stretch_order()
        .iter()
        .map(|&i| app.view.as_ref().unwrap().rows[i].laps[1].delta_s)
        .collect();
    assert_eq!(lost.len(), rows);
    assert!(lost.windows(2).all(|w| w[0] >= w[1]), "{lost:?}");
    assert!(lost[0] > 0.0 && lost[rows - 1] < 0.0, "{lost:?}");
    let _ = app.update(Message::ByLoss(false));
    assert!(!app.by_loss);
    assert!(App::new(app.store.clone()).stretch_order().is_empty());
    let pad = ((t1.segment.to_m - t1.segment.from_m) * 0.15).max(20.0);
    assert!(close(
        app.window,
        (t1.segment.from_m - pad, t1.segment.to_m + pad)
    ));
    let zoomed = app.window;

    // What the window holds: each channel's spread and the pair's points.
    let stats = app.window_stats();
    assert_eq!(
        stats.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        app.channels.iter().map(String::as_str).collect::<Vec<_>>()
    );
    let (k, laps) = &stats[0];
    assert_eq!(k, "speed_kmh");
    let v = app.view.clone().unwrap();
    let rows: Vec<f64> = v
        .overlay
        .grid
        .iter()
        .zip(&v.overlay.laps[0].channels["speed_kmh"])
        .filter(|(m, _)| **m >= zoomed.0 && **m <= zoomed.1)
        .map(|(_, s)| *s)
        .collect();
    let times: Vec<f64> = v
        .overlay
        .grid
        .iter()
        .zip(&v.overlay.laps[0].time)
        .filter(|(m, _)| **m >= zoomed.0 && **m <= zoomed.1)
        .map(|(_, t)| *t)
        .collect();
    assert_eq!(laps[0], vr_lab::stats::span(&times, &rows));
    assert_eq!(laps.len(), 2);
    let through = app.window_times();
    assert_eq!(through.len(), 2);
    assert_eq!(through[0], Some(times[times.len() - 1] - times[0]));
    let points = app.scatter_points(0);
    assert_eq!(points.len(), 2);
    assert_eq!(points[0].len(), rows.len(), "every row in the window");
    let few = app.scatter_points(10);
    assert_eq!(few[0].len(), 10);
    assert_eq!(few[0][0], points[0][0]);
    assert_eq!(few[0][1], points[0][points[0].len() / 10]);
    let _ = app.update(Message::Pair(Pair::Braking));
    let braking = app.scatter_points(0);
    assert!(!braking[0].is_empty(), "T1 is a braking zone");
    assert!(
        braking[0].iter().all(|(b, _)| *b >= 5.0),
        "only braking: {:?}",
        braking[0]
    );
    assert!(Pair::Braking.keeps(5.0) && !Pair::Braking.keeps(4.9));
    assert!(Pair::Grip.keeps(0.0));
    assert_eq!(Pair::Braking.keys(), ("brake_pct", "long_g"));
    let gg = Pair::Grip.keys();
    assert_eq!(gg, ("lat_g", "long_g"));
    assert!(Pair::Grip.same_scale() && !Pair::Braking.same_scale());
    assert_eq!(Pair::ALL.map(Pair::label)[1], "速度と舵角");
    assert_eq!(Pair::Steering.keys(), ("speed_kmh", "steer_deg"));
    assert_eq!(
        Mode::ALL.map(Mode::label),
        [
            "ダッシュボード",
            "グラフ",
            "ランシート",
            "散布図",
            "コーナー",
            "レース",
            "セットアップ",
        ]
    );
    let _ = app.update(Message::Mode(Mode::Sheet));
    assert_eq!(app.mode, Mode::Sheet);

    // The run sheet, for the open session only.
    assert!(app.sheet.is_none());
    let _ = app.update(Message::Sheet("other".into(), load_sheet(&app.store, ID)));
    assert!(app.sheet.is_none());
    let _ = app.update(Message::Sheet(ID.into(), load_sheet(&app.store, ID)));
    assert_eq!(app.sheet.as_ref().unwrap().rows.len(), record.laps.len());
    // A column added: picked, read off the laps, kept in its order, taken
    // off again.
    use vr_lab::report::{Column, Stat, Values};
    let draft = ColumnDraft::default();
    assert_eq!(draft.column(), None);
    let _ = app.update(Message::ColumnDraft(Some(draft.clone())));
    let _ = app.update(Message::AddColumn);
    assert_eq!(app.column_draft, Some(draft), "no channel yet: still open");
    let pick = |channel: &str, stat, corner: Option<&str>| ColumnDraft {
        channel: Some(channel.into()),
        stat,
        corner: corner.map(str::to_string),
    };
    for d in [
        pick("speed_kmh", Stat::Min, Some("T1")),
        pick("brake_pct", Stat::Max, None),
        pick("speed_kmh", Stat::Min, Some("T1")),
    ] {
        let _ = app.update(Message::ColumnDraft(Some(d)));
        let _ = app.update(Message::AddColumn);
    }
    assert_eq!(app.column_draft, None);
    let (slow, brake) = (
        Column::parse("speed_kmh:min@T1").unwrap(),
        Column::parse("brake_pct:max").unwrap(),
    );
    assert_eq!(app.columns, [slow.clone(), brake.clone()], "once each");
    // Kept for the next start, as the expressions are.
    assert_eq!(
        vr_lab::report::load(app.store.dir()),
        Ok(app.columns.clone())
    );
    let next = App::new(app.store.clone());
    assert_eq!(next.columns, app.columns);
    let (store, sheet) = (app.store.clone(), app.sheet.clone().unwrap());
    let read = |c: &Column| Ok(Box::new(vr_lab::report::column(&store, &sheet, c).unwrap()));
    let (b, a) = (read(&brake), read(&slow));
    let _ = app.update(Message::ColumnValues("other".into(), b.clone()));
    assert!(app.column_values.is_empty(), "for another session");
    let _ = app.update(Message::ColumnValues(ID.into(), b));
    let _ = app.update(Message::ColumnValues(ID.into(), a.clone()));
    let order =
        |app: &App| -> Vec<Column> { app.column_values.iter().map(|v| v.column.clone()).collect() };
    assert_eq!(order(&app), [slow.clone(), brake.clone()], "as added");
    let _ = app.update(Message::ColumnValues(ID.into(), a));
    assert_eq!(app.column_values.len(), 2, "read again, not twice");
    // The chart of a column keeps it as those before go; back to the
    // times when it goes.
    let _ = app.update(Message::Plot(Plot::Column(1)));
    let _ = app.update(Message::RemoveColumn(0));
    assert_eq!(app.plot, Plot::Column(0));
    let _ = app.update(Message::RemoveColumn(5));
    assert_eq!(app.columns, std::slice::from_ref(&brake));
    assert_eq!(
        vr_lab::report::load(app.store.dir()),
        Ok(app.columns.clone())
    );
    assert_eq!(order(&app), std::slice::from_ref(&brake));
    let gone: Result<Box<Values>, String> = read(&slow);
    let _ = app.update(Message::ColumnValues(ID.into(), gone));
    assert_eq!(
        order(&app),
        std::slice::from_ref(&brake),
        "taken off before it was read"
    );
    let _ = app.update(Message::ColumnValues(ID.into(), Err("no".into())));
    assert_eq!(app.error.as_deref(), Some("no"));
    // Every corner over the counted laps, for this session only; a sheet
    // read again reads them again.
    let names: Vec<&str> = sheet.corner_names.iter().map(String::as_str).collect();
    let spreads = vr_lab::report::spreads(&store, &sheet, &names);
    assert_eq!(spreads.len(), names.len());
    let _ = app.update(Message::Spreads("other".into(), spreads.clone()));
    assert!(app.spreads.is_empty());
    let _ = app.update(Message::Spreads(ID.into(), spreads.clone()));
    assert_eq!(app.spreads, spreads);
    // In the brief while the sheet is this run's.
    const SPREAD: &str = "コーナーごとのばらつき";
    assert!(app.brief("どう？").contains(SPREAD));
    app.sheet.as_mut().unwrap().session = "other".into();
    assert!(!app.brief("どう？").contains(SPREAD), "another run's sheet");
    app.sheet.as_mut().unwrap().session = ID.into();
    let _ = app.update(Message::Sheet(ID.into(), load_sheet(&app.store, ID)));
    assert!(app.spreads.is_empty());
    let _ = app.update(Message::ColumnValues(ID.into(), read(&brake)));
    let _ = app.update(Message::Plot(Plot::Tyres));
    app.columns.push(slow.clone());
    let _ = app.update(Message::RemoveColumn(1));
    assert_eq!(app.plot, Plot::Tyres, "another chart stays");
    app.columns.insert(0, slow.clone());
    let _ = app.update(Message::Plot(Plot::Column(1)));
    let _ = app.update(Message::RemoveColumn(0));
    assert_eq!(app.plot, Plot::Column(0), "the column moved up");
    let _ = app.update(Message::RemoveColumn(0));
    assert_eq!(app.plot, Plot::Time);
    // One after the chart's goes: the chart stays; one past the last is
    // nothing.
    app.columns = vec![slow.clone(), brake.clone()];
    let _ = app.update(Message::Plot(Plot::Column(0)));
    let _ = app.update(Message::RemoveColumn(2));
    assert_eq!(app.columns.len(), 2);
    let _ = app.update(Message::RemoveColumn(1));
    assert_eq!(app.plot, Plot::Column(0));
    assert_eq!(app.columns, std::slice::from_ref(&slow));
    app.columns.clear();
    let _ = app.update(Message::Plot(Plot::Time));
    app.columns.push(brake.clone());
    // On a sheet read again, each column is read again, but a corner the
    // track does not have is left out without an error.
    app.columns
        .push(Column::parse("speed_kmh:min@T99").unwrap());
    let corners = app.sheet.as_ref().unwrap().corner_names.len();
    let again = app.update(Message::Sheet(ID.into(), load_sheet(&app.store, ID)));
    assert_eq!(
        again.units(),
        2,
        "brake and the spreads only; {corners} corners"
    );
    app.columns.pop();
    let _ = app.update(Message::RemoveColumn(0));
    app.error = None;
    // A corner of the sheet opens in the graphs: the lap over the one
    // fastest there, through that corner of the lap.
    let mut cs = app.sheet.clone().unwrap();
    cs.corner_names = vec!["T1".into(), "T2".into()];
    cs.corner_starts = vec![0.0, 0.25];
    let n = cs.rows.len();
    for (i, r) in cs.rows.iter_mut().enumerate() {
        r.clean = i > 0;
        r.corners = vec![Some(20.0 + i as f64), Some(60.0 - i as f64)];
    }
    cs.rows[0].corners = vec![Some(1.0), Some(1.0)];
    cs.best_corners = vec![Some(21.0), Some(60.0 - (n - 1) as f64)];
    let length = app
        .data
        .iter()
        .find(|(k, _)| k.session == ID)
        .map(|(_, d)| d.length_m)
        .expect("a lap of the session loaded");
    let shown = |m: Option<Message>| match m {
        Some(Message::ShowStretch(k, r)) => Some((k, r)),
        _ => None,
    };
    let (l2, last) = (cs.rows[1].lap, cs.rows[n - 1].lap);
    assert_eq!(
        shown(app.corner_stretch(&cs, last, 0, false)),
        Some((vec![key(l2), key(last)], (0.0, 0.25 * length)))
    );
    assert_eq!(
        shown(app.corner_stretch(&cs, l2, 1, false)),
        Some((vec![key(last), key(l2)], (0.25 * length, length)))
    );
    assert_eq!(
        shown(app.corner_stretch(&cs, l2, 0, false)),
        Some((vec![key(l2)], (0.0, 0.25 * length))),
        "the fastest lap alone"
    );
    assert!(app.corner_stretch(&cs, l2, 2, false).is_none());
    // A lap's slides open on the corner it slid most in, that lap alone.
    let slides = |m: Option<Message>| match m {
        Some(Message::ShowSlides(k, r)) => Some((k, r)),
        _ => None,
    };
    assert_eq!(slides(app.slide_stretch(&cs, l2)), None, "it did not slide");
    cs.rows[1].slid_most = Some((1, 12.0));
    assert_eq!(
        slides(app.slide_stretch(&cs, l2)),
        Some((vec![key(l2)], (0.25 * length, length)))
    );
    cs.rows[1].slid_most = Some((0, 12.0));
    assert_eq!(
        slides(app.slide_stretch(&cs, l2)),
        Some((vec![key(l2)], (0.0, 0.25 * length)))
    );
    cs.rows[1].slid_most = Some((2, 12.0));
    assert_eq!(slides(app.slide_stretch(&cs, l2)), None, "no such corner");
    assert_eq!(slides(app.slide_stretch(&cs, 99)), None, "no such lap");
    cs.rows[1].slid_most = None;
    cs.best_corners[0] = None;
    assert_eq!(
        shown(app.corner_stretch(&cs, l2, 0, false)),
        Some((vec![key(l2)], (0.0, 0.25 * length))),
        "no best: the lap alone"
    );
    // The corner alone: its own span, its own fastest lap.
    cs.bend_spans = vec![(0.1, 0.2), (0.5, 0.75)];
    for (i, r) in cs.rows.iter_mut().enumerate() {
        r.bends = vec![Some(9.0 - i as f64), None];
    }
    cs.best_bends = vec![Some(9.0 - (n - 1) as f64), None];
    assert_eq!(
        shown(app.corner_stretch(&cs, l2, 0, true)),
        Some((vec![key(last), key(l2)], (0.1 * length, 0.2 * length)))
    );
    assert_eq!(
        shown(app.corner_stretch(&cs, l2, 1, true)),
        Some((vec![key(l2)], (0.5 * length, 0.75 * length)))
    );
    assert!(app.corner_stretch(&cs, l2, 2, true).is_none());
    cs.session = "other".into();
    assert!(
        app.corner_stretch(&cs, l2, 0, false).is_none(),
        "no lap of it loaded"
    );
    let _ = app.update(Message::Sheet(ID.into(), Err("slow".into())));
    assert_eq!(app.error.as_deref(), Some("slow"));

    // A channel worked out from two others, then redefined and dropped.
    let _ = app.update(Message::MathInput("p = throttle_pct - brake_pct".into()));
    let _ = app.update(Message::AddMath);
    assert_eq!(app.math_input, "");
    assert_eq!(app.error, None);
    assert_eq!(app.channels.last().map(String::as_str), Some("p"));
    assert_eq!(app.preset, None);
    let v = app.view.clone().unwrap();
    let l = &v.overlay.laps[0].channels;
    assert_eq!(l["p"][500], l["throttle_pct"][500] - l["brake_pct"][500]);
    let _ = app.update(Message::MathInput("p = 2 * brake_pct".into()));
    let _ = app.update(Message::AddMath);
    assert_eq!(app.math.len(), 1);
    assert_eq!(app.channels.iter().filter(|c| *c == "p").count(), 1);
    let l = app.view.as_ref().unwrap().overlay.laps[0].channels.clone();
    assert_eq!(l["p"][500], 2.0 * l["brake_pct"][500]);
    // Kept for the next start, drawn as left.
    let next = App::new(app.store.clone());
    assert_eq!(next.math, app.math);
    assert_eq!(next.channels.last().map(String::as_str), Some("p"));
    assert_eq!((next.preset, next.error), (None, None));
    let _ = app.update(Message::MathInput("q = nope".into()));
    let _ = app.update(Message::AddMath);
    assert_eq!(app.error.as_deref(), Some("数式: the lap has no nope"));
    let _ = app.update(Message::RemoveMath("q".into()));
    let _ = app.update(Message::MathInput("bad".into()));
    let _ = app.update(Message::AddMath);
    assert_eq!(
        app.error.as_deref(),
        Some("数式: expected NAME = EXPRESSION: bad")
    );
    assert_eq!(app.math_input, "bad", "kept to be fixed");
    let _ = app.update(Message::RemoveMath("p".into()));
    assert!(app.math.is_empty() && !app.channels.iter().any(|c| c == "p"));
    let next = App::new(app.store.clone());
    assert!(next.math.is_empty());
    assert_eq!(next.preset, Some(Preset::Driver));
    std::fs::write(app.store.dir().join(vr_lab::math::FILE), "bad\n").unwrap();
    let next = App::new(app.store.clone());
    assert!(next.math.is_empty());
    assert_eq!(
        next.error.as_deref(),
        Some("数式: math.txt:1: expected NAME = EXPRESSION: bad")
    );
    std::fs::remove_file(app.store.dir().join(vr_lab::math::FILE)).unwrap();
    assert!(
        !app.view.as_ref().unwrap().overlay.laps[0]
            .channels
            .contains_key("p")
    );
    let _ = app.update(Message::Mode(Mode::Graphs));
    app.error = None;

    // A third lap: the window stays.
    let third = clean[2].lap;
    let _ = app.update(Message::Toggle(third));
    assert_eq!(app.pending(), [key(third)]);
    settle(&mut app);
    assert_eq!(app.view.as_ref().unwrap().keys.len(), 3);
    assert_eq!(app.window, zoomed);
    // Five at most.
    for l in &clean[3..] {
        let _ = app.update(Message::Toggle(l.lap));
    }
    assert_eq!(app.picked.len(), MAX_LAPS);
    settle(&mut app);
    let _ = app.update(Message::Toggle(third));
    assert_eq!(app.picked.len(), MAX_LAPS - 1);
    assert!(!app.picked.contains(&key(third)));
    assert_eq!(app.view.as_ref().unwrap().keys.len(), MAX_LAPS - 1);

    // Another reference.
    let second = app.picked[1].clone();
    let _ = app.update(Message::Reference(second.clone()));
    assert_eq!(app.picked[0], second);
    assert_eq!(app.view.as_ref().unwrap().keys[0], second);
    let _ = app.update(Message::Reference(key(999)));
    assert_eq!(app.picked[0], second);

    // A lap of another session is named with its session.
    let other = Key {
        session: "20260101-000000-race-x".into(),
        lap: 4,
    };
    app.data
        .insert(other.clone(), app.data[&app.picked[0]].clone());
    app.picked.push(other);
    app.rebuild();
    assert_eq!(
        app.view.as_ref().unwrap().names.last().unwrap(),
        "20260101 L4"
    );

    // A lap that cannot be read is dropped and said.
    let gone = key(clean[0].lap);
    let _ = app.update(Message::Loaded(gone.clone(), Err("broken".into())));
    assert!(!app.picked.contains(&gone));
    assert_eq!(app.error.as_deref(), Some("broken"));

    // Channels.
    let _ = app.update(Message::Preset(Preset::Tyres));
    assert_eq!(app.channels, Preset::Tyres.channels());
    assert_eq!(app.preset, Some(Preset::Tyres));
    let _ = app.update(Message::AddChannel("rpm".into()));
    let _ = app.update(Message::AddChannel("rpm".into()));
    assert_eq!(app.channels.iter().filter(|c| *c == "rpm").count(), 1);
    assert_eq!(app.preset, None);
    let _ = app.update(Message::Preset(Preset::Engine));
    let _ = app.update(Message::RemoveChannel("rpm".into()));
    assert!(!app.channels.iter().any(|c| c == "rpm"));
    assert_eq!(app.preset, None);
    let _ = app.update(Message::AddChannel("gear".into()));
    assert_eq!(app.preset, None);

    // Tags, as the store answers.
    let _ = app.update(Message::TagInput("Wet".into()));
    assert_eq!(app.tag_input, "Wet");
    let _ = app.update(Message::AddTag);
    assert_eq!(app.tag_input, "");
    let tagged = app.store.tag(ID, &["wet"], &[]).unwrap();
    let _ = app.update(Message::Tagged(Ok(Box::new(tagged.clone()))));
    assert_eq!(app.record.as_ref().unwrap().tags, ["wet"]);
    assert_eq!(app.library.as_ref().unwrap()[0].tags, ["wet"]);
    let mut elsewhere = tagged;
    elsewhere.id = "20260101-000000-race-x".into();
    elsewhere.tags = vec!["other".into()];
    let _ = app.update(Message::Tagged(Ok(Box::new(elsewhere))));
    assert_eq!(app.record.as_ref().unwrap().tags, ["wet"]);
    let _ = app.update(Message::Tagged(Err("read only".into())));
    assert_eq!(app.error.as_deref(), Some("read only"));

    // A new list keeps the open session.
    let _ = app.update(Message::Library(load_library(&app.store)));
    assert!(app.opening.is_none());
    let _ = app.update(Message::Filter("demo".into()));
    assert_eq!(app.filter, "demo");
    let _ = app.update(Message::Library(Err("gone".into())));
    assert_eq!(app.error.as_deref(), Some("gone"));
    let _ = app.update(Message::Open(ID.into()));
    let _ = app.update(Message::Opened(Err("no such".into())));
    assert!(app.opening.is_none());
    assert_eq!(app.error.as_deref(), Some("no such"));
    // Every lap off: nothing drawn.
    app.picked.clear();
    app.rebuild();
    assert!(app.view.is_none());
}

#[test]
fn answers_build_the_board_as_they_stream_in() {
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 4);
    let mut app = App::new(SessionStore::new(dir.path())).with_coach(Arc::new(|| {
        vr_agent::agent::AgentLink::failed(String::new())
    }));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(open_session(&app.store, ID)));
    settle(&mut app);
    let _ = app.update(Message::Sheet(ID.into(), load_sheet(&app.store, ID)));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let _ = app.update(Message::Coach(coach::Event::Ready(tx)));
    let agent = |e| Message::Coach(coach::Event::Agent(e));
    let chunk = |turn, text: &str| {
        agent(AgentEvent::Chunk {
            turn,
            text: text.into(),
        })
    };
    let end = |turn| {
        agent(AgentEvent::TurnEnd {
            turn,
            stop: "end_turn".into(),
            usage: None,
        })
    };
    // An example question asks at once, and what it was about is kept
    // with it.
    let told = app.ai_context();
    let _ = app.update(Message::AskThis("T1 は？".into()));
    assert_eq!(app.coach().asked_with.get("T1 は？"), Some(&told));
    let Ok(AgentCmd::Prompt { turn: 1, text, .. }) = rx.try_recv() else {
        panic!("asked");
    };
    assert!(text.ends_with("質問: T1 は？\n"), "{text}");
    let _ = app.update(chunk(1, "T1 で 0.1 秒。\n```a2ui\n"));
    let _ = app.update(chunk(
        1,
        r#"{"version":"1.0","createSurface":{"surfaceId":"t1","catalogId":"vr:telemetry/1","metadata":{"title":"T1"}}}
{"version":"1.0","updateComponents":{"surfaceId":"t1","components":[{"id":"root","component":"Column","children":["g","times","more"]},{"id":"g","component":"LapGraph","laps":["L1","best"],"channels":["speed_kmh"]},{"id":"times","component":"LapTimes"},{"id":"more","component":"Button","child":"more_label","action":{"event":{"name":"deeper","userMessage":"もっと詳しく","context":{"lap":{"@path":"/lap"}}}}},{"id":"more_label","component":"Text","text":"もっと詳しく"}]}}
{"version":"1.0","updateDataModel":{"surfaceId":"t1","path":"/lap","value":2}}
{"version":"1.0","updateComponents""#,
    ));
    // What came is on the board; the line being written waits.
    assert_eq!(app.coach().board.surfaces.len(), 1);
    assert_eq!(app.coach.applied, 3);
    assert_eq!(
        app.coach().board.surfaces[0].question.as_deref(),
        Some("T1 は？")
    );
    assert_eq!(
        app.coach().log.last().unwrap(),
        &(Who::Coach, "T1 で 0.1 秒。".to_string())
    );
    let id = ("t1".to_string(), "g".to_string());
    assert!(
        app.coach().panels.contains_key(&id),
        "its laps were read already"
    );
    let times = ("t1".to_string(), "times".to_string());
    assert!(app.coach().trends.contains_key(&times));
    settle(&mut app);
    let p = &app.coach().panels[&id];
    assert_eq!(p.keys[0], key(1));
    assert_eq!(p.names.len(), 2);
    let _ = app.update(Message::BoardGraph(
        id.clone(),
        Interaction::Hover(Some(10.0)),
    ));
    assert_eq!(app.coach().panels[&id].cursor, Some(10.0));
    // A wrong line says why; the rest of the answer still comes.
    let _ = app.update(chunk(
        1,
        ":{}}\n{\"version\":\"1.0\",\"deleteSurface\":{\"surfaceId\":\"nope\"}}\n```\n",
    ));
    let notes: Vec<&String> = app
        .coach()
        .log
        .iter()
        .filter(|(w, _)| *w == Who::Note)
        .map(|(_, s)| s)
        .collect();
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[1].ends_with("no surface nope"), "{notes:?}");
    // A button is busy while the agent answers, then asks with its
    // context.
    let _ = app.update(Message::BoardAction("t1".into(), "more".into()));
    assert!(rx.try_recv().is_err());
    let _ = app.update(end(1));
    // Kept for the next time the session opens.
    let kept = vr_lab::board::path(app.store.dir(), ID);
    let lines = std::fs::read_to_string(&kept).unwrap();
    assert_eq!(vr_lab::board::Board::from_lines(&lines), app.coach().board);
    let board = app.coach().board.clone();
    let _ = app.update(Message::BoardKept("other".into(), Default::default()));
    assert_eq!(app.coach().board, board, "for another session");
    let _ = app.update(Message::Opened(open_session(&app.store, ID)));
    assert!(app.coach().board.surfaces.is_empty() && app.coach().panels.is_empty());
    let _ = app.update(Message::BoardKept(
        ID.into(),
        vr_lab::board::Board::from_lines(&lines),
    ));
    settle(&mut app);
    assert_eq!(app.coach().board, board);
    assert!(app.coach().panels.contains_key(&id));
    let _ = app.update(Message::BoardAction("t1".into(), "g".into()));
    let _ = app.update(Message::BoardAction("gone".into(), "more".into()));
    assert!(rx.try_recv().is_err(), "only buttons ask");
    let _ = app.update(Message::BoardAction("t1".into(), "more".into()));
    let Ok(AgentCmd::Prompt { turn: 2, text, .. }) = rx.try_recv() else {
        panic!("the button asks");
    };
    assert!(
        text.ends_with(
            "質問: ダッシュボードの操作: surfaceId=t1 name=deeper context={\"lap\":2}\n"
        ),
        "{text}"
    );
    assert_eq!(
        app.coach().log[app.coach().log.len() - 2],
        (Who::User, "もっと詳しく".to_string())
    );
    // A panel asked again is drawn again: a lap not of the session
    // says so; laps are read first; one that cannot be read is not
    // asked for again.
    let graph = |laps: &str| {
        chunk(
            2,
            &format!(
                "{{\"version\":\"1.0\",\"updateComponents\":{{\"surfaceId\":\"t1\",\"components\":[{{\"id\":\"g\",\"component\":\"LapGraph\",\"laps\":[{laps}],\"channels\":[\"speed_kmh\"]}}]}}}}\n"
            ),
        )
    };
    let _ = app.update(chunk(2, "```a2ui\n"));
    let _ = app.update(graph("\"L3\",\"L99\""));
    assert_eq!(app.coach().problems[&id], "L99: no such lap");
    assert!(!app.coach().panels.contains_key(&id));
    let _ = app.update(graph("\"L3\",\"other:1\""));
    let other = Key {
        session: "other".into(),
        lap: 1,
    };
    assert!(app.pending().contains(&other) && !app.coach().problems.contains_key(&id));
    app.loading.remove(&other);
    let _ = app.update(Message::Loaded(other.clone(), Err("no lap".into())));
    assert_eq!(app.coach().problems[&id], "L1 を読めません");
    assert!(!app.pending().contains(&other), "not asked for again");
    let _ = app.update(graph("\"L3\""));
    settle(&mut app);
    assert_eq!(app.coach().panels[&id].keys, [key(3)]);
    assert!(
        app.coach().panels[&id].brakes.is_empty(),
        "a graph has no stops"
    );
    assert!(app.coach().panels[&id].balance.is_none());
    let _ = app.update(chunk(2, "{\"version\":\"1.0\",\"updateComponents\":{\"surfaceId\":\"t1\",\"components\":[{\"id\":\"b\",\"component\":\"BrakeStop\",\"laps\":[\"L3\",\"L2\"],\"corner\":\"T5\"},{\"id\":\"f\",\"component\":\"BrakeBalance\",\"laps\":[\"L3\"]},{\"id\":\"e\",\"component\":\"CornerExit\",\"laps\":[\"L3\",\"L2\"]},{\"id\":\"u\",\"component\":\"Understeer\",\"laps\":[\"L3\",\"L2\"]}]}}\n"));
    settle(&mut app);
    for c in ["b", "f", "e", "u"] {
        let p = &app.coach().panels[&("t1".to_string(), c.to_string())];
        assert!(p.brakes.len() >= 8, "{c}: {}", p.brakes.len());
        assert!(p.exits.len() >= 8, "{c}: {}", p.exits.len());
        let b = p.balance.as_ref().unwrap();
        assert_eq!(b.corners.len(), p.brakes.len(), "{c}");
        assert_eq!(p.brakes[0].0.laps[0].lap, 3);
    }
    // An answer opens in the graphs: its laps, its stretch.
    let _ = app.update(chunk(2, "{\"version\":\"1.0\",\"updateComponents\":{\"surfaceId\":\"t1\",\"components\":[{\"id\":\"g\",\"component\":\"LapGraph\",\"laps\":[\"L3\",\"best\"],\"channels\":[\"speed_kmh\"],\"window\":[100.0,300.0]}]}}\n"));
    let best = board::key_of(&vr_lab::board::LapRef::Best, ID, &app.laps).unwrap();
    let _ = app.update(Message::Mode(Mode::Board));
    let _ = app.update(Message::OpenInGraphs("gone".into()));
    assert_eq!(app.mode, Mode::Board);
    let _ = app.update(Message::OpenInGraphs("t1".into()));
    settle(&mut app);
    assert_eq!(app.picked, [key(3), best.clone()]);
    assert_eq!(app.mode, Mode::Graphs);
    assert_eq!(app.window, (100.0, 300.0));
    assert_eq!(app.cursor, None);
    // The card says what it is about, in the header's words: `best` as
    // the lap it is.
    let t1 = app
        .coach()
        .board
        .surfaces
        .iter()
        .find(|s| s.id == "t1")
        .unwrap();
    assert_eq!(
        app.card_scope(t1).as_deref(),
        Some(format!("L3・L{} · T1 手前 100〜300 m", best.lap).as_str())
    );
    // A corner of an answer's table: those laps, the corner with 20 m
    // either side.
    let _ = app.update(Message::Mode(Mode::Board));
    let _ = app.update(Message::ShowStretch(vec![best.clone()], (500.0, 600.0)));
    settle(&mut app);
    assert_eq!(app.picked, std::slice::from_ref(&best));
    assert_eq!(app.window, (480.0, 620.0));
    assert_eq!(app.mode, Mode::Graphs);
    // A longer corner: 15 % of it either side.
    let _ = app.update(Message::ShowStretch(vec![best.clone()], (500.0, 900.0)));
    assert_eq!(app.window, (440.0, 960.0));
    let _ = app.update(Message::ShowStretch(Vec::new(), (0.0, 10.0)));
    assert_eq!(
        app.picked,
        std::slice::from_ref(&best),
        "no laps: nothing changes"
    );
    let _ = app.update(Message::OpenInGraphs("t1".into()));
    settle(&mut app);
    let _ = app.update(Message::Ai(Ai::Side));
    // Another answer leaves this panel as it is, pointed at; new
    // channels for the same laps draw it again; closing the other takes
    // only its drawing.
    let _ = app.update(Message::BoardGraph(
        id.clone(),
        Interaction::Hover(Some(150.0)),
    ));
    let _ = app.update(chunk(2, "{\"version\":\"1.0\",\"createSurface\":{\"surfaceId\":\"t2\",\"catalogId\":\"vr:telemetry/1\"}}\n{\"version\":\"1.0\",\"updateComponents\":{\"surfaceId\":\"t2\",\"components\":[{\"id\":\"h\",\"component\":\"LapGraph\",\"laps\":[\"L3\"],\"channels\":[\"speed_kmh\"]}]}}\n"));
    let other = ("t2".to_string(), "h".to_string());
    assert!(app.coach().panels.contains_key(&other));
    assert_eq!(app.coach().panels[&id].cursor, Some(150.0));
    // Beside the graphs, the two point at the same place both ways;
    // on the dashboard, the board keeps to itself.
    assert_eq!(app.cursor, Some(150.0));
    let _ = app.update(Message::Graph(Interaction::Hover(Some(120.0))));
    assert_eq!(app.coach().panels[&id].cursor, Some(120.0));
    let _ = app.update(Message::Graph(Interaction::Hover(Some(400.0))));
    assert_eq!(
        app.coach().panels[&id].cursor,
        Some(120.0),
        "outside the panel's window"
    );
    let _ = app.update(Message::Graph(Interaction::Hover(Some(300.0))));
    assert_eq!(app.coach().panels[&id].cursor, Some(300.0), "its end");
    let _ = app.update(Message::Graph(Interaction::Hover(Some(100.0))));
    assert_eq!(app.coach().panels[&id].cursor, Some(100.0), "its start");
    let _ = app.update(Message::Graph(Interaction::Hover(None)));
    assert_eq!(app.coach().panels[&id].cursor, Some(100.0));
    let _ = app.update(Message::BoardGraph(
        id.clone(),
        Interaction::Hover(Some(1e9)),
    ));
    assert_eq!(app.cursor, Some(app.length()), "on the lap");
    let _ = app.update(Message::BoardGraph(
        id.clone(),
        Interaction::Hover(Some(-5.0)),
    ));
    assert_eq!(app.cursor, Some(0.0));
    let _ = app.update(Message::BoardGraph(id.clone(), Interaction::Hover(None)));
    assert_eq!(app.cursor, Some(0.0));
    let _ = app.update(Message::Mode(Mode::Board));
    let _ = app.update(Message::BoardGraph(
        id.clone(),
        Interaction::Hover(Some(150.0)),
    ));
    assert_eq!(app.cursor, Some(0.0));
    let _ = app.update(Message::Graph(Interaction::Hover(Some(200.0))));
    assert_eq!(app.coach().panels[&id].cursor, Some(150.0));
    // A zoom on one panel brings the other to the same stretch; outside
    // the dashboard each keeps its own.
    let _ = app.update(Message::BoardGraph(
        id.clone(),
        Interaction::Zoom {
            at: 200.0,
            factor: 0.5,
        },
    ));
    let zoomed = app.coach().panels[&id].window;
    assert_eq!(zoomed, (150.0, 250.0));
    assert_eq!(app.coach().panels[&other].window, zoomed);
    let _ = app.update(Message::BoardGraph(other.clone(), Interaction::Pan(10.0)));
    assert_eq!(app.coach().panels[&id].window, (160.0, 260.0));
    let _ = app.update(Message::BoardGraph(
        other.clone(),
        Interaction::Hover(Some(170.0)),
    ));
    assert_eq!(
        app.coach().panels[&id].window,
        (160.0, 260.0),
        "a hover moves no window"
    );
    // But points the other panel at the same place, inside its window:
    // its ends count, past them it stays.
    let hover = |app: &mut App, m: f64| {
        let _ = app.update(Message::BoardGraph(
            other.clone(),
            Interaction::Hover(Some(m)),
        ));
        app.coach().panels[&id].cursor
    };
    assert_eq!(hover(&mut app, 170.0), Some(170.0));
    assert_eq!(hover(&mut app, 260.0), Some(260.0));
    assert_eq!(hover(&mut app, 160.0), Some(160.0));
    assert_eq!(hover(&mut app, 261.0), Some(160.0), "past its end");
    assert_eq!(hover(&mut app, 159.0), Some(160.0), "before its start");
    let _ = app.update(Message::Mode(Mode::Graphs));
    let _ = app.update(Message::BoardGraph(
        id.clone(),
        Interaction::Hover(Some(150.0)),
    ));
    let _ = app.update(Message::BoardGraph(id.clone(), Interaction::Reset));
    assert_eq!(app.coach().panels[&other].window, (160.0, 260.0));
    // The lap compared has the tab's color on the board too; the
    // reference is white in both.
    let (v, p) = (app.view.as_ref().unwrap(), &app.coach().panels[&id]);
    assert_eq!((p.keys[1].lap, v.keys[1].lap), (3, 3));
    assert_eq!(p.colors, v.colors);
    assert_eq!(p.colors[0], crate::palette::LAPS[0]);
    assert_ne!(p.colors[1], crate::palette::LAPS[0]);
    // A lap only a panel shows takes a color of its own, not white.
    let free = app
        .laps
        .iter()
        .map(|l| l.lap)
        .find(|n| !app.picked.iter().any(|k| k.lap == *n))
        .unwrap();
    let _ = app.update(chunk(2, &format!("{{\"version\":\"1.0\",\"createSurface\":{{\"surfaceId\":\"t3\",\"catalogId\":\"vr:telemetry/1\"}}}}\n{{\"version\":\"1.0\",\"updateComponents\":{{\"surfaceId\":\"t3\",\"components\":[{{\"id\":\"k\",\"component\":\"LapGraph\",\"laps\":[\"L3\",\"L{free}\"],\"channels\":[\"speed_kmh\"]}}]}}}}\n")));
    let k = ("t3".to_string(), "k".to_string());
    assert_ne!(app.coach().panels[&k].colors[1], crate::palette::LAPS[0]);
    let _ = app.update(Message::ClosePanel("t3".into()));
    let _ = app.update(chunk(2, "{\"version\":\"1.0\",\"updateComponents\":{\"surfaceId\":\"t1\",\"components\":[{\"id\":\"g\",\"component\":\"LapGraph\",\"laps\":[\"L3\",\"best\"],\"channels\":[\"brake_pct\"],\"window\":[100.0,300.0]}]}}\n"));
    assert!(matches!(
        &app.coach().panels[&id].node,
        vr_lab::board::Node::LapGraph { channels, .. } if channels == &["brake_pct"]
    ));
    let _ = app.update(Message::ClosePanel("t2".into()));
    assert!(app.coach().panels.contains_key(&id));
    assert!(!app.coach().panels.contains_key(&other));
    // An earlier answer is opened and folded again.
    let _ = app.update(Message::Unfold("t1".into()));
    assert!(app.coach().unfolded.contains("t1"));
    let _ = app.update(Message::Unfold("t1".into()));
    assert!(app.coach().unfolded.is_empty());
    let _ = app.update(chunk(2, "{\"version\":\"1.0\",\"updateComponents\":{\"surfaceId\":\"t1\",\"components\":[{\"id\":\"g\",\"component\":\"LapGraph\",\"laps\":[\"x\"],\"channels\":[]}]}}\n"));
    assert!(app.coach().problems[&id].starts_with("x: not a lap"));
    // Taking a panel away takes its drawings too.
    let _ = app.update(Message::ClosePanel("t1".into()));
    assert!(app.coach().board.surfaces.is_empty());
    assert!(!kept.exists(), "an empty board is not kept");
    app.error = None;
    let _ = app.update(Message::ClosePanel("t1".into()));
    assert!(app.error.is_none());
    assert!(app.coach().trends.is_empty() && app.coach().problems.is_empty());
    assert!(app.coach().panels.is_empty());
    // Nothing kept is nothing to take away; what cannot be taken away
    // says so.
    app.keep_board();
    assert_eq!(app.error, None);
    std::fs::create_dir_all(&kept).unwrap();
    app.keep_board();
    assert!(
        app.error
            .take()
            .unwrap()
            .starts_with("ダッシュボードを保存できません")
    );
    std::fs::remove_dir(&kept).unwrap();
    // Undo waits for the answer, then puts the panel back, kept again.
    let _ = app.update(Message::UndoBoard);
    assert!(app.coach().board.surfaces.is_empty(), "not while answering");
    app.coach.busy = false;
    let _ = app.update(Message::UndoBoard);
    assert_eq!(app.coach().board.surfaces[0].id, "t1");
    assert!(kept.exists(), "kept again");
    // A panel dragged beside another and a border moved: the board
    // keeps where they sit, for the agent and the next start.
    app.coach
        .board
        .apply(
            serde_json::from_str(r#"{"version":"1.0","createSurface":{"surfaceId":"t2"}}"#)
                .unwrap(),
        )
        .unwrap();
    let _ = app.update(Message::Mode(Mode::Board));
    let described = |app: &App| app.coach().board.layout.as_ref().map(|l| l.describe());
    assert_eq!(described(&app).as_deref(), Some("[t1 |50% t2]"));
    let pane_of = |app: &App, id: &str| {
        let d = app.dash.as_ref().unwrap();
        *d.iter().find(|(_, s)| s.as_str() == id).unwrap().0
    };
    let depth = app.coach().before.len();
    let (t1, t2) = (pane_of(&app, "t1"), pane_of(&app, "t2"));
    let _ = app.update(Message::DashDrag(pane_grid::DragEvent::Dropped {
        pane: t2,
        target: pane_grid::Target::Pane(t1, pane_grid::Region::Edge(pane_grid::Edge::Top)),
    }));
    assert_eq!(described(&app).as_deref(), Some("[t2 /50% t1]"));
    assert_eq!(app.coach().before.len(), depth + 1);
    let split = *app.dash.as_ref().unwrap().layout().splits().next().unwrap();
    let _ = app.update(Message::DashResize(pane_grid::ResizeEvent {
        split,
        ratio: 0.3,
    }));
    assert_eq!(described(&app).as_deref(), Some("[t2 /30% t1]"));
    assert_eq!(
        app.coach().before.len(),
        depth + 1,
        "a border is no step back"
    );
    let kept_text = std::fs::read_to_string(&kept).unwrap();
    assert_eq!(
        vr_lab::board::Board::from_lines(&kept_text).layout,
        app.coach().board.layout
    );
    // Picked up and let go elsewhere: nothing moves.
    let _ = app.update(Message::DashDrag(pane_grid::DragEvent::Canceled {
        pane: t2,
    }));
    assert_eq!(app.coach().before.len(), depth + 1);
    let _ = app.update(Message::UndoBoard);
    assert_eq!(described(&app).as_deref(), Some("[t1 |50% t2]"));
    assert_eq!(
        app.dash.as_ref().map(|d| d.len()),
        Some(2),
        "the panes follow"
    );
    // A ready panel from the menu goes where there is room.
    let _ = app.update(Message::AddPanel(vr_lab::board::Ready::LapTimes));
    assert_eq!(
        described(&app).as_deref(),
        Some("[[t1 /50% times] |50% t2]")
    );
    assert_eq!(app.dash.as_ref().map(|d| d.len()), Some(3));
    let _ = app.update(Message::ClosePanel("times".into()));
    let ids = |app: &App| -> Vec<String> {
        app.coach()
            .board
            .surfaces
            .iter()
            .map(|s| s.id.clone())
            .collect()
    };
    assert_eq!(ids(&app), ["t1", "t2"]);
    // Undo reaches back only so far.
    for _ in 0..30 {
        app.remember();
    }
    assert_eq!(app.coach().before.len(), UNDO_DEPTH);
    app.coach.before.clear();
    let _ = app.update(Message::UndoBoard);
    assert_eq!(ids(&app), ["t1", "t2"], "nothing to go back to");
}

#[test]
fn the_coach_is_told_what_is_on_screen_and_answers_in_turn() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    // Nothing open: nothing to ask about.
    let _ = app.update(Message::Ask);
    assert!(app.coach().log.is_empty());
    keep(dir.path(), 4);
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(open_session(&app.store, ID)));
    settle(&mut app);
    let _ = app.update(Message::Sheet(ID.into(), load_sheet(&app.store, ID)));

    // The race lap by lap, and the setup against the last run.
    app.record.as_mut().unwrap().setup = Some(vr_core::Setup {
        name: None,
        modified: None,
        passed_tech: None,
        items: vec![
            vr_core::SetupItem {
                path: "Chassis/Front/ArbBlades".into(),
                value: "3".into(),
            },
            vr_core::SetupItem {
                path: "Chassis/Rear/WingAngle".into(),
                value: "7 deg".into(),
            },
        ],
        unavailable: vec![],
    });
    let record = app.record.clone().unwrap();
    assert_eq!(app.race_log(), vr_lab::race::log(&record));
    assert!(app.race_log().len() >= record.laps.len());
    assert!(previous(&app.store, &record).is_none(), "the only run");
    let mut earlier = record.clone();
    earlier.id = "earlier".into();
    earlier.started_ms -= 1000;
    app.store.save(earlier).unwrap();
    assert_eq!(
        previous(&app.store, &record).map(|r| r.id),
        Some("earlier".to_string())
    );
    assert!(app.setup_rows().iter().all(|r| r.before.is_none()));
    assert_eq!(
        app.setup_rows().len(),
        record.setup.as_ref().unwrap().items.len()
    );
    let mut before = record.clone();
    before.setup.as_mut().unwrap().items[0].value = "old".into();
    let _ = app.update(Message::Previous(
        "other".into(),
        Some(Box::new(before.clone())),
    ));
    assert!(app.previous.is_none(), "for another session");
    // What the driver said in that run comes with it.
    let said = vr_lab::notes::Note {
        lap: 2,
        at_m: 300.0,
        tag: vr_lab::notes::Tag::Brake,
        text: "ロックしそう".into(),
    };
    vr_lab::notes::save(app.store.dir(), ID, std::slice::from_ref(&said)).unwrap();
    let _ = app.update(Message::Previous(ID.into(), Some(Box::new(before))));
    assert_eq!(app.setup_rows()[0].before.as_deref(), Some("old"));
    assert_eq!(app.previous_notes, [said]);
    let b = app.brief("x");
    assert!(
        b.contains(
            "前回のドライバーのコメント（今回も同じか照らす）:\n- L2 300 m ブレーキ ロックしそう\n"
        ),
        "{b}"
    );
    // The previous run's sheet is for this session only.
    let mut then = load_sheet(&app.store, ID).unwrap();
    then.corner_names = vec!["T1".into()];
    then.best_corners = vec![Some(1.0)];
    let _ = app.update(Message::PreviousSheet("other".into(), Some(then.clone())));
    assert!(app.previous_sheet.is_none(), "for another session");
    let _ = app.update(Message::PreviousSheet(ID.into(), Some(then)));
    assert_eq!(
        app.previous_sheet.as_ref().unwrap().best_corners,
        [Some(1.0)]
    );
    // The coach is told what changed in the garage.
    let b = app.brief("x");
    assert!(
        b.contains("セットアップ変更:\n- ArbBlades old → 3\n"),
        "{b}"
    );
    // ... and how each corner's best moved, for the sheet of this session.
    const CORNERS: &str = "コーナーごとの最速の差";
    assert!(!b.contains(CORNERS), "no corners in this sheet");
    let kept = app.sheet.clone();
    let mut now = load_sheet(&app.store, ID).unwrap();
    now.corner_names = vec!["T1".into()];
    now.best_corners = vec![Some(1.5)];
    app.sheet = Some(*now);
    assert!(app.brief("x").contains(CORNERS), "{}", app.brief("x"));
    app.sheet.as_mut().unwrap().session = "other".into();
    assert!(!app.brief("x").contains(CORNERS));
    app.sheet = kept;
    // The runs side by side, once both sheets are read: the same run
    // twice, the same figures.
    let lines = app.outing_lines();
    assert_eq!(lines[0].label, "有効周");
    assert!(lines.iter().all(|l| l.values[0] == l.values[1]));
    assert!(
        app.brief("x")
            .contains("走行の比較（前回 → 今回、有効周から）:\n- 有効周: "),
        "{}",
        app.brief("x")
    );
    // No change, nothing said about it.
    assert!(
        !app.brief("x").contains("ばらつきの範囲内）"),
        "{}",
        app.brief("x")
    );
    app.sheet.as_mut().unwrap().session = "other".into();
    assert!(app.outing_lines().is_empty(), "not this session's sheet");
    app.sheet = kept_sheet(&app);
    // The runs of the car on the track, for this session; another picked.
    assert_eq!(app.versus(), "前回");
    let like = vr_lab::race::runs_like(&app.store, &record);
    assert_eq!(like.len(), 1);
    let _ = app.update(Message::RunsLike("other".into(), like.clone()));
    assert!(app.runs_like.is_empty());
    let _ = app.update(Message::RunsLike(ID.into(), like));
    assert_eq!(app.runs_like.len(), 1);
    assert_eq!(app.update(Message::CompareWith("none".into())).units(), 0);
    assert_eq!(
        app.update(Message::CompareWith("earlier".into())).units(),
        1
    );
    assert_eq!(app.previous.as_ref().unwrap().id, "earlier");
    assert!(app.previous_sheet.is_none(), "read again");
    assert!(app.previous_notes.is_empty(), "that run's, none");
    assert!(app.outing_lines().is_empty());
    assert_eq!(
        app.versus(),
        short_time(app.previous.as_ref().unwrap().started_ms),
        "not the last before: when it began"
    );
    app.default_previous = Some("earlier".into());
    assert_eq!(app.versus(), "前回");

    // A lap of the log opens in the graphs against the reference.
    let reference = app.picked[0].clone();
    let _ = app.update(Message::Mode(Mode::Race));
    let lap = if reference.lap == 2 { 3 } else { 2 };
    let _ = app.update(Message::Inspect(lap));
    settle(&mut app);
    assert_eq!(app.mode, Mode::Graphs);
    assert_eq!(
        app.picked,
        [
            reference.clone(),
            Key {
                session: ID.into(),
                lap
            }
        ]
    );
    assert_eq!(app.view.as_ref().unwrap().names.len(), 2);
    // A change of brake bias on that lap, drawn where it was made.
    let end = record
        .laps
        .iter()
        .find(|l| l.lap == lap)
        .unwrap()
        .session_time_s;
    app.record.as_mut().unwrap().adjustments = vec![vr_engine::Adjustment {
        session_time_s: end - 0.001,
        lap: Some(lap),
        control: "BB".into(),
        from: 56.5,
        to: 56.0,
    }];
    app.rebuild();
    let marks = &app.view.as_ref().unwrap().adjustments;
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].1, format!("L{lap} BB 56.5 → 56.0"));
    assert!(marks[0].0 > app.length() - 50.0, "{marks:?}");
    let b = app.brief("x");
    let told = format!(
        "走行中の調整:\n- L{lap} {:.0} m BB 56.5 → 56.0\n",
        marks[0].0
    );
    assert!(b.contains(&told), "{b}");
    app.record.as_mut().unwrap().adjustments.clear();
    // The reference itself: only the reference.
    let _ = app.update(Message::Inspect(reference.lap));
    assert_eq!(app.picked, [reference]);
    assert_eq!(app.view.as_ref().unwrap().names.len(), 1);
    let _ = app.update(Message::Inspect(lap));
    settle(&mut app);
    assert!(Mode::Graphs.beside() && Mode::Scatter.beside());
    assert!(!Mode::Sheet.beside() && !Mode::Race.beside() && !Mode::Setup.beside());

    // The AI is told the laps and the stretch; asked about the
    // stretch, it opens beside the analysis.
    let names = app.view.as_ref().unwrap().names.join("・");
    assert_eq!(app.ai_context(), format!("グラフ · {names} · 1 周全体"));
    assert_eq!(app.selection_question(), None);
    let seg = app.view.as_ref().unwrap().rows[1].segment.clone();
    let _ = app.update(Message::Segment(1));
    let (a, b) = app.window;
    assert_eq!(
        app.ai_context(),
        format!("グラフ · {names} · {} {a:.0}〜{b:.0} m", seg.name)
    );
    let asked = about_window(Some(&seg.name), app.window);
    assert_eq!(app.selection_question(), Some(asked.clone()));
    assert_eq!(app.ai, Ai::Closed);
    let _ = app.update(Message::AskAbout(asked));
    assert_eq!(app.ai, Ai::Side);
    assert_eq!(
        app.coach().log.last().map(|(w, _)| *w),
        Some(Who::Note),
        "no agent here: said so where the question was asked"
    );
    let _ = app.update(Message::Mode(Mode::Board));
    let _ = app.update(Message::AskAbout("x".into()));
    assert_eq!(
        app.mode,
        Mode::Board,
        "a question keeps the dashboard where it is"
    );
    let _ = app.update(Message::Mode(Mode::Sheet));
    assert_eq!((app.mode, app.ai), (Mode::Sheet, Ai::Side));
    // A table holds every lap: zoomed or not, no stretch to ask about.
    assert!(app.zoomed());
    assert_eq!(app.ai_context(), format!("ランシート · {names}"));
    assert_eq!(app.selection_question(), None);
    assert!(!app.brief("x").contains(&format!("{a:.0}")));
    // Opening puts the cursor in the box to ask; closing does not.
    assert_eq!(app.update(Message::Ai(Ai::Closed)).units(), 0);
    assert_eq!(app.update(Message::Ai(Ai::Side)).units(), 1);
    let _ = app.update(Message::Ai(Ai::Closed));
    let _ = app.update(Message::Nav(Nav::Ai));
    assert_eq!(app.ai, Ai::Side);
    let _ = app.update(Message::Nav(Nav::Ai));
    assert_eq!(app.ai, Ai::Side, "/ opens, it does not close");
    let _ = app.update(Message::Ai(Ai::Closed));
    let _ = app.update(Message::Mode(Mode::Graphs));
    assert_eq!(app.ai, Ai::Closed, "a tab does not open the AI");
    // The questions to start from follow the tab, the stretch first.
    assert_eq!(app.suggestions()[0], app.selection_question().unwrap());
    assert_eq!(app.suggestions().len(), 3);
    assert_eq!(app.screen_name(), "グラフ");
    assert!(app.brief("x").contains("画面は「グラフ」を見ています。\n"));
    let _ = app.update(Message::Mode(Mode::Setup));
    assert_eq!(
        app.suggestions(),
        [
            "前回からのセットアップ変更は、タイムと挙動にどう効いた？",
            "次に試すセットアップ変更を、理由と一緒に 1 つ",
            "一番タイムを失っているコーナーを、ベストと比べて見せて",
        ]
    );
    let _ = app.update(Message::Mode(Mode::Board));
    assert_eq!(app.screen_name(), "ダッシュボード");
    let board = app.coach.board.clone();
    app.coach.board.add(vr_lab::board::Ready::LossMap);
    assert!(
        app.brief("x")
            .contains("\nダッシュボード: loss「どこで遅いか」 · 並び loss\n")
    );
    app.coach.board = board;
    let _ = app.update(Message::Mode(Mode::Graphs));
    let _ = app.update(Message::Nav(Nav::Reset));
    assert_eq!(
        app.suggestions(),
        [
            "一番タイムを失っているコーナーを、ベストと比べて見せて",
            "ブレーキングを最速の周と比べて、どこを直せばいい？",
        ],
        "the same question once"
    );
    let _ = app.update(Message::Mode(Mode::Race));
    assert_eq!(app.suggestions().len(), 3);
    assert_eq!(app.suggestions()[0], "順位や差が動いた周に、何があった？");
    let _ = app.update(Message::Mode(Mode::Sheet));
    assert_eq!(app.suggestions()[1], "タイヤ温度の推移と、前後のバランス");
    let _ = app.update(Message::Mode(Mode::Scatter));
    assert_eq!(
        app.suggestions()[1],
        "ブレーキングを最速の周と比べて、どこを直せばいい？"
    );
    let _ = app.update(Message::Mode(Mode::Graphs));
    let _ = app.update(Message::Segment(1));
    let _ = app.update(Message::Nav(Nav::Reset));
    let mut bare = App::new(app.store.clone());
    assert!(bare.race_log().is_empty() && bare.setup_rows().is_empty());
    let _ = bare.update(Message::Opened(Ok(Box::new(record))));
    assert!(bare.previous.is_none());

    // What is told can be looked at before asking.
    assert!(!app.coach().show_brief);
    let _ = app.update(Message::ShowBrief(true));
    assert!(app.coach().show_brief);
    let _ = app.update(Message::ShowBrief(false));
    assert!(!app.coach().show_brief);

    // The brief: the laps by their spec, the corners, the sheet.
    let v = app.view.clone().unwrap();
    let b = app.brief("T1 は？");
    let specs: Vec<String> = v.keys.iter().map(|k| format!("{ID}:{}", k.lap)).collect();
    assert!(
        b.contains(&format!("`vr lab compare {}`", specs.join(" "))),
        "{b}"
    );
    assert!(b.contains("Demo Raceway"), "{b}");
    assert!(b.contains("区間ごとの差"), "{b}");
    assert!(b.contains("ランシート"), "{b}");
    assert!(!b.contains("拡大"), "the whole lap: {b}");
    assert!(b.ends_with("質問: T1 は？\n"), "{b}");
    let _ = app.update(Message::Graph(Interaction::Zoom {
        at: 1000.0,
        factor: 0.25,
    }));
    assert!(app.brief("?").contains("を拡大して見ています"));

    // No agent set up: says so.
    let _ = app.update(Message::Ask);
    assert!(!app.coach().busy);
    assert_eq!(
        app.coach().log.last().unwrap(),
        &(
            Who::Note,
            "AI コーチのエージェントが設定されていません".to_string()
        )
    );

    // The first question starts the agent and waits for it.
    let mut app = app.with_coach(Arc::new(|| {
        vr_agent::agent::AgentLink::failed(String::new())
    }));
    app.coach.log.clear();
    let _ = app.update(Message::CoachInput("  ".into()));
    let _ = app.update(Message::Ask);
    assert!(app.coach().busy && app.coach.started);
    // Nothing typed, zoomed on a stretch: the stretch is asked about.
    assert_eq!(
        app.coach().log,
        [
            (Who::User, about_window(None, (750.0, 1900.0))),
            (Who::Coach, String::new())
        ]
    );
    assert_eq!(app.coach().input, "");
    // Asking again while it thinks does nothing.
    let _ = app.update(Message::Ask);
    assert_eq!(app.coach().log.len(), 2);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let _ = app.update(Message::Coach(coach::Event::Ready(tx)));
    let Ok(AgentCmd::Prompt {
        turn: 1,
        text,
        keep: true,
    }) = rx.try_recv()
    else {
        panic!("the waiting question goes out");
    };
    assert_eq!(text, app.brief(&about_window(None, (750.0, 1900.0))));
    let agent = |e| Message::Coach(coach::Event::Agent(e));
    let _ = app.update(agent(AgentEvent::Ready {
        name: "claude".into(),
    }));
    assert_eq!(app.coach().agent.as_deref(), Some("claude"));
    let tool = |state, title: Option<&str>| {
        agent(AgentEvent::Tool {
            turn: 1,
            id: "t".into(),
            title: title.map(str::to_string),
            state,
        })
    };
    let _ = app.update(tool(ToolState::Running, Some("vr lab compare")));
    let _ = app.update(tool(ToolState::Running, None));
    assert_eq!(app.coach().tool.as_deref(), Some("vr lab compare"));
    let _ = app.update(tool(ToolState::Done, None));
    assert_eq!(app.coach().tool, None);
    let _ = app.update(tool(ToolState::Running, Some("x")));
    let _ = app.update(tool(ToolState::Failed, None));
    assert_eq!(app.coach().tool, None);
    // A tool of an earlier turn is not this one's.
    let _ = app.update(agent(AgentEvent::Tool {
        turn: 0,
        id: "old".into(),
        title: Some("old".into()),
        state: ToolState::Running,
    }));
    assert_eq!(app.coach().tool, None);
    let chunk = |turn, text: &str| {
        agent(AgentEvent::Chunk {
            turn,
            text: text.into(),
        })
    };
    let _ = app.update(chunk(1, "T1 の"));
    let _ = app.update(chunk(0, "古い答え"));
    let _ = app.update(chunk(1, "ブレーキを 5 m 奥へ。"));
    let _ = app.update(agent(AgentEvent::Permission {
        turn: 1,
        title: "rm -rf".into(),
        allowed: false,
    }));
    let _ = app.update(agent(AgentEvent::Permission {
        turn: 1,
        title: "vr lab".into(),
        allowed: true,
    }));
    let _ = app.update(agent(AgentEvent::TurnEnd {
        turn: 0,
        stop: "end_turn".into(),
        usage: None,
    }));
    assert!(app.coach().busy, "an old turn does not end this one");
    let _ = app.update(agent(AgentEvent::TurnEnd {
        turn: 1,
        stop: "end_turn".into(),
        usage: None,
    }));
    assert!(!app.coach().busy);
    assert!(
        app.coach().before.is_empty(),
        "nothing built, nothing to undo"
    );
    assert_eq!(
        app.coach().log[1..],
        [
            (Who::Coach, "T1 のブレーキを 5 m 奥へ。".to_string()),
            (Who::Note, "許可しませんでした: rm -rf".to_string())
        ]
    );

    // The next question goes straight out; stopping cancels it.
    let _ = app.update(Message::CoachInput("T2 は？".into()));
    let _ = app.update(Message::Ask);
    let Ok(AgentCmd::Prompt { turn: 2, text, .. }) = rx.try_recv() else {
        panic!("asked at once");
    };
    assert!(text.ends_with("質問: T2 は？\n"));
    let _ = app.update(chunk(2, "T2"));
    // While it answers, what is typed waits in the box.
    let _ = app.update(Message::CoachInput("T3 は？".into()));
    let _ = app.update(Message::Ask);
    assert_eq!(app.coach().input, "T3 は？");
    let _ = app.update(Message::CoachInput(String::new()));
    let _ = app.update(Message::StopCoach);
    assert_eq!(rx.try_recv(), Ok(AgentCmd::Cancel));
    let _ = app.update(agent(AgentEvent::TurnFailed {
        turn: 1,
        error: "old".into(),
    }));
    assert!(app.coach().busy);
    let _ = app.update(agent(AgentEvent::TurnFailed {
        turn: 2,
        error: "cancelled".into(),
    }));
    assert!(!app.coach().busy);
    assert_eq!(
        app.coach().log.last().unwrap(),
        &(Who::Note, "cancelled".to_string())
    );
    // A turn cut off before a word leaves no empty answer.
    let _ = app.update(Message::Ask);
    let _ = app.update(agent(AgentEvent::TurnEnd {
        turn: 3,
        stop: "cancelled".into(),
        usage: None,
    }));
    assert_eq!(app.coach().log.last().unwrap().0, Who::User);

    // The agent goes away: the next question starts it again.
    let _ = app.update(Message::Ask);
    let _ = app.update(agent(AgentEvent::Closed {
        error: Some("exit 1".into()),
    }));
    assert!(!app.coach().busy && !app.coach.started && app.coach.tx.is_none());
    assert_eq!(
        app.coach().log.last().unwrap(),
        &(Who::Note, "エージェントが終了しました: exit 1".to_string())
    );
    let _ = app.update(agent(AgentEvent::Closed { error: None }));
    assert_eq!(
        app.coach().log.last().unwrap().1,
        "エージェントが終了しました"
    );
    let _ = app.update(Message::Ask);
    assert!(app.coach.started && app.coach.waiting.is_some());
    // A sender whose session is gone.
    drop(rx);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    drop(rx);
    let _ = app.update(Message::Coach(coach::Event::Ready(tx)));
    assert!(!app.coach().busy && app.coach.tx.is_none() && !app.coach.started);
    assert_eq!(
        app.coach().log.last().unwrap().1,
        "エージェントとの接続が切れました"
    );
    // The agent is started once, however often it is asked.
    assert_eq!(app.update(Message::Ask).units(), 1);
    app.coach.busy = false;
    assert_eq!(app.update(Message::Ask).units(), 0, "already starting");
}

#[test]
fn a_pinned_reference_stays_for_the_next_run_of_the_track() {
    const NEXT: &str = "20261211-090000-race-demo-raceway";
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 3);
    keep_as(dir.path(), NEXT, 3, 1_797_086_400_000);
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(open_session(&app.store, ID)));
    settle(&mut app);
    let reference = app.picked[0].clone();
    assert_eq!(app.pinned(), None);
    let _ = app.update(Message::Pin(true));
    assert_eq!(app.pinned(), Some(&reference));

    // The next run: its best against the pinned lap.
    let _ = app.update(Message::Opened(open_session(&app.store, NEXT)));
    assert_eq!(app.picked.len(), 2);
    assert_eq!(app.picked[0], reference);
    assert_eq!(app.picked[1].session, NEXT);
    settle(&mut app);
    let v = app.view.clone().unwrap();
    assert_eq!(v.names[0], format!("{} L{}", &ID[..8], reference.lap));
    assert!(app.brief("?").contains(&format!("{ID}:{}", reference.lap)));

    // Letting go drops it from this run's comparison.
    let _ = app.update(Message::Pin(false));
    assert_eq!(app.pinned(), None);
    assert_eq!(app.picked.len(), 1);
    assert_eq!(app.picked[0].session, NEXT);
    assert_eq!(app.view.as_ref().unwrap().keys, app.picked);
    // Within its own session a pin let go stays compared.
    let _ = app.update(Message::Pin(true));
    let _ = app.update(Message::Pin(false));
    assert_eq!(app.picked.len(), 1);

    // Another track: the pin is kept but not used.
    let _ = app.update(Message::Pin(true));
    assert_eq!(app.pinned().unwrap().session, NEXT);
    app.tracks.insert(NEXT.into(), Some("Elsewhere".into()));
    let _ = app.update(Message::Opened(open_session(&app.store, ID)));
    assert!(app.picked.iter().all(|k| k.session == ID));
    assert!(app.pinned().is_some());
    let _ = app.update(Message::Opened(open_session(&app.store, NEXT)));
    assert!(
        app.picked.iter().all(|k| k.session == NEXT),
        "its own session: {:?}",
        app.picked
    );
}

#[test]
fn keys_move_the_cursor_zoom_and_open_tabs() {
    use iced::keyboard::{Key as K, key::Named};
    let c = |s: &str| K::Character(s.into());
    assert_eq!(
        Nav::of(&K::Named(Named::ArrowLeft), false),
        Some(Nav::Step(-10.0))
    );
    assert_eq!(
        Nav::of(&K::Named(Named::ArrowRight), true),
        Some(Nav::Step(100.0))
    );
    assert_eq!(
        Nav::of(&K::Named(Named::ArrowRight), false),
        Some(Nav::Step(10.0))
    );
    assert_eq!(
        Nav::of(&K::Named(Named::ArrowUp), false),
        Some(Nav::Zoom(0.8))
    );
    assert_eq!(
        Nav::of(&K::Named(Named::ArrowDown), false),
        Some(Nav::Zoom(1.25))
    );
    assert_eq!(Nav::of(&K::Named(Named::Escape), false), Some(Nav::Reset));
    assert_eq!(Nav::of(&c("["), false), Some(Nav::Stretch(-1)));
    assert_eq!(Nav::of(&c("]"), false), Some(Nav::Stretch(1)));
    assert_eq!(Nav::of(&c("1"), false), Some(Nav::Mode(Mode::Board)));
    assert_eq!(Nav::of(&c("2"), false), Some(Nav::Mode(Mode::Graphs)));
    assert_eq!(Nav::of(&c("7"), false), Some(Nav::Mode(Mode::Setup)));
    assert_eq!(Nav::of(&c("/"), true), Some(Nav::Ai));
    assert_eq!(Nav::of(&c("0"), false), None);
    assert_eq!(Nav::of(&c("8"), false), None);
    assert_eq!(Nav::of(&c("a"), false), None);
    assert_eq!(Nav::of(&K::Named(Named::Enter), false), None);
    let pressed = |key| iced::keyboard::Event::KeyPressed {
        key,
        modified_key: c("x"),
        physical_key: iced::keyboard::key::Physical::Unidentified(
            iced::keyboard::key::NativeCode::Unidentified,
        ),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::SHIFT,
        text: None,
        repeat: false,
    };
    assert!(matches!(
        key_pressed(pressed(K::Named(Named::ArrowLeft))),
        Some(Message::Nav(Nav::Step(-100.0)))
    ));
    assert!(key_pressed(pressed(c("a"))).is_none());
    assert!(
        key_pressed(iced::keyboard::Event::ModifiersChanged(
            iced::keyboard::Modifiers::SHIFT
        ))
        .is_none()
    );

    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    // Nothing open: nothing moves.
    let _ = app.update(Message::Nav(Nav::Stretch(1)));
    assert_eq!(app.cursor, None);
    keep(dir.path(), 3);
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(open_session(&app.store, ID)));
    settle(&mut app);
    let len = app.length();
    let rows: Vec<(f64, f64)> = app
        .view
        .as_ref()
        .unwrap()
        .rows
        .iter()
        .map(|r| (r.segment.from_m, r.segment.to_m))
        .collect();

    // From the middle of the lap, then along it; never past the ends.
    let _ = app.update(Message::Nav(Nav::Step(10.0)));
    assert_eq!(app.cursor, Some(len / 2.0 + 10.0));
    let _ = app.update(Message::Nav(Nav::Step(-1e9)));
    assert_eq!(app.cursor, Some(0.0));
    let _ = app.update(Message::Nav(Nav::Step(1e9)));
    assert_eq!(app.cursor, Some(len));

    // Zoomed round the cursor; the window follows the cursor out.
    app.cursor = Some(1000.0);
    let _ = app.update(Message::Nav(Nav::Zoom(0.5)));
    assert_eq!(app.window, (500.0, 500.0 + len / 2.0));
    let _ = app.update(Message::Nav(Nav::Step(-600.0)));
    assert_eq!(
        (app.cursor, app.window),
        (Some(400.0), (400.0, 400.0 + len / 2.0))
    );
    let _ = app.update(Message::Nav(Nav::Step(len / 2.0 + 10.0)));
    assert_eq!(app.window, (410.0, 410.0 + len / 2.0));
    let _ = app.update(Message::Nav(Nav::Reset));
    assert_eq!(app.window, (0.0, len));

    // Stretch to stretch from the one at the cursor.
    app.cursor = Some(rows[1].0 + 1.0);
    let _ = app.update(Message::Nav(Nav::Stretch(1)));
    assert_eq!(app.cursor, Some((rows[2].0 + rows[2].1) / 2.0));
    let pad = ((rows[2].1 - rows[2].0) * 0.15).max(20.0);
    assert_eq!(app.window, (rows[2].0 - pad, rows[2].1 + pad));
    let _ = app.update(Message::Nav(Nav::Stretch(-1)));
    assert_eq!(app.cursor, Some((rows[1].0 + rows[1].1) / 2.0));
    // Exactly at a stretch's end is already the next one.
    app.cursor = Some(rows[1].1);
    let _ = app.update(Message::Nav(Nav::Stretch(1)));
    assert_eq!(app.cursor, Some((rows[3].0 + rows[3].1) / 2.0));
    // Before the first and after the last: nowhere to go.
    app.cursor = Some(1.0);
    let _ = app.update(Message::Nav(Nav::Stretch(-1)));
    assert_eq!(app.cursor, Some(1.0));
    app.cursor = Some(len);
    let _ = app.update(Message::Nav(Nav::Stretch(1)));
    assert_eq!(app.cursor, Some(len));
    let _ = app.update(Message::Nav(Nav::Stretch(-1)));
    let last = rows.len() - 2;
    assert_eq!(app.cursor, Some((rows[last].0 + rows[last].1) / 2.0));

    let _ = app.update(Message::Nav(Nav::Mode(Mode::Sheet)));
    assert_eq!(app.mode, Mode::Sheet);
}

#[test]
fn red_is_lost_and_green_gained_beyond_five_milliseconds() {
    let grey = palette::gain(0.0);
    assert_eq!(palette::gain(0.005), grey);
    assert_eq!(palette::gain(-0.005), grey);
    assert_eq!(palette::gain(0.006), Color::from_rgb8(0xf8, 0x71, 0x71));
    assert_eq!(palette::gain(-0.006), Color::from_rgb8(0x4a, 0xde, 0x80));
}

#[test]
fn the_four_wheels_share_a_scale() {
    assert_eq!(share("lf_temp_m_c"), Some("tyre_temp"));
    assert_eq!(share("rr_core_c"), Some("tyre_temp"));
    assert_eq!(share("rf_hot_kpa"), Some("pressure"));
    assert_eq!(share("lr_ride_mm"), Some("ride"));
    assert_eq!(share("lf_shock_mps"), Some("shock"));
    assert_eq!(share("lf_travel_mm"), Some("travel"));
    assert_eq!(share("lf_load_n"), Some("load"));
    assert_eq!(share("lf_brake_temp_c"), Some("brake_temp"));
    assert_eq!(share("lf_speed_kmh"), Some("wheel_speed"));
    assert_eq!(share("lf_camber_deg"), None);
    assert_eq!(share("speed_kmh"), None);
    assert_eq!(Preset::ALL.map(Preset::label)[1], "タイヤ");
}

#[test]
fn the_ai_is_told_the_laps_and_the_stretch_in_a_line() {
    let names = ["L3".to_string(), "L5".to_string()];
    assert_eq!(context_line(&names, None, None), "L3・L5 · 1 周全体");
    assert_eq!(
        context_line(&names[..1], Some((1200.4, 1799.6)), None),
        "L3 · 1200〜1800 m"
    );
    assert_eq!(
        context_line(&names[..1], Some((1200.0, 1800.0)), Some("T4")),
        "L3 · T4 1200〜1800 m"
    );
    assert_eq!(
        context_line(&[], None, None),
        "周を選んでいません · 1 周全体"
    );
    assert_eq!(
        about_window(Some("T1"), (100.0, 250.0)),
        "T1（100〜250 m）で、基準の周との差はどこから来ている？次の走行で試すことは？"
    );
    assert_eq!(
        about_window(None, (100.0, 250.0)),
        "100〜250 m の区間で、基準の周との差はどこから来ている？次の走行で試すことは？"
    );
    // 100 m picked shows 20 m either side: 140 m, one more for
    // rounding, is still the stretch; wider is the lap round it.
    let spans = [("T1", 0.0, 100.0), ("T2", 100.0, 300.0)];
    assert_eq!(stretch_named(spans, (-20.0, 120.0)), Some("T1"));
    assert_eq!(stretch_named(spans, (-20.5, 120.5)), Some("T1"));
    assert_eq!(stretch_named(spans, (-21.0, 120.1)), None);
    assert_eq!(stretch_named(spans, (90.0, 110.0)), Some("T2"));
    assert_eq!(stretch_named(spans, (300.0, 320.0)), None);
    // 200 m: 15 % is 30 m.
    assert_eq!(stretch_named(spans, (70.0, 330.0)), Some("T2"));
    assert_eq!(stretch_named(spans, (69.0, 331.0)), None);
}

fn sample_record() -> SessionRecord {
    let mut frame = synth_frames(SynthConfig::demo(), Some(0.0)).pop().unwrap();
    frame.session.time_s = 60.0;
    let mut state = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    state.ingest(frame);
    SessionRecord::of(&state).unwrap()
}

#[test]
fn session_labels_use_the_same_local_minute() {
    use chrono::TimeZone;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    let mut record = sample_record();
    record.started_ms = chrono::Local
        .with_ymd_and_hms(2026, 12, 11, 12, 40, 55)
        .unwrap()
        .timestamp_millis();
    assert_eq!(local_time(record.started_ms), "2026-12-11 12:40");
    app.default_previous = Some(record.id.clone());
    app.previous = Some(record.clone());
    assert_eq!(app.versus(), "前回");
    app.default_previous = Some("other".into());
    assert_eq!(app.versus(), "12/11 12:40");
    let lap = Key {
        session: record.id.clone(),
        lap: 4,
    };
    app.runs_like.push(record);
    assert_eq!(app.lap_label(&lap), "12/11 12:40 L4");
    assert_eq!(read_from("motec"), Some("MoTeC"));
    assert_eq!(read_from("demo"), None);
}

#[test]
fn search_takes_the_keyboard_at_minimum_window_size() {
    use iced::keyboard::key::Named;
    use iced_test::simulator::Simulator;
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    app.record = Some(sample_record());
    let _ = app.update(Message::Nav(Nav::Find));
    assert!(!app.find.open);
    let _ = app.update(Message::Screen(Screen::Analysis));
    let _ = app.update(Message::Nav(Nav::Find));
    assert!(app.find.open);
    let _ = app.update(Message::Nav(Nav::Mode(Mode::Race)));
    assert_eq!(app.mode, Mode::Board);
    app.window = (0.2, 0.5);
    let _ = app.update(Message::Nav(Nav::Reset));
    assert!(!app.find.open);
    assert_eq!(app.window, (0.2, 0.5));
    let _ = app.update(Message::Nav(Nav::Reset));
    assert_eq!(app.window, (0.0, 1.0));
    let _ = app.update(Message::Nav(Nav::Find));
    let mut ui = Simulator::with_size(
        iced::Settings::default(),
        iced::Size::new(1100., 640.),
        app.find_dialog(Space::new().into()),
    );
    let _ = ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
        iced::time::Instant::now(),
    ))]);
    ui.tap_key(Named::ArrowDown);
    ui.tap_key(Named::Enter);
    let selection = ui
        .into_messages()
        .find(|m| matches!(m, Message::FindGo(_)))
        .unwrap();
    assert!(matches!(selection, Message::FindGo(1)));
    let _ = app.update(selection);
    assert_eq!(app.mode, Mode::Graphs);
    assert!(!app.find.open);
    let _ = app.update(Message::FindGo(0));
    assert_eq!(app.mode, Mode::Graphs);
}

#[test]
fn anything_is_reached_by_name() {
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 5);
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(Ok(open_session(&app.store, ID).unwrap())));
    settle(&mut app);
    // Ctrl+K opens the box; Escape closes it before it resets the zoom.
    let ctrl_k = iced::keyboard::Event::KeyPressed {
        key: iced::keyboard::Key::Character("k".into()),
        modified_key: iced::keyboard::Key::Character("k".into()),
        physical_key: iced::keyboard::key::Physical::Unidentified(
            iced::keyboard::key::NativeCode::Unidentified,
        ),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::CTRL,
        text: None,
        repeat: false,
    };
    let m = key_pressed(ctrl_k).unwrap();
    let _ = app.update(m);
    assert!(app.find.open);
    assert_eq!(app.find.query, "");
    let _ = app.update(Message::Nav(Nav::Reset));
    assert!(!app.find.open);
    // Ctrl+S takes a picture of the window; once taken it is saved beside
    // the sessions, named by the session and the tab.
    let ctrl_s = iced::keyboard::Event::KeyPressed {
        key: iced::keyboard::Key::Character("s".into()),
        modified_key: iced::keyboard::Key::Character("s".into()),
        physical_key: iced::keyboard::key::Physical::Unidentified(
            iced::keyboard::key::NativeCode::Unidentified,
        ),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::CTRL,
        text: None,
        repeat: false,
    };
    assert!(matches!(key_pressed(ctrl_s), Some(Message::Snap)));
    // Ctrl with another key is neither the palette nor a picture.
    let ctrl_a = iced::keyboard::Event::KeyPressed {
        key: iced::keyboard::Key::Character("a".into()),
        modified_key: iced::keyboard::Key::Character("a".into()),
        physical_key: iced::keyboard::key::Physical::Unidentified(
            iced::keyboard::key::NativeCode::Unidentified,
        ),
        location: iced::keyboard::Location::Standard,
        modifiers: iced::keyboard::Modifiers::CTRL,
        text: None,
        repeat: false,
    };
    assert!(key_pressed(ctrl_a).is_none());
    assert_eq!(app.update(Message::Snap).units(), 1);
    let shot = iced::window::Screenshot::new(vec![0u8; 4], iced::Size::new(1, 1), 1.0);
    let _ = app.update(Message::Snapped(shot));
    let saved = app.saved.clone().unwrap();
    assert!(saved.exists());
    assert_eq!(saved.parent().unwrap(), dir.path().join(export::DIR));
    let file = saved.file_name().unwrap().to_string_lossy().to_string();
    assert!(file.starts_with(&format!("{ID}-{:?}-", app.mode)), "{file}");
    // The whole run for MoTeC i2, written off the screen's thread.
    assert_eq!(app.update(Message::ExportLd).units(), 1);
    let ld = dir.path().join("run.ld");
    let _ = app.update(Message::ExportedLd(Ok(ld.clone())));
    assert_eq!(app.saved.as_ref(), Some(&ld));
    let _ = app.update(Message::ExportedLd(Err("full".into())));
    assert_eq!(app.error.as_deref(), Some("full"));
    app.error = None;
    // The laps shown as CSV, a row a metre, named by their laps.
    let _ = app.update(Message::ExportCsv);
    let saved = app.saved.clone().unwrap();
    let file = saved.file_name().unwrap().to_string_lossy().to_string();
    let v = app.view.as_ref().unwrap();
    let laps: Vec<String> = v.keys.iter().map(|k| format!("L{}", k.lap)).collect();
    assert!(
        file.starts_with(&format!("{ID}-{}-", laps.join("-"))),
        "{file}"
    );
    assert!(file.ends_with(".csv"), "{file}");
    let csv = std::fs::read_to_string(&saved).unwrap();
    let head = csv.lines().next().unwrap();
    assert!(
        head.starts_with(&format!(
            "distance_m,{} time_s,{} delta_s,",
            v.names[0], v.names[0]
        )),
        "{head}"
    );
    assert!(
        head.contains(&format!("{} speed_kmh", v.names[0])),
        "{head}"
    );
    assert_eq!(csv.lines().count(), v.overlay.grid.len() + 1);
    // Nothing typed: the tabs first, no question.
    let all = app.hits("");
    assert_eq!(all.len(), find::SHOWN);
    assert_eq!(all[0].go, find::Go::Tab(Mode::Board));
    assert!(all.iter().all(|h| h.kind != "AI に聞く"));
    // A corner by its name opens in the graphs, zoomed on it.
    let _ = app.update(Message::Find(Some("t5".into())));
    let hits = app.hits("t5");
    assert_eq!(hits[0].label, "T5", "the whole name first");
    let at = 0;
    assert_eq!(hits[at].kind, "区間");
    assert_eq!(hits.last().unwrap().go, find::Go::Ask("t5".into()));
    let _ = app.update(Message::FindGo(at));
    assert_eq!(app.mode, Mode::Graphs);
    assert!(!app.find.open);
    assert!(app.zoomed());
    // A channel by its key or its words goes on the graphs.
    let _ = app.update(Message::Find(Some("ステア".into())));
    assert!(app.hits("throttle").iter().any(|h| h.kind == "チャンネル"));
    let gear = app.hits("gear");
    let g = gear
        .iter()
        .position(|h| h.go == find::Go::Channel("gear".into()))
        .unwrap();
    let _ = app.update(Message::Find(Some("gear".into())));
    let _ = app.update(Message::FindGo(g));
    assert!(app.channels.contains(&"gear".to_string()));
    // A lap goes in the comparison; a panel on the dashboard.
    let _ = app.update(Message::Mode(Mode::Race));
    let _ = app.update(Message::Find(Some("L2 ".into())));
    let l2 = app.hits("L2 ");
    assert_eq!(l2[0].go, find::Go::Lap(2));
    let _ = app.update(Message::FindGo(0));
    assert!(app.picked.iter().any(|k| k.lap == 2));
    assert_eq!(app.mode, Mode::Graphs);
    // A lap shown offers to come out; one not shown, to go in.
    assert_eq!(app.hits("L2 ")[0].kind, "比較から外す");
    let other = app
        .laps
        .iter()
        .find(|l| !app.picked.iter().any(|k| k.lap == l.lap))
        .unwrap()
        .lap;
    assert_eq!(app.hits(&format!("L{other} "))[0].kind, "比較に追加");
    // Many found: the list keeps to its length, the question included.
    let many = app.hits("t");
    assert_eq!(many.len(), find::SHOWN);
    assert_eq!(many.last().unwrap().go, find::Go::Ask("t".into()));
    let _ = app.update(Message::Find(Some("タイヤ".into())));
    let t = app
        .hits("タイヤ")
        .iter()
        .position(|h| h.go == find::Go::Panel(vr_lab::board::Ready::TyreWindow))
        .unwrap();
    let _ = app.update(Message::FindGo(t));
    assert_eq!(app.mode, Mode::Board);
    assert!(app.coach().board.surface("tyres").is_some());
    // Keep the closing dialog stable, but ignore late selections.
    let _ = app.update(Message::Find(Some("グラフ".into())));
    let _ = app.update(Message::Find(None));
    assert!(!app.find.open);
    assert_eq!(app.find.query, "グラフ");
    assert_eq!(app.find.hits[0].go, find::Go::Tab(Mode::Graphs));
    let _ = app.update(Message::FindGo(0));
    assert_eq!(app.mode, Mode::Board);
    let mode = app.mode;
    // A click outside the list goes nowhere.
    let _ = app.update(Message::Find(Some("x".into())));
    let _ = app.update(Message::FindGo(usize::MAX));
    let _ = app.update(Message::Nav(Nav::Mode(Mode::Race)));
    assert_eq!(app.mode, mode);
    assert!(app.find.open);
    assert_eq!(app.find.query, "x");
    let _ = app.update(Message::Screen(Screen::Library));
    let _ = app.update(Message::Nav(Nav::Find));
    assert!(!app.find.open);
    let _ = app.update(Message::Screen(Screen::Analysis));
    // The debrief as one PDF: each tab shown in turn, its picture a page,
    // then back where it began.
    let _ = app.update(Message::Find(None));
    let _ = app.update(Message::Mode(Mode::Graphs));
    assert!(app.view.is_some());
    assert!(app.update(Message::Report).units() > 0);
    let mut seen = vec![app.mode];
    let page = |n: u8| iced::window::Screenshot::new(vec![n; 8], iced::Size::new(2, 1), 1.0);
    // Asked again while taken: nothing more.
    assert_eq!(app.update(Message::Report).units(), 0);
    for n in 0..4 {
        assert!(app.update(Message::ReportPage(page(n))).units() > 0);
        seen.push(app.mode);
    }
    assert_eq!(seen, REPORT_TABS);
    let _ = app.update(Message::ReportPage(page(4)));
    assert!(app.report.is_none());
    assert_eq!(app.mode, Mode::Graphs);
    let saved = app.saved.clone().unwrap();
    let file = saved.file_name().unwrap().to_string_lossy().to_string();
    assert!(
        file.starts_with(&format!("{ID}-report-")) && file.ends_with(".pdf"),
        "{file}"
    );
    let pdf = std::fs::read(&saved).unwrap();
    let count = "/Type /Page /Parent";
    assert_eq!(
        pdf.windows(count.len())
            .filter(|w| *w == count.as_bytes())
            .count(),
        5
    );
    // Without laps shown, no corner tab; a page lost, the rest kept.
    app.view = None;
    let _ = app.update(Message::Report);
    let mut seen = vec![app.mode];
    for _ in 0..3 {
        let _ = app.update(Message::ReportPage(page(0)));
        seen.push(app.mode);
    }
    assert_eq!(seen, [Mode::Board, Mode::Sheet, Mode::Race, Mode::Setup]);
    // A report that took nothing writes nothing.
    app.report = Some(Report {
        back: Mode::Sheet,
        left: Vec::new(),
        pages: Vec::new(),
    });
    app.saved = None;
    let _ = app.update(Message::ReportPage(page(0)));
    assert!(app.saved.is_some(), "the page that came");
    app.report = Some(Report {
        back: Mode::Sheet,
        left: Vec::new(),
        pages: Vec::new(),
    });
    app.saved = None;
    assert_eq!(app.report_next().units(), 0);
    assert_eq!((app.saved.clone(), app.mode), (None, Mode::Sheet));
    // A page with no report under way: nothing.
    assert_eq!(app.update(Message::ReportPage(page(0))).units(), 0);
    // No session open: no report.
    app.record = None;
    assert_eq!(app.update(Message::Report).units(), 0);
    assert!(app.report.is_none());
}

#[test]
fn the_map_is_colored_by_loss_or_a_channel() {
    assert_eq!(Paint::default(), Paint::Loss);
    assert_eq!(
        Paint::ALL.map(Paint::label),
        ["ロス", "速度", "アクセル", "ブレーキ", "ギア", "滑り"]
    );
    assert_eq!(
        Paint::ALL.map(Paint::channel),
        [
            None,
            Some(("speed_kmh", None)),
            Some(("throttle_pct", Some((0.0, 100.0)))),
            Some(("brake_pct", Some((0.0, 100.0)))),
            Some(("gear", None)),
            None,
        ]
    );
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Paint(Paint::Gear));
    assert_eq!(app.paint, Paint::Gear);
    assert_eq!(
        Paint::ALL.map(|p| p.needs().len()),
        [0, 0, 0, 0, 1, 5],
        "gear, or the four wheels and the yaw"
    );
    assert_eq!(Paint::Gear.needs(), ["gear"]);
}

#[test]
fn painting_the_slides_loads_the_wheel_speeds() {
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 3);
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(Ok(open_session(&app.store, ID).unwrap())));
    settle(&mut app);
    let _ = app.update(Message::ShowStop(vec![key(3), key(2)], None));
    settle(&mut app);
    let wheels = |app: &App| {
        app.view.as_ref().unwrap().overlay.laps[0]
            .channels
            .contains_key("lr_speed_kmh")
    };
    assert!(!wheels(&app), "not shown: not loaded");
    let _ = app.update(Message::Paint(Paint::Slip));
    assert!(wheels(&app));
    assert!(
        app.view.as_ref().unwrap().overlay.laps[0]
            .channels
            .contains_key("yaw_dps")
    );
    // A kind pressed: the window on the reference's first slide of it,
    // then its next, then round to the first again.
    let v = app.view.as_ref().unwrap();
    let kinds = crate::map::slides(&v.overlay.laps[0], &v.overlay.grid);
    let (k, runs) = kinds
        .iter()
        .enumerate()
        .find_map(|(k, (_, r))| Some((k, r.clone().filter(|r| r.len() >= 2)?)))
        .expect("the demo laps slide more than once");
    let shown = around;
    // A long stretch a share of its length either side, a short one 20 m.
    assert_eq!(around((100.0, 400.0)), (55.0, 445.0));
    assert_eq!(around((100.0, 110.0)), (80.0, 130.0));
    let _ = app.update(Message::NextSlide(k));
    assert_eq!(app.window, shown(runs[0]));
    let _ = app.update(Message::NextSlide(k));
    assert_eq!(app.window, shown(runs[1]));
    // The slide shaded on the graphs, with where it stands.
    let label = crate::map::step_label(crate::map::SLIDES[k], &runs, runs[1]);
    assert!(label.contains(&format!(" {} 回中 2 回目・", runs.len())));
    assert_eq!(
        app.focus_shown(),
        Some((runs[1].0, runs[1].1, label.as_str()))
    );
    for _ in 2..runs.len() {
        let _ = app.update(Message::NextSlide(k));
    }
    let _ = app.update(Message::NextSlide(k));
    assert_eq!(app.window, shown(runs[0]), "round to the first");
    // A kind not recorded, or not one: the window stays.
    let _ = app.update(Message::NextSlide(9));
    assert_eq!(app.window, shown(runs[0]));
    // From the run sheet: a lap alone, its slides painted, the window on
    // the stretch with its margins.
    app.paint = Paint::Loss;
    let _ = app.update(Message::Mode(Mode::Sheet));
    let _ = app.update(Message::ShowSlides(vec![key(3)], (100.0, 400.0)));
    assert_eq!(app.paint, Paint::Slip);
    assert_eq!(app.mode, Mode::Graphs);
    assert_eq!(app.picked, vec![key(3)]);
    assert_eq!(app.window, around((100.0, 400.0)));
}

#[test]
fn the_run_sheet_plots_any_figure_over_the_laps() {
    assert_eq!(Plot::default(), Plot::Time);
    assert_eq!(
        Plot::ALL.map(Plot::label),
        [
            "タイム",
            "最低速度",
            "最高速度",
            "消費",
            "全開",
            "タイヤ温度",
            "空気圧",
            "滑り"
        ]
    );
    assert_eq!(
        Plot::ALL.map(Plot::unit),
        ["", "km/h", "km/h", "L", "%", "°C", "kPa", "m"]
    );
    let row = vr_lab::sheet::SheetRow {
        lap: 2,
        time_s: Some(90.5),
        gap_s: None,
        sectors: Vec::new(),
        corners: Vec::new(),
        bends: Vec::new(),
        top_kmh: Some(280.0),
        min_kmh: Some(72.0),
        full_throttle: Some(0.625),
        braking: None,
        coasting: None,
        fuel_l: Some(2.25),
        tyres_c: Some([81.0, 83.0, 85.0, 87.0]),
        pressures_kpa: Some([180.0, 181.0, 182.0, 183.0]),
        slides_m: Some([1.0, 2.0, 4.5]),
        slid_most: None,
        pit: false,
        invalid: false,
        caution: false,
        incident: false,
        first: false,
        clean: true,
    };
    assert_eq!(
        Plot::ALL.map(|p| p.of(&row, 2)),
        [
            Some(90.5),
            Some(72.0),
            Some(280.0),
            Some(2.25),
            Some(62.5),
            Some(85.0),
            Some(182.0),
            // Every kind together.
            Some(7.5)
        ]
    );
    assert_eq!(
        Plot::ALL.map(Plot::by_wheel),
        [false, false, false, false, false, true, true, false]
    );
    assert_eq!(
        Plot::ALL.map(Plot::window),
        [
            None,
            None,
            None,
            None,
            None,
            None,
            Some((180.0, 190.0)),
            None
        ]
    );
    assert_eq!(Plot::Pressures.of(&row, 7), Some(183.0));
    let c = Plot::Column(0);
    assert_eq!(
        (c.label(), c.unit(), c.of(&row, 0), c.by_wheel(), c.window()),
        ("列", "", None, false, None)
    );
    // Past the last wheel stays on the last.
    assert_eq!(Plot::Tyres.of(&row, 9), Some(87.0));
    assert_eq!(Plot::Tyres.of(&row, 0), Some(81.0));
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Plot(Plot::Tyres));
    assert_eq!(app.plot, Plot::Tyres);
    assert!(!app.corner_columns);
    let _ = app.update(Message::CornerColumns(true));
    assert!(app.corner_columns);
    assert!(!app.corner_gaps);
    let _ = app.update(Message::CornerGaps(true));
    assert!(app.corner_gaps);
    assert!(!app.corner_alone);
    let _ = app.update(Message::CornerAlone(true));
    assert!(app.corner_alone);
}

#[test]
fn a_bad_columns_file_is_told_and_nothing_added() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(vr_lab::report::FILE), "bad\n").unwrap();
    let app = App::new(SessionStore::new(dir.path()));
    assert!(app.columns.is_empty());
    assert!(
        app.error
            .as_deref()
            .is_some_and(|e| e.starts_with("ランシートの列: columns.txt:1: ")),
        "{:?}",
        app.error
    );
    // A bad expression is told first.
    std::fs::write(dir.path().join(vr_lab::math::FILE), "bad\n").unwrap();
    let app = App::new(SessionStore::new(dir.path()));
    assert!(
        app.error
            .as_deref()
            .is_some_and(|e| e.starts_with("数式: ")),
        "{:?}",
        app.error
    );
    // Saving where no file can be: told.
    let mut app = App::new(SessionStore::new(dir.path().join(vr_lab::math::FILE)));
    app.columns
        .push(vr_lab::report::Column::parse("speed_kmh:max").unwrap());
    app.keep_columns();
    assert!(
        app.error
            .as_deref()
            .is_some_and(|e| e.starts_with("ランシートの列を保存できません")),
        "{:?}",
        app.error
    );
}

#[test]
fn the_setup_tab_reads_the_changes_up_of_the_laps_shown() {
    use vr_engine::LapTrace;
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 3);
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(Ok(open_session(&app.store, ID).unwrap())));
    settle(&mut app);
    let _ = app.update(Message::ShowStop(vec![key(3), key(2)], None));
    settle(&mut app);
    let g = |app: &App| app.view.as_ref().unwrap().gearing.clone().unwrap();
    assert_eq!(g(&app).laps, 2);
    let shown = g(&app).gearing;
    // A panel of the same two laps reads the same lap against the same.
    let node = vr_lab::board::Node::Shifts {
        laps: vec!["L3".into(), "L2".into()],
    };
    let p = board::panel(&node, vec![key(3), key(2)], &app.data, &[], ID, None, None).unwrap();
    assert_eq!(p.gearing.unwrap().gearing.shifts, shown.shifts);
    // A gear pressed: the graphs on the first change up from it of the
    // lap read, the run up to it before; pressed again, the next.
    let v = app.view.as_ref().unwrap();
    let ups = crate::map::changes_up(&v.overlay.grid, &v.overlay.laps[1].channels["gear"], 2);
    assert!(
        ups.len() >= 2,
        "the demo lap changes up from 2nd more than once"
    );
    // The reference's own changes are not the ones stepped through.
    app.view.as_mut().unwrap().overlay.laps[0]
        .channels
        .insert("gear".into(), Vec::new());
    app.channels.retain(|c| c != "rpm");
    let _ = app.update(Message::NextChange(2));
    assert_eq!(app.mode, Mode::Graphs);
    // The revs shown, once.
    assert_eq!(app.channels.iter().filter(|c| *c == "rpm").count(), 1);
    assert_eq!(app.window, (ups[0].0 - 80.0, ups[0].0 + 40.0));
    // The change marked, with the revs the lap read went through.
    let v = app.view.as_ref().unwrap();
    let revs = crate::map::change_revs(
        &v.overlay.grid,
        &v.overlay.laps[1].channels["rpm"],
        ups[0].0,
    );
    assert!(revs.is_some());
    let label = crate::map::change_label(2, &ups, ups[0], revs);
    assert!(label.ends_with(" rpm"));
    assert_eq!(
        app.focus_shown(),
        Some((ups[0].0, ups[0].0, label.as_str()))
    );
    // Other laps shown: not theirs.
    app.view.as_mut().unwrap().keys.pop();
    assert_eq!(app.focus_shown(), None);
    app.view.as_mut().unwrap().keys.push(key(2));
    // From the setup tab again: the first once more, wherever the graphs
    // were left.
    let _ = app.update(Message::Mode(Mode::Setup));
    let _ = app.update(Message::NextChange(2));
    assert_eq!(app.window, (ups[0].0 - 80.0, ups[0].0 + 40.0));
    let _ = app.update(Message::NextChange(2));
    assert_eq!(app.window, (ups[1].0 - 80.0, ups[1].0 + 40.0));
    // No change up from 9th: the window stays.
    let _ = app.update(Message::NextChange(9));
    assert_eq!(app.window, (ups[1].0 - 80.0, ups[1].0 + 40.0));
    // The second lap shown is the one read, against the first.
    let read = vr_lab::shift::gearing(&[&app.data[&key(3)], &app.data[&key(2)]], 1, None);
    assert_eq!(read.unwrap().gearing.shifts, shown.shifts);
    assert_eq!(shown.shifts[0].gear, 2);
    assert_ne!(shown.shifts[0].rpm, 0.0);
    assert!(shown.shifts.iter().all(|s| s.reference_rpm.is_some()));
    // The session's traces, of this session only, count where it pulls.
    let traces = |app: &App| app.traces.as_ref().map(|(id, t)| (id.clone(), t.len()));
    let t = vr_lab::shift::trace(&app.data[&key(1)]).unwrap();
    let _ = app.update(Message::Traces("other".into(), Arc::new(vec![t.clone()])));
    assert_eq!(traces(&app), None);
    let _ = app.update(Message::Traces(ID.into(), Arc::new(vec![t])));
    assert_eq!(traces(&app), Some((ID.to_string(), 1)));
    assert_eq!(g(&app).laps, 3, "the two shown and the one kept");
    assert_eq!(
        g(&app).gearing.shifts,
        shown.shifts,
        "the lap read is still the shown one"
    );
    // On the dashboard too, and read again when the traces come.
    let _ = app.add_panel(vr_lab::board::Ready::Shifts);
    settle(&mut app);
    let _ = app.refresh_panels();
    let shifts = |app: &App| {
        app.coach
            .panels
            .values()
            .find(|p| matches!(p.node, vr_lab::board::Node::Shifts { .. }))
            .and_then(|p| Some(p.gearing.as_ref()?.laps))
    };
    assert_eq!(shifts(&app), Some(2), "the best lap and the one kept");
    let mut more = vr_lab::shift::trace(&app.data[&key(1)]).unwrap();
    more.lap = 9;
    let two = vec![more.clone(), LapTrace { lap: 10, ..more }];
    let _ = app.update(Message::Traces(ID.into(), Arc::new(two)));
    assert_eq!(shifts(&app), Some(3), "drawn again at once");
    // Another session opened: its own traces, read again.
    let _ = app.update(Message::Opened(Ok(open_session(&app.store, ID).unwrap())));
    assert_eq!(traces(&app), None);
    // One lap alone: read against itself.
    settle(&mut app);
    let _ = app.update(Message::ShowStop(vec![key(3)], None));
    settle(&mut app);
    let alone = g(&app).gearing;
    assert!(alone.shifts.iter().all(|s| s.reference_rpm == Some(s.rpm)));
    // Its own changes up stepped through.
    let v = app.view.as_ref().unwrap();
    let ups = crate::map::changes_up(&v.overlay.grid, &v.overlay.laps[0].channels["gear"], 2);
    let _ = app.update(Message::NextChange(2));
    assert_eq!(app.window, (ups[0].0 - 80.0, ups[0].0 + 40.0));
    // A press steps on from the middle of a window, even one from the
    // start of the lap; from the whole lap, from before it.
    app.window = (0.0, 200.0);
    assert_eq!(app.step_from(), 100.0);
    app.window = (0.0, app.length());
    assert_eq!(app.step_from(), f64::NEG_INFINITY);
}

#[test]
fn revs_against_speed_are_a_series_a_gear() {
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 3);
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(Ok(open_session(&app.store, ID).unwrap())));
    settle(&mut app);
    // The gear left out of the traces: the pair reads it all the same.
    app.channels.retain(|c| c != "gear");
    let _ = app.update(Message::ShowStop(vec![key(3), key(2)], None));
    settle(&mut app);
    assert!(
        app.gear_points(0).is_empty(),
        "the gear is read only for the pair"
    );
    let _ = app.update(Message::Pair(Pair::Gearing));
    assert_eq!(Pair::Gearing.keys(), ("speed_kmh", "rpm"));
    assert_eq!(Pair::ALL.map(Pair::label)[3], "速度と回転数");
    let all = app.gear_points(0);
    let gears: Vec<i8> = all.iter().map(|(g, _)| *g).collect();
    assert_eq!(gears, vec![1, 2, 3, 4, 5, 6]);
    // Every row of both laps with a gear in, the whole lap shown.
    let v = app.view.as_ref().unwrap();
    let rows: usize = v
        .overlay
        .laps
        .iter()
        .map(|l| l.channels["gear"].iter().filter(|g| **g >= 1.0).count())
        .sum();
    let total: usize = all.iter().map(|(_, p)| p.len()).sum();
    assert_eq!(total, rows);
    // Thinned, each gear alike: its share of the points kept, one at least.
    let thin = app.gear_points(100);
    for ((g, a), (h, b)) in all.iter().zip(&thin) {
        assert_eq!(g, h);
        // Unthinned, the whole gear: it runs from one speed to another.
        assert_ne!(a.first(), a.last());
        assert_eq!(b.len(), (a.len() * 100 / total).max(1));
        assert_eq!(b[0], a[0]);
        // Spread over the gear, the last kept as far on as the first.
        let k = b.len() - 1;
        assert_eq!(b[k], a[k * a.len() / b.len()]);
    }
    assert_eq!(
        app.gear_points(total)
            .iter()
            .map(|(_, p)| p.len())
            .sum::<usize>(),
        total
    );
    // Neutral, and a row without the speed or the revs, are left out.
    let lap = &mut app.view.as_mut().unwrap().overlay.laps[0];
    let geared: Vec<usize> = (0..lap.channels["gear"].len())
        .filter(|&i| lap.channels["gear"][i] >= 1.0)
        .take(3)
        .collect();
    lap.channels.get_mut("gear").unwrap()[geared[0]] = 0.0;
    lap.channels.get_mut("speed_kmh").unwrap()[geared[1]] = f64::NAN;
    lap.channels.get_mut("rpm").unwrap()[geared[2]] = f64::NAN;
    let left = app.gear_points(0);
    assert_eq!(left[0].0, 1);
    assert_eq!(left.iter().map(|(_, p)| p.len()).sum::<usize>(), total - 3);
}

#[test]
fn the_driver_says_what_the_car_did_where() {
    use vr_lab::notes::{Note, Tag};
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 3);
    // A note kept before, read when the session opens.
    vr_lab::notes::save(
        dir.path(),
        ID,
        &[Note {
            lap: 2,
            at_m: 300.0,
            tag: Tag::Brake,
            text: "ロックしそう".into(),
        }],
    )
    .unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(Ok(open_session(&app.store, ID).unwrap())));
    settle(&mut app);
    assert_eq!(app.notes.len(), 1);
    let _ = app.update(Message::ShowStop(vec![key(3), key(2)], None));
    settle(&mut app);
    let _ = app.update(Message::Mode(Mode::Graphs));
    // Nothing written: nothing kept.
    let _ = app.update(Message::NoteAdd);
    assert_eq!(app.notes.len(), 1);
    // Written at the cursor, on the first lap shown.
    let _ = app.update(Message::NoteOpen(true));
    assert_eq!(app.note_draft.as_ref().map(|d| d.tag), Some(Tag::Under));
    let _ = app.update(Message::NoteTag(Tag::Over));
    let _ = app.update(Message::NoteText("  出口でリアが出る ".into()));
    app.cursor = Some(812.6);
    let _ = app.update(Message::NoteAdd);
    assert_eq!(app.note_draft, None);
    let want = Note {
        lap: 3,
        at_m: 813.0,
        tag: Tag::Over,
        text: "出口でリアが出る".into(),
    };
    assert_eq!(app.notes[1], want);
    assert_eq!(
        vr_lab::notes::load(dir.path(), ID).unwrap()[1],
        want,
        "kept"
    );
    // No cursor: the middle of the window. In lap order.
    app.cursor = None;
    app.window = (100.0, 300.0);
    let _ = app.update(Message::NoteOpen(true));
    let _ = app.update(Message::NoteAdd);
    let laps: Vec<(i32, f64)> = app.notes.iter().map(|n| (n.lap, n.at_m)).collect();
    assert_eq!(laps, [(2, 300.0), (3, 200.0), (3, 813.0)]);
    assert_eq!(app.notes[1].tag, Tag::Under);
    // Marked on the graphs: the laps shown only.
    let marks = app.note_marks();
    assert_eq!(marks.len(), 3);
    assert_eq!(
        marks[2],
        (813.0, "L3 オーバー 出口でリアが出る".to_string())
    );
    assert_eq!(marks[1], (200.0, "L3 アンダー".to_string()));
    // In the brief, with the stretch said in.
    let brief = app.brief("どう？");
    let v = app.view.as_ref().unwrap();
    let _ = v;
    let at = match app.place_of(813.0) {
        Some(c) => format!("813 m（{c}）"),
        None => "813 m ".into(),
    };
    assert!(
        brief.contains(&format!("- L3 {at}オーバー 出口でリアが出る\n")),
        "{brief}"
    );
    // Said in a stretch of the graphs: named.
    app.view.as_mut().unwrap().marks = vec![("T4".into(), 700.0)];
    let brief = app.brief("どう？");
    let place = app.place_of(813.0).unwrap();
    assert!(place.starts_with("T4 "), "{place}");
    // The part of the corner against the reference lap's lowest speed in
    // it, up to the next stretch.
    app.view.as_mut().unwrap().marks = vec![("T4".into(), 700.0), ("T5".into(), 1150.0)];
    let lap = &app.data[&app.view.as_ref().unwrap().keys[0]];
    let len = lap.length_m;
    let apex = vr_lab::report::figure(
        lap,
        "speed_kmh",
        vr_lab::report::Stat::MinAt,
        (700.0 / len, 1150.0 / len),
    )
    .unwrap();
    let on = vr_lab::report::figure(
        lap,
        "throttle_pct",
        vr_lab::report::Stat::OnAt,
        (apex / len, 1150.0 / len),
    );
    // The demo car keeps a little throttle through the apex: the way out
    // then starts the apex's 25 m past it.
    assert_eq!(on, Some(apex), "on at the apex");
    assert_eq!(vr_lab::notes::phase(1149.0, apex, on), "立ち上がり");
    let out = apex + vr_lab::notes::APEX_M;
    assert_eq!(app.place_of(out).as_deref(), Some("T4 旋回中"));
    assert_eq!(app.place_of(out + 1.0).as_deref(), Some("T4 立ち上がり"));
    for at in [701.0, 813.0, 999.0, 1149.0] {
        assert_eq!(
            app.place_of(at),
            Some(format!("T4 {}", vr_lab::notes::phase(at, apex, on)))
        );
    }
    assert_eq!(app.place_of(699.0), None, "before every stretch");
    // Off the throttle for 60 m past the apex: the way out starts where it
    // goes back on, not 25 m past the apex.
    {
        let key = app.view.as_ref().unwrap().keys[0].clone();
        let lap = std::sync::Arc::make_mut(app.data.get_mut(&key).unwrap());
        let d = lap.distance.clone();
        let t = lap.channels.get_mut("throttle_pct").unwrap();
        for (k, at) in d.iter().enumerate() {
            if (apex..apex + 60.0).contains(at) {
                t[k] = 0.0;
            }
        }
    }
    assert_eq!(app.place_of(apex + 40.0).as_deref(), Some("T4 旋回中"));
    // The corner tab lists what was said in its corner, the last run's
    // after this one's.
    let phase = |at| vr_lab::notes::phase(at, apex, on);
    assert_eq!(
        app.corner_notes("T4"),
        [(
            format!("L3 {}", phase(813.0)),
            "オーバー",
            "出口でリアが出る".to_string()
        )]
    );
    assert!(app.corner_notes("T5").is_empty());
    // The run sheet's comment column: where, the tag, the words; the
    // metres where no stretch is.
    assert_eq!(
        app.lap_notes(3),
        [
            "200 m アンダー".to_string(),
            format!("T4 {} オーバー 出口でリアが出る", phase(813.0))
        ]
    );
    assert!(app.lap_notes(9).is_empty());
    app.previous_notes = vec![Note {
        lap: 4,
        at_m: 701.0,
        tag: Tag::Under,
        text: String::new(),
    }];
    assert_eq!(
        app.corner_notes("T4")[1],
        (
            format!("前回 L4 {}", phase(701.0)),
            "アンダー",
            String::new()
        )
    );
    app.previous_notes.clear();
    assert!(
        brief.contains(&format!("- L3 813 m（{place}）オーバー 出口でリアが出る\n")),
        "{brief}"
    );
    // A press on one: the graphs on it, the cursor where it was said.
    let _ = app.update(Message::ShowNote(2));
    assert_eq!(app.window, (713.0, 913.0));
    assert_eq!(app.cursor, Some(813.0));
    // One of the other lap shown: there, the laps kept.
    let _ = app.update(Message::ShowNote(0));
    assert_eq!(app.window, (200.0, 400.0));
    assert_eq!(app.picked, vec![key(3), key(2)]);
    // One of a lap not shown: that lap shown.
    let _ = app.update(Message::ShowStop(vec![key(3)], None));
    settle(&mut app);
    let _ = app.update(Message::ShowNote(0));
    assert_eq!(app.mode, Mode::Graphs);
    assert_eq!(app.picked, vec![key(2)]);
    assert_eq!(app.cursor, Some(300.0));
    settle(&mut app);
    assert_eq!(app.note_marks().len(), 1);
    let _ = app.update(Message::ShowNote(9));
    assert_eq!(app.cursor, Some(300.0), "no such note");
    // Its lap shown but on another screen: the graphs come up.
    app.mode = Mode::Board;
    let _ = app.update(Message::ShowNote(0));
    assert_eq!(app.mode, Mode::Graphs);
    // Forgotten, one at a time; none left, the file goes.
    let _ = app.update(Message::NoteRemove(9));
    let _ = app.update(Message::NoteRemove(3));
    assert_eq!(app.notes.len(), 3, "past the last");
    for _ in 0..3 {
        let _ = app.update(Message::NoteRemove(0));
    }
    assert!(app.notes.is_empty());
    assert_eq!(vr_lab::notes::load(dir.path(), ID), Ok(Vec::new()));
    assert!(!dir.path().join("notes").read_dir().unwrap().any(|_| true));
    // Put away without keeping.
    let _ = app.update(Message::NoteOpen(true));
    let _ = app.update(Message::NoteOpen(false));
    assert_eq!(app.note_draft, None);
}

#[test]
fn a_place_is_in_the_last_stretch_begun() {
    let marks = vec![("T1".to_string(), 0.0), ("T2".to_string(), 100.0)];
    assert_eq!(super::stretch_at(&marks, 0.0), Some("T1"));
    assert_eq!(super::stretch_at(&marks, 99.0), Some("T1"));
    assert_eq!(super::stretch_at(&marks, 100.0), Some("T2"));
    assert_eq!(super::stretch_at(&marks, -1.0), None);
    assert_eq!(super::stretch_at(&[], 5.0), None);
}

/// The open session's sheet, read again.
fn kept_sheet(app: &App) -> Option<Sheet> {
    load_sheet(&app.store, ID).ok().map(|b| *b)
}

#[test]
fn what_to_try_next_run_is_read_against_it() {
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 3);
    vr_lab::targets::save(dir.path(), ID, &["T9 を奥へ".to_string()]).unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(Ok(open_session(&app.store, ID).unwrap())));
    settle(&mut app);
    assert_eq!(app.targets, ["T9 を奥へ"], "kept before, read on open");
    // Kept trimmed, once; blank is nothing.
    let _ = app.update(Message::KeepTarget("  T1 を奥へ ".into()));
    let _ = app.update(Message::KeepTarget("T1 を奥へ".into()));
    let _ = app.update(Message::KeepTarget(" ".into()));
    assert_eq!(app.targets, ["T9 を奥へ", "T1 を奥へ"]);
    assert_eq!(vr_lab::targets::load(dir.path(), ID).unwrap(), app.targets);
    assert!(
        app.brief("?")
            .contains("次の走行の課題（決めたもの）:\n- T9 を奥へ\n- T1 を奥へ\n")
    );
    let _ = app.update(Message::DropTarget(9));
    let _ = app.update(Message::DropTarget(app.targets.len()));
    let _ = app.update(Message::DropTarget(0));
    assert_eq!(app.targets, ["T1 を奥へ"]);
    let _ = app.update(Message::DropTarget(0));
    assert!(app.targets.is_empty());
    assert!(!dir.path().join("targets").read_dir().unwrap().any(|_| true));

    // Set after the run before: read against this one, corner by corner.
    let mut now = kept_sheet(&app).unwrap();
    now.corner_names = vec!["T1".into(), "T2".into()];
    for r in &mut now.rows {
        r.clean = true;
        r.corners = vec![Some(10.0), Some(9.0)];
    }
    let mut before = now.clone();
    before.session = "before".into();
    for r in &mut before.rows {
        r.corners = vec![Some(10.5), Some(9.0)];
    }
    app.sheet = Some(now.clone());
    app.previous_sheet = Some(Box::new(before));
    assert!(app.follow_ups().is_empty(), "nothing was set");
    app.previous_targets = vec!["T1 を奥へ".into(), "T2 で踏む".into()];
    let f = app.follow_ups();
    let v: Vec<_> = f.iter().map(|f| f.verdict).collect();
    use vr_lab::targets::Verdict;
    assert_eq!(v, [Some(Verdict::Faster), Some(Verdict::Same)]);
    assert!(
        app.brief("?").contains(
            "前回決めた課題と結果（コーナーの平均、ばらつきの範囲内なら差なし）:\n- T1 を奥へ → T1 10.500 → 10.000 s（-0.500）速くなった\n"
        ),
        "{}",
        app.brief("?")
    );
    // How the driver's braking and speed moved there, once measured:
    // against the run compared with only, a follow-up each.
    let before = app.previous_sheet.clone().unwrap();
    assert_eq!(
        app.update(Message::PreviousSheet(ID.into(), Some(before)))
            .units(),
        1,
        "measured"
    );
    let moves = vec![Some("ブレーキ 2 m 奥".to_string()), None];
    let _ = app.update(Message::Moves(
        "nope".into(),
        "before".into(),
        moves.clone(),
    ));
    assert_eq!(app.follow_ups()[0].moved, None, "another session's");
    let _ = app.update(Message::Moves(ID.into(), "other".into(), moves.clone()));
    assert_eq!(app.follow_ups()[0].moved, None, "another run compared with");
    let _ = app.update(Message::Moves(
        ID.into(),
        "before".into(),
        moves[..1].to_vec(),
    ));
    assert_eq!(app.follow_ups()[0].moved, None, "not a move each");
    let _ = app.update(Message::Moves(ID.into(), "before".into(), moves));
    let f = app.follow_ups();
    assert_eq!(
        (f[0].moved.as_deref(), f[1].moved.as_deref()),
        (Some("ブレーキ 2 m 奥"), None)
    );
    assert!(app.brief("?").contains("速くなった（ブレーキ 2 m 奥）\n"));
    app.previous_targets.clear();
    assert_eq!(app.measure_targets().units(), 0, "nothing to measure");
    // How far each corner strays this run, off the open sheet: from
    // enough laps only.
    let mut wide = now.clone();
    wide.rows = (0..6)
        .map(|k| {
            let mut r = now.rows[0].clone();
            r.lap = k + 2;
            (r.first, r.clean, r.pit) = (false, true, false);
            r.time_s = Some(90.0 + f64::from(k) * 0.1);
            r.corners = vec![Some(10.0 + 0.2 * f64::from(k % 2)), Some(9.0)];
            r
        })
        .collect();
    app.sheet = Some(wide.clone());
    let spread = app.corner_spread();
    assert_eq!(spread, vr_lab::pace::corner_spread(&wide.rows));
    assert!(
        spread.first().copied().flatten().is_some_and(|s| s > 0.0),
        "{spread:?}"
    );
    app.sheet = None;
    assert!(app.corner_spread().is_empty());
    // The sheet of another session: nothing to read, whatever was set.
    app.previous_targets = vec!["T1 を奥へ".into()];
    now.session = "other".into();
    app.sheet = Some(now);
    assert!(app.follow_ups().is_empty());
}

#[test]
fn the_best_of_another_run_is_the_reference() {
    const NEXT: &str = "20261211-090000-race-demo-raceway";
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 3);
    keep_as(dir.path(), NEXT, 3, 1_797_086_400_000);
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(open_session(&app.store, NEXT)));
    settle(&mut app);
    let older = app.store.find(ID).unwrap();
    let mine = app.picked.clone();
    assert!(mine.iter().all(|k| k.session == NEXT));
    // Not a run like it: nothing changes.
    let _ = app.update(Message::ReferenceFrom("nope".into()));
    assert_eq!(app.picked, mine);
    app.tracks.remove(ID);
    let _ = app.update(Message::RunsLike("nope".into(), vec![older.clone()]));
    assert!(app.runs_like.is_empty(), "another session's");
    let _ = app.update(Message::RunsLike(NEXT.into(), vec![older.clone()]));
    assert_eq!(app.tracks.get(ID), Some(&older.track), "its track known");
    let _ = app.update(Message::ReferenceFrom(ID.into()));
    settle(&mut app);
    let (lap, _) = vr_lab::race::best_counted(&older).unwrap();
    let reference = Key {
        session: ID.into(),
        lap,
    };
    let mut want = vec![reference.clone()];
    want.extend(mine.iter().cloned());
    assert_eq!(app.picked, want, "this run's laps stay");
    assert_eq!(app.mode, Mode::Graphs);
    // Another counted lap of that run in its place, this run's untouched.
    let other = older
        .laps
        .iter()
        .filter(|l| l.time_s.is_some())
        .map(|l| l.lap)
        .find(|l| *l != lap)
        .expect("another timed lap");
    let _ = app.update(Message::ReferenceLap(other));
    settle(&mut app);
    assert_eq!(
        app.picked[0],
        Key {
            session: ID.into(),
            lap: other
        }
    );
    assert_eq!(app.picked[1..], mine[..]);
    let _ = app.update(Message::ReferenceLap(lap));
    settle(&mut app);
    assert_eq!(app.picked, want);
    // Named by when the run began; the last run as 前回.
    let v = app.view.clone().unwrap();
    let when = format!("{} L{lap}", short_time(older.started_ms));
    assert_eq!(v.names[0], when);
    assert_eq!(v.names[1], format!("今回 L{}", mine[0].lap));
    let alone: Vec<String> = mine.iter().map(|k| format!("L{}", k.lap)).collect();
    assert_eq!(app.lap_names(&mine), alone, "this run alone");
    app.default_previous = Some(ID.into());
    assert_eq!(app.lap_label(&reference), format!("前回 L{lap}"));
    app.runs_like.clear();
    app.default_previous = None;
    assert_eq!(app.lap_label(&reference), format!("{} L{lap}", &ID[..8]));
    assert_eq!(app.lap_label(&mine[0]), format!("L{}", mine[0].lap));
    // Another run picked while one is the reference: it takes its place;
    // none of this run shown, this run's best beside it.
    app.runs_like = vec![older];
    app.picked = vec![reference.clone()];
    let _ = app.update(Message::ReferenceFrom(ID.into()));
    assert_eq!(app.picked.len(), 2);
    assert_eq!(app.picked[0], reference);
    assert_eq!(app.picked[1].session, NEXT);
    // With no other run's lap first, a lap of "that run" is no one's.
    app.picked = mine.clone();
    let _ = app.update(Message::ReferenceLap(other));
    assert_eq!(app.picked, mine);
}

#[test]
fn the_laps_are_read_against_a_car_of_the_race() {
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 3);
    let mut app = App::new(SessionStore::new(dir.path()));
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(open_session(&app.store, ID)));
    settle(&mut app);
    assert_eq!(app.rival_pace(), None);
    let number = app.record.as_ref().unwrap().others[0].car.number.clone();
    let _ = app.update(Message::Rival(Some(number.clone())));
    let v = app.rival_pace().unwrap();
    assert_eq!(v.number, number);
    assert!(
        app.brief("?")
            .contains(&format!("\nレースの相手: {}\n", v.told()))
    );
    let _ = app.update(Message::Rival(Some("nope".into())));
    assert_eq!(app.rival_pace(), None, "no such car");
    let _ = app.update(Message::Rival(Some(number)));
    // Another session opened: let go.
    let _ = app.update(Message::Opened(open_session(&app.store, ID)));
    assert_eq!(app.rival, None);
}

#[test]
fn a_motec_log_dropped_on_the_window_comes_in_as_sessions() {
    let from = tempfile::tempdir().unwrap();
    keep(from.path(), 3);
    let store = SessionStore::new(from.path());
    let log = vr_lab::ld::session(&store, ID, vr_lab::ld::HZ).unwrap();
    let ld = from.path().join("run.ld");
    std::fs::write(&ld, vr_lab::ld::write(&log)).unwrap();
    std::fs::write(from.path().join("run.ldx"), vr_lab::ld::ldx(&log)).unwrap();

    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()));
    // A file let go over the window is taken in off the screen's thread.
    let drop = iced::window::Event::FileDropped(ld.clone());
    let m = dropped((iced::window::Id::unique(), drop)).unwrap();
    assert!(matches!(&m, Message::Import(p) if *p == ld));
    assert!(dropped((iced::window::Id::unique(), iced::window::Event::Focused)).is_none());
    // Held over the window, it says what letting go does.
    let over = iced::window::Event::FileHovered(ld.clone());
    let m_over = dropped((iced::window::Id::unique(), over)).unwrap();
    let _ = app.update(m_over);
    assert_eq!(app.drop, Some(Dropping::Over));
    let away = iced::window::Event::FilesHoveredLeft;
    let _ = app.update(dropped((iced::window::Id::unique(), away)).unwrap());
    assert_eq!(app.drop, None);
    assert_eq!(app.update(m).units(), 1);
    assert_eq!(app.drop, Some(Dropping::Taking));

    let into = SessionStore::new(dir.path());
    let taken = import(&into, &ld).unwrap();
    let ids = taken.ids.clone();
    assert_eq!(ids.len(), 1);
    assert!(
        taken
            .said
            .starts_with("run.ld: 1 セッション・3 周。読んだチャンネル "),
        "{}",
        taken.said
    );
    assert_eq!(into.list().len(), 1);
    assert_eq!(into.list()[0].laps_completed, 3);
    // Said where it came from, in the list and over the session.
    assert_eq!(read_from(&into.list()[0].game), Some("MoTeC"));
    assert_eq!(read_from("demo"), None);
    // Once kept, the list is read again and the newest opened.
    let _ = app.update(Message::Imported(ld.clone(), Ok(taken.clone())));
    assert_eq!(app.drop, None);
    assert_eq!(app.notice.as_deref(), Some(taken.said.as_str()));
    let _ = app.update(Message::Notice(None));
    assert_eq!(app.notice, None);
    assert_eq!(app.opening.as_deref(), Some(ids[0].as_str()));
    // A log dropped with its beacons is taken in once; another file
    // beside them waits with it, and what went wrong is said.
    app.opening = None;
    app.error = Some("old".into());
    let ldx = from.path().join("run.LDX");
    assert_eq!(app.update(Message::Import(ldx)).units(), 1);
    assert_eq!(
        (app.error.as_ref(), app.notice.as_ref()),
        (None, None),
        "a new drop starts afresh"
    );
    assert_eq!(app.update(Message::Import(ld.clone())).units(), 0);
    let other = from.path().join("other.ld");
    assert_eq!(app.update(Message::Import(other.clone())).units(), 1);
    assert_eq!(app.taking, [ld.clone(), other.clone()]);
    let _ = app.update(Message::Imported(other, Err("bad".into())));
    assert_eq!(app.drop, Some(Dropping::Taking));
    assert_eq!(
        app.opening, None,
        "nothing opened while one is still coming"
    );
    let two = Taken {
        ids: vec!["b".into(), "c".into()],
        said: "two".into(),
    };
    app.notice = Some("one".into());
    let _ = app.update(Message::Imported(ld.clone(), Ok(two)));
    assert_eq!(app.notice.as_deref(), Some("one\ntwo"));
    assert_eq!((app.error.as_deref(), app.drop), (Some("bad"), None));
    assert_eq!(app.opening.as_deref(), Some("b"));
    assert!(app.taken.is_empty());
    let _ = app.update(Message::Import(ld.clone()));
    let _ = app.update(Message::Imported(ld.clone(), Err("bad".into())));
    assert_eq!((app.error.as_deref(), app.drop), (Some("bad"), None));
    assert!(app.taking.is_empty());

    // Only MoTeC logs are taken.
    let csv = from.path().join("run.csv");
    std::fs::write(&csv, "a,b").unwrap();
    assert_eq!(
        import(&into, &csv).unwrap_err(),
        "run.csv: 取り込めるのは MoTeC の .ld と iRacing の .ibt です"
    );
    let broken = from.path().join("bad.ld");
    std::fs::write(&broken, b"not a log").unwrap();
    assert!(import(&into, &broken).unwrap_err().starts_with("bad.ld: "));
    // An iRacing file goes to `vr sessions import`, kept in the same
    // place: here a stand-in that says what it was asked.
    let ibt = from.path().join("run.IBT");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let fake = from.path().join("vr");
        std::fs::write(
            &fake,
            "#!/bin/sh\nif [ \"$3\" = bad ]; then echo ' broken file ' >&2; exit 1; fi\necho \"$VR_SESSIONS\"; echo; echo \"$1 $2 $(basename \"$3\")\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            import_ibt(&into, &ibt, &fake).unwrap(),
            [
                dir.path().display().to_string(),
                "sessions import run.IBT".to_string()
            ]
        );
        assert_eq!(
            import_ibt(&into, std::path::Path::new("bad"), &fake).unwrap_err(),
            "bad: broken file"
        );
    }
    assert!(
        import_ibt(&into, &ibt, std::path::Path::new("/no/vr"))
            .unwrap_err()
            .starts_with("run.IBT: vr を起動できません")
    );
    let said = import(&into, &ibt).unwrap_err();
    assert!(said.starts_with("run.IBT: "), "{said}");
    assert!(!said.contains("取り込めるのは"), "an .ibt is taken: {said}");
    // The `vr` it runs: beside this program, else the one on the path.
    assert_eq!(
        vr_program().file_stem().and_then(|s| s.to_str()),
        Some("vr")
    );
}

#[test]
fn a_file_taken_in_says_what_came_and_what_was_left() {
    assert_eq!(taken_said("a.ibt", 2, 7, None), "a.ibt: 2 セッション・7 周");
    assert_eq!(
        taken_said("a.ld", 0, 0, Some((3, vec![]))),
        "a.ld: 取り込める周がありません。読んだチャンネル 3"
    );
    let names = |n: usize| (0..n).map(|i| format!("c{i}")).collect::<Vec<_>>();
    assert_eq!(
        taken_said("a.ld", 1, 4, Some((20, names(UNREAD_SAID)))),
        "a.ld: 1 セッション・4 周。読んだチャンネル 20、使っていないもの 6: c0, c1, c2, c3, c4, c5"
    );
    assert_eq!(
        taken_said("a.ld", 1, 4, Some((20, names(UNREAD_SAID + 2)))),
        "a.ld: 1 セッション・4 周。読んだチャンネル 20、使っていないもの 8: c0, c1, c2, c3, c4, c5 ほか 2"
    );
}

#[test]
fn a_plot_over_the_track_starts_at_the_earliest_point() {
    assert_eq!(earliest([None, Some(3.0), Some(2.0)].into_iter(), 9.0), 2.0);
    assert_eq!(earliest([None, None].into_iter(), 9.0), 9.0);
}

#[test]
fn the_lap_list_scrolls_to_the_first_lap_compared() {
    let rows = |n: i32| -> Vec<LapRow> {
        (1..=n)
            .map(|lap| LapRow {
                lap,
                time_s: Some(90.0),
                pit: false,
                invalid: false,
                clean: true,
                first: lap == 1,
            })
            .collect()
    };
    let laps = rows(21);
    // Row 10 of 21 (from 0): half way; the earlier of two in list order.
    assert_eq!(lap_list_at(&laps, &[16, 11]), Some(0.5));
    assert_eq!(lap_list_at(&laps, &[21]), Some(1.0));
    assert_eq!(lap_list_at(&laps, &[1]), Some(0.0));
    assert_eq!(lap_list_at(&laps, &[99]), None);
    // One lap: nothing to scroll.
    assert_eq!(lap_list_at(&rows(1), &[1]), None);
    assert_eq!(lap_list_at(&[], &[1]), None);
}

#[test]
fn the_lap_list_is_scrolled_once_a_run_is_open() {
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 5);
    let mut app = App::new(SessionStore::new(dir.path()));
    assert_eq!(app.reveal_laps().units(), 0, "nothing open");
    let _ = app.update(Message::Library(load_library(&app.store)));
    let _ = app.update(Message::Opened(Ok(open_session(&app.store, ID).unwrap())));
    assert_eq!(app.reveal_laps().units(), 1);
    assert_eq!(app.update(Message::Mode(Mode::Graphs)).units(), 1);
    // Only laps of another run compared: none of the list to show.
    app.picked = vec![Key {
        session: "other".into(),
        lap: 2,
    }];
    assert_eq!(app.reveal_laps().units(), 0);
}

#[test]
fn the_driver_names_the_corners_read_off_the_track() {
    let dir = tempfile::tempdir().unwrap();
    keep(dir.path(), 3);
    let store = SessionStore::new(dir.path());
    // A track written in the program: nothing to name.
    let mut app = App::new(store.clone());
    let _ = app.update(Message::Opened(open_session(&store, ID)));
    settle(&mut app);
    assert!(app.read_corners().is_none());
    let _ = app.update(Message::CornersOpen(true));
    assert_eq!(app.corner_draft, None);
    // Under a name with none written, its corners are read off.
    let mut r = store.find(ID).unwrap();
    r.track = Some("Studio Corner Park".into());
    store.save(r).unwrap();
    let mut app = App::new(store.clone());
    let _ = app.update(Message::Opened(open_session(&store, ID)));
    settle(&mut app);
    let read = app.read_corners().expect("read off").to_vec();
    let n = read.len();
    assert!(n > 3, "{read:?}");
    let _ = app.update(Message::CornersOpen(true));
    let names: Vec<String> = read.iter().map(|b| b.name.to_string()).collect();
    assert_eq!(app.corner_draft.as_ref(), Some(&names));
    // Pointed at: the corner on the graphs.
    let len = app.view.as_ref().unwrap().length;
    let _ = app.update(Message::CornerHover(Some(1)));
    assert_eq!(
        app.focus_shown(),
        Some((read[1].from * len, read[1].to * len, read[1].name))
    );
    let _ = app.update(Message::CornerHover(Some(n + 5)));
    assert_eq!(app.focus_shown(), None);
    let _ = app.update(Message::CornerHover(Some(1)));
    let _ = app.update(Message::CornerHover(None));
    assert_eq!(app.focus_shown(), None);
    let _ = app.update(Message::CornerName(0, " Paddock ".into()));
    let _ = app.update(Message::CornerName(n + 5, "nowhere".into()));
    let _ = app.update(Message::CornerJoin(1));
    // Joined at once; the name being written stays.
    assert_eq!(app.read_corners().unwrap().len(), n - 1);
    let draft = app.corner_draft.clone().unwrap();
    assert_eq!((draft[0].as_str(), draft.len()), (" Paddock ", n - 1));
    assert_eq!(draft[1], "T2-3", "an untouched name, the joined one's");
    // Not a corner: taken out at once.
    let _ = app.update(Message::CornerDrop(n - 2));
    let _ = app.update(Message::CornerDrop(n + 5));
    assert_eq!(app.read_corners().unwrap().len(), n - 2);
    assert_eq!(app.corner_draft.as_ref().map(Vec::len), Some(n - 2));
    let _ = app.update(Message::CornersName);
    assert_eq!(app.corner_draft, None, "kept and put away");
    let now = app.read_corners().unwrap();
    assert_eq!(
        (now[0].name, now[1].name, now[1].from, now[1].to),
        ("Paddock", "T2-3", read[1].from, read[2].to)
    );
    assert_eq!(
        now.last().map(|b| b.name),
        Some(read[n - 2].name),
        "the last gone"
    );
    let v = app.view.as_ref().unwrap();
    assert!(
        v.rows.iter().any(|r| r.segment.name == "Paddock"),
        "cut anew"
    );
    // A name another corner has is refused, and said.
    let _ = app.update(Message::CornersOpen(true));
    let _ = app.update(Message::CornerName(0, now[1].name.into()));
    let _ = app.update(Message::CornersName);
    assert!(
        app.error
            .as_deref()
            .is_some_and(|e| e.contains("another corner"))
    );
    assert!(app.corner_draft.is_some(), "left open to put right");
    // Read again off the best lap: the numbers back.
    // Asked once: nothing gone yet.
    let _ = app.update(Message::CornersAgain(false));
    assert!(app.corners_asked && app.corner_draft.is_some());
    let _ = app.update(Message::CornersAgain(true));
    assert_eq!((app.corner_draft.clone(), app.corners_asked), (None, false));
    // Read off the graphs' reference when it is a lap of this run.
    let first = app.picked[0].clone();
    assert_eq!(app.corners_lap(), Some(first.lap));
    app.picked[0].session = "another run".into();
    assert_eq!(
        app.corners_lap(),
        None,
        "another run's lap is not this track's"
    );
    app.picked[0] = first;
    let again =
        vr_lab::track::again(&store, &store.find(ID).unwrap(), app.corners_lap()).map(|_| ());
    let _ = app.update(Message::CornersChanged(again));
    assert_eq!(app.read_corners().unwrap(), &read[..]);
    let _ = app.update(Message::CornersOpen(true));
    let _ = app.update(Message::CornersAgain(false));
    let _ = app.update(Message::CornerHover(Some(0)));
    assert!(app.corner_pointed().is_some());
    let _ = app.update(Message::CornersOpen(false));
    assert_eq!((app.corner_hover, app.corner_pointed()), (None, None));
    assert_eq!((app.corner_draft.clone(), app.corners_asked), (None, false));
}

#[test]
fn the_button_screen_opens_once_and_keeps_what_was_typed() {
    use controls::{Control, Msg};
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(SessionStore::new(dir.path()))
        .with_bindings(dir.path().join("bindings"), dir.path().join("docs"));
    let _ = app.update(Message::Screen(Screen::Library));
    assert!(app.controls.is_none(), "read only when its screen opens");
    let _ = app.update(Message::Controls(Msg::Steps(None)));
    assert!(app.controls.is_none());
    let _ = app.update(Message::Screen(Screen::Controls));
    assert_eq!(app.screen, Screen::Controls);
    let up = Control::Action(vr_bind::Action::GearUp);
    let _ = app.update(Message::Controls(Msg::Edit(up)));
    let _ = app.update(Message::Controls(Msg::Type("key:F5".into())));
    let _ = app.update(Message::Screen(Screen::Library));
    let _ = app.update(Message::Screen(Screen::Controls));
    let c = app.controls.as_ref().unwrap();
    assert_eq!(c.edit.as_ref().unwrap().text, "key:F5", "not read again");
}
