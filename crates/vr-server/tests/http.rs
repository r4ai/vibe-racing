use std::io::BufRead;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use tokio::sync::broadcast;
use vr_core::{Capabilities, SourceError, TelemetrySource};
use vr_engine::*;
use vr_replay::{SynthConfig, SynthSource};
use vr_server::*;

fn synth_factory(laps: i32) -> vr_core::SourceFactory {
    Box::new(move || {
        Ok(Box::new(SynthSource::new(
            SynthConfig {
                laps,
                ..Default::default()
            },
            0.0,
        )) as Box<dyn TelemetrySource>)
    })
}

fn new_state() -> SharedState {
    Arc::new(RwLock::new(RaceState::new(
        "synthetic",
        SourceKind::Synthetic,
        Capabilities::default(),
    )))
}

/// Run the collector over a short synthetic race to completion.
fn collected(record: Option<std::path::PathBuf>) -> (SharedState, Vec<Event>) {
    let state = new_state();
    let (tx, mut rx) = broadcast::channel(10_000);
    let cfg = CollectorConfig {
        record: record.map(|p| (p, 0.0)),
        ..Default::default()
    };
    let h = spawn_collector(
        synth_factory(3),
        state.clone(),
        tx,
        cfg,
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    h.join().unwrap();
    let mut events = Vec::new();
    while let Ok(e) = rx.try_recv() {
        events.push(e);
    }
    (state, events)
}

struct Server {
    url: String,
    tx: broadcast::Sender<Event>,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Server {
    fn start(state: SharedState) -> Self {
        Self::start_with(state, None)
    }

    fn start_with(state: SharedState, sessions: Option<SessionStore>) -> Self {
        Self::start_full(state, sessions, Default::default())
    }

    fn start_full(
        state: SharedState,
        sessions: Option<SessionStore>,
        control: vr_server::control::Control,
    ) -> Self {
        let (tx, _) = broadcast::channel(64);
        let app = AppState {
            state,
            events: tx.clone(),
            sessions,
            control: Arc::new(std::sync::Mutex::new(control)),
        };
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel::<()>();
        let (addr_tx, addr_rx) = std::sync::mpsc::channel::<SocketAddr>();
        let thread = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(serve(
                app,
                "127.0.0.1:0".parse().unwrap(),
                async {
                    let _ = stop_rx.await;
                },
                move |a| addr_tx.send(a).unwrap(),
            ))
            .unwrap();
        });
        let addr = addr_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        Self {
            url: format!("http://{addr}"),
            tx,
            stop: Some(stop_tx),
            thread: Some(thread),
        }
    }

    fn get(&self, path: &str) -> (u16, serde_json::Value) {
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .into();
        let mut r = agent.get(format!("{}{}", self.url, path)).call().unwrap();
        let code = r.status().as_u16();
        (code, r.body_mut().read_json().unwrap())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[test]
fn collector_ingests_whole_race_and_records() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("rec.ndjson");
    let (state, events) = collected(Some(path.clone()));
    let st = state.read().unwrap();
    assert!(!st.meta().connected, "finite stream ends disconnected");
    assert_eq!(st.meta().game, "synthetic");
    assert_eq!(
        st.meta().capabilities,
        Capabilities::ALL,
        "taken from the opened source"
    );
    assert!(st.frames_ingested() > 2500);
    // Every event produced was broadcast, in order.
    assert_eq!(events.len() as u64, st.event_log().last_seq());
    assert!(events.windows(2).all(|w| w[0].seq + 1 == w[1].seq));
    let lines = std::fs::read_to_string(&path).unwrap().lines().count() as u64;
    assert_eq!(lines, st.frames_ingested());
}

#[test]
fn collector_retries_until_game_appears_then_stops() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let a = attempts.clone();
    let factory: vr_core::SourceFactory = Box::new(move || {
        if a.fetch_add(1, Ordering::SeqCst) < 2 {
            Err(SourceError::NotRunning("not yet".into()))
        } else {
            Ok(Box::new(SynthSource::new(
                SynthConfig {
                    laps: 1,
                    cars: 2,
                    ..Default::default()
                },
                0.0,
            )) as Box<dyn TelemetrySource>)
        }
    });
    let state = new_state();
    let (tx, _) = broadcast::channel(16);
    let cfg = CollectorConfig {
        retry_delay: Duration::from_millis(250),
        ..Default::default()
    };
    let t0 = Instant::now();
    spawn_collector(
        factory,
        state.clone(),
        tx,
        cfg,
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap()
    .join()
    .unwrap();
    assert_eq!(attempts.load(Ordering::SeqCst), 3);
    assert!(
        t0.elapsed() >= Duration::from_millis(500),
        "two retry delays: {:?}",
        t0.elapsed()
    );
    assert!(state.read().unwrap().frames_ingested() > 0);
}

#[test]
fn collector_gives_up_on_unsupported_and_honours_stop() {
    let state = new_state();
    let (tx, _) = broadcast::channel(16);
    let f: vr_core::SourceFactory = Box::new(|| Err(SourceError::Unsupported("nope".into())));
    let t0 = Instant::now();
    spawn_collector(
        f,
        state.clone(),
        tx.clone(),
        CollectorConfig::default(),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap()
    .join()
    .unwrap();
    assert!(t0.elapsed() < Duration::from_secs(1));

    let stop = Arc::new(AtomicBool::new(false));
    let f: vr_core::SourceFactory = Box::new(|| Err(SourceError::NotRunning("waiting".into())));
    let h = spawn_collector(f, state, tx, CollectorConfig::default(), stop.clone()).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    stop.store(true, Ordering::Relaxed);
    let t0 = Instant::now();
    h.join().unwrap();
    assert!(
        t0.elapsed() < Duration::from_secs(1),
        "stop interrupts the retry sleep"
    );
}

#[test]
fn http_endpoints_serve_race_api() {
    let (state, _) = collected(None);
    let s = Server::start(state.clone());

    let (code, h) = s.get("/v1/health");
    assert_eq!(code, 200);
    assert_eq!(h["ok"], true);
    assert_eq!(h["pid"], std::process::id());
    assert_eq!(h["game"], "synthetic");
    assert!(h["frames"].as_u64().unwrap() > 0);

    let (code, b) = s.get("/v1/brief");
    assert_eq!(code, 200);
    let b: Brief = serde_json::from_value(b).unwrap();
    assert_eq!(
        b,
        state
            .brief()
            .unwrap_or_else(|_| unreachable!())
            .clone_with_age(b.meta.age_ms)
    );

    let (_, v) = s.get("/v1/standings?top=2");
    assert_eq!(v["rows"].as_array().unwrap().len(), 2);
    let (_, v) = s.get("/v1/standings?around=1&class_only=false");
    assert_eq!(v["rows"].as_array().unwrap().len(), 3);
    assert_eq!(v["class_only"], false);

    let (_, v) = s.get("/v1/laps?last=2");
    assert_eq!(v["laps"].as_array().unwrap().len(), 2);
    let (_, v) = s.get("/v1/sectors?car=16");
    assert_eq!(v["rows"][1]["role"], "asked");
    let (_, v) = s.get("/v1/fuel");
    assert!(v["fuel"]["fuel_l"].as_f64().is_some());
    let (_, v) = s.get("/v1/events?since=3&limit=2");
    let evs = v["events"].as_array().unwrap();
    assert_eq!(evs.len(), 2);
    assert!(evs.iter().all(|e| e["seq"].as_u64().unwrap() > 3));
    let (_, v) = s.get("/v1/car");
    assert_eq!(v["car"]["controls"][0]["id"], "brake_bias");
    let (_, v) = s.get("/v1/setup");
    assert_eq!(v["setup"]["name"], "baseline");
    let (_, v) = s.get("/v1/handling?last=2");
    assert_eq!(v["laps_sampled"], 2);
    let (_, v) = s.get("/v1/channels?filter=session%20TIME");
    assert_eq!(v["channels"][0]["name"], "SessionTime");
    let (_, v) = s.get("/v1/channels?filter=nope");
    assert_eq!(
        (v["total"].clone(), v["channels"].clone()),
        (1.into(), serde_json::json!([]))
    );
    let (_, v) = s.get("/v1/info?path=WeekendInfo/TrackName");
    assert_eq!(v["value"], "demo");
    let (code, _) = s.get("/v1/info?path=Nope");
    assert_eq!(code, 404);
    let (_, v) = s.get("/v1/snapshot");
    assert_eq!(v["frame"]["game"], "synthetic");

    let leader = state
        .standings(&StandingsParams {
            top: Some(1),
            ..Default::default()
        })
        .unwrap()
        .rows[0]
        .car
        .number
        .clone();
    let (code, v) = s.get(&format!("/v1/gaps?car={leader}&window_s=5"));
    assert_eq!(code, 200, "{v}");
    assert!(v["target"].is_object());

    let (code, v) = s.get("/v1/gaps?car=999");
    assert_eq!(code, 404);
    assert_eq!(v["kind"], "not_found");
    let (code, v) = s.get("/v1/laps?car=999");
    assert_eq!(code, 404);
    assert!(v["error"].as_str().unwrap().contains("#999"));
}

#[test]
fn past_sessions_have_a_page() {
    let (state, _) = collected(None);
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let id = store
        .save(SessionRecord::of(&state.read().unwrap()).unwrap())
        .unwrap();
    let s = Server::start_with(state.clone(), Some(store));
    let (code, v) = s.get("/v1/sessions");
    assert_eq!(code, 200);
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["id"], id);
    assert_eq!(v[0]["laps_completed"], 3);
    let (_, v) = s.get(&format!("/v1/sessions/{id}"));
    assert_eq!(v["laps"].as_array().unwrap().len(), 3);
    assert_eq!(s.get("/v1/sessions/nope").0, 404);
    let mut page = ureq::get(format!("{}/", s.url)).call().unwrap();
    assert!(
        page.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    let html = page.body_mut().read_to_string().unwrap();
    assert!(html.contains("過去のセッション"));
    assert!(!html.contains("innerHTML"), "names are shown as text only");

    let none = Server::start(state);
    assert_eq!(none.get("/v1/sessions").0, 404);
}

#[test]
fn laps_of_past_sessions() {
    let (state, _) = collected(None);
    let dir = tempfile::tempdir().unwrap();
    let store = SessionStore::new(dir.path());
    let id = store
        .save(SessionRecord::of(&state.read().unwrap()).unwrap())
        .unwrap();
    let frames = vr_replay::synth_frames(
        vr_replay::SynthConfig {
            laps: 3,
            balance: Some(Default::default()),
            ..Default::default()
        },
        None,
    );
    let mut st = RaceState::new("synthetic", SourceKind::Replay, Capabilities::ALL);
    frames.into_iter().for_each(|f| st.ingest(f));
    for lap in st.take_traces() {
        store.save_trace(&id, &lap).unwrap();
    }
    let s = Server::start_with(state, Some(store));
    let (code, v) = s.get(&format!("/v1/sessions/{id}/analysis"));
    assert_eq!((code, &v["session"]), (200, &id.clone().into()));
    assert!(v["findings"].is_array() && v["chassis"].is_null());
    assert_eq!(s.get("/v1/sessions/nope/analysis").0, 404);
    let (code, v) = s.get(&format!("/v1/sessions/{id}/laps"));
    assert_eq!((code, v.as_array().unwrap().len()), (200, 3));
    assert_eq!((&v[1]["lap"], &v[1]["pit"]), (&2.into(), &false.into()));
    let (_, v) = s.get(&format!("/v1/sessions/{id}/laps/2"));
    assert_eq!(v["speed"].as_array().unwrap().len(), TRACE_POINTS);
    // A steady speed: no corners.
    let compare = format!("/v1/sessions/{id}/laps/2/compare?lap=3");
    assert_eq!(s.get(&compare), (200, serde_json::json!([])));
    assert_eq!(s.get(&format!("{compare}&session={id}")).0, 200);
    for missing in [
        "laps/9",
        "laps/2/compare?lap=9",
        "laps/2/compare?lap=3&session=nope",
    ] {
        assert_eq!(s.get(&format!("/v1/sessions/{id}/{missing}")).0, 404);
    }
    assert_eq!(
        s.get("/v1/sessions/nope/laps"),
        (200, serde_json::json!([]))
    );
}

#[test]
fn any_answer_can_be_narrowed_to_the_values_asked() {
    let (state, _) = collected(None);
    let s = Server::start(state.clone());
    let full = state.standings(&StandingsParams::default()).unwrap();

    let (code, v) = s.get("/v1/standings?select=rows%5B0%5D.car.number");
    assert_eq!(code, 200, "{v}");
    assert_eq!(v, serde_json::json!(full.rows[0].car.number));
    let (_, v) = s.get("/v1/standings?select=rows%5B0%5D.car.number,class_only");
    assert_eq!(
        v,
        serde_json::json!({
            "rows[0].car.number": full.rows[0].car.number,
            "class_only": full.class_only,
        })
    );
    // An empty selection is the whole answer.
    let (_, v) = s.get("/v1/standings?select=");
    assert_eq!(v["rows"].as_array().unwrap().len(), full.rows.len());

    let (code, v) = s.get("/v1/brief?select=nope.deeper");
    assert_eq!((code, v), (200, serde_json::Value::Null));
    let (code, v) = s.get("/v1/brief?select=rows%5B");
    assert_eq!(code, 400, "{v}");
    assert_eq!(v["kind"], "bad_request");
    // Errors stay errors.
    let (code, v) = s.get("/v1/gaps?car=999&select=target");
    assert_eq!((code, v["kind"].as_str()), (404, Some("not_found")));
}

#[test]
fn any_car_can_be_asked_about_in_detail() {
    let (state, _) = collected(None);
    let s = Server::start(state.clone());
    let leader = state
        .standings(&StandingsParams {
            top: Some(1),
            ..Default::default()
        })
        .unwrap()
        .rows[0]
        .car
        .clone();

    let (code, v) = s.get("/v1/driver?car=leader&laps=3");
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["car"]["number"], leader.number.as_str());
    assert_eq!(v["car"]["position"], 1);
    let (_, by_number) = s.get(&format!("/v1/driver?car={}", leader.number));
    assert_eq!(by_number["car"], v["car"]);
    let (_, by_place) = s.get("/v1/driver?car=p1");
    assert_eq!(by_place["car"], v["car"]);
    let (_, me) = s.get("/v1/driver?car=me");
    assert_eq!(me["is_player"], true);
    let (code, v) = s.get("/v1/driver?car=nobody-at-all");
    assert_eq!((code, v["kind"].as_str()), (404, Some("not_found")));
}

fn post(s: &Server, path: &str, body: serde_json::Value) -> (u16, serde_json::Value) {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let mut r = agent
        .post(format!("{}{}", s.url, path))
        .send_json(body)
        .unwrap();
    (r.status().as_u16(), r.body_mut().read_json().unwrap())
}

#[test]
fn the_game_is_told_what_the_policy_allows_and_every_outcome_is_an_event() {
    let (state, _) = collected(None);
    let game = vr_replay::SynthController::default();
    let told = game.told.clone();
    let policy: vr_server::control::Policy =
        serde_json::from_str(r#"{"grants": {"pit.fuel": {"mode": "auto", "max": 60}}}"#).unwrap();
    let s = Server::start_full(
        state.clone(),
        None,
        vr_server::control::Control::new(policy, Some(Box::new(game)), None),
    );
    let (code, v) = s.get("/v1/control");
    assert_eq!(code, 200);
    assert_eq!(v["game"], "synthetic");
    assert_eq!(v["policy"]["grants"]["pit.fuel"]["max"], 60.0);
    assert_eq!(v["policy"]["grants"]["pit.*"]["mode"], "auto");

    let before = state.read().unwrap().event_log().last_seq();
    let (code, v) = post(
        &s,
        "/v1/control",
        serde_json::json!({"command": "pit_fuel", "litres": 30}),
    );
    assert_eq!(code, 200, "{v}");
    assert_eq!(
        v,
        serde_json::json!({"capability": "pit.fuel", "done": true, "detail": "fuel 30 L at the stop"})
    );
    let (code, v) = post(
        &s,
        "/v1/control",
        serde_json::json!({"command": "pit_fuel", "litres": 61}),
    );
    assert_eq!((code, v["kind"].as_str()), (403, Some("refused")), "{v}");
    let (code, v) = post(
        &s,
        "/v1/control",
        serde_json::json!({"command": "chat", "text": "hi"}),
    );
    assert_eq!((code, v["kind"].as_str()), (403, Some("refused")));
    assert!(v["error"].as_str().unwrap().contains("--yes"), "{v}");
    let (code, _) = post(
        &s,
        "/v1/control",
        serde_json::json!({"command": "chat", "text": "hi", "confirmed": true}),
    );
    assert_eq!(code, 200);
    let (code, v) = post(
        &s,
        "/v1/control",
        serde_json::json!({"command": "adjust", "id": "brake_bias", "value": 55}),
    );
    assert_eq!((code, v["kind"].as_str()), (422, Some("unable")), "{v}");
    let (code, v) = post(
        &s,
        "/v1/control",
        serde_json::json!({"command": "pit_clear", "dry_run": true}),
    );
    assert_eq!(
        (code, v["detail"].as_str()),
        (200, Some("would: pit requests cleared"))
    );
    assert_eq!(
        *told.lock().unwrap(),
        vec![
            vr_core::Command::PitFuel { litres: Some(30.0) },
            vr_core::Command::Chat { text: "hi".into() }
        ]
    );
    // Done and refused alike are events; a dry run is not.
    let events = state.read().unwrap().event_log().since(before, 100);
    let control: Vec<(bool, String)> = events
        .iter()
        .filter_map(|e| match &e.kind {
            EventKind::Control {
                done, capability, ..
            } => Some((*done, capability.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(
        control,
        [
            (true, "pit.fuel".to_string()),
            (false, "pit.fuel".to_string()),
            (false, "chat".to_string()),
            (true, "chat".to_string()),
            (false, "adjust.brake_bias".to_string()),
        ]
    );
}

#[test]
fn commands_do_not_go_to_a_game_that_is_not_read() {
    let (state, _) = collected(None);
    let s = Server::start_full(
        state,
        None,
        vr_server::control::Control::new(
            Default::default(),
            Some(Box::new(vr_iracing_like::Other)),
            None,
        ),
    );
    let (code, v) = post(
        &s,
        "/v1/control",
        serde_json::json!({"command": "pit_clear"}),
    );
    assert_eq!((code, v["kind"].as_str()), (422, Some("unable")));
    assert_eq!(v["error"], "reading synthetic, but commands go to other");
}

mod vr_iracing_like {
    use vr_core::{Command, ControlError, Controller, Outcome};

    pub struct Other;

    impl Controller for Other {
        fn game(&self) -> &str {
            "other"
        }
        fn supports(&self, _: &Command) -> bool {
            true
        }
        fn send(&mut self, _: &Command) -> Result<Outcome, ControlError> {
            unreachable!("never sent")
        }
    }
}

#[test]
fn sse_streams_published_events() {
    let s = Server::start(new_state());
    let url = format!("{}/v1/events/stream", s.url);
    let (line_tx, line_rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        let resp = ureq::get(&url).call().unwrap();
        for line in std::io::BufReader::new(resp.into_body().into_reader()).lines() {
            let Ok(line) = line else { return };
            if line_tx.send(line).is_err() {
                return;
            }
        }
    });
    let ev = Event {
        seq: 42,
        session_time_s: 1.0,
        timestamp_ms: 0,
        kind: EventKind::Incident {
            added: 1,
            total: 1,
            limit: None,
        },
        text: "incident".into(),
    };
    // Keep publishing until the subscriber is attached and receives one.
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut got = None;
    while Instant::now() < deadline && got.is_none() {
        let _ = s.tx.send(ev.clone());
        while let Ok(line) = line_rx.recv_timeout(Duration::from_millis(100)) {
            if let Some(d) = line.strip_prefix("data:") {
                got = Some(serde_json::from_str::<Event>(d.trim()).unwrap());
                break;
            }
            assert!(
                line.is_empty() || line.starts_with("event:") || line.starts_with(':'),
                "{line}"
            );
        }
    }
    assert_eq!(got, Some(ev));
}

#[test]
fn live_values_are_streamed_while_they_change() {
    let (state, _) = collected(None);
    let s = Server::start(state.clone());
    let live: LiveReport = ureq::get(format!("{}/v1/live", s.url))
        .call()
        .unwrap()
        .body_mut()
        .read_json()
        .unwrap();
    assert!(live.values.contains_key("lap"));
    let strategy: StrategyReport = ureq::get(format!("{}/v1/strategy", s.url))
        .call()
        .unwrap()
        .body_mut()
        .read_json()
        .unwrap();
    assert!(strategy.lap.is_some());

    let url = format!("{}/v1/live/stream?hz=50", s.url);
    let (tx, rx) = std::sync::mpsc::channel::<LiveReport>();
    std::thread::spawn(move || {
        let resp = ureq::get(&url).call().unwrap();
        for line in std::io::BufReader::new(resp.into_body().into_reader()).lines() {
            let Ok(line) = line else { return };
            if let Some(d) = line.strip_prefix("data:")
                && tx.send(serde_json::from_str(d.trim()).unwrap()).is_err()
            {
                return;
            }
        }
    });
    let first = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(first.values, live.values);
    // The same frame is not sent twice.
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    let mut frame = state.read().unwrap().frame().unwrap().clone();
    frame.session.time_s += 1.0;
    state.write().unwrap().ingest(frame);
    let next = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(
        next.values["session_time"],
        first.values["session_time"] + 1.0
    );
}

#[test]
fn discovery_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sub").join("server.json");
    // SAFETY: this is the only test in this binary touching VR_DISCOVERY.
    unsafe { std::env::set_var("VR_DISCOVERY", &path) };
    assert_eq!(discovery_path(), path);
    assert!(read_discovery().is_none());
    let info = ServerInfo {
        url: "http://127.0.0.1:1".into(),
        pid: 7,
        game: "g".into(),
        started_ms: 1,
    };
    assert_eq!(write_discovery(&info).unwrap(), path);
    assert_eq!(read_discovery(), Some(info));
    clear_discovery(8);
    assert!(path.exists(), "another pid's file is left alone");
    clear_discovery(7);
    assert!(!path.exists());
    unsafe { std::env::remove_var("VR_DISCOVERY") };
    assert!(
        discovery_path().ends_with("vibe-racing/server.json")
            || discovery_path().ends_with("vibe-racing\\server.json")
    );
}

trait WithAge {
    fn clone_with_age(&self, age: Option<i64>) -> Self;
}

impl WithAge for Brief {
    fn clone_with_age(&self, age: Option<i64>) -> Self {
        let mut b = self.clone();
        b.meta.age_ms = age;
        b
    }
}

#[test]
fn the_cars_setups_are_listed_and_a_new_one_put_there() {
    let dir = tempfile::tempdir().unwrap();
    let setups = dir.path().join("car");
    let file = dir.path().join("sprint.sto");
    std::fs::write(&file, "sprint").unwrap();
    let (state, _) = collected(None);
    let game = vr_replay::SynthController {
        setups: Some(setups.clone()),
        ..Default::default()
    };
    let s = Server::start_full(
        state.clone(),
        None,
        vr_server::control::Control::new(Default::default(), Some(Box::new(game)), None),
    );
    let (code, v) = s.get("/v1/control/setups");
    assert_eq!(code, 200, "{v}");
    assert_eq!(
        v,
        serde_json::json!({"game": "synthetic", "dir": setups.display().to_string(), "files": []})
    );
    let (code, v) = post(
        &s,
        "/v1/control",
        serde_json::json!({"command": "setup_install", "from": file.display().to_string()}),
    );
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["capability"], "setup.install");
    assert_eq!(v["done"], true);
    let last = state.read().unwrap().event_log().last(1).pop().unwrap();
    assert_eq!(
        last.kind,
        vr_engine::EventKind::Control {
            capability: "setup.install".into(),
            done: true,
            detail: format!("setup put in {}", setups.join("sprint.sto").display()),
        }
    );
    let (code, v) = s.get("/v1/control/setups?select=files[0].bytes");
    assert_eq!((code, v), (200, serde_json::json!(6)));
    let (code, v) = post(
        &s,
        "/v1/control",
        serde_json::json!({"command": "setup_install", "from": file.display().to_string()}),
    );
    assert_eq!((code, v["kind"].as_str()), (422, Some("unable")), "{v}");

    let none = Server::start_full(state, None, vr_server::control::Control::default());
    let (code, v) = none.get("/v1/control/setups");
    assert_eq!(
        (code, v),
        (
            422,
            serde_json::json!({"error": "no game that takes commands", "kind": "unable"})
        )
    );
}

/// A game slow to take a command: the control lock is held meanwhile.
struct Slow;

impl vr_core::Controller for Slow {
    fn game(&self) -> &str {
        "synthetic"
    }
    fn supports(&self, _: &vr_core::Command) -> bool {
        true
    }
    fn send(&mut self, _: &vr_core::Command) -> Result<vr_core::Outcome, vr_core::ControlError> {
        std::thread::sleep(Duration::from_millis(1500));
        Ok(vr_core::Outcome {
            sent: true,
            detail: "slowly".into(),
        })
    }
}

#[test]
fn asking_about_control_while_the_game_is_told_stalls_nothing_else() {
    let s = Arc::new(Server::start_full(
        new_state(),
        None,
        vr_server::control::Control::new(
            serde_json::from_str(r#"{"default": "auto"}"#).unwrap(),
            Some(Box::new(Slow)),
            None,
        ),
    ));
    let told = {
        let s = s.clone();
        std::thread::spawn(move || {
            post(
                &s,
                "/v1/control",
                serde_json::json!({"command": "pit_clear"}),
            )
        })
    };
    std::thread::sleep(Duration::from_millis(200));
    // More waiting questions than the server has workers.
    let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
    let waiting: Vec<_> = (0..workers * 2 + 4)
        .map(|i| {
            let s = s.clone();
            let path = if i % 2 == 0 {
                "/v1/control"
            } else {
                "/v1/control/setups"
            };
            std::thread::spawn(move || {
                let agent: ureq::Agent = ureq::Agent::config_builder()
                    .http_status_as_error(false)
                    .build()
                    .into();
                let mut r = agent.get(format!("{}{}", s.url, path)).call().unwrap();
                let code = r.status().as_u16();
                (
                    code,
                    path,
                    r.body_mut().read_to_string().unwrap_or_default(),
                )
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(100));
    let t = Instant::now();
    let (code, _) = s.get("/v1/health");
    assert_eq!(code, 200);
    assert!(
        t.elapsed() < Duration::from_millis(800),
        "{:?}",
        t.elapsed()
    );
    let (code, v) = told.join().unwrap();
    assert_eq!((code, v["detail"].as_str()), (200, Some("slowly")));
    for w in waiting {
        let (code, path, body) = w.join().unwrap();
        assert!(code == 200 || code == 422, "{code} {path} {body}");
    }
}

/// Keys that only count how often they are pressed.
struct CountKeys(Arc<AtomicUsize>);

impl vr_server::control::Keys for CountKeys {
    fn press(&mut self, _: &str) -> Result<(), vr_core::ControlError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn a_setting_is_read_by_its_own_id_while_its_keys_are_pressed() {
    let (state, _) = collected(None);
    let reading = |id: &str| {
        let st = state.read().unwrap();
        let p = st.frame().unwrap().player.as_ref().unwrap();
        p.car.controls.iter().find(|c| c.id == id).unwrap().value
    };
    let bias = reading("brake_bias");
    assert_ne!(bias, reading("traction_control"));
    let pressed = Arc::new(AtomicUsize::new(0));
    let policy: vr_server::control::Policy =
        serde_json::from_str(r#"{"keys": {"brake_bias": {"up": "Up", "down": "Down"}}}"#).unwrap();
    let s = Server::start_full(
        state.clone(),
        None,
        vr_server::control::Control::new(policy, None, Some(Box::new(CountKeys(pressed.clone())))),
    );
    // Already there: done without a press.
    let (code, v) = post(
        &s,
        "/v1/control",
        serde_json::json!({"command": "adjust", "id": "brake_bias", "value": bias}),
    );
    assert_eq!(code, 200, "{v}");
    assert_eq!(
        (v["from"].as_f64(), v["to"].as_f64()),
        (Some(bias), Some(bias))
    );
    assert_eq!(pressed.load(Ordering::SeqCst), 0);
}

/// A game whose setups depend on the car its session description names.
struct ByCar(std::path::PathBuf);

impl vr_core::Controller for ByCar {
    fn game(&self) -> &str {
        "bycar"
    }
    fn supports(&self, _: &vr_core::Command) -> bool {
        false
    }
    fn send(&mut self, _: &vr_core::Command) -> Result<vr_core::Outcome, vr_core::ControlError> {
        unreachable!()
    }
    fn setup_place(&self, info: Option<&serde_json::Value>) -> Option<vr_core::SetupPlace> {
        Some(vr_core::SetupPlace {
            dir: self.0.clone(),
            extension: "sto".into(),
            loaded: info.and_then(|i| i["car"].as_str()).map(String::from),
        })
    }
}

#[test]
fn the_setups_are_found_from_the_game_s_own_description() {
    let dir = tempfile::tempdir().unwrap();
    let (state, _) = collected(None);
    state.write().unwrap().set_extras(vr_core::Extras {
        info: Some(serde_json::json!({"car": "mx5"})),
        ..Default::default()
    });
    let s = Server::start_full(
        state,
        None,
        vr_server::control::Control::new(
            Default::default(),
            Some(Box::new(ByCar(dir.path().to_path_buf()))),
            None,
        ),
    );
    let (code, v) = s.get("/v1/control/setups?select=loaded");
    assert_eq!((code, v), (200, serde_json::json!("mx5")));
}

#[test]
fn a_rival_is_named_asked_about_and_let_go() {
    let (state, _) = collected(None);
    let s = Server::start(state.clone());
    let (code, v) = s.get("/v1/rival");
    assert_eq!(
        (code, &v["spec"], &v["car"]),
        (200, &serde_json::Value::Null, &serde_json::Value::Null)
    );

    let (code, v) = post(&s, "/v1/rival", serde_json::json!({"car": "leader"}));
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["spec"], "leader");
    assert_eq!(v["car"]["position"], 1);
    let (_, asked) = s.get("/v1/rival");
    assert_eq!(asked["car"], v["car"]);
    assert!(state.live().unwrap().values.contains_key("rival_position"));

    let (code, v) = post(&s, "/v1/rival", serde_json::json!({"car": "nobody-at-all"}));
    assert_eq!((code, v["kind"].as_str()), (404, Some("not_found")));
    let (code, v) = post(&s, "/v1/rival", serde_json::json!({}));
    assert_eq!((code, &v["spec"]), (200, &serde_json::Value::Null));
}
