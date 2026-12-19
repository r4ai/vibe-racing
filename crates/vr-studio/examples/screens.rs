//! Renders the studio headlessly to PNG files over a demo race, for
//! reviewing the screens without a game.
//!
//! ```sh
//! ICED_TEST_BACKEND=tiny-skia cargo run -p vr-studio --example screens
//! ```
//!
//! Writes `target/snapshots/vr-studio-<scene>-tiny-skia.png`.

use iced::{Size, Theme};
use iced_test::simulator::Simulator;
use shadcn_iced::Mode;
use vr_core::Capabilities;
use vr_engine::{RaceState, SessionRecord, SourceKind};
use vr_replay::{SynthConfig, synth_frames};
use vr_server::SessionStore;
use vr_server::lake::Writer;
use vr_studio::app::{
    Ai, App, ColumnDraft, Message, Mode as Show, Paint, Pair, Panel, Plot, Preset, Screen,
};
use vr_studio::graph::Interaction;

fn settings() -> iced::Settings {
    let mut fonts = shadcn_iced::font::all();
    fonts.extend(
        vr_studio::fonts::FILES
            .iter()
            .map(|f| std::borrow::Cow::Borrowed(*f)),
    );
    shadcn_iced::font::set_sans(vr_studio::fonts::FAMILY);
    iced::Settings {
        fonts,
        default_font: shadcn_iced::font::sans(),
        default_text_size: vr_studio::scale::BODY.into(),
        ..Default::default()
    }
}

/// A demo race of `laps` laps kept in `dir` as `vr serve` keeps it.
fn keep(dir: &std::path::Path, id: &str, laps: i32, epoch_ms: i64) {
    let cfg = SynthConfig {
        laps,
        cars: 4,
        epoch_ms,
        ..SynthConfig::demo()
    };
    let mut state = RaceState::new("synthetic", SourceKind::Synthetic, Capabilities::ALL);
    let mut lake = Writer::new().unwrap();
    for (i, f) in synth_frames(cfg, Some(f64::from(laps) * 91.0))
        .into_iter()
        .enumerate()
    {
        lake.push(&f);
        state.ingest(f);
        if i % 6000 == 5999 {
            lake.flush(dir, id).unwrap();
        }
    }
    lake.flush(dir, id).unwrap();
    let mut r = SessionRecord::of(&state).unwrap();
    r.id = id.into();
    r.tags = vec!["demo".into(), "baseline".into()];
    // Brake bias moved back a step on the second lap, 30 s into it.
    if let Some(start) = r.laps.first().map(|l| l.session_time_s) {
        r.adjustments = vec![vr_engine::Adjustment {
            session_time_s: start + 30.0,
            lap: Some(2),
            control: "brake_bias".into(),
            from: 56.5,
            to: 56.0,
        }];
    }
    // The garage of a GT3 car, as a game tells it.
    let item = |path: &str, value: &str| vr_core::SetupItem {
        path: path.into(),
        value: value.into(),
    };
    r.setup = Some(vr_core::Setup {
        name: Some("baseline".into()),
        modified: Some(false),
        passed_tech: Some(true),
        items: vec![
            item("Tyres/LeftFront/ColdPressure", "1.65 bar"),
            item("Tyres/RightFront/ColdPressure", "1.65 bar"),
            item("Chassis/Front/ArbBlades", "3"),
            item("Chassis/Front/RideHeight", "52 mm"),
            item("Chassis/Rear/WingAngle", "7 deg"),
            item("Chassis/Rear/RideHeight", "68 mm"),
            item("Brakes/BrakeBias", "56.0%"),
        ],
        unavailable: Vec::new(),
    });
    SessionStore::new(dir).save(r).unwrap();
    lake.seal(dir, id).unwrap();
}

fn redraw(ui: &mut Simulator<'_, Message>) {
    let _ = ui.simulate([iced::Event::Window(iced::window::Event::RedrawRequested(
        iced::time::Instant::now(),
    ))]);
}

fn render(name: &str, app: &App, theme: &Theme) {
    render_at(name, app, theme, 900.0);
    if matches!(
        name,
        "overview" | "find" | "dock" | "sheet" | "setup" | "race" | "dashboard" | "brakes" | "grip"
    ) {
        render_size(&format!("{name}-min"), app, theme, Size::new(1100.0, 640.0));
    }
}

/// A taller window, to see a whole board at once.
fn render_at(name: &str, app: &App, theme: &Theme, height: f32) {
    render_size(name, app, theme, Size::new(1440.0, height));
}

