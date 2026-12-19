//! End-to-end tests of the `vr` binary. No game required: they use the
//! synthetic race, recordings and a real `vr serve` child process.

use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const VR: &str = env!("CARGO_BIN_EXE_vr");

/// A `vr` command isolated from any server running on this machine.
fn vr(discovery: &Path) -> Command {
    let mut c = Command::new(VR);
    c.env("VR_DISCOVERY", discovery)
        .env_remove("VR_SERVER")
        .env("VR_LOG", "warn");
    c
}

fn run(discovery: &Path, args: &[&str]) -> Output {
    vr(discovery).args(args).output().expect("run vr")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn json(o: &Output) -> serde_json::Value {
    assert!(
        o.status.success(),
        "status {:?}\nstdout {}\nstderr {}",
        o.status,
        stdout(o),
        stderr(o)
    );
    serde_json::from_slice(&o.stdout).unwrap_or_else(|e| panic!("{e}: {}", stdout(o)))
}

fn tmp() -> (tempfile::TempDir, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let disc = d.path().join("server.json");
    (d, disc)
}

const SYN: &[&str] = &["--game", "synthetic", "--until", "600"];

fn with_syn<'a>(args: &[&'a str]) -> Vec<&'a str> {
    let mut v: Vec<&str> = args.to_vec();
    v.extend_from_slice(SYN);
    v
}

#[test]
fn brief_text_for_synthetic_race() {
    let (_d, disc) = tmp();
    let o = run(&disc, &with_syn(&["brief"]));
    assert!(o.status.success(), "{}", stderr(&o));
    let out = stdout(&o);
    assert!(out.starts_with("[synthetic synthetic"), "{out}");
    for want in [
        "race [racing] @ Demo Raceway - GP",
        "you: P4/12",
        "ahead: P3",
        "behind: P5",
        "fuel:",
        "recent events:",
    ] {
        assert!(out.contains(want), "missing {want:?}:\n{out}");
    }
}

#[test]
fn sectors_and_spoken_answers() {
    let (_d, disc) = tmp();
    let o = run(&disc, &with_syn(&["sectors"]));
    assert!(o.status.success(), "{}", stderr(&o));
    let out = stdout(&o);
    for want in [
        "the game's sector lines",
        "you: P4",
        "ahead: P3",
        "leader: P1",
        "you vs #16 C. Ito (last lap, + is slower): S1 -0.",
    ] {
        assert!(out.contains(want), "missing {want:?}:\n{out}");
    }
    let s = json(&run(
        &disc,
        &with_syn(&["sectors", "--car", "16", "-f", "json"]),
    ));
    assert_eq!(s["basis"], "game_lines");
    assert_eq!(s["versus"]["number"], "16");
    assert_eq!(s["delta"].as_array().unwrap().len(), 3);
    let o = run(&disc, &with_syn(&["sectors", "--car", "999"]));
    assert_eq!(o.status.code(), Some(4));
    // Before the first lap is done there are none.
    let o = run(&disc, &["sectors", "--game", "synthetic", "--until", "5"]);
    assert_eq!(o.status.code(), Some(3));

    let o = run(&disc, &with_syn(&["say", "position"]));
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(
        stdout(&o),
        "4番手。燃料が足りない、ピットが要る。
"
    );
    let s = json(&run(&disc, &with_syn(&["say", "leader-lap", "-f", "json"])));
    assert_eq!(s["topic"], "leader-lap");
    assert!(s["text"].as_str().unwrap().starts_with("トップは"));
    let o = run(&disc, &with_syn(&["forecast"]));
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(
        stdout(&o).contains("forecast (pace of the last clean laps, stops not counted): now P4, "),
        "{}",
        stdout(&o)
    );
    let f = json(&run(&disc, &with_syn(&["forecast", "-f", "json"])));
    assert_eq!(f["cars"].as_array().unwrap().len(), 11);
    let o = run(&disc, &with_syn(&["say", "nothing"]));
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("one of status, position"));
}

#[test]
fn every_query_command_emits_json() {
    let (_d, disc) = tmp();
    let b = json(&run(&disc, &with_syn(&["brief", "-f", "json"])));
    assert_eq!(b["meta"]["source"], "synthetic");
    assert_eq!(b["player"]["car"]["position"], 4);

    let s = json(&run(
        &disc,
        &with_syn(&["standings", "--around", "1", "-f", "json"]),
    ));
    let rows = s["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[1]["is_player"], true);
    let s = json(&run(
        &disc,
        &with_syn(&["standings", "--top", "2", "--overall", "-f", "json"]),
    ));
    assert_eq!(s["rows"].as_array().unwrap().len(), 2);
    assert_eq!(s["class_only"], false);

    let leader = s["rows"][0]["car"]["number"].as_str().unwrap().to_string();
    let g = json(&run(
        &disc,
        &with_syn(&["gap", "--car", &leader, "--window", "5", "-f", "json"]),
    ));
    assert_eq!(g["target_is_ahead"], true);

    let f = json(&run(&disc, &with_syn(&["fuel", "-f", "json"])));
    assert_eq!(f["fuel"]["basis"], "history");

    let s = json(&run(&disc, &with_syn(&["strategy", "-f", "json"])));
    assert!(s["lap"].is_i64() && s["rivals"].is_array());
    let l = json(&run(&disc, &with_syn(&["live", "-f", "json"])));
    assert_eq!(l["values"]["position"], 4.0);
    let h = json(&run(
        &disc,
        &with_syn(&["live", "--last", "2", "--keys", "speed", "-f", "json"]),
    ));
    let t = h["t"].as_array().unwrap();
    let span = t.last().unwrap().as_f64().unwrap() - t[0].as_f64().unwrap();
    assert!((1.9..=2.0 + 1e-9).contains(&span), "{h}");
    assert_eq!(h["values"].as_object().unwrap().len(), 1, "{h}");
    assert_eq!(h["values"]["speed"].as_array().unwrap().len(), t.len());
    let stream = run(
        &disc,
        &["live", "--hz", "2", "--game", "synthetic", "--speed", "0"],
    );
    let lines: Vec<serde_json::Value> = stdout(&stream)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert!(lines[0]["values"]["speed"].is_f64());

    let l = json(&run(
        &disc,
        &with_syn(&["laps", "--last", "3", "-f", "json"]),
    ));
    assert_eq!(l["laps"].as_array().unwrap().len(), 3);

    let e = json(&run(
        &disc,
        &with_syn(&["events", "--since", "2", "--limit", "4", "-f", "json"]),
    ));
    let evs = e["events"].as_array().unwrap();
    assert_eq!(evs.len(), 4);
    assert!(evs.iter().all(|x| x["seq"].as_u64().unwrap() > 2));

    let snap = json(&run(&disc, &with_syn(&["snapshot", "-f", "json"])));
    assert_eq!(snap["frame"]["cars"].as_array().unwrap().len(), 12);
}

#[test]
fn any_value_can_be_selected_from_any_answer() {
    let (_d, disc) = tmp();
    let full = json(&run(&disc, &with_syn(&["standings", "-f", "json"])));
    let line = |args: &[&str]| {
        let o = run(&disc, &with_syn(args));
        assert!(o.status.success(), "{args:?}: {}", stderr(&o));
        stdout(&o)
    };
    // Text bare, numbers bare, the rest as JSON; `--select` implies JSON.
    assert_eq!(
        line(&["standings", "--select", "rows[0].car.driver"]),
        format!("{}\n", full["rows"][0]["car"]["driver"].as_str().unwrap())
    );
    assert_eq!(
        line(&["standings", "--select", "rows[-1].car.position"]),
        format!("{}\n", full["rows"].as_array().unwrap().len())
    );
    let v: serde_json::Value = serde_json::from_str(&line(&[
        "standings",
        "--select",
        "rows[*].car.number,class_only",
    ]))
    .unwrap();
    assert_eq!(v["class_only"], full["class_only"]);
    assert_eq!(
        v["rows[*].car.number"].as_array().unwrap().len(),
        full["rows"].as_array().unwrap().len()
    );
    let me: serde_json::Value = serde_json::from_str(&line(&[
        "standings",
        "--select",
        "rows[is_player=true].car",
    ]))
    .unwrap();
    assert_eq!(me["driver"], "You");

    // A value the answer does not have is null; a path that does not read is an error.
    assert_eq!(line(&["fuel", "--select", "fuel.nope"]), "null\n");
    let o = run(&disc, &with_syn(&["fuel", "--select", "fuel["]));
    assert_eq!(o.status.code(), Some(1), "{}", stdout(&o));
    assert!(stderr(&o).contains("not closed"), "{}", stderr(&o));
}

#[test]
fn any_car_in_detail() {
    let (_d, disc) = tmp();
    let ahead = json(&run(&disc, &with_syn(&["driver", "-f", "json"])));
    assert_eq!(ahead["car"]["position"], 3);
    assert_eq!(ahead["is_player"], false);
    assert!(ahead["to_you"]["gap_s"].as_f64().unwrap() > 0.0, "{ahead}");
    let by_number = json(&run(
        &disc,
        &with_syn(&[
            "driver",
            ahead["car"]["number"].as_str().unwrap(),
            "-f",
            "json",
        ]),
    ));
    assert_eq!(by_number["car"], ahead["car"]);
    let p3 = json(&run(&disc, &with_syn(&["driver", "p3", "-f", "json"])));
    assert_eq!(p3["car"], ahead["car"]);
    let behind = json(&run(&disc, &with_syn(&["driver", "behind", "-f", "json"])));
    assert_eq!(behind["car"]["position"], 5);

    let o = run(&disc, &with_syn(&["driver", "leader", "--laps", "3"]));
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stdout(&o).contains("P1"), "{}", stdout(&o));

    let o = run(&disc, &with_syn(&["driver", "999"]));
    assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    assert!(stderr(&o).contains("not found: car #999"), "{}", stderr(&o));
}

