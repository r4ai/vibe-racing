//! `vr` — race-engineer telemetry CLI for AI agents.

mod bind;
mod client;
mod control;
mod doctor;
mod inbox;
mod keys;
mod lab;
mod logging;
mod mcp;
mod out;
mod sessions;
mod skill;
mod sources;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use vr_core::Poll;
use vr_engine::*;

use crate::client::NoData;
use crate::sources::SourceArgs;

const EXIT_NO_DATA: u8 = 3;
const EXIT_NOT_FOUND: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    /// Compact plain text tuned for agents answering on the radio.
    Text,
    /// Machine-readable JSON (one object).
    Json,
}

#[derive(Debug, Parser)]
#[command(
    name = "vr",
    version,
    about = "Race-engineer telemetry for AI agents (iRacing and more)"
)]
#[command(
    long_about = "Reads live race telemetry and answers the questions a race engineer gets on the radio.\n\n\
Start `vr serve` once per racing session so lap history, fuel averages and gap trends are tracked; \
query commands then read from it instantly. Without a server, query commands take a one-shot \
sample from the game (no history).\n\nTry it without a game: `vr serve --game synthetic --speed 10`."
)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
    /// Output format.
    #[arg(long, short, value_enum, default_value_t = Format::Text, global = true)]
    format: Format,
    /// Only these values of the JSON answer, e.g. `ahead.gap_s`,
    /// `rows[0].car.number`, `frame.cars[number=23].extra`, `laps[*].time_s`,
    /// `laps[-1]`; several separated by commas. Implies `-f json`.
    #[arg(long, global = true)]
    select: Option<String>,
    /// URL of a running `vr serve` (default: $VR_SERVER or auto-discovered).
    #[arg(long, global = true, env = "VR_SERVER")]
    server: Option<String>,
    #[command(flatten)]
    src: SourceArgs,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Run the live collector + local HTTP API (keep this running while racing).
    Serve {
        /// Port on 127.0.0.1.
        #[arg(long, default_value_t = vr_server::DEFAULT_PORT)]
        port: u16,
        /// Also record normalized telemetry to this NDJSON file.
        #[arg(long)]
        record: Option<PathBuf>,
        /// Recording rate (frames per second of session time).
        #[arg(long, default_value_t = 10.0)]
        record_hz: f64,
        /// Do nothing if a server already answers.
        #[arg(long)]
        if_needed: bool,
        /// Do not keep sessions (`vr sessions`).
        #[arg(long)]
        no_sessions: bool,
        /// Keep the sessions of a replay or the demo race too, e.g. to try
        /// the analyzer (`vr-studio`) without a game.
        #[arg(long, conflicts_with = "no_sessions")]
        keep_sessions: bool,
        /// Do not read the telemetry files the game leaves behind.
        #[arg(long)]
        no_import: bool,
        /// Do every command `control.json` does not deny without asking the
        /// driver (its limits still hold): for a race with no time to ask.
        #[arg(long)]
        control_bypass: bool,
    },
    /// Everything a race engineer needs in one call: position, gaps, pace, fuel, flags, events.
    Brief,
    /// Standings table.
    Standings {
        /// Only the first N rows.
        #[arg(long)]
        top: Option<usize>,
        /// Only N rows either side of you.
        #[arg(long)]
        around: Option<usize>,
        /// Overall instead of class standings (multi-class).
        #[arg(long)]
        overall: bool,
    },
    /// Gaps to the cars ahead/behind, nearby traffic, or a specific car.
    Gap {
        /// Car number to compare against, e.g. 23.
        #[arg(long)]
        car: Option<String>,
        /// Nearby-traffic window in seconds.
        #[arg(long)]
        window: Option<f64>,
    },
    /// Fuel level, consumption per lap, laps remaining and fuel to finish.
    Fuel,
    /// Pit strategy: fade, cost of a stop, plans, undercuts, rivals.
    Strategy,
    /// Where the race ends at this pace: your place, whom you meet and when.
    Forecast,
    /// Lap history (yours by default).
    Laps {
        /// Car number (default: you).
        #[arg(long)]
        car: Option<String>,
        /// Only the last N laps.
        #[arg(long, default_value_t = 10)]
        last: usize,
    },
    /// One car in detail: pace, pit stops, stint, tyres, sectors and the gap to you.
    Driver {
        /// The car: number, `#23`, `ahead`, `behind`, `leader`, `p3`, `me`,
        /// or part of the driver's name (default: the car ahead).
        car: Option<String>,
        /// Laps the pace is averaged over.
        #[arg(long, default_value_t = 5)]
        laps: usize,
    },
    /// Follow one car as your rival: its gap each lap of a race (`rival`
    /// event) and `rival_*` live values for radio watches. Without a car,
    /// tells which is followed. Needs `vr serve`.
    Rival {
        /// The car: number, `#23`, `ahead`, `behind`, `leader`, `p3`, or part
        /// of the driver's name. A number stays that car; `ahead` follows
        /// whoever is ahead.
        car: Option<String>,
        /// Stop following.
        #[arg(long, conflicts_with = "car")]
        off: bool,
    },
    /// Sector times of you and the cars around, and where the lap is lost.
    Sectors {
        /// Car number to compare with, or `ahead` / `behind` (default: the car ahead).
        #[arg(long)]
        car: Option<String>,
    },
    /// One spoken answer in Japanese, with what the driver would ask next.
    Say {
        /// What about.
        topic: vr_engine::SpeechTopic,
    },
    /// Race events (flags, position changes, pit stops, incidents, laps).
    Events {
        /// Only events newer than this sequence number.
        #[arg(long)]
        since: Option<u64>,
        #[arg(long, default_value_t = 30)]
        limit: usize,
    },
    /// Stream events as they happen (one per line) until interrupted.
    Watch,
    /// Block until an event of these kinds happens or a live value passes a
    /// threshold, then print what came (exit 3 when the time runs out).
    Wait {
        /// Event kinds, as `type` in `vr events -f json`, e.g.
        /// `pit_stop_done,flag_raised,leader_changed`.
        #[arg(long, value_delimiter = ',')]
        event: Vec<String>,
        /// A live value (see `vr live`) against a number, e.g. `fuel<3`,
        /// `lap>=12`, `gap_ahead<1`. Repeat for more; any one is enough.
        #[arg(long)]
        when: Vec<Condition>,
        /// Give up after this many seconds.
        #[arg(long, default_value_t = 50.0)]
        timeout: f64,
    },
    /// What changes from moment to moment (speed, pedals, gaps...), as numbers.
    Live {
        /// Keep printing, so often per second (one JSON object per line).
        #[arg(long, conflicts_with_all = ["last", "keys", "every"])]
        hz: Option<f64>,
        /// The last N seconds instead of now, 20 rows a second (kept: 120).
        #[arg(long)]
        last: Option<f64>,
        /// With `--last`: only these values, e.g. `speed,brake,steer`.
        #[arg(long, requires = "last")]
        keys: Option<String>,
        /// With `--last`: at most one row per this many seconds.
        #[arg(long, requires = "last")]
        every: Option<f64>,
    },
    /// Full normalized telemetry frame plus metadata (large; prefer `brief`).
    Snapshot,
    /// Your car: tyres, damage, engine, pit service, push-to-pass, in-car settings.
    Car,
    /// Every value the game publishes, under its own name.
    Channels {
        /// Words the name, unit or description must contain.
        filter: Vec<String>,
    },
    /// The game's own description of the session (weekend, drivers, results).
    Info {
        /// E.g. `WeekendInfo` or `DriverInfo/Drivers/0` (default: all of it).
        path: Option<String>,
    },
    /// The garage setup and what can be adjusted while driving.
    Setup,
    /// How the car behaves (under/oversteer, wheelspin, locking) and what to adjust.
    Handling {
        /// Mean over the last N laps.
        #[arg(long, default_value_t = 3)]
        last: usize,
    },
    /// Past sessions: list, show, compare, annotate, import.
    Sessions {
        #[command(subcommand)]
        cmd: sessions::SessionsCmd,
    },
    /// Analysis of kept sessions: the library, laps side by side corner by
    /// corner, channel statistics and histograms (what the studio shows).
    Lab {
        #[command(subcommand)]
        cmd: lab::LabCmd,
    },
    /// Ask the kept sessions anything in SQL (DuckDB): every frame driven,
    /// every car, every corner of every lap. `--schema` tells the tables.
    Query {
        /// One SELECT (or WITH, FROM, DESCRIBE, SUMMARIZE).
        sql: Option<String>,
        #[arg(long)]
        schema: bool,
    },
    /// Record normalized telemetry to NDJSON without serving.
    Record {
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 10.0)]
        hz: f64,
    },
    /// Tell the game: the pit crew's list, chat, recording, in-car settings
    /// (under the capabilities in control.json).
    Control {
        #[command(subcommand)]
        cmd: control::ControlCmd,
    },
    /// One set of button assignments for every game: keep it as a profile,
    /// import it from a game already set up, write it into the others.
    Bind {
        #[command(subcommand)]
        cmd: bind::BindCmd,
    },
    /// Diagnose game connection, server and skill installation.
    Doctor,
    /// Serve every question as a tool of an MCP server on stdin/stdout
    /// (Model Context Protocol), for agents that call tools.
    Mcp {
        /// Longest a tool call may take, in seconds.
        #[arg(long, default_value_t = 60)]
        timeout: u64,
    },
    /// Manage the bundled agent skill.
    Skill {
        #[command(subcommand)]
        cmd: skill::SkillCmd,
    },
}