fn render_size(name: &str, app: &App, theme: &Theme, size: Size) {
    let mut ui = Simulator::with_size(settings(), size, app.view());
    redraw(&mut ui);
    std::thread::sleep(std::time::Duration::from_millis(300));
    redraw(&mut ui);
    let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/snapshots");
    std::fs::create_dir_all(&out).unwrap();
    let path = out.join(format!("vr-studio-{name}.png"));
    let _ = std::fs::remove_file(&path);
    let written = out.join(format!("vr-studio-{name}-tiny-skia.png"));
    let _ = std::fs::remove_file(&written);
    ui.snapshot(theme).unwrap().matches_image(&path).unwrap();
    println!("{}", written.display());
}

/// Does what the tasks of a message would do, here and now.
fn settle(app: &mut App, store: &SessionStore) {
    for _ in 0..4 {
        let pending = app.pending();
        if pending.is_empty() {
            break;
        }
        for k in pending {
            let r = vr_studio::app::load_lap(store, &k);
            let _ = app.update(Message::Loaded(k, r));
        }
    }
}

/// Assetto Corsa set up with a wheel and pedals, as the game writes it.
const AC_CONTROLS: &str = "[HEADER]\nINPUT_METHOD=WHEEL\n[CONTROLLERS]\nCON0=FANATEC Podium Wheel Base DD1\nPGUID0=00060EB7-0000-0000-0000-504944564944\nCON1=Sim Pedals Sprint\nPGUID1=100130B7-0000-0000-0000-504944564944\n[STEER]\nJOY=0\nAXLE=0\n[THROTTLE]\nJOY=1\nAXLE=1\n[BRAKES]\nJOY=1\nAXLE=2\n[CLUTCH]\nJOY=1\nAXLE=0\n[GEARUP]\nJOY=0\nBUTTON=4\n[GEARDN]\nJOY=0\nBUTTON=5\n[TCUP]\nJOY=0\nBUTTON=10\n[TCDN]\nJOY=0\nBUTTON=11\n[ABSUP]\nJOY=0\nBUTTON=12\n[ABSDN]\nJOY=0\nBUTTON=13\n[BALANCEUP]\nJOY=0\nBUTTON=14\n[BALANCEDN]\nJOY=0\nBUTTON=15\n[ACTION_HEADLIGHTS]\nJOY=0\nBUTTON=2\n[ACTION_HEADLIGHTS_FLASH]\nJOY=0\nBUTTON=3\n[GLANCELEFT]\nJOY=0\nBUTTON=20\n[GLANCERIGHT]\nJOY=0\nBUTTON=21\n";

/// ACC set up with the same wheel and pedals (`productId` holds the
/// product GUID's first 32 bits, in decimal).
const ACC_CONTROLS: &str = r#"{"commandDevices":[{"productName":"FANATEC Podium Wheel Base DD1","productId":"396983-0-0-00807368867368","raceCommandAxisList":[{"axisIndex":0,"axisCode":"Steer","minRange":0,"maxRange":1,"isCombined":false}],"raceCommandButtonList":[{"buttonIndex":4,"powIndex":-1,"powValue":-1,"instantActionCode":"GearUp"},{"buttonIndex":5,"powIndex":-1,"powValue":-1,"instantActionCode":"GearDown"},{"buttonIndex":10,"powIndex":-1,"powValue":-1,"instantActionCode":"IncreaseTC"}]},{"productName":"Sim Pedals Sprint","productId":"268513463-0-0-00807368867368","raceCommandAxisList":[{"axisIndex":1,"axisCode":"Gas","minRange":0,"maxRange":1,"isCombined":false},{"axisIndex":2,"axisCode":"Brake","minRange":0,"maxRange":1,"isCombined":false}],"raceCommandButtonList":[]}]}"#;

/// The button screen at the window sizes a PC shows it at.
const SIZES: [(f32, f32); 4] = [
    (1024.0, 640.0),
    (1280.0, 720.0),
    (1440.0, 900.0),
    (2560.0, 1440.0),
];

fn render_sizes(name: &str, app: &App, theme: &Theme) {
    for (w, h) in SIZES {
        render_size(&format!("{name}-{w}"), app, theme, Size::new(w, h));
    }
}

