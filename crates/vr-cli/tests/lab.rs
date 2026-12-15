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
    old.started_ms -= 86_400_000;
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
            "1. {ID} | Demo Raceway - GP | GT3 Demo | laps 3 | best 1:29.750 | "
        )),
        "{library}"
    );
    assert!(library.contains(" (laps only)\n2 sessions, "), "{library}");

    // Runs of the car on the track side by side: one named brings the
    // rest.
    let runs = out(dir, &["outings", ID]);
    assert!(
        runs.starts_with(&format!(
            "runs {ID} | {OLD}\n有効周: 1 | 1\nベスト s: 89.750 | 89.750\n気温 °C: 22 | 22\n路面温度 °C: 31 | 31\n燃料（平均） L: 2.5 | 2.5\nT1 s: 19.249 | 19.249\n"
        )),
        "{runs}"
    );
    // The older run kept its laps only: no tyres.
    assert!(
        runs.contains("\nタイヤ中央温度 左前 °C: 82 | --\n"),
        "{runs}"
    );
    assert_eq!(out(dir, &["outings", ID, OLD]), runs);

    // The laps against another car of the race.
    assert_eq!(
        out(dir, &["rival", ID, "2"]),
        "#2 A. Senna とのペース: -0.350 s/周（比較 1 周、+ は自分が遅い）· 比較周のベスト差 -0.350 s\n\
         L1 1:29.383 1:30.167 -0.783 ·\n\
         L2 1:29.567 1:30.150 -0.583 ·\n\
         L3 1:29.750 1:30.100 -0.350\n"
    );
    let o = lab(dir, &["rival", ID, "9"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("no car 9 in the race: there are 2"));
    let json = out(dir, &["--format", "json", "rival", ID, "2"]);
    assert!(json.contains("\"pace_s\":-0.35"), "{json}");

    // How alike the counted laps take a corner: one counted lap here,
    // so no spread.
    assert_eq!(
        out(dir, &["spread", ID, "--corner", "T1"]),
        "T1 | 1 laps, fastest L3 | brake on -- | min -- | pickup -- | time --\n"
    );
    assert_eq!(
        out(dir, &["spread", ID]).lines().count(),
        10,
        "a line a corner"
    );
    let o = lab(dir, &["spread", ID, "--corner", "T99"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("コーナー T99 はこのコースにありません"));

    // What to try next run, set after the older one and read against
    // this one: the corner it names, its mean then and now.
    assert_eq!(out(dir, &["targets", ID]), "no targets\n");
    assert_eq!(
        out(
            dir,
            &[
                "targets",
                OLD,
                "--add",
                " T1 を奥へ ",
                "--add",
                "ブレーキ",
                "--add",
                "x"
            ]
        ),
        "1 T1 を奥へ\n2 ブレーキ\n3 x\n"
    );
    assert_eq!(
        out(dir, &["targets", OLD, "--remove", "3"]),
        "1 T1 を奥へ\n2 ブレーキ\n"
    );
    assert_eq!(
        out(dir, &["targets", ID]),
        format!(
            "no targets\nset after {OLD}:\n- T1 を奥へ → T1 19.249 → 19.249 s（0.000）ばらつきの範囲内（ブレーキ 同じ・最低速度 同じ）\n- ブレーキ → コーナーの名前なし\n"
        )
    );
    let json = out(dir, &["--format", "json", "targets", ID]);
    assert!(json.contains(&format!("\"before\":\"{OLD}\"")), "{json}");
    assert!(json.contains("\"verdict\":\"same\""), "{json}");
    let o = lab(dir, &["targets", OLD, "--remove", "3"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stderr).contains("no target 3: there are 2"));

    // Laps out as CSV: the channels named, or every one recorded; the
    // second lap's time behind the first.
    let l1 = format!("{ID}:1");
    let l2 = format!("{ID}:2");
    let csv = out(
        dir,
        &[
            "export",
            &l1,
            &l2,
            "--channel",
            "speed_kmh",
            "--step",
            "100",
        ],
    );
    let mut lines = csv.lines();
    assert_eq!(
        lines.next().map(str::to_string),
        Some(format!(
            "distance_m,{l1} time_s,{l1} delta_s,{l1} speed_kmh,{l2} time_s,{l2} delta_s,{l2} speed_kmh"
        ))
    );
    assert!(lines.next().unwrap().starts_with("0,0,0,"), "{csv}");
    assert!(
        csv.lines().skip(1).all(|l| l.split(',').count() == 7),
        "{csv}"
    );
    assert!(
        csv.lines().count() > 40,
        "a row every 100 m of the lap: {csv}"
    );
    let all = out(dir, &["export", &l1, "--step", "500"]);
    let head = all.lines().next().unwrap();
    assert!(head.contains(&format!(",{l1} brake_pct,")), "{head}");
    assert!(head.contains(&format!(",{l1} throttle_pct")), "{head}");
    let file = dir.join("lap.csv");
    let told = out(
        dir,
        &[
            "export",
            &l1,
            &l2,
            "--channel",
            "speed_kmh",
            "--step",
            "100",
            "--out",
            file.to_str().unwrap(),
        ],
    );
    assert!(told.starts_with(&format!("{} (", file.display())), "{told}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), csv);

    // The whole run for MoTeC i2: the log and its lap beacons beside it.
    let ld = dir.join("run.ld");
    let told = out(
        dir,
        &["motec", ID, "--hz", "10", "--out", ld.to_str().unwrap()],
    );
    assert!(told.starts_with(&format!("{} (", ld.display())), "{told}");
    assert!(
        told.ends_with(" Hz)\n") && told.contains(", 10 Hz"),
        "{told}"
    );
    let bytes = std::fs::read(&ld).unwrap();
    assert_eq!(&bytes[74..77], b"ADL");
    let ldx = std::fs::read_to_string(dir.join("run.ldx")).unwrap();
    assert!(ldx.contains("ClassName=\"BCN\" Name=\"Manual.1\""), "{ldx}");
    // And back: the log kept as a session of its own, a lap a beacon.
    let back = dir.join("back");
    let imported = Command::new(VR)
        .env("VR_SESSIONS", &back)
        .env("VR_LOG", "warn")
        .args(["sessions", "import", ld.to_str().unwrap()])
        .output()
        .expect("run vr");
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    // What the frame has no place for is told, by name.
    let told = String::from_utf8_lossy(&imported.stderr);
    assert!(
        told.starts_with(&format!(
            "{}: read 78 channels; not read: battery_pct, damage_aero,",
            ld.display()
        )),
        "{told}"
    );
    let id = String::from_utf8_lossy(&imported.stdout).trim().to_string();
    let laps = out(&back, &["laps", &id]);
    // Every lap written comes back, its time to the log's 10 Hz, every
    // frame kept as a driven session's.
    assert!(
        laps.starts_with(&format!(
            "{id} | Demo Raceway - GP\nlap 1 1:29.400\nlap 2 1:29.600\n"
        )),
        "{laps}"
    );
    assert_eq!(laps.lines().count(), 5, "{laps}");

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
    // An empty range is refused, not printed as nothing.
    let empty = lab(
        dir,
        &[
            "histogram",
            &lap2,
            "--channel",
            "gear",
            "--from",
            "4",
            "--to",
            "2",
        ],
    );
    assert!(!empty.status.success());
    assert!(String::from_utf8_lossy(&empty.stderr).contains("the range 4 .. 2 is empty"));
    // A kept expression this lap cannot compute fails only what uses it.
    std::fs::write(dir.join("math.txt"), "lost = no_such_channel * 2\n").unwrap();
    assert!(h(&["--bins", "2", "--from", "2"]).starts_with("ギア (gear) lap 2\n"));
    let lost = lab(dir, &["histogram", &lap2, "--channel", "lost"]);
    assert!(!lost.status.success());
    std::fs::remove_file(dir.join("math.txt")).unwrap();

    // Corner by corner, with where the brakes and the throttle moved.
    assert_eq!(
        out(dir, &["compare", &format!("{ID}:1"), &lap2]),
        "reference lap 1 1:29.383 | lap 2 1:29.567\n\
         T1 手前 0-851 m: 13.432s min 151 | +0.010s min 150 throttle -1m\n\
         T1 851-1077 m: 5.783s min 89 | -0.018s min 90 brake -1m\n\
         T1→T2 1077-1275 m: 4.492s min 108 | -0.008s min 109\n\
         T2 1275-1537 m: 4.494s min 197 | +0.019s min 197 brake -1m\n\
         T2→T3 1537-1583 m: 0.768s min 212 | +0.006s min 210\n\
         T3 1583-1827 m: 5.097s min 132 | +0.002s min 132 throttle -1m\n\
         T4 1827-1956 m: 3.061s min 141 | +0.016s min 141 brake -1m\n\
         T4→T5 1956-2554 m: 9.839s min 158 | +0.025s min 157\n\
         T5 2554-2780 m: 6.249s min 78 | +0.040s min 78 brake -4m\n\
         T5→T6 2780-3079 m: 6.400s min 98 | +0.006s min 98\n\
         T6 3079-3350 m: 4.958s min 173 | 0.000s min 174 brake -1m throttle -2m\n\
         T7 3350-3507 m: 3.290s min 166 | +0.027s min 165 brake -3m throttle -1m\n\
         T8 3507-3640 m: 2.646s min 174 | +0.001s min 172 brake +2m\n\
         T8→T9 3640-3741 m: 1.818s min 188 | -0.003s min 189\n\
         T9 3741-3981 m: 5.369s min 120 | +0.033s min 119 brake -3m throttle -2m\n\
         T9→T10 3981-4381 m: 7.466s min 131 | +0.014s min 131\n\
         T10 4381-4602 m: 4.223s min 141 | +0.015s min 140 brake -2m throttle -1m\n\
         total: +0.183s\n\
         ideal (best of each part): 1:29.354\n"
    );

    // The brakes, the exits and the balance of each corner, as lines.
    let lap1 = format!("{ID}:1");
    let brake = out(dir, &["brake", &lap1, &lap2]);
    let exits = out(dir, &["exits", &lap1, &lap2]);
    let balance = out(dir, &["balance", &lap1, &lap2]);
    let line = out(dir, &["lines", &lap1, &lap2]);
    let tyres = out(dir, &["tyres", &lap1, &lap2]);
    assert!(
        tyres.starts_with(
            "lap 1 (outer/middle/inner °C, kPa, worn %)\n  左前 78.9 / 82.9 / 86.9, 183.9, 1.00\n"
        ),
        "{tyres}"
    );
    assert!(
        tyres.ends_with(
            "後輪: 左右とも中央が端より 4.5°C 熱い。温間 186 kPa は目安 180〜190 kPa の内でも、温度の分布からは空気圧が高め \
             -> 冷間空気圧を 5.0 kPa 下げる\n"
        ),
        "{tyres}"
    );
    // Two clean laps after the first: too few for a line.
    let pace = lab(dir, &["pace", ID]);
    assert!(!pace.status.success());
    assert!(
        String::from_utf8_lossy(&pace.stderr).contains("fewer than 3 clean laps after the first"),
        "{}",
        String::from_utf8_lossy(&pace.stderr)
    );
    let platform = out(dir, &["platform", &lap1, &lap2]);
    assert_eq!(
        platform,
        "ride (front / rear / rake mm)\n  低速 46.9 / 62.6 / 15.7\n  中速 43.9 / 59.6 / 15.6\n  \
         高速 38.3 / 52.4 / 14.1\ndampers (fast rebound / rebound / bump / fast bump %), floor\n  \
         左前 0 / 51 / 49 / 0, on the ground 6 m, lowest 4.8 mm\n  \
         右前 0 / 50 / 50 / 0, on the ground 0 m, lowest 12.6 mm\n  \
         左後 0 / 50 / 50 / 0, on the ground 0 m, lowest 25.2 mm\n  \
         右後 0 / 50 / 50 / 0, on the ground 0 m, lowest 32.7 mm\n\
         前: 床が路面に当たっている（6 m、車高 5 mm 以下） -> 車高を 1〜2 mm 上げるか、バネかバンプストップを硬く\n"
    );
    let shifts = out(dir, &["shifts", &lap1, &lap2]);
    // The three laps kept are read; the synthetic car pulls alike in
    // every gear, so there is no crossing.
    assert_eq!(
        shifts,
        "laps read: 3 | usual: 2->3 median 8496 rpm (8430-8517, 6 changes), \
         3->4 median 8499 rpm (7794-8580, 13 changes), 4->5 median 8562 rpm (7822-8592, 18 changes), \
         5->6 median 8504 rpm (7522-8594, 18 changes) | after: 2->3 lands at 7085 rpm, \
         3->4 lands at 7306 rpm, 4->5 lands at 7422 rpm, 5->6 lands at 7504 rpm | \
         highest 9991 rpm in gear 6 at 870 m | \
         changes up: 2->3 at 8504 rpm 117 km/h (reference 8490 rpm, 117 km/h) | \
         3->4 at 8514 rpm 146 km/h (reference 8508 rpm, 145 km/h) | \
         4->5 at 8572 rpm 175 km/h (reference 8185 rpm, 175 km/h) | \
         5->6 at 8562 rpm 204 km/h (reference 8564 rpm, 204 km/h) | \
         no limiter reached, highest 9996 rpm\n"
    );
    let json = out(dir, &["--format", "json", "shifts", &lap1]);
    assert!(
        json.contains("\"max_rpm\":9996.0,\"limiter_rpm\":null"),
        "{json}"
    );
    let lines = |t: &str, n: usize| t.lines().take(n).collect::<Vec<_>>().join("\n");
    assert_eq!(
        lines(&brake, 6),
        "T1 (771-1029 m)\n  lap 2 -0.006s\nT2 (1324-1478 m)\n  lap 2 +0.009s\nT3 (1568-1762 m)\n  \
         lap 2 +0.010s ブレーキ前: ブレーキまでの速度が低い: 前のコーナーの立ち上がりで失っている"
    );
    assert!(
        brake.ends_with(
            "bias 58.1% (ブレーキ圧) -> 57.6%: front first in 12, rear first in 0 of 20 stops; \
             locked 0/0 m, up to -0.067s a lap, Medium\n"
        ),
        "{brake}"
    );
    assert_eq!(
        lines(&exits, 4),
        "T1 exit (1029-1324 m): on 1057 m, full 1073 m in 0.60s\n  lap 2 -0.020s\n\
         T2 exit (1478-1568 m): on 1448 m, full 1530 m in 1.42s\n  lap 2 +0.014s"
    );
    assert_eq!(
        lines(&balance, 5),
        "steering gain 37.8, understeer gradient 6.9 deg/G\n\
         lap 1 (deg/G)    低速    中速    高速\n  \
         進入        2.1    2.1    2.4\n  \
         旋回        6.9    9.9   13.5\n  \
         立ち上がり    12.5   12.5   12.5"
    );
    assert!(
        balance.contains(
            "\nsetup: 高速コーナーほどアンダー -> 空力バランスを前へ（前の車高を下げる、またはリアウイングを 1 段寝かせる）。\
             リアが落ち着いている時だけ、1 段ずつ。全体のダウンフォースは減る (旋回中 高速 13.5°/G、低速 6.9°/G)\n\
             lap 2: ほとんどのコーナーの進入でオーバー。運転より車かタイヤの違い\n\
             T1 (771-1324 m): 2.1 / 6.9 / 12.5\n"
        ),
        "{balance}"
    );
    assert!(
        line.starts_with(
            "T1 (871-1424 m, left): turn-in 996 m, apex 1041 m, radius 45 m\n  \
             lap 2 turn-in +0, apex -2, radius 45 m, inside -0.1 / +1.0 / +2.4 m: \
             頂点が基準より 1.0 m 内。基準に合わせるなら 1.0 m 外へ\n\
             T2 (1424-1668 m, right): turn-in --, apex 1479 m, radius 180 m\n  \
             lap 2 turn-in --, apex +2, radius 180 m, inside -- / +0.0 / -0.1 m\n"
        ),
        "{line}"
    );
    assert!(
        line.ends_with(
            "T10 (4462-4602 m, left): turn-in 4524 m, apex 4566 m, radius 100 m\n  \
             lap 2 turn-in -2, apex -2, radius 100 m, inside +0.0 / +0.4 / -- m\n"
        ),
        "{line}"
    );
    assert!(
        balance.ends_with("T10 (4362-4602 m): 2.2 / 10.5 / 12.5\n"),
        "{balance}"
    );
}

#[test]
fn corners_read_off_a_track_are_named_joined_and_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let store = keep(dir.path());
    let mut r = store.find(ID).unwrap();
    r.track = Some("Nowhere Park".into());
    store.save(r).unwrap();
    // The folder as <dir>, with `/` on every system.
    let at = |s: String| {
        s.replace(&dir.path().display().to_string(), "<dir>")
            .replace("<dir>\\tracks\\", "<dir>/tracks/")
    };
    let first = at(out(dir.path(), &["corners", ID]));
    assert_eq!(
        first,
        "Nowhere Park (4602 m): 10 corners, read off L3 of 20260101-000000-race-demo-raceway, kept in <dir>/tracks/nowhere-park-4602.tsv
T1\t835–1090 m
T2\t1390–1530 m
T3\t1630–1875 m
T4\t1875–1960 m
T5\t2540–2800 m
T6\t3155–3350 m
T7\t3350–3505 m
T8\t3510–3640 m
T9\t3785–3990 m
T10\t4425–4595 m
"
    );
    let edited = at(out(
        dir.path(),
        &[
            "corners",
            ID,
            "--name",
            "T1=Paddock",
            "--join",
            "T3+T4",
            "--drop",
            "T9",
        ],
    ));
    assert!(
        edited.starts_with("Nowhere Park (4602 m): 8 corners,"),
        "{edited}"
    );
    assert!(
        edited.contains("\nPaddock\t835–1090 m\nT2\t1390–1530 m\nT3-4\t1630–1960 m\nT5\t"),
        "{edited}"
    );
    assert!(
        edited.ends_with("\nT8\t3510–3640 m\nT10\t4425–4595 m\n"),
        "{edited}"
    );
    // Kept in the file: read the same next time, by every command.
    assert_eq!(at(out(dir.path(), &["corners", ID])), edited);
    assert!(out(dir.path(), &["sheet", ID]).contains("Paddock"));
    // Read again: the names given are gone.
    assert_eq!(at(out(dir.path(), &["corners", ID, "--again"])), first);
    // Read off another lap of the run, which says so.
    let off_two = at(out(dir.path(), &["corners", ID, "--again", "--lap", "2"]));
    assert!(
        off_two.starts_with("Nowhere Park (4602 m): ")
            && off_two.contains(", read off L2 of 20260101-000000-race-demo-raceway, kept in "),
        "{off_two}"
    );
    assert!(
        !lab(dir.path(), &["corners", ID, "--lap", "2"])
            .status
            .success(),
        "only with --again"
    );
    assert_eq!(at(out(dir.path(), &["corners", ID, "--again"])), first);
    // A track written in the program is told, never changed.
    let written = out(dir.path(), &["corners", OLD]);
    assert!(
        written.starts_with(
            "Demo Raceway - GP (4602 m): 10 corners, written in the program\nT1\t851–1077 m\n"
        ),
        "{written}"
    );
    for args in [["--name", "T1=X"], ["--join", "T1+T2"]] {
        let o = lab(dir.path(), &["corners", OLD, args[0], args[1]]);
        assert!(!o.status.success());
        assert_eq!(
            String::from_utf8_lossy(&o.stderr),
            "error: the corners of Demo Raceway - GP are written in the program: they are not changed here\n"
        );
    }
    let o = lab(dir.path(), &["corners", OLD, "--again"]);
    assert!(!o.status.success());
    for (args, said) in [
        (
            ["--name", "T1"],
            "error: --name takes OLD=NEW: T3=Eau Rouge\n",
        ),
        (["--join", "T1"], "error: --join takes FIRST+NEXT: T3+T4\n"),
        (
            ["--join", "T1+T3"],
            "error: T3 does not come right after T1\n",
        ),
    ] {
        let o = lab(dir.path(), &["corners", ID, args[0], args[1]]);
        assert!(!o.status.success());
        assert_eq!(String::from_utf8_lossy(&o.stderr), said);
    }
    let json: serde_json::Value =
        serde_json::from_str(&out(dir.path(), &["--format", "json", "corners", ID])).unwrap();
    assert_eq!(json["read_off"], true);
    assert_eq!(json["corners"][0]["name"], "T1");
    assert_eq!(
        json["corners"][0]["from_m"].as_f64().map(f64::round),
        Some(835.0)
    );
}