/// The stack the commands run on. A debug build of `vr mcp` needs more
/// than the 1 MiB Windows gives the main thread (it overflowed there at
/// 900 KiB on Linux), so the commands get a thread of their own.
const STACK: usize = 16 << 20;

fn main() -> ExitCode {
    std::thread::Builder::new()
        .name("vr".into())
        .stack_size(STACK)
        .spawn(command)
        .expect("a thread for the command")
        .join()
        .unwrap_or(ExitCode::FAILURE)
}

fn command() -> ExitCode {
    let cli = Cli::parse();
    let verbose = matches!(cli.cmd, Cmd::Serve { .. } | Cmd::Record { .. });
    init_logging(verbose);
    match run(cli) {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e:#}");
            if e.downcast_ref::<NoData>().is_some() {
                ExitCode::from(EXIT_NO_DATA)
            } else if matches!(e.downcast_ref::<ApiError>(), Some(ApiError::NotFound(_))) {
                ExitCode::from(EXIT_NOT_FOUND)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

fn init_logging(verbose: bool) {
    let default = if verbose { "info" } else { "warn" };
    let filter = tracing_subscriber::EnvFilter::try_from_env("VR_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new(default));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(logging::Lines::to(std::io::stderr()))
        .try_init();
}

trait Render: Serialize {
    fn text(&self) -> String;
    fn has_data(&self) -> bool {
        true
    }
}

macro_rules! render {
    ($($t:ty => $has:expr),* $(,)?) => {
        $(impl Render for $t {
            fn text(&self) -> String { self.to_text() }
            fn has_data(&self) -> bool { let f: fn(&$t) -> bool = $has; f(self) }
        })*
    };
}

render! {
    Brief => |r| r.session.is_some(),
    StandingsReport => |r| !r.rows.is_empty(),
    GapReport => |_| true,
    FuelReport => |r| r.fuel.is_some(),
    LapsReport => |r| r.car.is_some(),
    ForecastReport => |r| r.position.is_some(),
    SectorsReport => |r| r.basis != SectorBasis::None,
    Speech => |r| !r.text.is_empty(),
    EventsReport => |_| true,
    CarReport => |r| r.car.is_some(),
    DriverReport => |r| r.car.is_some(),
    ChannelsReport => |r| r.total > 0,
    InfoReport => |r| r.value.is_some(),
    SetupReport => |r| r.setup.is_some() || !r.controls.is_empty(),
    HandlingReport => |r| r.meta.session_time_s.is_some(),
    StrategyReport => |r| r.lap.is_some(),
    LiveReport => |r| !r.values.is_empty(),
    WaitReport => |r| r.hit.is_some(),
    LiveHistoryReport => |r| !r.t.is_empty(),
    RivalReport => |r| r.spec.is_some(),
}

impl Render for SnapshotReport {
    fn text(&self) -> String {
        // The frame is too rich for a useful text form; JSON is the text.
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
    fn has_data(&self) -> bool {
        self.frame.is_some()
    }
}

/// The race as it is, for the `now_*` tables: only from a running server.
fn live_tables(server: Option<&str>) -> Option<vr_server::lake::Live> {
    let c = client::find_server(server)?;
    let frame = c.snapshot().ok()?.frame;
    let channels = c
        .channels(&ChannelsParams::default())
        .map(|r| r.channels)
        .unwrap_or_default();
    let history = c
        .live_history(&LiveHistoryParams {
            seconds: Some(HISTORY_S),
            ..Default::default()
        })
        .ok();
    Some(vr_server::lake::Live {
        frame,
        channels,
        history,
    })
}

fn query(
    sql: Option<String>,
    schema: bool,
    server: Option<&str>,
    fmt: Format,
) -> anyhow::Result<ExitCode> {
    let sql = match sql {
        Some(s) if !schema => s,
        _ => {
            println!("{}", *vr_server::lake::SCHEMA);
            return Ok(ExitCode::SUCCESS);
        }
    };
    let live = vr_server::lake::mentions_now(&sql)
        .then(|| live_tables(server))
        .flatten();
    match vr_server::lake::query_live(&vr_server::sessions_dir(), &sql, live) {
        Ok(r) => {
            match fmt {
                Format::Json => crate::out::json(&r)?,
                _ => print!("{}", r.to_text()),
            }
            Ok(ExitCode::SUCCESS)
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            Ok(ExitCode::FAILURE)
        }
    }
}

fn emit<T: Render>(fmt: Format, v: ApiResult<T>) -> anyhow::Result<ExitCode> {
    let v = v?;
    match fmt {
        Format::Text => print!("{}", v.text()),
        Format::Json => crate::out::json(&v)?,
    }
    Ok(if v.has_data() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(EXIT_NO_DATA)
    })
}

fn run(cli: Cli) -> anyhow::Result<ExitCode> {
    // A selection reads JSON: `--select` implies `-f json`.
    let fmt = if cli.select.is_some() {
        Format::Json
    } else {
        cli.format
    };
    crate::out::set_select(cli.select.clone());
    let server = cli.server.as_deref();
    match cli.cmd {
        Cmd::Serve {
            port,
            record,
            record_hz,
            if_needed,
            no_sessions,
            keep_sessions,
            no_import,
            control_bypass,
        } => {
            if if_needed && let Some(c) = client::find_server(server) {
                eprintln!("already served by {}", c.base());
                return Ok(ExitCode::SUCCESS);
            }
            // Demo races are not the driver's.
            let keep = cli.src.keeps(keep_sessions, no_sessions);
            let record = record.map(|p| (p, record_hz));
            serve(&cli.src, port, record, keep, !no_import, control_bypass)
        }
        Cmd::Record { out, hz } => record(&cli.src, out, hz),
        Cmd::Watch => watch(&cli.src, server, fmt),
        Cmd::Wait {
            event,
            when,
            timeout,
        } => wait(&cli.src, server, fmt, Wait::new(event, when), timeout),
        Cmd::Live { hz: Some(hz), .. } => live(&cli.src, server, hz),
        Cmd::Doctor => doctor::run(server, fmt),
        Cmd::Bind { cmd } => bind::run(cmd, fmt),
        Cmd::Control { cmd } => control::run(cmd, &cli.src, server, fmt),
        Cmd::Rival { car, off } => {
            let Some(c) = client::find_server(server) else {
                anyhow::bail!("following a rival needs `vr serve` running");
            };
            if car.is_none() && !off {
                return emit(fmt, c.rival());
            }
            // `--off` sends no car: following stops.
            emit(fmt, c.set_rival(&RivalParams { car }))
        }
        Cmd::Mcp { timeout } => {
            let tools = mcp::tools(&<Cli as clap::CommandFactory>::command());
            let mut globals = cli.src.to_args();
            if let Some(s) = server {
                globals.extend(["--server".to_string(), s.to_string()]);
            }
            let runner = mcp::SelfRunner {
                exe: std::env::current_exe()?,
                globals,
                timeout: std::time::Duration::from_secs(timeout),
            };
            mcp::serve(&tools, &runner, std::io::stdin().lock(), std::io::stdout())?;
            Ok(ExitCode::SUCCESS)
        }
        Cmd::Skill { cmd } => skill::run(cmd),
        Cmd::Sessions { cmd } => sessions::run(cmd, fmt),
        Cmd::Lab { cmd } => lab::run(cmd, fmt),
        Cmd::Query { sql, schema } => query(sql, schema, server, fmt),
        cmd => {
            let backend = client::resolve(&cli.src, server)?;
            let api = backend.api();
            match cmd {
                Cmd::Brief => emit(fmt, api.brief()),
                Cmd::Standings {
                    top,
                    around,
                    overall,
                } => emit(
                    fmt,
                    api.standings(&StandingsParams {
                        top,
                        around,
                        class_only: overall.then_some(false),
                    }),
                ),
                Cmd::Gap { car, window } => emit(
                    fmt,
                    api.gaps(&GapParams {
                        car,
                        window_s: window,
                    }),
                ),
                Cmd::Fuel => emit(fmt, api.fuel()),
                Cmd::Strategy => emit(fmt, api.strategy()),
                Cmd::Forecast => emit(fmt, api.forecast()),
                Cmd::Live {
                    last: Some(seconds),
                    keys,
                    every,
                    ..
                } => emit(
                    fmt,
                    api.live_history(&LiveHistoryParams {
                        seconds: Some(seconds),
                        keys,
                        every,
                    }),
                ),
                Cmd::Live { .. } => emit(fmt, api.live()),
                Cmd::Laps { car, last } => emit(
                    fmt,
                    api.laps(&LapsParams {
                        car,
                        last: Some(last),
                    }),
                ),
                Cmd::Driver { car, laps } => emit(
                    fmt,
                    api.driver(&DriverParams {
                        car,
                        laps: Some(laps),
                    }),
                ),
                Cmd::Sectors { car } => emit(fmt, api.sectors(&SectorsParams { car })),
                Cmd::Say { topic } => {
                    let corners = (topic == SpeechTopic::Losing)
                        .then(sessions::live_corners)
                        .flatten();
                    emit(fmt, speak_with(api, topic, corners.as_ref()))
                }
                Cmd::Events { since, limit } => emit(
                    fmt,
                    api.events(&EventsParams {
                        since,
                        limit: Some(limit),
                    }),
                ),
                Cmd::Snapshot => emit(fmt, api.snapshot()),
                Cmd::Car => emit(fmt, api.car()),
                Cmd::Channels { filter } => emit(
                    fmt,
                    api.channels(&ChannelsParams {
                        filter: Some(filter.join(" ")),
                    }),
                ),
                Cmd::Info { path } => emit(fmt, api.info(&InfoParams { path })),
                Cmd::Setup => emit(fmt, api.setup()),
                Cmd::Handling { last } => {
                    emit(fmt, api.handling(&HandlingParams { last: Some(last) }))
                }
                _ => unreachable!(),
            }
        }
    }
}

fn serve(
    src: &SourceArgs,
    port: u16,
    record: Option<(PathBuf, f64)>,
    keep: bool,
    import: bool,
    control_bypass: bool,
) -> anyhow::Result<ExitCode> {
    let factory = src.factory(1.0)?;
    let policy_path = vr_server::control::policy_path();
    let mut policy = vr_server::control::Policy::load(&policy_path)?;
    policy.bypass |= control_bypass;
    tracing::info!(
        "commands to the game: {} ({})",
        if policy.bypass {
            "bypass"
        } else {
            "as control.json says"
        },
        policy_path.display()
    );
    let control =
        vr_server::control::Control::new(policy, src.controller(), keys::for_this_computer())
            .shared(vr_server::control::history_path(&policy_path))
            .logged(vr_server::control::log_path(&policy_path));
    let state: SharedState = Arc::new(RwLock::new(RaceState::new(
        src.game_id(),
        src.source_kind(true),
        vr_core::Capabilities::ALL,
    )));
    let (tx, _) = tokio::sync::broadcast::channel(256);
    let stop = Arc::new(AtomicBool::new(false));
    let store = vr_server::SessionStore::new(vr_server::sessions_dir());
    let cfg = vr_server::CollectorConfig {
        record,
        sessions: keep.then(|| store.clone()),
        ..Default::default()
    };
    let collector =
        vr_server::spawn_collector(factory, state.clone(), tx.clone(), cfg, stop.clone())?;
    if let Some(dir) = src.inbox(keep, import, dirs::document_dir().as_deref()) {
        inbox::spawn(dir, store.clone(), state.clone(), stop.clone());
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let game = src.game_id().to_string();
    let pid = std::process::id();
    let app = vr_server::AppState {
        state,
        events: tx,
        sessions: Some(store),
        control: Arc::new(std::sync::Mutex::new(control)),
    };
    let result = rt.block_on(vr_server::serve(
        app,
        addr,
        async {
            let _ = tokio::signal::ctrl_c().await;
        },
        move |bound| {
            let url = format!("http://{bound}");
            let info = vr_server::ServerInfo {
                url: url.clone(),
                pid,
                game,
                started_ms: now_ms(),
            };
            match vr_server::write_discovery(&info) {
                Ok(p) => tracing::info!(
                    "serving on {url} (past sessions: {url}/, discovery: {})",
                    p.display()
                ),
                Err(e) => tracing::warn!("serving on {url}; could not write discovery file: {e}"),
            }
        },
    ));
    stop.store(true, Ordering::Relaxed);
    vr_server::clear_discovery(pid);
    let _ = collector.join();
    result?;
    Ok(ExitCode::SUCCESS)
}

fn record(src: &SourceArgs, out: PathBuf, hz: f64) -> anyhow::Result<ExitCode> {
    let mut factory = src.factory(1.0)?;
    let mut rec = vr_replay::Recorder::create(&out, hz)?;
    let stop = Arc::new(AtomicBool::new(false));
    {
        let stop = stop.clone();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        std::thread::spawn(move || {
            rt.block_on(async {
                let _ = tokio::signal::ctrl_c().await;
            });
            stop.store(true, Ordering::Relaxed);
        });
    }
    let mut frames = 0u64;
    tracing::info!("recording to {} (Ctrl-C to stop)", out.display());
    'outer: while !stop.load(Ordering::Relaxed) {
        let mut s = match factory() {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("waiting for game: {e}");
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
        };
        while !stop.load(Ordering::Relaxed) {
            match s.poll(Duration::from_millis(250))? {
                Poll::Frame(f) => {
                    rec.record(&f)?;
                    frames += 1;
                }
                Poll::Idle => {}
                Poll::Disconnected if s.reconnectable() => continue 'outer,
                Poll::Disconnected => break 'outer,
            }
        }
    }
    rec.flush()?;
    eprintln!("recorded {frames} frames to {}", out.display());
    Ok(ExitCode::SUCCESS)
}

fn print_event(fmt: Format, e: &Event) {
    match fmt {
        Format::Text => println!("{}", render::event_to_text(e)),
        Format::Json => match crate::out::render(e) {
            Ok(line) => println!("{line}"),
            Err(err) => eprintln!("error: {err:#}"),
        },
    }
}

/// One line per sample; the reader ends it by closing the pipe.
fn live(src: &SourceArgs, server: Option<&str>, hz: f64) -> anyhow::Result<ExitCode> {
    use std::io::Write;
    let mut out = std::io::stdout();
    let mut print = move |r: &vr_engine::LiveReport| -> bool {
        serde_json::to_string(r)
            .is_ok_and(|line| writeln!(out, "{line}").is_ok() && out.flush().is_ok())
    };
    if !src.explicit()
        && let Some(c) = client::find_server(server)
    {
        c.stream_live(hz, |r| print(&r))?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut factory = src.factory(1.0)?;
    let mut st = RaceState::new(
        src.game_id(),
        src.source_kind(true),
        vr_core::Capabilities::ALL,
    );
    let mut s = factory().map_err(|e| anyhow::Error::new(NoData(e.to_string())))?;
    let every = Duration::from_secs_f64(1.0 / hz.clamp(0.1, 60.0));
    let mut last: Option<std::time::Instant> = None;
    loop {
        match s.poll(Duration::from_millis(250))? {
            Poll::Frame(f) => {
                st.ingest(*f);
                if last.is_none_or(|t| t.elapsed() >= every) {
                    last = Some(std::time::Instant::now());
                    if !print(&st.live()?) {
                        break;
                    }
                }
            }
            Poll::Idle => {}
            Poll::Disconnected => break,
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn wait(
    src: &SourceArgs,
    server: Option<&str>,
    fmt: Format,
    mut w: Wait,
    timeout: f64,
) -> anyhow::Result<ExitCode> {
    if w.is_empty() {
        anyhow::bail!("nothing to wait for: give --event and/or --when");
    }
    let start = std::time::Instant::now();
    let limit = Duration::from_secs_f64(timeout.max(0.0));
    let done = |meta: Meta, hit: Option<Hit>| {
        emit(
            fmt,
            Ok(WaitReport {
                meta,
                timed_out: hit.is_none(),
                hit,
                waited_s: start.elapsed().as_secs_f64(),
            }),
        )
    };
    if !src.explicit()
        && let Some(c) = client::find_server(server)
    {
        loop {
            let events = c.events(&EventsParams {
                since: w.since(),
                limit: Some(1000),
            })?;
            let live = c.live()?;
            if let Some(hit) = w.check(&events, &live) {
                return done(live.meta, Some(hit));
            }
            let left = limit.saturating_sub(start.elapsed());
            if left.is_zero() {
                return done(live.meta, None);
            }
            std::thread::sleep(Duration::from_millis(200).min(left));
        }
    }
    // No server: run the source in-process.
    let mut factory = src.factory(1.0)?;
    let mut st = RaceState::new(
        src.game_id(),
        src.source_kind(true),
        vr_core::Capabilities::ALL,
    );
    let mut s = factory().map_err(|e| anyhow::Error::new(NoData(e.to_string())))?;
    loop {
        let left = limit.saturating_sub(start.elapsed());
        if left.is_zero() {
            break;
        }
        match s.poll(left.min(Duration::from_millis(250)))? {
            Poll::Frame(f) => {
                st.ingest(*f);
                let events = st.events(&EventsParams {
                    since: w.since(),
                    limit: Some(usize::MAX),
                })?;
                let live = st.live()?;
                if let Some(hit) = w.check(&events, &live) {
                    return done(live.meta, Some(hit));
                }
            }
            Poll::Idle => {}
            Poll::Disconnected => break,
        }
    }
    done(st.live()?.meta, None)
}

fn watch(src: &SourceArgs, server: Option<&str>, fmt: Format) -> anyhow::Result<ExitCode> {
    if !src.explicit()
        && let Some(c) = client::find_server(server)
    {
        eprintln!("watching events from {} (Ctrl-C to stop)", c.base());
        c.stream_events(|e| {
            print_event(fmt, &e);
            true
        })?;
        return Ok(ExitCode::SUCCESS);
    }
    // No server: run the source in-process.
    let mut factory = src.factory(1.0)?;
    let mut st = RaceState::new(
        src.game_id(),
        src.source_kind(true),
        vr_core::Capabilities::ALL,
    );
    let mut s = factory().map_err(|e| anyhow::Error::new(NoData(e.to_string())))?;
    eprintln!("watching {} in-process (Ctrl-C to stop)", s.game());
    loop {
        match s.poll(Duration::from_millis(250))? {
            Poll::Frame(f) => {
                let before = st.event_log().last_seq();
                st.ingest(*f);
                for e in st.event_log().since(before, usize::MAX) {
                    print_event(fmt, &e);
                }
            }
            Poll::Idle => {}
            Poll::Disconnected => break,
        }
    }
    Ok(ExitCode::SUCCESS)
}