/// The button assignments: nothing kept yet; ACC refused; taken from Assetto Corsa
/// with one button moved, one put on a button already in use, a typo
/// refused and iRacing's steps opened; then written into AC and ACC.
fn controls(store: &SessionStore, theme: &Theme) {
    use vr_studio::app::controls::{Control, Game, Msg};
    let dir = tempfile::tempdir().unwrap();
    let docs = dir.path().join("Documents");
    let ac = docs.join("Assetto Corsa").join("cfg");
    std::fs::create_dir_all(&ac).unwrap();
    std::fs::write(ac.join("controls.ini"), AC_CONTROLS).unwrap();
    let mut app = App::new(store.clone()).with_bindings(dir.path().join("bindings"), docs.clone());
    let _ = app.update(Message::Library(vr_studio::app::load_library(store)));
    let _ = app.update(Message::Screen(Screen::Controls));
    render_sizes("controls-empty", &app, theme);
    // ACC asked for before it ever saved its controls.
    let _ = app.update(Message::Controls(Msg::Import(Game::Acc)));
    render_size("controls-refused", &app, theme, Size::new(1440.0, 900.0));
    let _ = app.update(Message::Controls(Msg::Import(Game::Ac)));
    let acc = docs.join("Assetto Corsa Competizione").join("Config");
    std::fs::create_dir_all(&acc).unwrap();
    std::fs::write(acc.join("controls.json"), ACC_CONTROLS).unwrap();
    for (what, input) in [
        (Control::Action(vr_bind::Action::GearUp), "wheel:7"),
        (Control::Action(vr_bind::Action::PitLimiter), "wheel:9"),
        (Control::Action(vr_bind::Action::Horn), "wheel:6"),
    ] {
        let _ = app.update(Message::Controls(Msg::Edit(what)));
        let _ = app.update(Message::Controls(Msg::Type(input.into())));
        let _ = app.update(Message::Controls(Msg::Commit));
    }
    let _ = app.update(Message::Controls(Msg::Steps(Some(Game::Iracing))));
    let _ = app.update(Message::Controls(Msg::Edit(Control::Action(
        vr_bind::Action::TcCutUp,
    ))));
    let _ = app.update(Message::Controls(Msg::Type("whel:8".into())));
    let _ = app.update(Message::Controls(Msg::Commit));
    render("controls", &app, theme);
    render_sizes("controls", &app, theme);
    let _ = app.update(Message::Controls(Msg::Cancel));
    let _ = app.update(Message::Controls(Msg::Steps(None)));
    let _ = app.update(Message::Controls(Msg::Write));
    render_sizes("controls-written", &app, theme);
}