#[test]
fn text_forms_of_other_commands() {
    let (_d, disc) = tmp();
    let checks: &[(&[&str], &str)] = &[
        (&["standings", "--top", "3"], "standings:"),
        (&["gap"], "ahead: P3"),
        (&["fuel"], "L/lap (avg"),
        (&["strategy"], "tyres "),
        (
            &["live"],
            "
position 4 | in class
",
        ),
        (&["laps", "--last", "2"], "laps for #23 You"),
        (&["events", "--limit", "3"], "last_seq="),
        (&["snapshot"], "\"frame\""),
    ];
    for (args, want) in checks {
        let o = run(&disc, &with_syn(args));
        assert!(o.status.success(), "{args:?}: {}", stderr(&o));
        assert!(
            stdout(&o).contains(want),
            "{args:?} missing {want:?}:\n{}",
            stdout(&o)
        );
    }
}

#[test]
fn exit_codes() {
    let (_d, disc) = tmp();
    let o = run(&disc, &with_syn(&["gap", "--car", "999"]));
    assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    assert!(stderr(&o).contains("not found: car #999"));

    let o = run(&disc, &with_syn(&["laps", "--car", "999"]));
    assert_eq!(o.status.code(), Some(4));

    let o = run(&disc, &["brief", "--game", "replay"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("--file"));

    let o = run(&disc, &["rival", "12", "--server", "http://127.0.0.1:9"]);
    assert!(
        stderr(&o).contains("following a rival needs `vr serve` running"),
        "{}",
        stderr(&o)
    );
    let o = run(&disc, &["brief", "--server", "http://127.0.0.1:9"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("not reachable"), "{}", stderr(&o));

    // No server and no live iRacing session (CI, or sim not in a session).
    let o = run(&disc, &["brief"]);
    if o.status.success() {
        eprintln!("live iRacing session detected; skipping no-data assertion");
    } else {
        assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
        assert!(!stderr(&o).is_empty());
    }

    let o = run(&disc, &["bogus"]);
    assert_eq!(o.status.code(), Some(2), "clap usage error");
}

#[test]
fn record_then_query_replay() {
    let (d, disc) = tmp();
    let file = d.path().join("race.ndjson");
    let f = file.to_str().unwrap();
    let o = run(
        &disc,
        &[
            "record",
            "--out",
            f,
            "--hz",
            "2",
            "--game",
            "synthetic",
            "--speed",
            "0",
        ],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(stderr(&o).contains("recorded"), "{}", stderr(&o));
    let lines = std::fs::read_to_string(&file).unwrap().lines().count();
    assert!(lines > 3000, "{lines} frames at 2 Hz for a ~31 min race");

    // --file implies --game replay; the recorded game id is kept.
    let b = json(&run(
        &disc,
        &["brief", "--file", f, "--until", "600", "-f", "json"],
    ));
    assert_eq!(b["meta"]["source"], "replay");
    assert_eq!(b["meta"]["game"], "synthetic");
    assert_eq!(b["player"]["car"]["position"], 4);
    // Whole replay: the race is over.
    let b = json(&run(&disc, &["brief", "--file", f, "-f", "json"]));
    assert_eq!(b["session"]["phase"], "checkered");
    assert_eq!(b["meta"]["connected"], false);
}

#[test]
fn watch_in_process_streams_events() {
    let (_d, disc) = tmp();
    let o = run(&disc, &["watch", "--game", "synthetic", "--speed", "0"]);
    assert!(o.status.success(), "{}", stderr(&o));
    let out = stdout(&o);
    assert!(out.lines().count() > 20, "{out}");
    assert!(
        out.contains("pit in: you") && out.contains("chequered flag"),
        "{out}"
    );
    let o = run(
        &disc,
        &["watch", "--game", "synthetic", "--speed", "0", "-f", "json"],
    );
    let first: serde_json::Value =
        serde_json::from_str(stdout(&o).lines().next().unwrap()).unwrap();
    assert_eq!(first["type"], "session_changed");
}

struct ServeChild(Child);

impl Drop for ServeChild {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[test]
fn serve_then_query_through_discovery() {
    let (_d, disc) = tmp();
    let port = free_port().to_string();
    let child = vr(&disc)
        .args([
            "serve",
            "--game",
            "synthetic",
            "--speed",
            "0",
            "--port",
            &port,
            "--control-bypass",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let _guard = ServeChild(child);

    // Wait for the discovery file and for the (fast) race to finish.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        assert!(Instant::now() < deadline, "server did not come up");
        if disc.exists() {
            let o = run(&disc, &["brief", "-f", "json"]);
            if o.status.success() {
                let b: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
                if b["session"]["phase"] == "checkered" && b["meta"]["connected"] == false {
                    assert_eq!(b["meta"]["history"], true);
                    break;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let info: serde_json::Value = serde_json::from_slice(&std::fs::read(&disc).unwrap()).unwrap();
    assert_eq!(info["url"], format!("http://127.0.0.1:{port}"));
    assert_eq!(info["game"], "synthetic");
    // A game named: `vr wait` runs it here, not the server's finished race.
    let w = json(&run(
        &disc,
        &[
            "wait",
            "--when",
            "lap>=3",
            "-f",
            "json",
            "--game",
            "synthetic",
            "--speed",
            "0",
        ],
    ));
    assert_eq!(w["hit"]["value"], 3.0, "{w}");
    assert_eq!(w["meta"]["connected"], true, "{w}");

    // Explicit --server, every endpoint through the HTTP client.
    let url = format!("http://127.0.0.1:{port}");
    let srv = |args: &[&str]| {
        let mut v = vec!["--server", url.as_str()];
        v.extend_from_slice(args);
        run(&disc, &v)
    };
    let e = json(&srv(&["events", "--limit", "500", "-f", "json"]));
    assert!(e["events"].as_array().unwrap().len() > 20);
    assert!(
        json(&srv(&["standings", "--around", "1", "-f", "json"]))["rows"]
            .as_array()
            .unwrap()
            .len()
            >= 2
    );
    assert!(
        json(&srv(&["laps", "-f", "json"]))["laps"]
            .as_array()
            .unwrap()
            .len()
            == 10
    );
    assert!(json(&srv(&["fuel", "-f", "json"]))["fuel"].is_object());
    assert!(json(&srv(&["gap", "-f", "json"]))["nearby"].is_array());
    assert!(json(&srv(&["snapshot", "-f", "json"]))["frame"].is_object());
    for (cmd, field) in [
        ("car", "car"),
        ("setup", "setup"),
        ("handling", "mean"),
        ("info", "value"),
    ] {
        assert!(json(&srv(&[cmd, "-f", "json"]))[field].is_object(), "{cmd}");
    }
    let c = json(&srv(&["channels", "session", "-f", "json"]));
    assert_eq!(c["channels"][0]["name"], "SessionTime");
    let o = srv(&["info", "Nope"]);
    assert_eq!(o.status.code(), Some(4));

    // A second server is not needed.
    let o = run(&disc, &["serve", "--if-needed"]);
    assert!(o.status.success());
    assert!(stderr(&o).contains(&format!("already served by {url}")));
    // Demo races are not kept.
    assert_eq!(
        stdout(&run(&disc, &["sessions", "list"])),
        "no sessions
"
    );

    let o = srv(&["gap", "--car", "999"]);
    assert_eq!(o.status.code(), Some(4), "404 maps to not-found exit code");

    // A rival: none, named, asked about, let go.
    let o = srv(&["rival"]);
    assert_eq!(
        (stdout(&o).as_str(), o.status.code()),
        ("no rival followed\n", Some(3))
    );
    let named = json(&srv(&["rival", "leader", "-f", "json"]));
    assert_eq!(named["spec"], "leader");
    assert_eq!(named["car"]["position"], 1);
    assert_eq!(json(&srv(&["rival", "-f", "json"]))["car"], named["car"]);
    assert_eq!(srv(&["rival", "999"]).status.code(), Some(4));
    let o = srv(&["rival", "--off"]);
    assert_eq!(stdout(&o), "no rival followed\n");

    // VR_SERVER env var works too.
    let o = vr(&disc)
        .env("VR_SERVER", &url)
        .args(["brief"])
        .output()
        .unwrap();
    assert!(
        stdout(&o).starts_with("[synthetic synthetic"),
        "{}",
        stdout(&o)
    );

    // SQL over the race as it is, from the server.
    let q = json(&run(
        &disc,
        &["query", "select count(*) as n from now_cars", "-f", "json"],
    ));
    assert_eq!(q["columns"], serde_json::json!(["n"]));
    assert!(q["rows"][0][0].as_i64().unwrap() > 1, "{q}");
    let o = run(&disc, &["query", "select 7 as seven"]);
    assert_eq!(stdout(&o), "seven\n7\n");
    // All the two minutes the server keeps, not the default ten seconds.
    let q = json(&run(
        &disc,
        &[
            "query",
            "select min(ago_s), max(ago_s) from now_history",
            "-f",
            "json",
        ],
    ));
    assert_eq!(q["rows"][0][0], 0.0, "{q}");
    let oldest = q["rows"][0][1].as_f64().unwrap();
    assert!((119.0..=120.0).contains(&oldest), "{q}");
    // Commands go through the server, which was told to bypass asking.
    let o = run(&disc, &["control", "status"]);
    assert!(
        stdout(&o).starts_with("game: synthetic\n") && stdout(&o).contains("bypass (all auto)"),
        "{}",
        stdout(&o)
    );

    // Doctor sees the server.
    let d = json(&run(&disc, &["doctor", "-f", "json"]));
    assert_eq!(d["server"]["ok"], true, "{d}");
    assert!(
        d["server"]["detail"]
            .as_str()
            .unwrap()
            .contains("game synthetic")
    );
}

#[test]
fn doctor_without_server() {
    let (_d, disc) = tmp();
    let d = json(&run(&disc, &["doctor", "-f", "json"]));
    assert_eq!(d["server"]["ok"], false);
    assert!(
        d["hints"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h.as_str().unwrap().contains("vr serve"))
    );
    assert!(d["ac"]["ok"].is_boolean(), "{d}");
    let o = run(&disc, &["doctor"]);
    assert!(stdout(&o).contains("-- server:"), "{}", stdout(&o));
    assert!(stdout(&o).contains("ac:      "), "{}", stdout(&o));
    let o = vr(&disc)
        .env("VR_SERVER", "http://127.0.0.1:9")
        .args(["doctor"])
        .output()
        .unwrap();
    assert!(stdout(&o).contains("not reachable"), "{}", stdout(&o));
}

#[test]
fn skill_install_matches_repository_files() {
    let (d, disc) = tmp();
    let target = d.path().join("skills");
    let o = run(
        &disc,
        &["skill", "install", "--dir", target.to_str().unwrap()],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../skills/race-engineer");
    for rel in [
        "SKILL.md",
        "references/commands.md",
        "references/radio-style.md",
        "references/setup.md",
        "references/glossary.md",
    ] {
        let installed = std::fs::read_to_string(target.join("race-engineer").join(rel)).unwrap();
        let source = std::fs::read_to_string(repo.join(rel)).unwrap();
        assert_eq!(installed, source, "{rel}");
    }
    let o = run(&disc, &["skill", "show"]);
    assert!(
        stdout(&o).starts_with("---\nname: race-engineer\n"),
        "{}",
        stdout(&o)
    );
}

#[test]
fn skill_install_project_targets() {
    let (d, disc) = tmp();
    let o = vr(&disc)
        .current_dir(d.path())
        .args(["skill", "paths", "--project"])
        .output()
        .unwrap();
    assert!(stdout(&o).contains("not installed"));
    let o = vr(&disc)
        .current_dir(d.path())
        .args(["skill", "install", "--project", "--target", "codex"])
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(
        d.path()
            .join(".agents/skills/race-engineer/SKILL.md")
            .exists()
    );
    assert!(!d.path().join(".claude").exists());
    let o = vr(&disc)
        .current_dir(d.path())
        .args(["skill", "install", "--project"])
        .output()
        .unwrap();
    assert!(stdout(&o).contains("for claude") && stdout(&o).contains("for codex"));
    let o = vr(&disc)
        .current_dir(d.path())
        .args(["skill", "paths", "--project"])
        .output()
        .unwrap();
    assert_eq!(
        stdout(&o).matches("(installed)").count(),
        2,
        "{}",
        stdout(&o)
    );
}

#[test]
fn car_setup_handling_channels_and_info() {
    let (_d, disc) = tmp();
    let get = |args: &[&str]| json(&run(&disc, &with_syn(&[args, &["-f", "json"]].concat())));
    assert_eq!(get(&["car"])["car"]["controls"][0]["id"], "brake_bias");
    assert_eq!(get(&["setup"])["setup"]["name"], "baseline");
    assert_eq!(get(&["handling", "--last", "2"])["laps_sampled"], 2);
    let v = get(&["channels", "session", "time"]);
    assert_eq!(v["channels"][0]["name"], "SessionTime");
    assert_eq!(get(&["info", "WeekendInfo"])["value"]["TrackName"], "demo");
    let o = run(&disc, &with_syn(&["info", "Nope"]));
    assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    let text = stdout(&run(&disc, &with_syn(&["car"])));
    for want in [
        "car: GT3 Demo",
        "tyres:",
        "pit: open",
        "P2P/OTS: 200 left",
        "settings in the car: brake_bias 54 | traction_control 3",
    ] {
        assert!(text.contains(want), "missing {want:?}:\n{text}");
    }
    let text = stdout(&run(&disc, &with_syn(&["setup"])));
    assert!(text.contains("Chassis/Front:\n  ArbBlades: 3\n"), "{text}");
}

/// A kept session with the given id and lap times.
fn keep(dir: &Path, id: &str, started_ms: i64, laps: &[f64], wing: &str) {
    let laps: Vec<serde_json::Value> = laps
        .iter()
        .enumerate()
        .map(|(i, t)| {
            serde_json::json!({
                "lap": i + 1, "time_s": t, "fuel_used_l": 2.5, "pit": false,
                "caution": false, "position": 3, "session_time_s": 0.0
            })
        })
        .collect();
    let r = serde_json::json!({
        "id": id, "game": "iracing", "started_ms": started_ms, "updated_ms": started_ms,
        "duration_s": 600.0, "kind": "race", "track": "Spa", "car": "SF23", "player": null,
        "laps_completed": laps.len(), "laps": laps, "standings": [], "events": [],
        "fuel": null, "weather": null,
        "setup": { "name": "a.sto", "modified": false, "passed_tech": true,
                   "items": [{ "path": "Rear/Wing", "value": wing }] }
    });
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join(format!("{id}.json")), r.to_string()).unwrap();
}

#[test]
fn sessions_can_be_managed() {
    let (d, disc) = tmp();
    // Next to the discovery file, so that tests never see the real ones.
    let dir = d.path().join("sessions");
    let o = run(&disc, &["sessions", "dir"]);
    assert_eq!(Path::new(stdout(&o).trim()), dir);
    assert_eq!(stdout(&run(&disc, &["sessions", "list"])), "no sessions\n");
    keep(
        &dir,
        "20260101-000000-race-spa",
        1_767_225_600_000,
        &[120.0, 118.0],
        "7",
    );
    keep(
        &dir,
        "20260102-000000-race-spa",
        1_767_312_000_000,
        &[119.5, 117.25],
        "8",
    );

    let list = stdout(&run(&disc, &["sessions", "list"]));
    let lines: Vec<&str> = list.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines[0].starts_with("1. 20260102-000000-race-spa | 2026-01-02 00:00 UTC | race | Spa")
    );
    assert!(lines[0].contains("2 laps | best 1:57.250"), "{list}");
    let analysed = stdout(&run(&disc, &["sessions", "analyse"]));
    assert!(
        analysed.contains("nothing measured at the wheels"),
        "{analysed}"
    );
    let one = |args: &[&str]| stdout(&run(&disc, &[&["sessions", "list"], args].concat()));
    assert_eq!(one(&["--limit", "1"]).lines().count(), 1);
    assert_eq!(one(&["--track", "SPA"]).lines().count(), 2);
    assert_eq!(one(&["--track", "suzuka"]), "no sessions\n");
    assert_eq!(one(&["--car", "sf"]).lines().count(), 2);
    assert_eq!(one(&["--kind", "practice"]), "no sessions\n");

    let show = stdout(&run(&disc, &["sessions", "show", "2"]));
    assert!(
        show.contains("car: SF23 | duration 10m00s | fuel 2.50L/lap"),
        "{show}"
    );
    assert!(show.contains("  2: 1:58.000 | 2.50L"), "{show}");
    let cmp = stdout(&run(&disc, &["sessions", "compare", "20260101", "last"]));
    for want in [
        "best: 1:58.000 / 1:57.250 (B -0.750s)",
        "clean average: 1:59.000 / 1:58.375 (B -0.625s)",
        "  1: 2:00.000 / 1:59.500 (-0.500s)",
        "setup differences (A -> B):\n  Rear/Wing: 7 -> 8",
    ] {
        assert!(cmp.contains(want), "missing {want:?}:\n{cmp}");
    }
    let setup = stdout(&run(&disc, &["sessions", "setup", "last"]));
    assert_eq!(setup, "a.sto\n  Rear/Wing: 8\n");

    assert!(
        run(&disc, &["sessions", "note", "last", "good"])
            .status
            .success()
    );
    assert!(one(&["--limit", "1"]).trim_end().ends_with("| note: good"));
    let tagged = stdout(&run(
        &disc,
        &["sessions", "tag", "last", "--add", "Wet", "--add", "quali"],
    ));
    assert_eq!(tagged, "20260102-000000-race-spa: quali, wet\n");
    let none = stdout(&run(&disc, &["sessions", "tag", "20260101"]));
    assert!(
        none.starts_with("20260101-") && none.ends_with(": no tags\n"),
        "{none}"
    );
    let library = stdout(&run(&disc, &["lab", "library", "--tag", "wet"]));
    let lines: Vec<&str> = library.lines().collect();
    assert_eq!(lines.len(), 2, "{library}");
    assert!(
        lines[0].starts_with("1. 20260102-000000-race-spa | Spa"),
        "{library}"
    );
    assert!(
        lines[0].contains("| laps 2 | best 1:57.250 |")
            && lines[0].ends_with("(laps only) | tags: quali, wet | note: good"),
        "{library}"
    );
    assert!(lines[1].starts_with("1 sessions, "), "{library}");
    let o = run(&disc, &["lab", "stats", "last"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).contains("expected SESSION:LAP"),
        "{}",
        stderr(&o)
    );
    let o = run(&disc, &["lab", "laps", "nothing"]);
    assert_eq!(o.status.code(), Some(4), "not found");
    let sheet = stdout(&run(&disc, &["lab", "sheet", "last"]));
    assert_eq!(
        sheet,
        "20260102-000000-race-spa\n\
         lap 1 1:59.500 +2.250 | S -- -- -- | top -- min -- | full -- brake -- coast -- | fuel 2.50 | tyres -- | first\n\
         lap 2 1:57.250 +0.000 | S -- -- -- | top -- min -- | full -- brake -- coast -- | fuel 2.50 | tyres --\n\
         best 1:57.250 | best sectors -- -- -- | ideal -- | ideal by corner --\n",
        "laps without data show what their records tell"
    );
    // A column more: a lap without data has no figure; a corner the
    // track does not have is an error.
    let sheet = stdout(&run(
        &disc,
        &["lab", "sheet", "last", "--column", "speed_kmh:min"],
    ));
    assert!(
        sheet.ends_with("速度 最小 (km/h): 1 -- · 2 --\n"),
        "{sheet}"
    );
    let v = json(&run(
        &disc,
        &[
            "lab",
            "sheet",
            "last",
            "--column",
            "speed_kmh:max",
            "-f",
            "json",
        ],
    ));
    assert_eq!(v["columns"][0]["label"], "速度 最大");
    assert_eq!(v["columns"][0]["laps"][1], serde_json::json!([2, null]));
    assert_eq!(v["rows"].as_array().map(Vec::len), Some(2));
    let o = run(
        &disc,
        &["lab", "sheet", "last", "--column", "speed_kmh:min@T1"],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).contains("コーナー T1 はこのコースにありません"),
        "{}",
        stderr(&o)
    );
    let o = run(&disc, &["lab", "sheet", "last", "--column", "speed_kmh"]);
    assert_eq!(o.status.code(), Some(1));
    // The columns kept in the studio come too, once each; one of a corner
    // this track lacks is left out.
    std::fs::write(
        dir.join("columns.txt"),
        "# kept\nspeed_kmh:max\nspeed_kmh:min@T1\n",
    )
    .unwrap();
    let sheet = stdout(&run(
        &disc,
        &["lab", "sheet", "last", "--column", "speed_kmh:max"],
    ));
    assert_eq!(sheet.matches("速度 最大").count(), 1, "{sheet}");
    assert!(!sheet.contains("T1"), "{sheet}");
    std::fs::write(dir.join("columns.txt"), "bad\n").unwrap();
    let o = run(&disc, &["lab", "sheet", "last"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("columns.txt:1: "), "{}", stderr(&o));
    std::fs::remove_file(dir.join("columns.txt")).unwrap();
    // No column asked or kept: the sheet as it always is.
    let v = json(&run(&disc, &["lab", "sheet", "last", "-f", "json"]));
    assert_eq!(v.get("columns"), None, "{v}");
    let o = run(&disc, &["lab", "stats", "last:1", "--math", "bad"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).contains("bad: expected NAME = EXPRESSION"),
        "{}",
        stderr(&o)
    );
    // Kept expressions: added, replaced, forgotten, read by every command.
    assert_eq!(stdout(&run(&disc, &["lab", "math"])), "");
    assert!(!dir.join("math.txt").exists(), "a listing writes nothing");
    let kept = stdout(&run(
        &disc,
        &["lab", "math", "--add", "a=1", "--add", "b = a * 2"],
    ));
    assert_eq!(kept, "a = 1\nb = a * 2\n");
    let kept = stdout(&run(
        &disc,
        &["lab", "math", "--add", "a=3", "--remove", "b"],
    ));
    assert_eq!(kept, "a = 3\n");
    let kept = json(&run(&disc, &["lab", "math", "-f", "json"]));
    assert_eq!(kept, serde_json::json!(["a = 3"]));
    let o = run(&disc, &["lab", "math", "--add", "nope"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        stdout(&run(&disc, &["lab", "math"])),
        "a = 3\n",
        "unchanged"
    );
    // The driver's notes: added, listed in lap and track order with the
    // numbers --remove takes, forgotten.
    assert_eq!(stdout(&run(&disc, &["lab", "notes", "last"])), "no notes\n");
    let kept = stdout(&run(
        &disc,
        &[
            "lab",
            "notes",
            "last",
            "--add",
            "3 900 over 出口でリアが出る",
            "--add",
            "L2 120m アンダー",
        ],
    ));
    assert_eq!(
        kept,
        "1 L2 120 m アンダー\n2 L3 900 m オーバー 出口でリアが出る\n"
    );
    let o = run(&disc, &["lab", "notes", "last", "--remove", "3"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).contains("no note 3: there are 2"),
        "{}",
        stderr(&o)
    );
    let o = run(&disc, &["lab", "notes", "last", "--add", "3 x under"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).contains("距離が数ではありません: x"),
        "{}",
        stderr(&o)
    );
    let kept = json(&run(
        &disc,
        &["lab", "notes", "last", "--remove", "1", "-f", "json"],
    ));
    assert_eq!(
        kept,
        serde_json::json!([{"lap": 3, "at_m": 900.0, "tag": "over", "text": "出口でリアが出る"}])
    );
    let _ = run(&disc, &["lab", "notes", "last", "--remove", "1"]);
    assert_eq!(stdout(&run(&disc, &["lab", "notes", "last"])), "no notes\n");
    // The dashboard's answers: the catalog, and a check of an answer
    // that knows the kept expressions.
    let catalog = json(&run(&disc, &["lab", "board", "catalog"]));
    assert_eq!(catalog["catalogId"], "vr:telemetry/1");
    let answer = d.path().join("answer.txt");
    std::fs::write(
        &answer,
        "答え\n```a2ui\n{\"version\":\"1.0\",\"createSurface\":{\"surfaceId\":\"a\",\"metadata\":{\"title\":\"T1\"}}}\n\
         {\"version\":\"1.0\",\"updateComponents\":{\"surfaceId\":\"a\",\"components\":[{\"id\":\"root\",\"component\":\"LapGraph\",\"laps\":[\"best\"],\"channels\":[\"speed_kmh\",\"q\"]}]}}\n```\n",
    )
    .unwrap();
    let check = |args: &[&str]| run(&disc, &[&["lab", "board", "check"], args].concat());
    let o = check(&[answer.to_str().unwrap()]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        stderr(&o),
        "error: a/root: no channel q (vr lab channels)\n"
    );
    stdout(&run(&disc, &["lab", "math", "--add", "q = speed_kmh / 2"]));
    assert_eq!(
        stdout(&check(&[answer.to_str().unwrap()])),
        "ok: a (T1) 1 components\n"
    );
    let listed = json(&check(&[answer.to_str().unwrap(), "-f", "json"]));
    assert_eq!(
        listed,
        serde_json::json!([{"surface": "a", "title": "T1", "components": 1}])
    );
    // Against a session: the laps it names are there.
    let checked = |text: &str| {
        let f = d.path().join("laps.txt");
        std::fs::write(&f, text).unwrap();
        check(&[f.to_str().unwrap(), "--session", "last"])
    };
    let laps = |names: &str| {
        format!(
            "{{\"version\":\"1.0\",\"createSurface\":{{\"surfaceId\":\"a\"}}}}\n\
             {{\"version\":\"1.0\",\"updateComponents\":{{\"surfaceId\":\"a\",\"components\":[{{\"id\":\"root\",\"component\":\"TrackMap\",\"laps\":[{names}]}}]}}}}\n"
        )
    };
    let o = checked(&laps("\"best\",\"L1\",\"last:1\""));
    assert_eq!(
        String::from_utf8_lossy(&o.stdout),
        "ok: a (no title) 1 components\n",
        "{}",
        stderr(&o)
    );
    let o = checked(&laps("\"L99\",\"nope:1\",\"last:99\""));
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(
        stderr(&o),
        "error: a/root: L99: no such lap\na/root: nope:1: no such lap\na/root: last:99: no such lap\n"
    );
    let f = d.path().join("laps.txt");
    let o = check(&[f.to_str().unwrap(), "--session", "nope"]);
    assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    stdout(&run(&disc, &["lab", "math", "--remove", "q"]));
    assert_eq!(stdout(&run(&disc, &["lab", "math"])), "a = 3\n");
    std::fs::write(d.path().join("sessions").join("math.txt"), "bad\n").unwrap();
    let o = run(&disc, &["lab", "stats", "last:1"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).contains("math.txt:1: expected"),
        "{}",
        stderr(&o)
    );
    std::fs::remove_file(d.path().join("sessions").join("math.txt")).unwrap();
    let out = d.path().join("x.json");
    let o = run(
        &disc,
        &["sessions", "export", "last", "--out", out.to_str().unwrap()],
    );
    assert!(o.status.success());
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!(v["note"], "good");

    let o = run(&disc, &["sessions", "delete", "last"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("--yes"));
    assert_eq!(one(&[]).lines().count(), 2, "nothing was deleted");
    assert!(
        run(&disc, &["sessions", "delete", "last", "--yes"])
            .status
            .success()
    );
    assert_eq!(one(&[]).lines().count(), 1);
    let o = run(&disc, &["sessions", "show", "20270101"]);
    assert_eq!(o.status.code(), Some(4));
    let o = run(&disc, &["sessions", "import", "no-such.ibt"]);
    assert_eq!(o.status.code(), Some(1));
}

/// A stand-in for the game's UDP telemetry: answers the handshake and sends
/// the car until the test ends.
fn fake_ac_udp() -> std::net::SocketAddr {
    use vr_ac::layout::{HANDSHAKE_RESPONSE, RT_CAR_INFO, RT_LAP, Writer};
    let game = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = game.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut hello = Writer::new(&HANDSHAKE_RESPONSE);
        hello
            .text("carName", "ks_mazda_mx5_cup")
            .text("driverName", "Ada Lovelace")
            .i32("identifier", 4242)
            .text("trackName", "magione");
        let mut car = Writer::new(&RT_CAR_INFO);
        car.text("identifier", "a")
            .i32("size", 328)
            .f32("speed_Ms", 40.0)
            .i32("lapCount", 3)
            .i32("lastLap", 70_100)
            .i32("gear", 4)
            .f32("carPositionNormalized", 0.5);
        let mut lap = Writer::new(&RT_LAP);
        lap.i32("carIdentifierNumber", 2)
            .i32("lap", 3)
            .text("driverName", "Grace Hopper")
            .i32("time", 70_900);
        let mut buf = [0u8; 64];
        let mut subscribed = Vec::new();
        game.set_read_timeout(Some(Duration::from_millis(10)))
            .unwrap();
        loop {
            if let Ok((12, from)) = game.recv_from(&mut buf) {
                match i32::from_le_bytes(buf[8..12].try_into().unwrap()) {
                    0 => {
                        let _ = game.send_to(&hello.bytes, from);
                    }
                    1 => subscribed.push(from),
                    2 => {
                        let _ = game.send_to(&lap.bytes, from);
                    }
                    _ => subscribed.retain(|f| *f != from),
                }
            }
            for to in &subscribed {
                let _ = game.send_to(&car.bytes, *to);
            }
        }
    });
    addr
}

#[test]
fn assetto_corsa_over_udp() {
    let (_d, disc) = tmp();
    let host = fake_ac_udp().to_string();
    let o = run(
        &disc,
        &[
            "standings",
            "--game",
            "ac-udp",
            "--host",
            &host,
            "-f",
            "json",
        ],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let s = json(&o);
    assert_eq!(s["meta"]["game"], "ac", "{s}");
    assert_eq!(s["meta"]["source"], "oneshot");
    let text = run(&disc, &["brief", "--game", "ac-udp", "--host", &host]);
    assert!(text.status.success(), "{}", stderr(&text));
    assert!(
        stdout(&text).starts_with("[ac oneshot"),
        "{}",
        stdout(&text)
    );
    assert!(stdout(&text).contains("magione"), "{}", stdout(&text));
}

#[test]
fn assetto_corsa_without_the_game() {
    let (_d, disc) = tmp();
    let o = run(&disc, &["brief", "--game", "ac"]);
    if o.status.success() {
        eprintln!("live Assetto Corsa session detected; skipping no-data assertion");
        return;
    }
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    assert!(stderr(&o).contains("Assetto Corsa"), "{}", stderr(&o));
}

/// A stand-in for F1 25: sends a two-car race to `port` until the test ends.
fn fake_f1(port: u16) {
    use vr_f1::fake::{Car, Session};
    let mut ada = Car::new("Ada Lovelace", 4, 2);
    ada.lap = 4;
    ada.laps_ms = vec![91_000, 90_500, 90_250];
    ada.gap_to_leader_ms = 1_500;
    let mut grace = Car::new("Grace Hopper", 81, 1);
    grace.lap = 4;
    grace.laps_ms = vec![90_800, 90_100, 90_000];
    let s = Session::race(vec![ada, grace]);
    let game = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    std::thread::spawn(move || {
        loop {
            for p in s.packets() {
                let _ = game.send_to(&p, ("127.0.0.1", port));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

#[test]
fn f1_25_over_udp() {
    let (_d, disc) = tmp();
    // A port nobody listens on, for `vr` to take.
    let port = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    fake_f1(port);
    let host = format!("127.0.0.1:{port}");
    let o = run(
        &disc,
        &[
            "standings",
            "--game",
            "f1-25",
            "--host",
            &host,
            "-f",
            "json",
        ],
    );
    assert!(o.status.success(), "{}", stderr(&o));
    let s = json(&o);
    assert_eq!(s["meta"]["game"], "f1-25", "{s}");
    assert_eq!(s["meta"]["source"], "oneshot");
    assert_eq!(s["rows"].as_array().unwrap().len(), 2, "{s}");
    let text = run(&disc, &["brief", "--game", "f1-25", "--host", &host]);
    assert!(text.status.success(), "{}", stderr(&text));
    let out = stdout(&text);
    assert!(out.starts_with("[f1-25 oneshot"), "{out}");
    assert!(out.contains("Suzuka"), "{out}");
}

#[test]
fn f1_25_without_the_game() {
    let (_d, disc) = tmp();
    let port = std::net::UdpSocket::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let host = format!("127.0.0.1:{port}");
    let o = run(&disc, &["brief", "--game", "f1-25", "--host", &host]);
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
}

#[test]
fn every_question_is_a_tool_of_an_mcp_server() {
    use std::io::Write;
    let (_d, disc) = tmp();
    let mut child = vr(&disc)
        .args([
            "mcp",
            "--game",
            "synthetic",
            "--until",
            "400",
            "--speed",
            "0",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let requests = [
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                           "params": {"protocolVersion": "2025-06-18"}}),
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                           "params": {"name": "driver",
                                      "arguments": {"car": "leader", "select": "car.position"}}}),
        serde_json::json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
                           "params": {"name": "gap", "arguments": {"car": "999"}}}),
    ];
    let mut stdin = child.stdin.take().unwrap();
    for r in &requests {
        writeln!(stdin, "{r}").unwrap();
    }
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let answers: Vec<serde_json::Value> = stdout(&out)
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(answers.len(), 4, "{answers:?}");
    assert_eq!(answers[0]["result"]["serverInfo"]["name"], "vibe-racing");
    let names: Vec<&str> = answers[1]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    for want in ["brief", "driver", "query", "sessions_corners", "channels"] {
        assert!(names.contains(&want), "{want} missing: {names:?}");
    }
    for not in ["serve", "record", "mcp", "skill_install", "sessions_delete"] {
        assert!(!names.contains(&not), "{not} is not a question");
    }
    assert_eq!(
        answers[2]["result"],
        serde_json::json!({"content": [{"type": "text", "text": "1\n"}], "isError": false})
    );
    assert_eq!(answers[3]["result"]["isError"], true);
    let text = answers[3]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("not found: car #999"), "{text}");
}

#[test]
fn the_game_is_told_under_the_capabilities() {
    let (d, disc) = tmp();
    let policy = d.path().join("control.json");
    std::fs::write(
        &policy,
        r#"{"grants": {"pit.fuel": {"mode": "auto", "max": 60}, "record": "deny"}}"#,
    )
    .unwrap();
    let ctl = |args: &[&str]| {
        vr(&disc)
            .env("VR_CONTROL", &policy)
            .args(["control"])
            .args(args)
            .args(["--game", "synthetic"])
            .output()
            .unwrap()
    };
    let o = ctl(&["pit", "fuel", "30"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(stdout(&o), "done: fuel 30 L at the stop\n");
    // To the finish: the demo car has more than enough, so nothing to add.
    let o = ctl(&["pit", "fuel", "--to-finish", "--dry-run"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(stdout(&o), "would: fuel 0 L at the stop\n");
    let o = ctl(&["pit", "fuel", "5", "--to-finish"]);
    assert!(!o.status.success());
    assert!(stderr(&o).contains("cannot be used with"), "{}", stderr(&o));
    let o = ctl(&["pit", "tyres", "rear", "--kpa", "170", "-f", "json"]);
    assert_eq!(
        json(&o),
        serde_json::json!({"capability": "pit.tyres", "done": true, "detail": "change LR RR at 170 kPa"})
    );
    let o = ctl(&["pit", "fuel", "61"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("outside"), "{}", stderr(&o));
    let o = ctl(&["record"]);
    assert!(stderr(&o).contains("`record` is denied"), "{}", stderr(&o));
    let o = ctl(&["chat", "box", "now"]);
    assert!(stderr(&o).contains("--yes"), "{}", stderr(&o));
    let o = ctl(&["chat", "box", "now", "--yes"]);
    assert_eq!(stdout(&o), "done: chat: box now\n");
    let o = ctl(&["pit", "tyres", "middle"]);
    assert!(stderr(&o).contains("unknown tyre"), "{}", stderr(&o));
    let o = ctl(&["status"]);
    assert!(
        stdout(&o).starts_with("game: synthetic\n"),
        "{}",
        stdout(&o)
    );
    assert!(
        stdout(&o).contains("  pit.fuel: Auto (..60)\n"),
        "{}",
        stdout(&o)
    );
    let o = ctl(&["pit", "fuel", "--select", "detail"]);
    assert_eq!(stdout(&o), "fuel at the stop\n");
}

#[test]
fn a_setup_is_put_among_the_cars_for_the_garage() {
    let (d, disc) = tmp();
    let setups = d.path().join("setups");
    let file = d.path().join("sprint.sto");
    std::fs::write(&file, "sprint").unwrap();
    let ctl = |args: &[&str]| {
        vr(&disc)
            .env("VR_CONTROL", d.path().join("none.json"))
            .env("VR_SYNTH_SETUPS", &setups)
            .args(["control"])
            .args(args)
            .args(["--game", "synthetic"])
            .output()
            .unwrap()
    };
    let o = ctl(&["setup", "list"]);
    assert_eq!(
        stdout(&o),
        format!("synthetic setups in {}\n(none)\n", setups.display())
    );
    let o = ctl(&[
        "setup",
        "install",
        file.to_str().unwrap(),
        "--name",
        "vr/s.sto",
    ]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert_eq!(
        stdout(&o),
        format!(
            "done: setup put in {}\n",
            setups.join("vr").join("s.sto").display()
        )
    );
    let o = ctl(&[
        "setup",
        "install",
        file.to_str().unwrap(),
        "--name",
        "vr/s.sto",
    ]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("never overwritten"), "{}", stderr(&o));
    let o = ctl(&["setup", "list", "--select", "files[*].name"]);
    assert_eq!(stdout(&o), "[\"vr/s.sto\"]\n");
    let o = ctl(&["status"]);
    assert!(stdout(&o).contains("setup.install"), "{}", stdout(&o));
}

#[test]
fn wait_for_a_value_an_event_or_the_time() {
    let (_d, disc) = tmp();
    let fast = ["--game", "synthetic", "--speed", "0"];
    let mut args = vec!["wait", "--when", "lap>=3", "-f", "json"];
    args.extend(fast);
    let w = json(&run(&disc, &args));
    assert_eq!(w["hit"]["by"], "value", "{w}");
    assert_eq!(w["hit"]["condition"], "lap>=3");
    assert_eq!(w["hit"]["value"], 3.0);
    assert_eq!(w["timed_out"], false);

    let mut args = vec!["wait", "--event", "flag_raised,lap_completed", "-f", "json"];
    args.extend(fast);
    let w = json(&run(&disc, &args));
    assert_eq!(w["hit"]["by"], "event", "{w}");
    let kind = w["hit"]["event"]["type"].as_str().unwrap();
    assert!(["flag", "lap_completed"].contains(&kind), "{w}");

    // Real time: nothing comes in 0.3 s.
    let o = run(
        &disc,
        &[
            "wait",
            "--when",
            "lap>=99",
            "--timeout",
            "0.3",
            "--game",
            "synthetic",
        ],
    );
    assert_eq!(o.status.code(), Some(3), "{}", stderr(&o));
    assert!(
        stdout(&o).starts_with("timed out after 0 s"),
        "{}",
        stdout(&o)
    );

    let o = run(&disc, &["wait", "--game", "synthetic"]);
    assert!(!o.status.success());
    assert!(
        stderr(&o).contains("nothing to wait for: give --event and/or --when"),
        "{}",
        stderr(&o)
    );
    let o = run(&disc, &["wait", "--when", "lap", "--game", "synthetic"]);
    assert!(stderr(&o).contains("no comparison"), "{}", stderr(&o));
}

/// `vr bind` with its profiles and the games' Documents in a temp dir.
fn bind(d: &Path, args: &[&str]) -> Output {
    let mut c = vr(&d.join("server.json"));
    c.env("VR_BINDINGS", d.join("bindings"))
        .env("VR_DOCUMENTS", d.join("docs"))
        .arg("bind")
        .args(args);
    c.output().expect("run vr")
}

#[test]
fn one_button_profile_goes_into_every_game() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    let ac = p.join("docs/Assetto Corsa/cfg/controls.ini");
    let acc = p.join("docs/Assetto Corsa Competizione/Config/controls.json");
    std::fs::create_dir_all(ac.parent().unwrap()).unwrap();
    std::fs::create_dir_all(acc.parent().unwrap()).unwrap();
    let ac_text = "[HEADER]\r\nINPUT_METHOD=WHEEL\r\n[CONTROLLERS]\r\nCON0=Simucube 2 Pro\r\nPGUID0=0D6016D0-0000-0000-0000-504944564944\r\n[STEER]\r\nJOY=0\r\nAXLE=0\r\n[GEARUP]\r\nJOY=0\r\nBUTTON=4\r\n[GEARDN]\r\nJOY=0\r\nBUTTON=5\r\n[ACTION_HORN]\r\nJOY=0\r\nBUTTON=9\r\n";
    std::fs::write(&ac, ac_text).unwrap();
    let acc_json = serde_json::json!({
        "commandDevices": [{
            "productName": "Simucube 2 Pro",
            "productId": "224401104-0-0-00807368867368",
            "instanceGuid": "{23AE8D30-908A-11EA-8002-444553540000}",
            "raceCommandButtonList": [],
            "raceCommandAxisList": []
        }]
    });
    // Kunos writes its JSON as UTF-16.
    let mut bytes = vec![0xFF, 0xFE];
    for u in acc_json.to_string().encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&acc, &bytes).unwrap();

    let o = bind(p, &["show", "--profile", "gt3"]);
    assert_eq!(o.status.code(), Some(4), "{}", stderr(&o));
    assert_eq!(stderr(&o), "プロファイル gt3 が無い\n");
    let o = bind(p, &["list"]);
    assert_eq!(stdout(&o), "プロファイルなし\n");
    let o = bind(p, &["apply", "--profile", "gt3"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("プロファイル gt3 が無い（vr bind import か vr bind set で作る）"));

    let games = json(&bind(p, &["games", "-f", "json"]));
    let rows: Vec<(String, String, bool)> = games
        .as_array()
        .unwrap()
        .iter()
        .map(|g| {
            (
                g["game"].as_str().unwrap().to_string(),
                g["mode"].as_str().unwrap().to_string(),
                g["found"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            ("ac".into(), "write".into(), true),
            ("acc".into(), "write".into(), true),
            ("evo".into(), "guide".into(), false),
            ("iracing".into(), "guide".into(), false),
            ("f1".into(), "guide".into(), false),
        ]
    );
    let text = stdout(&bind(p, &["games"]));
    assert!(text.starts_with("ac       Assetto Corsa"), "{text}");
    assert!(
        text.contains("iracing  iRacing                      手順を表示\n"),
        "{text}"
    );

    // From the game already set up.
    let o = bind(p, &["import", "ac", "--profile", "gt3", "-f", "json"]);
    let imported = json(&o);
    assert_eq!(
        imported["profile"]["buttons"],
        serde_json::json!({"gear_up": "simucube-2-pro:5", "gear_down": "simucube-2-pro:6", "horn": "simucube-2-pro:10"})
    );
    assert_eq!(imported["skipped"], serde_json::json!([]));
    let o = bind(p, &["import", "ac", "--profile", "gt3"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        stderr(&o).contains("プロファイル gt3 はもうある"),
        "{}",
        stderr(&o)
    );
    let o = bind(p, &["import", "ac", "--profile", "gt3", "--force"]);
    assert!(o.status.success(), "{}", stderr(&o));
    assert!(
        stdout(&o)
            .starts_with("プロファイル gt3\nデバイス simucube-2-pro: Simucube 2 Pro [16D0:0D60]\n"),
        "{}",
        stdout(&o)
    );
    let o = bind(p, &["import", "iracing", "--profile", "x"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("iRacing の割り当てはファイルから読めない"));

    // Then a few more.
    let o = bind(p, &["set", "tc_up", "simucube-2-pro:7", "--profile", "gt3"]);
    assert!(
        stdout(&o).contains("  tc_up            simucube-2-pro:7 TC +\n"),
        "{}",
        stdout(&o)
    );
    let o = bind(p, &["set", "tc_up", "wheel:0", "--profile", "gt3"]);
    assert_eq!(o.status.code(), Some(1));
    let o = bind(p, &["unset", "horn", "--profile", "gt3", "-f", "json"]);
    assert_eq!(json(&o)["buttons"].get("horn"), None);
    let o = bind(p, &["unset", "horn", "--profile", "nobody"]);
    assert_eq!(o.status.code(), Some(1));
    let o = bind(
        p,
        &[
            "device",
            "box",
            "--name",
            "DSD",
            "--usb",
            "04D8:8A3D",
            "--profile",
            "gt3",
            "-f",
            "json",
        ],
    );
    assert_eq!(
        json(&o)["devices"][1],
        serde_json::json!({"id": "box", "name": "DSD", "usb": "04D8:8A3D"})
    );
    let o = bind(
        p,
        &[
            "device",
            "box",
            "--name",
            "DSD Box",
            "--profile",
            "gt3",
            "-f",
            "json",
        ],
    );
    assert_eq!(
        json(&o)["devices"][1],
        serde_json::json!({"id": "box", "name": "DSD Box", "usb": "04D8:8A3D"})
    );
    let o = bind(p, &["device", "a b", "--name", "x", "--profile", "gt3"]);
    assert_eq!(o.status.code(), Some(1));
    let o = bind(
        p,
        &[
            "device",
            "box",
            "--name",
            "x",
            "--usb",
            "nope",
            "--profile",
            "gt3",
        ],
    );
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(stdout(&bind(p, &["list"])), "gt3\n");
    assert_eq!(
        json(&bind(p, &["list", "-f", "json"])),
        serde_json::json!(["gt3"])
    );
    let kept: serde_json::Value =
        serde_json::from_slice(&std::fs::read(p.join("bindings/gt3.json")).unwrap()).unwrap();
    assert_eq!(
        json(&bind(p, &["show", "--profile", "gt3", "-f", "json"])),
        kept
    );
    assert!(stdout(&bind(p, &["show", "--profile", "gt3"])).starts_with("プロファイル gt3\n"));

    // A look first: nothing is written.
    let dry = json(&bind(
        p,
        &["apply", "--profile", "gt3", "--dry-run", "-f", "json"],
    ));
    assert_eq!(dry[0]["written"], false);
    assert_eq!(
        dry[0]["changes"],
        serde_json::json!([{"what": "tc_up", "from": null, "to": "simucube-2-pro:7"}])
    );
    assert_eq!(std::fs::read_to_string(&ac).unwrap(), ac_text);
    assert_eq!(std::fs::read(&acc).unwrap(), bytes);
    let o = bind(p, &["apply", "--profile", "gt3", "--dry-run"]);
    assert!(
        stdout(&o).contains("Assetto Corsa: 1 件書き換える予定\n  tc_up なし → simucube-2-pro:7\n"),
        "{}",
        stdout(&o)
    );

    // Then every game.
    let done = json(&bind(p, &["apply", "--profile", "gt3", "-f", "json"]));
    assert_eq!(done[0]["written"], true);
    assert_eq!(done[1]["written"], true);
    assert_eq!(
        done[1]["changes"].as_array().unwrap().len(),
        4,
        "{}",
        done[1]
    );
    assert_eq!(done[2]["steps"][0]["menu"], "Steering");
    assert_eq!(
        done[3]["steps"][1],
        serde_json::json!({"what": "gear_up", "menu": "Shift Up", "press": "Simucube 2 Pro のボタン 5"})
    );
    assert_eq!(done[4]["file"], serde_json::Value::Null);
    let backup = done[0]["backup"].as_str().unwrap();
    assert_eq!(std::fs::read_to_string(backup).unwrap(), ac_text);
    assert!(
        std::fs::read_to_string(&ac)
            .unwrap()
            .contains("[TCUP]\r\nJOY=0\r\nBUTTON=6\r\n")
    );
    let written = std::fs::read(&acc).unwrap();
    assert_eq!(&written[..2], &[0xFF, 0xFE], "stays UTF-16");
    let o = bind(p, &["apply", "ac", "acc", "--profile", "gt3"]);
    assert_eq!(
        stdout(&o),
        "Assetto Corsa: 変更なし\nAssetto Corsa Competizione: 変更なし\n"
    );
    let o = bind(
        p,
        &["apply", "ac", "acc", "--profile", "gt3", "--file", "x.ini"],
    );
    assert_eq!(o.status.code(), Some(1));
    assert!(stderr(&o).contains("--file はゲームを 1 つだけ指定したとき"));
    let other = p.join("other.ini");
    std::fs::write(&other, ac_text).unwrap();
    let one = json(&bind(
        p,
        &[
            "apply",
            "ac",
            "--profile",
            "gt3",
            "--file",
            other.to_str().unwrap(),
            "-f",
            "json",
        ],
    ));
    assert_eq!(one.as_array().unwrap().len(), 1);
    assert_eq!(one[0]["written"], true);
}
