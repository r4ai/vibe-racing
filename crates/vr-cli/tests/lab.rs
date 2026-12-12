//! `vr lab` over a kept demo race: what each command prints.

use std::path::Path;
use std::process::{Command, Output};

use vr_core::Capabilities;
use vr_engine::{RaceState, SessionRecord, SourceKind};
use vr_replay::{SynthConfig, synth_frames};
use vr_server::SessionStore;
use vr_server::lake::Writer;

const VR: &str = env!("CARGO_BIN_EXE_vr");
const ID: &str = "20260101-000000-race-demo-raceway";
const OLD: &str = "20250101-000000-race-demo-raceway";

fn lab(sessions: &Path, args: &[&str]) -> Output {
    Command::new(VR)
        .env("VR_SESSIONS", sessions)
        .env("VR_DISCOVERY", sessions.join("server.json"))
        .env_remove("VR_SERVER")
        .env("VR_LOG", "warn")
        .arg("lab")
        .args(args)
        .output()
        .expect("run vr")
}

fn out(sessions: &Path, args: &[&str]) -> String {
    let o = lab(sessions, args);
    assert!(
        o.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// Three laps of the demo race kept in `dir` the way `vr serve` keeps
/// them, with the laps' traces.
fn keep(dir: &Path) -> SessionStore {
    let store = SessionStore::new(dir);
    let cfg = SynthConfig {
        laps: 4,
        cars: 2,
        player_pit_lap: None,
        ..SynthConfig::demo()
    };
    let mut state = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    let mut lake = Writer::new().unwrap();
    for (i, f) in synth_frames(cfg, Some(3.0 * 92.0)).into_iter().enumerate() {
        lake.push(&f);
        state.ingest(f);
        if i % 3000 == 2999 {
            lake.flush(dir, ID).unwrap();
        }
    }
    lake.flush(dir, ID).unwrap();
    let traces = state.take_traces();
    let mut r = SessionRecord::of(&state).unwrap();
    r.id = ID.into();
    store.save(r).unwrap();
    for t in &traces {
        store.save_trace(ID, t).unwrap();
    }
    // The same race kept by an older vr: the laps' traces, no lake.
    let mut old = store.find(ID).unwrap();
    old.id = OLD.into();
    store.save(old).unwrap();
    for t in &traces {
        store.save_trace(OLD, t).unwrap();
    }
    store
}

#[test]
fn lab_commands_print_the_kept_race() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    assert_eq!(out(dir, &["library"]), "no sessions\n");
    let store = keep(dir);
    assert!(!store.traces(ID).is_empty());

    let library = out(dir, &["library"]);
    assert!(
        library.starts_with(&format!(
            "1. {ID} | Demo Raceway - GP | GT3 Demo | laps 3 | best 1:29.383 | "
        )),
        "{library}"
    );
    assert!(library.contains(" (laps only)\n2 sessions, "), "{library}");

    // By name or by key; only the groups that have one.
    assert_eq!(
        out(dir, &["channels", "速度"]),
        "車の動き: speed_kmh (速度, km/h); vel_x_mps (前後速度, m/s); vel_y_mps (横滑り速度, m/s)\n\
         サスペンション: lf_shock_mps (左前 ダンパー速度, m/s); rf_shock_mps (右前 ダンパー速度, m/s); lr_shock_mps (左後 ダンパー速度, m/s); rr_shock_mps (右後 ダンパー速度, m/s)\n"
    );
    assert_eq!(
        out(dir, &["channels", "LAT_G"]),
        "車の動き: lat_g (横 G, G)\n"
    );

    // Each lap with the time of its record; from the traces where there
    // is no lake.
    assert_eq!(
        out(dir, &["laps", ID]),
        format!(
            "{ID} | Demo Raceway - GP\nlap 1 1:29.383\nlap 2 1:29.567\nlap 3 1:29.750\nlap 4 --\n"
        )
    );
    assert_eq!(
        out(dir, &["laps", OLD]),
        format!(
            "{OLD} | Demo Raceway - GP\nlap 1 1:29.383 (trace)\nlap 2 1:29.567 (trace)\nlap 3 1:29.750 (trace)\n"
        )
    );

    // The bands asked for, and the rest from the values.
    let lap2 = format!("{ID}:2");
    let h = |more: &[&str]| {
        let mut a = vec!["histogram", lap2.as_str(), "--channel", "gear"];
        a.extend(more);
        out(dir, &a)
    };
    assert_eq!(
        h(&["--bins", "3", "--from", "0", "--to", "6"]),
        format!(
            "ギア (gear) lap 2\n    0.000 .. 2.000       3.0% {}\n    2.000 .. 4.000      18.2% {}\n    4.000 .. 6.000      78.8% {}\n",
            "#".repeat(3),
            "#".repeat(18),
            "#".repeat(79)
        )
    );
    assert_eq!(
        h(&["--bins", "2", "--from", "2"]),
        format!(
            "ギア (gear) lap 2\n    2.000 .. 4.000      18.8% {}\n    4.000 .. 6.000      81.2% {}\n",
            "#".repeat(19),
            "#".repeat(81)
        )
    );

    // Corner by corner, with where the brakes and the throttle moved.
    assert_eq!(
        out(dir, &["compare", &format!("{ID}:1"), &lap2]),
        "reference lap 1 1:29.383 | lap 2 1:29.567\n\
         T1 手前 0-851 m: 13.432s min 151 | +0.010s min 150 throttle -1m\n\
         T1 851-1077 m: 5.783s min 89 | -0.018s min 90 brake -1m\n\
         T2 手前 1077-1275 m: 4.492s min 108 | -0.008s min 109\n\
         T2 1275-1537 m: 4.494s min 197 | +0.019s min 197 brake -1m\n\
         T3 手前 1537-1583 m: 0.768s min 212 | +0.006s min 210\n\
         T3 1583-1827 m: 5.097s min 132 | +0.002s min 132 throttle -1m\n\
         T4 1827-1956 m: 3.061s min 141 | +0.016s min 141 brake -1m\n\
         T5 手前 1956-2554 m: 9.839s min 158 | +0.025s min 157\n\
         T5 2554-2780 m: 6.249s min 78 | +0.040s min 78 brake -4m\n\
         T6 手前 2780-3079 m: 6.400s min 98 | +0.006s min 98\n\
         T6 3079-3350 m: 4.958s min 173 | -0.000s min 174 brake -1m throttle -2m\n\
         T7 3350-3507 m: 3.290s min 166 | +0.027s min 165 brake -3m throttle -2m\n\
         T8 3507-3640 m: 2.646s min 174 | +0.001s min 172 brake +2m\n\
         T9 手前 3640-3741 m: 1.818s min 188 | -0.003s min 189\n\
         T9 3741-3981 m: 5.369s min 120 | +0.033s min 119 brake -3m throttle -2m\n\
         T10 手前 3981-4381 m: 7.466s min 131 | +0.014s min 131\n\
         T10 4381-4597 m: 4.126s min 141 | +0.014s min 140 brake -2m throttle -2m\n\
         ホームストレート 4597-4602 m: 0.097s min 148 | +0.000s min 148\n\
         total: +0.183s\n\
         ideal (best of each part): 1:29.354\n"
    );
}