fn main() {
    let theme = shadcn_iced::theme::zinc(Mode::Dark).build();
    // To try a real agent on the demo: `VR_SCREENS_DIR` keeps the demo
    // sessions there (for `VR_SESSIONS=... vr lab ...`), `VR_SCREENS_BRIEF`
    // writes what the agent would be told, and `VR_SCREENS_ANSWER` draws
    // its answer, read from a file, in place of the one written here.
    let temp = tempfile::tempdir().unwrap();
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    let kept = env("VR_SCREENS_DIR").map(std::path::PathBuf::from);
    if let Some(k) = &kept {
        std::fs::create_dir_all(k).unwrap();
    }
    let dir = kept.as_deref().unwrap_or(temp.path());
    let store = SessionStore::new(dir);
    // `VR_SCREENS_ONLY=controls` draws only the button screen.
    if env("VR_SCREENS_ONLY").is_some_and(|v| v == "controls") {
        controls(&store, &theme);
        return;
    }

    let mut empty = App::new(store.clone());
    let _ = empty.update(Message::Library(Ok(Vec::new())));
    render("empty", &empty, &theme);

    keep(
        dir,
        "20261210-090000-race-demo-raceway",
        6,
        1_797_000_000_000,
    );
    keep(
        dir,
        "20261210-100000-race-demo-raceway",
        4,
        1_797_003_600_000,
    );

    let mut app = App::new(store.clone());
    let _ = app.update(Message::Library(vr_studio::app::load_library(&store)));
    let _ = app.update(Message::Opened(vr_studio::app::open_session(
        &store,
        "20261210-090000-race-demo-raceway",
    )));
    settle(&mut app, &store);
    let id = "20261210-090000-race-demo-raceway";
    let _ = app.update(Message::Sheet(
        id.into(),
        vr_studio::app::load_sheet(&store, id),
    ));
    // Every corner over the counted laps, as read after the sheet.
    let sheet = vr_studio::app::load_sheet(&store, id).unwrap();
    let names: Vec<&str> = sheet.corner_names.iter().map(String::as_str).collect();
    let _ = app.update(Message::Spreads(
        id.into(),
        vr_lab::report::spreads(&store, &sheet, &names),
    ));
    // Nothing kept for the session: it opens on the starter dashboard.
    let _ = app.update(Message::BoardKept(id.into(), Default::default()));
    settle(&mut app, &store);
    render("dashboard", &app, &theme);
    // Anything by name: Ctrl+K.
    let _ = app.update(Message::Find(Some("t5".into())));
    render("find", &app, &theme);
    let _ = app.update(Message::Find(None));
    let _ = app.update(Message::Mode(Show::Graphs));
    render("overview", &app, &theme);
    // The same laps against the reference lap's time.
    let _ = app.update(Message::TimeAxis(true));
    render("time-axis", &app, &theme);
    let _ = app.update(Message::TimeAxis(false));
    // The map colored by the reference lap's speed.
    let _ = app.update(Message::Paint(Paint::Speed));
    render("map-speed", &app, &theme);
    // Where its wheels lock or spin.
    let _ = app.update(Message::Paint(Paint::Slip));
    render("map-slides", &app, &theme);
    // A kind of slide pressed (空転, all the demo car does): zoomed on
    // the first of them.
    let _ = app.update(Message::NextSlide(2));
    render("slide-step", &app, &theme);
    let _ = app.update(Message::Graph(Interaction::Reset));
    let _ = app.update(Message::Paint(Paint::Loss));

    // A third lap, the cursor at the braking for T1, zoomed on it.
    let _ = app.update(Message::Toggle(5));
    settle(&mut app, &store);
    let _ = app.update(Message::Segment(1));
    let _ = app.update(Message::Graph(Interaction::Hover(Some(905.0))));
    render("corner", &app, &theme);

    // What the driver said, kept where it was said; a third being written.
    use vr_lab::notes::Tag;
    for (tag, words) in [
        (Tag::Brake, "T1 の進入でフロントが抜ける"),
        (Tag::Under, ""),
    ] {
        let _ = app.update(Message::NoteOpen(true));
        let _ = app.update(Message::NoteTag(tag));
        let _ = app.update(Message::NoteText(words.into()));
        let _ = app.update(Message::NoteAdd);
        let _ = app.update(Message::Graph(Interaction::Hover(Some(1010.0))));
    }
    let _ = app.update(Message::NoteOpen(true));
    let _ = app.update(Message::NoteTag(Tag::Traction));
    let _ = app.update(Message::NoteText("立ち上がりで踏めない".into()));
    render("notes", &app, &theme);
    let _ = app.update(Message::NoteOpen(false));
    // The corner tab: what was said there, over its figures.
    let _ = app.update(Message::Mode(Show::Brakes));
    render("corner-notes", &app, &theme);
    let _ = app.update(Message::Mode(Show::Graphs));
    while !app.notes.is_empty() {
        let _ = app.update(Message::NoteRemove(0));
    }
    let _ = app.update(Message::Graph(Interaction::Hover(Some(905.0))));

    // The graphs alone, the panels put away.
    let _ = app.update(Message::Panel(Panel::Laps));
    let _ = app.update(Message::Panel(Panel::Side));
    render("focus", &app, &theme);
    let _ = app.update(Message::Panel(Panel::Laps));
    let _ = app.update(Message::Panel(Panel::Side));

    // The sessions kept, on their own screen.
    let _ = app.update(Message::Screen(Screen::Library));
    render("library", &app, &theme);
    render_size("library-1024", &app, &theme, Size::new(1024.0, 640.0));
    // A MoTeC log held over the window.
    let _ = app.update(Message::Hover(true));
    render("drop", &app, &theme);
    let _ = app.update(Message::Hover(false));
    controls(&store, &theme);
    let _ = app.update(Message::Screen(Screen::Analysis));

    // The grip used through T1, and the brake against the speed.
    let _ = app.update(Message::Mode(Show::Scatter));
    render("grip", &app, &theme);
    let _ = app.update(Message::Pair(Pair::Braking));
    render("braking", &app, &theme);
    let _ = app.update(Message::Pair(Pair::Gearing));
    render("gearing", &app, &theme);

    // How each lap brakes: the stop that cost the most, the pointer on
    // its shape.
    let _ = app.update(Message::Mode(Show::Brakes));
    let _ = app.update(Message::BrakeGraph(Interaction::Hover(Some(0.4))));
    render("brakes", &app, &theme);
    // The same over the metres of the track.
    let _ = app.update(Message::CornerAlong(true));
    render("corner-along", &app, &theme);
    let _ = app.update(Message::CornerAlong(false));
    let _ = app.update(Message::BrakeGraph(Interaction::Hover(Some(0.4))));
    render_at("brakes-tall", &app, &theme, 3200.0);

    let _ = app.update(Message::Mode(Show::Sheet));
    render("sheet", &app, &theme);
    // The tyre temperatures of the run, a line a wheel.
    let _ = app.update(Message::Plot(Plot::Tyres));
    render("sheet-tyres", &app, &theme);
    let _ = app.update(Message::Plot(Plot::Pressures));
    render("sheet-pressures", &app, &theme);
    // The metres each lap slid.
    let _ = app.update(Message::Plot(Plot::Slides));
    render("sheet-slides", &app, &theme);
    let _ = app.update(Message::Plot(Plot::Time));
    // A column a corner, the best and the spread under the laps.
    let _ = app.update(Message::CornerColumns(true));
    render("sheet-corners", &app, &theme);
    let _ = app.update(Message::CornerGaps(true));
    render("sheet-corner-gaps", &app, &theme);
    let _ = app.update(Message::CornerAlone(true));
    render("sheet-corner-alone", &app, &theme);
    let _ = app.update(Message::CornerAlone(false));
    let _ = app.update(Message::CornerGaps(false));
    let _ = app.update(Message::CornerColumns(false));
    // Two columns added: the slowest speed in T1 and the hardest braking,
    // the picker open for a third.
    let sheet = vr_studio::app::load_sheet(&store, id).unwrap();
    for c in [
        "speed_kmh:min@T1",
        "speed_kmh:min_at@T1",
        "brake_pct:on_at@T1",
    ] {
        let c = vr_lab::report::Column::parse(c).unwrap();
        let _ = app.update(Message::ColumnDraft(Some(ColumnDraft {
            channel: Some(c.channel.clone()),
            stat: c.stat,
            corner: c.corner.clone(),
        })));
        let _ = app.update(Message::AddColumn);
        let v = vr_lab::report::column(&store, &sheet, &c)
            .map(Box::new)
            .unwrap();
        let _ = app.update(Message::ColumnValues(id.into(), Ok(v)));
    }
    let _ = app.update(Message::ColumnDraft(Some(ColumnDraft::default())));
    render("sheet-columns", &app, &theme);
    let _ = app.update(Message::ColumnDraft(None));
    // The apex of T1 lap by lap, in the chart.
    let _ = app.update(Message::Plot(Plot::Column(1)));
    render("sheet-column-chart", &app, &theme);
    let _ = app.update(Message::RemoveColumn(0));
    let _ = app.update(Message::RemoveColumn(0));
    let _ = app.update(Message::RemoveColumn(0));
    // The same run as if the car came in at the end of lap 4: a stint
    // each side of the stop.
    let mut stopped = vr_studio::app::load_sheet(&store, id).unwrap();
    stopped.rows[3].pit = true;
    // The lap out of the pits does not count, as the rule leaves it out.
    stopped.rows[4].clean = false;
    let _ = app.update(Message::Sheet(id.into(), Ok(stopped)));
    render("sheet-stints", &app, &theme);
    let _ = app.update(Message::Sheet(
        id.into(),
        vr_studio::app::load_sheet(&store, id),
    ));
    let _ = app.update(Message::Mode(Show::Race));
    render("race", &app, &theme);
    // A car of the race pressed: its laps beside the player's.
    let rival = vr_studio::app::open_session(&store, id)
        .ok()
        .and_then(|r| r.others.first().map(|c| c.car.number.clone()));
    let _ = app.update(Message::Rival(rival));
    render("race-rival", &app, &theme);
    let _ = app.update(Message::Rival(None));
    // Against the run before, with the wing one click up.
    let r = vr_studio::app::open_session(&store, id).unwrap();
    let mut before = (*r).clone();
    before.id = format!("{id}-before");
    before.started_ms -= 86_400_000;
    if let Some(s) = before.setup.as_mut() {
        s.items[4].value = "6 deg".into();
        s.items[6].value = "56.5%".into();
    }
    // Its laps 0.18 s slower, as its sheet below says.
    for l in &mut before.laps {
        l.time_s = l.time_s.map(|t| t + 0.18);
    }
    // Kept with its laps, the traces of this one: a reference to pick.
    store.save(before.clone()).unwrap();
    copy_dir(
        &store.dir().join(format!("{id}.lake")),
        &store.dir().join(format!("{}.lake", before.id)),
    );
    // The runs of the car on the track it can be compared with.
    let mut older = before.clone();
    older.id = format!("{id}-older");
    older.started_ms -= 86_400_000;
    let _ = app.update(Message::RunsLike(id.into(), vec![before.clone(), older]));
    let _ = app.update(Message::Previous(id.into(), Some(Box::new(before))));
    // That run's corners: faster into T1 and T5 with less wing, slower
    // through the quick ones.
    let mut then = vr_studio::app::load_sheet(&store, id).unwrap();
    for (k, d) in [(0, 0.12), (1, -0.05), (4, 0.08), (6, -0.04), (7, -0.03)] {
        if let Some(Some(b)) = then.best_corners.get_mut(k) {
            *b -= d;
        }
        for r in &mut then.rows {
            if let Some(Some(c)) = r.corners.get_mut(k) {
                *c -= d;
            }
        }
    }
    // Its laps a little slower, its tyres cooler.
    for r in &mut then.rows {
        r.time_s = r.time_s.map(|t| t + 0.18);
        if let Some(t) = r.tyres_c.as_mut() {
            t.iter_mut().for_each(|c| *c -= 3.0);
        }
    }
    let _ = app.update(Message::PreviousSheet(id.into(), Some(then)));
    let _ = app.update(Message::Mode(Show::Setup));
    render("setup", &app, &theme);
    // A gear of the shifts pressed: the graphs on its first change up.
    let _ = app.update(Message::NextChange(3));
    render("shift-step", &app, &theme);
    // What was set to try after that run, and what is set for the next.
    app.previous_targets = vec![
        "T1 のブレーキを 2 m 奥へ".into(),
        "T2 の進入で速度を残す".into(),
        "T4 で早めに踏む".into(),
    ];
    // How the braking and the lowest speed moved there (the demo's run
    // before is this one's laps: told here).
    let _ = app.update(Message::Moves(
        id.into(),
        id.into(),
        vec![
            Some("ブレーキ 3 m 手前・最低速度 -2 km/h".into()),
            Some("ブレーキ 同じ・最低速度 +3 km/h".into()),
            Some("ブレーキ 同じ・最低速度 同じ".into()),
        ],
    ));
    let _ = app.update(Message::KeepTarget("T6 の立ち上がりでラインを広く".into()));
    let _ = app.update(Message::Mode(Show::Board));
    render("dashboard", &app, &theme);
    // The best of the run before as the reference on the graphs, with
    // what the driver said in that run.
    app.previous_notes = vec![
        vr_lab::notes::Note {
            lap: 4,
            at_m: 1080.0,
            tag: Tag::Traction,
            text: "T1 の出口で踏むと滑る".into(),
        },
        vr_lab::notes::Note {
            lap: 5,
            at_m: 1500.0,
            tag: Tag::Under,
            text: String::new(),
        },
    ];
    let _ = app.update(Message::ReferenceFrom(format!("{id}-before")));
    settle(&mut app, &store);
    render("reference-run", &app, &theme);
    // The AI beside the setup: questions about the setup to start from.
    let _ = app.update(Message::Graph(Interaction::Reset));
    let _ = app.update(Message::Mode(Show::Setup));
    let _ = app.update(Message::Ai(Ai::Side));
    render("dock-setup", &app, &theme);
    let _ = app.update(Message::Ai(Ai::Closed));
    let _ = app.update(Message::Mode(Show::Graphs));

    // A channel worked out from two others.
    let _ = app.update(Message::MathInput(
        "pedals = throttle_pct - brake_pct".into(),
    ));
    let _ = app.update(Message::AddMath);
    render("math", &app, &theme);

    let _ = app.update(Message::Graph(Interaction::Reset));
    let _ = app.update(Message::Preset(Preset::Tyres));
    let _ = app.update(Message::Graph(Interaction::Hover(Some(2600.0))));
    render("tyres", &app, &theme);

    // The AI beside the graphs: empty with the stretch zoomed on as the
    // first question, then an answer built as panels; then the board
    // over the whole middle.
    use vr_agent::agent::{AgentEvent, AgentLink, ToolState};
    use vr_studio::coach::Event;
    let mut app = app.with_coach(std::sync::Arc::new(|| AgentLink::failed(String::new())));
    let _ = app.update(Message::Preset(Preset::Driver));
    let _ = app.update(Message::Graph(Interaction::Reset));
    let _ = app.update(Message::Segment(4));
    let _ = app.update(Message::Ai(Ai::Side));
    render("dock-empty", &app, &theme);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let _ = app.update(Message::Coach(Event::Ready(tx)));
    let agent = |e| Message::Coach(Event::Agent(e));
    let _ = app.update(agent(AgentEvent::Ready {
        name: "claude-agent-acp".into(),
    }));
    let question = std::env::var("VR_SCREENS_QUESTION")
        .unwrap_or_else(|_| "一番タイムを失っているコーナーを、ベストと比べて見せて".into());
    if let Some(path) = env("VR_SCREENS_BRIEF") {
        let told = format!("{}\n\n{}", vr_studio::coach::primer(), app.brief(&question));
        std::fs::write(path, told).unwrap();
    }
    let _ = app.update(Message::CoachInput(question));
    let _ = app.update(Message::Ask);
    let answer = r#"L5 が一番失ったのは T2（L3 より 0.036 秒）。ブレーキが 2 m 早い。
```a2ui
{"version":"1.0","createSurface":{"surfaceId":"t5","catalogId":"vr:telemetry/1","metadata":{"title":"T2 のブレーキング（L5 とベスト）"}}}
{"version":"1.0","updateComponents":{"surfaceId":"t5","components":[{"id":"root","component":"Column","children":["todo","stats","graph","bottom","hist","corners","actions"]},{"id":"todo","component":"Callout","text":"次の走行: T2 のブレーキを 2 m 奥へ"},{"id":"stats","component":"Row","children":["loss","vmin"]},{"id":"loss","component":"Measure","label":"T2 の通過時間","laps":["best","L5"],"stat":"time","window":[1275,1537]},{"id":"vmin","component":"Measure","label":"T2 の最低速度","laps":["best","L5"],"stat":"min","channel":"speed_kmh","window":[1275,1537]},{"id":"graph","component":"LapGraph","laps":["best","L5"],"channels":["speed_kmh","brake_pct","throttle_pct"],"window":[1275,1537]},{"id":"bottom","component":"Row","children":["map","gg"]},{"id":"hist","component":"Histogram","laps":["best","L5"],"channel":"brake_pct","bins":5,"window":[1275,1537]},{"id":"corners","component":"CornerTable","laps":["best","L5","L6"]},{"id":"map","component":"TrackMap","laps":["L5"],"window":[1275,1537]},{"id":"gg","component":"Scatter","laps":["best","L5"],"x":"brake_pct","y":"long_g","window":[1275,1537]},{"id":"actions","component":"Row","children":["t9","why"]},{"id":"t9","component":"Button","child":"t9_label","action":{"event":{"name":"next_corner","userMessage":"次にロスの大きい T3 も見る","context":{"corner":"T3"}}}},{"id":"t9_label","component":"Text","text":"次にロスの大きい T3 も見る"},{"id":"why","component":"Button","child":"why_label","action":{"event":{"name":"explain","userMessage":"なぜ早く踏むのか","context":{"corner":"T2"}}}},{"id":"why_label","component":"Text","text":"なぜ早く踏むのか"}]}}
{"version":"1.0","createSurface":{"surfaceId":"pace","catalogId":"vr:telemetry/1","metadata":{"title":"ペースの落ち方"}}}
{"version":"1.0","updateComponents":{"surfaceId":"pace","components":[{"id":"root","component":"Column","children":["note","table","platform"]},{"id":"platform","component":"Platform","laps":["L3","L5","L6"]},{"id":"note","component":"Text","text":"L3・L5・L6 で 1 周ごとに +0.15 秒悪化（燃料補正後）。推測: 後輪の中央が熱く、空気圧が高め。","variant":"caption"},{"id":"table","component":"Table","columns":["周","タイム","ベストとの差"],"rows":{"@path":"/rows"},"source":"vr lab sheet last"}]}}
{"version":"1.0","updateDataModel":{"surfaceId":"pace","path":"/rows","value":[["L3","1:29.767","最速"],["L5","1:30.000","+0.233"],["L6","1:30.017","+0.250"]]}}
```
"#;
    let answer = env("VR_SCREENS_ANSWER")
        .map(|p| std::fs::read_to_string(p).unwrap())
        .unwrap_or_else(|| answer.to_string());
    let _ = app.update(agent(AgentEvent::Chunk {
        turn: 1,
        text: answer,
    }));
    settle(&mut app, &store);
    let _ = app.update(agent(AgentEvent::TurnEnd {
        turn: 1,
        stop: "end_turn".into(),
        usage: None,
    }));
    let id = ("t5".to_string(), "graph".to_string());
    let _ = app.update(Message::BoardGraph(id, Interaction::Hover(Some(2520.0))));
    render("dock", &app, &theme);
    render_at("dock-tall", &app, &theme, 1700.0);
    let _ = app.update(Message::Mode(Show::Sheet));
    render("dock-sheet", &app, &theme);
    let _ = app.update(Message::Mode(Show::Board));
    render("board", &app, &theme);
    let _ = app.update(Message::Ai(Ai::Closed));
    render("board-full", &app, &theme);
    let _ = app.update(Message::Mode(Show::Graphs));
    // Building while the answer comes in: beside the graphs, the earlier
    // answers folded; then over the middle with the conversation.
    let _ = app.update(Message::Ai(Ai::Side));
    let _ = app.update(Message::CoachInput("T9 も同じように".into()));
    let _ = app.update(Message::Ask);
    let _ = app.update(agent(AgentEvent::Tool {
        turn: 2,
        id: "1".into(),
        title: Some("vr lab compare".into()),
        state: ToolState::Running,
    }));
    render("dock-busy", &app, &theme);
    let _ = app.update(Message::Mode(Show::Board));
    render("board-log", &app, &theme);
    let _ = app.update(Message::Mode(Show::Graphs));
    // A brake question answered with the brake analysis' own panels.
    let _ = app.update(agent(AgentEvent::TurnEnd {
        turn: 2,
        stop: "end_turn".into(),
        usage: None,
    }));
    let _ = app.update(Message::Ai(Ai::Side));
    let _ = app.update(Message::CoachInput(
        "T5 のブレーキと立ち上がり、前後バランス、どこを直せばいい？".into(),
    ));
    let _ = app.update(Message::Ask);
    let brakes = r#"T5 は L3 より 0.008 秒遅く、差はブレーキの踏み方から。前後どちらも先に限界に達していません。
```a2ui
{"version":"1.0","createSurface":{"surfaceId":"brakes","catalogId":"vr:telemetry/1","metadata":{"title":"T5 のブレーキ・立ち上がりと前後バランス"}}}
{"version":"1.0","updateComponents":{"surfaceId":"brakes","components":[{"id":"root","component":"Column","children":["todo","stop","exit","line","turn","balance"]},{"id":"todo","component":"Callout","text":"次の走行: T5 はピークまで踏み切る。ブレーキバランスはそのまま"},{"id":"stop","component":"BrakeStop","laps":["best","L5"],"corner":"T5"},{"id":"exit","component":"CornerExit","laps":["best","L5"],"corner":"T5"},{"id":"line","component":"CornerLine","laps":["best","L5"],"corner":"T5"},{"id":"turn","component":"Understeer","laps":["best","L2","L3","L5"]},{"id":"balance","component":"BrakeBalance","laps":["best","L2","L3","L5"]}]}}
```
"#;
    let _ = app.update(agent(AgentEvent::Chunk {
        turn: 3,
        text: brakes.into(),
    }));
    settle(&mut app, &store);
    let _ = app.update(agent(AgentEvent::TurnEnd {
        turn: 3,
        stop: "end_turn".into(),
        usage: None,
    }));
    let _ = app.update(Message::Mode(Show::Brakes));
    render("dock-brakes", &app, &theme);
    render_at("dock-brakes-tall", &app, &theme, 3400.0);
    // The changes up put on the dashboard from its menu.
    let _ = app.update(Message::Ai(Ai::Closed));
    let _ = app.update(Message::Mode(Show::Board));
    let _ = app.update(Message::AddPanel(vr_lab::board::Ready::Shifts));
    settle(&mut app, &store);
    render("board-shifts", &app, &theme);

    // The run written for MoTeC and taken back in, as a log from another
    // logger would come in.
    let other = tempfile::tempdir().unwrap();
    let ld = other.path().join("run.ld");
    let log =
        vr_lab::ld::session(&store, "20261210-090000-race-demo-raceway", vr_lab::ld::HZ).unwrap();
    std::fs::write(&ld, vr_lab::ld::write(&log)).unwrap();
    std::fs::write(ld.with_extension("ldx"), vr_lab::ld::ldx(&log)).unwrap();
    let back = SessionStore::new(other.path().join("store"));
    let taken = vr_studio::app::import(&back, &ld).unwrap();
    let ids = taken.ids.clone();
    let mut app = App::new(back.clone());
    let _ = app.update(Message::Library(vr_studio::app::load_library(&back)));
    let _ = app.update(Message::Opened(vr_studio::app::open_session(
        &back, &ids[0],
    )));
    // What came in is said over it, to check against the log.
    let _ = app.update(Message::Notice(Some(taken.said)));
    settle(&mut app, &back);
    let _ = app.update(Message::Sheet(
        ids[0].clone(),
        vr_studio::app::load_sheet(&back, &ids[0]),
    ));
    let _ = app.update(Message::BoardKept(ids[0].clone(), Default::default()));
    settle(&mut app, &back);
    render("imported", &app, &theme);
    let _ = app.update(Message::Mode(Show::Brakes));
    settle(&mut app, &back);
    render("imported-corner", &app, &theme);
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let to = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to);
        } else {
            std::fs::copy(e.path(), to).unwrap();
        }
    }
}
