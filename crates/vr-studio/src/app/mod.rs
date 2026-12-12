//! The studio: the kept sessions on the left, the laps of one in the middle
//! drawn on one distance, the track and the corners on the right.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::widget::canvas::{self, Cache};
use iced::widget::{Space, container, row, text};
use iced::{Center, Color, Element, Fill, Task, Theme};
use shadcn_iced::button::{self, Variant};
use shadcn_iced::prelude::*;
use shadcn_iced::{badge, font, style};
use tokio::sync::mpsc::UnboundedSender;
use vr_agent::agent::{AgentCmd, AgentEvent, ToolState, Turn};
use vr_engine::SessionRecord;
use vr_engine::render::fmt_lap;
use vr_lab::coach::how;
use vr_lab::compare::{self, Ideal, Overlay, SegmentRow};
use vr_lab::lap::{LapData, Want};
use vr_lab::library::{Entry, Filter};
use vr_lab::math::Definition;
use vr_lab::sheet::Sheet;
use vr_lab::stats::Span;
use vr_server::SessionStore;

use crate::coach;
use crate::graph::{Graph, Interaction, Strip};
use crate::map::{self, Map};

mod board;
mod view;

pub use board::{LapPanel, PanelId};

/// A lap of a session.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub session: String,
    pub lap: i32,
}

/// A lap in the list of the open session.
#[derive(Debug, Clone, PartialEq)]
pub struct LapRow {
    pub lap: i32,
    pub time_s: Option<f64>,
    pub pit: bool,
    pub invalid: bool,
}

/// Channels shown together, the way an engineer looks at one thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    Driver,
    Tyres,
    Suspension,
    Engine,
}

impl Preset {
    pub const ALL: [Preset; 4] = [
        Preset::Driver,
        Preset::Tyres,
        Preset::Suspension,
        Preset::Engine,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Driver => "ドライビング",
            Preset::Tyres => "タイヤ",
            Preset::Suspension => "サスペンション",
            Preset::Engine => "エンジン",
        }
    }

    pub fn channels(self) -> &'static [&'static str] {
        match self {
            Preset::Driver => &vr_lab::channels::DEFAULT,
            Preset::Tyres => &[
                "speed_kmh",
                "lf_temp_m_c",
                "rf_temp_m_c",
                "lr_temp_m_c",
                "rr_temp_m_c",
            ],
            Preset::Suspension => &[
                "speed_kmh",
                "lf_ride_mm",
                "rr_ride_mm",
                "lf_shock_mps",
                "rr_shock_mps",
            ],
            Preset::Engine => &["speed_kmh", "rpm", "gear", "throttle_pct", "water_temp_c"],
        }
    }
}

/// The two screens: the sessions kept, and one session's analysis, which
/// has the whole window to itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Library,
    Analysis,
}

/// How the sessions are listed: newest first, or by track and car with the
/// fastest first, to find the record to beat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Newest,
    Track,
}

/// The panels either side of the analysis, which can give their room to
/// the graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Panel {
    Laps,
    Side,
}

/// What the middle of the studio shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Channels against the distance.
    Graphs,
    /// Every lap on one line.
    Sheet,
    /// One channel against another.
    Scatter,
    /// How each lap brakes for each corner.
    Brakes,
    /// The session as it went: each lap, its place and what happened.
    Race,
    /// The garage setup, against the last run of the car on the track.
    Setup,
}

/// Where the AI is: put away, beside the analysis, or with the whole
/// window for its board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ai {
    #[default]
    Closed,
    /// A column on the right, beside whatever tab is open: questions and
    /// answers as a conversation, the analysis still in view.
    Side,
    /// The answers' board over the middle, laid out in two columns.
    Full,
}

/// The id of the box the questions are typed in, focused when the AI
/// opens.
pub const AI_INPUT: &str = "ai-input";

impl Mode {
    /// The modes about the laps compared, with the lap list and the map
    /// beside them; the others are tables of the whole session.
    pub fn beside(self) -> bool {
        matches!(self, Mode::Graphs | Mode::Scatter | Mode::Brakes)
    }

    /// Drawn along the distance, so a zoomed stretch is part of it.
    pub fn on_distance(self) -> bool {
        matches!(self, Mode::Graphs | Mode::Scatter)
    }

    pub const ALL: [Mode; 6] = [
        Mode::Graphs,
        Mode::Sheet,
        Mode::Scatter,
        Mode::Brakes,
        Mode::Race,
        Mode::Setup,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Graphs => "グラフ",
            Mode::Sheet => "ランシート",
            Mode::Scatter => "散布図",
            Mode::Brakes => "コーナー",
            Mode::Race => "レース",
            Mode::Setup => "セットアップ",
        }
    }
}

/// Pairs of channels drawn one against the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pair {
    /// Lateral against longitudinal G: how much of the grip is used.
    Grip,
    /// Steering against speed: understeer shows as more lock for the speed.
    Steering,
    /// Deceleration against brake pressure, braking only: how much of the
    /// pedal turns into slowing down, and where the tyres stop giving more.
    Braking,
}

impl Pair {
    pub const ALL: [Pair; 3] = [Pair::Grip, Pair::Steering, Pair::Braking];

    pub fn label(self) -> &'static str {
        match self {
            Pair::Grip => "G-G",
            Pair::Steering => "速度と舵角",
            Pair::Braking => "ブレーキと減速G",
        }
    }

    /// The channels across and up.
    pub fn keys(self) -> (&'static str, &'static str) {
        match self {
            Pair::Grip => ("lat_g", "long_g"),
            Pair::Steering => ("speed_kmh", "steer_deg"),
            Pair::Braking => ("brake_pct", "long_g"),
        }
    }

    /// Both axes on one scale: a circle of grip stays a circle.
    pub fn same_scale(self) -> bool {
        self == Pair::Grip
    }

    /// Whether a point belongs: braking points only for the brake.
    pub fn keeps(self, x: f64) -> bool {
        self != Pair::Braking || x >= vr_lab::stats::PEDAL_ON_PCT
    }
}

/// What is drawn: the laps on one distance and what follows from them.
#[derive(Debug, Clone)]
pub struct View {
    pub keys: Vec<Key>,
    pub overlay: Overlay,
    /// Each lap behind the reference at each distance.
    pub delta: Vec<Vec<f64>>,
    pub rows: Vec<SegmentRow>,
    pub ideal: Option<Ideal>,
    pub line: map::Line,
    pub length: f64,
    pub names: Vec<String>,
    /// Where each named corner begins, for the graphs.
    pub marks: Vec<(String, f64)>,
    /// The middle of each named corner, for the map.
    pub labels: Vec<(String, f64)>,
    /// What the driver changed in the car on the laps shown, and where.
    pub adjustments: Vec<(f64, String)>,
    /// Each stretch in the color of what the first lap compared lost or
    /// gained there.
    pub stretches: Vec<(f64, f64, Color)>,
    /// Each stop of the reference and every lap through it, with each
    /// lap's pedal against the time since its brake point.
    pub brakes: Vec<(vr_lab::brake::Zone, BrakePlot)>,
    /// The exit after each stop, with each lap's throttle and speed
    /// against the time since it went back on.
    pub exits: Vec<(vr_lab::exit::Exit, BrakePlot)>,
    /// How the car turns for its steering, by part of the corner and
    /// speed, and in each corner.
    pub balance: Option<vr_lab::balance::Balance>,
    /// The line of each lap through each corner against the reference's.
    pub lines: Vec<vr_lab::line::CornerLine>,
    /// Each tyre of each lap shown.
    pub tyres: Vec<vr_lab::tyres::LapTyres>,
    /// Ride heights, the floor and the dampers over the laps shown.
    pub platform: Option<vr_lab::platform::Platform>,
}

/// The pedal and the deceleration of each lap through a stop, against the
/// time since its own brake point: one shape over another.
#[derive(Debug, Clone, PartialEq)]
pub struct BrakePlot {
    /// Seconds from the brake point, every [`PLOT_DT`].
    pub grid: Vec<f64>,
    pub brake: Vec<Vec<f64>>,
    pub decel: Vec<Vec<f64>>,
}

/// Seconds between two points of a brake plot.
pub const PLOT_DT: f64 = 0.02;
/// Seconds drawn before the brake point.
pub const PLOT_BEFORE: f64 = 0.3;

/// The plot of a stop: from [`PLOT_BEFORE`] ahead of each lap's brake
/// point to half a second past the longest press. Laps with no press there
/// are NaN.
/// The stops of laps and their plots, from the channels the brake
/// analysis reads, the first lap the reference.
pub fn brake_zones(
    data: &[&LapData],
    segments: &[vr_lab::Segment],
) -> Vec<(vr_lab::brake::Zone, BrakePlot)> {
    corners(data, segments).stops
}

/// The stops and the exits of laps, and their plots: the exit plot holds
/// the throttle where the brake plot holds the pedal, and the speed where
/// it holds the deceleration. With them, how the car turns in each.
#[derive(Debug, Clone, Default)]
pub struct Corners {
    pub stops: Vec<(vr_lab::brake::Zone, BrakePlot)>,
    pub exits: Vec<(vr_lab::exit::Exit, BrakePlot)>,
    pub balance: Option<vr_lab::balance::Balance>,
    pub lines: Vec<vr_lab::line::CornerLine>,
}

/// The stops and the exits of laps, the first lap the reference.
pub fn corners(data: &[&LapData], segments: &[vr_lab::Segment]) -> Corners {
    let laps: Vec<LapData> = data
        .iter()
        .map(|d| {
            let mut l = d.clone_without_channels();
            for (c, v) in &d.channels {
                if vr_lab::brake::reads(c) {
                    l.channels.insert(c.clone(), v.clone());
                }
            }
            l.x.clone_from(&d.x);
            l.y.clone_from(&d.y);
            vr_lab::line::with_line(l)
        })
        .collect();
    let o = compare::overlay(&laps, 1.0);
    let zones = vr_lab::brake::zones(&o, segments, 0);
    let exits = vr_lab::exit::exits(&o, &zones, 0)
        .into_iter()
        .map(|e| {
            let plot = exit_plot(&o, &e);
            (e, plot)
        })
        .collect();
    let balance = vr_lab::balance::balance(&o, &zones, 0);
    let lines = vr_lab::line::lines(&o, &zones, 0);
    let stops = zones
        .into_iter()
        .map(|z| {
            let plot = brake_plot(&o, &z);
            (z, plot)
        })
        .collect();
    Corners {
        stops,
        exits,
        balance,
        lines,
    }
}

/// The plot of an exit: from [`PLOT_BEFORE`] ahead of each lap's throttle
/// going back on to a second past the longest to full; the throttle and
/// the speed.
pub fn exit_plot(o: &Overlay, e: &vr_lab::exit::Exit) -> BrakePlot {
    let after = e
        .laps
        .iter()
        .filter_map(|l| l.shape.as_ref()?.to_full_s)
        .fold(0.0, f64::max)
        + 1.0;
    let n = ((PLOT_BEFORE + after) / PLOT_DT).round() as usize + 1;
    let grid = (0..n).map(|i| i as f64 * PLOT_DT - PLOT_BEFORE).collect();
    let mut throttle = Vec::new();
    let mut speed = Vec::new();
    for (l, lap) in o.laps.iter().zip(&e.laps) {
        let read = |key: &str| {
            lap.shape
                .as_ref()
                .and_then(|s| {
                    vr_lab::brake::pedal_by_time(
                        l,
                        s.pickup_m,
                        &o.grid,
                        key,
                        (PLOT_BEFORE, after, PLOT_DT),
                    )
                })
                .unwrap_or_else(|| vec![f64::NAN; n])
        };
        throttle.push(read("throttle_pct"));
        speed.push(read("speed_kmh"));
    }
    BrakePlot {
        grid,
        brake: throttle,
        decel: speed,
    }
}

/// The stop for `corner`, else the corner the first lap compared loses
/// most in, its stop and exit together (the first of equals; the
/// reference's first alone).
pub fn pick_stop(
    stops: &[(vr_lab::brake::Zone, BrakePlot)],
    exits: &[(vr_lab::exit::Exit, BrakePlot)],
    corner: Option<&str>,
) -> Option<usize> {
    if let Some(i) = corner.and_then(|c| stops.iter().position(|(z, _)| z.corner == c)) {
        return Some(i);
    }
    let loss = |i: usize| corner_loss(&stops[i].0, exits).unwrap_or(0.0);
    (0..stops.len()).max_by(|&a, &b| loss(a).total_cmp(&loss(b)).then(b.cmp(&a)))
}

/// The exit after a stop: the one that starts where it ends.
pub fn exit_of<'a>(
    z: &vr_lab::brake::Zone,
    exits: &'a [(vr_lab::exit::Exit, BrakePlot)],
) -> Option<&'a (vr_lab::exit::Exit, BrakePlot)> {
    exits
        .iter()
        .find(|(e, _)| e.corner == z.corner && e.from_m == z.to_m)
}

/// The line through the corner of a stop.
pub fn line_of<'a>(
    z: &vr_lab::brake::Zone,
    lines: &'a [vr_lab::line::CornerLine],
) -> Option<&'a vr_lab::line::CornerLine> {
    lines.iter().find(|c| c.corner == z.corner)
}

/// What the first lap compared loses through a corner: its stop and the
/// exit after it. None where only the reference is shown.
pub fn corner_loss(
    z: &vr_lab::brake::Zone,
    exits: &[(vr_lab::exit::Exit, BrakePlot)],
) -> Option<f64> {
    let stop = z.laps.get(1)?.total_s;
    let exit = exit_of(z, exits)
        .and_then(|(e, _)| e.laps.get(1))
        .map_or(0.0, |l| l.total_s);
    Some(stop + exit)
}

pub fn brake_plot(o: &Overlay, z: &vr_lab::brake::Zone) -> BrakePlot {
    let after = z
        .laps
        .iter()
        .filter_map(|l| l.shape.as_ref())
        .map(|s| s.to_peak_s + s.hold_s + s.release_s)
        .fold(0.0, f64::max)
        + 0.5;
    let n = ((PLOT_BEFORE + after) / PLOT_DT).round() as usize + 1;
    let grid = (0..n).map(|i| i as f64 * PLOT_DT - PLOT_BEFORE).collect();
    let mut brake = Vec::new();
    let mut decel = Vec::new();
    for (l, lap) in o.laps.iter().zip(&z.laps) {
        let read = |key: &str| {
            lap.shape
                .as_ref()
                .and_then(|s| {
                    vr_lab::brake::pedal_by_time(
                        l,
                        s.onset_m,
                        &o.grid,
                        key,
                        (PLOT_BEFORE, after, PLOT_DT),
                    )
                })
                .unwrap_or_else(|| vec![f64::NAN; n])
        };
        brake.push(read("brake_pct"));
        decel.push(read("long_g").into_iter().map(|g| -g).collect());
    }
    BrakePlot { grid, brake, decel }
}

#[derive(Debug, Clone)]
pub enum Message {
    Library(Result<Vec<Entry>, String>),
    Screen(Screen),
    Order(Order),
    /// Shows or hides a panel beside the analysis.
    Panel(Panel),
    Filter(String),
    Refresh,
    Open(String),
    Opened(Result<Box<SessionRecord>, String>),
    Toggle(i32),
    Reference(Key),
    /// Opens a lap of the race log in the graphs, against the reference.
    Inspect(i32),
    Loaded(Key, Result<Arc<LapData>, String>),
    Graph(Interaction),
    Pick(f64),
    Segment(usize),
    Preset(Preset),
    Mode(Mode),
    Pair(Pair),
    /// Shows this stop in the brake tab.
    BrakeZone(usize),
    /// Pointing on the brake plot: seconds from the brake point.
    BrakeGraph(Interaction),
    Sheet(String, Result<Box<Sheet>, String>),
    MathInput(String),
    AddMath,
    RemoveMath(String),
    AddChannel(String),
    RemoveChannel(String),
    TagInput(String),
    AddTag,
    RemoveTag(String),
    Tagged(Result<Box<SessionRecord>, String>),
    /// Keeps the reference lap when another session of the track opens,
    /// or lets it go.
    Pin(bool),
    /// Lists the stretches by time lost, or round the lap.
    ByLoss(bool),
    /// Graphs against the reference lap's time, not distance.
    TimeAxis(bool),
    Nav(Nav),
    /// The last run of the same car on the same track, for the setup.
    Previous(String, Option<Box<SessionRecord>>),
    CoachInput(String),
    /// Opens the AI beside the analysis or over it, or puts it away.
    Ai(Ai),
    /// Shows an answer's laps and stretch in the graphs.
    OpenInGraphs(String),
    /// Shows these laps through this stretch in the graphs, with some of
    /// the way in and out: a corner of an answer's table.
    ShowStretch(Vec<Key>, (f64, f64)),
    /// Shows these laps in the brake tab, at the stop for this corner.
    ShowStop(Vec<Key>, Option<String>),
    /// Opens or folds an earlier answer beside the analysis.
    Unfold(String),
    /// Opens the AI if it is put away and asks this: the question about
    /// what is selected.
    AskAbout(String),
    /// Pointing and zooming on a lap panel of the board.
    BoardGraph(PanelId, Interaction),
    /// A button of a surface: sent to the agent with its context.
    BoardAction(String, String),
    /// Takes a surface off the board.
    ClosePanel(String),
    /// Puts a surface first on the board.
    RaisePanel(String),
    /// Puts the board back as it was before the last change.
    UndoBoard,
    ShowLog(bool),
    /// Asks this question (an example on the empty board).
    AskThis(String),
    /// The board kept for a session, read when it opens.
    BoardKept(String, vr_lab::board::Board),
    /// Shows or hides what the coach is told with each question.
    ShowBrief(bool),
    /// Asks the coach what is typed, or the usual question.
    Ask,
    StopCoach,
    Coach(coach::Event),
}

/// What the keyboard does, away from the text boxes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Nav {
    /// Moves the cursor along the lap, metres; the window follows it.
    Step(f64),
    /// Narrows (below 1) or widens the window around the cursor.
    Zoom(f64),
    /// The whole lap.
    Reset,
    /// The stretch before (-1) or after (1) the one at the cursor.
    Stretch(i32),
    Mode(Mode),
    /// Opens the AI beside the analysis, ready to type.
    Ai,
}

/// Metres the cursor moves on an arrow, and with Shift.
pub const STEP_M: f64 = 10.0;
pub const LEAP_M: f64 = 100.0;

impl Nav {
    /// The key pressed, as a move: arrows step the cursor (Shift for
    /// further), up and down zoom, Escape shows the whole lap, `[` and `]`
    /// go from stretch to stretch, 1 to 5 open the tabs, `/` opens the AI.
    pub fn of(key: &iced::keyboard::Key, shift: bool) -> Option<Nav> {
        use iced::keyboard::Key;
        use iced::keyboard::key::Named;
        let step = if shift { LEAP_M } else { STEP_M };
        Some(match key {
            Key::Named(Named::ArrowLeft) => Nav::Step(-step),
            Key::Named(Named::ArrowRight) => Nav::Step(step),
            Key::Named(Named::ArrowUp) => Nav::Zoom(0.8),
            Key::Named(Named::ArrowDown) => Nav::Zoom(1.25),
            Key::Named(Named::Escape) => Nav::Reset,
            Key::Character(c) => match c.as_str() {
                "[" => Nav::Stretch(-1),
                "]" => Nav::Stretch(1),
                "/" => Nav::Ai,
                d => {
                    let n: usize = d.parse().ok()?;
                    Nav::Mode(*Mode::ALL.get(n.checked_sub(1)?)?)
                }
            },
            _ => return None,
        })
    }
}

fn key_pressed(e: iced::keyboard::Event) -> Option<Message> {
    match e {
        iced::keyboard::Event::KeyPressed { key, modifiers, .. } => {
            Nav::of(&key, modifiers.shift()).map(Message::Nav)
        }
        _ => None,
    }
}

/// Who said a line of the coach's conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    User,
    Coach,
    /// What happened: a tool the agent ran, a refusal, an error.
    Note,
}

/// The conversation with the coach.
#[derive(Default)]
pub struct Coach {
    connect: Option<coach::Connect>,
    tx: Option<UnboundedSender<AgentCmd>>,
    /// The session is starting or running.
    started: bool,
    /// The prompt waiting for the session to start.
    waiting: Option<String>,
    pub agent: Option<String>,
    turn: Turn,
    pub busy: bool,
    /// The tool the agent is running.
    pub tool: Option<String>,
    pub log: Vec<(Who, String)>,
    pub input: String,
    /// What the coach would be told now is shown above the conversation.
    pub show_brief: bool,
    /// The conversation is shown beside the board.
    pub show_log: bool,
    /// The dashboard the answers build.
    pub board: vr_lab::board::Board,
    /// The answer coming in, as written, and how many of its messages are
    /// on the board already.
    answer: String,
    applied: usize,
    question: String,
    /// What each question was asked about, in a line: the laps and the
    /// stretch, as they were then.
    pub asked_with: HashMap<String, String>,
    /// Earlier answers opened again beside the analysis; the others are
    /// folded to a line.
    pub unfolded: HashSet<String>,
    /// The lap panels drawn, and why the others are not.
    pub panels: HashMap<PanelId, LapPanel>,
    pub problems: HashMap<PanelId, String>,
    /// The canvases of the lap-time panels.
    pub trends: HashMap<PanelId, Cache>,
    /// Laps that could not be read, not asked for again.
    failed: HashSet<Key>,
    /// The boards before the last changes, the latest last: what undo
    /// goes back to.
    pub before: Vec<vr_lab::board::Board>,
}

/// How many boards back undo reaches.
const UNDO_DEPTH: usize = 20;

pub struct App {
    store: SessionStore,
    library: Option<Vec<Entry>>,
    filter: String,
    record: Option<SessionRecord>,
    opening: Option<String>,
    laps: Vec<LapRow>,
    /// The laps compared; the first is the reference.
    picked: Vec<Key>,
    data: HashMap<Key, Arc<LapData>>,
    loading: HashSet<Key>,
    tracks: HashMap<String, Option<String>>,
    channels: Vec<String>,
    preset: Option<Preset>,
    view: Option<View>,
    window: (f64, f64),
    cursor: Option<f64>,
    graph_cache: Cache,
    map_cache: Cache,
    scatter_cache: Cache,
    brake_cache: Cache,
    exit_cache: Cache,
    /// The stop picked in the brake tab, an index of the view's brakes;
    /// none shows the one the first lap compared loses most in.
    brake_zone: Option<usize>,
    /// The stop to show by its corner, where none is picked: one an answer
    /// opened.
    brake_corner: Option<String>,
    pub brake_cursor: Option<f64>,
    trend_cache: Cache,
    gaps_cache: Cache,
    error: Option<String>,
    tag_input: String,
    mode: Mode,
    pair: Pair,
    /// The run sheet of the open session, once read.
    sheet: Option<Sheet>,
    math: Vec<Definition>,
    math_input: String,
    coach: Coach,
    /// The last run of the open session's car on its track.
    previous: Option<SessionRecord>,
    /// A reference lap kept across sessions of its track.
    pinned: Option<Key>,
    /// The stretches by time lost instead of round the lap.
    pub by_loss: bool,
    pub time_axis: bool,
    /// Where the AI is shown.
    pub ai: Ai,
    pub screen: Screen,
    pub order: Order,
    /// The lap list and the side panel (map, stretches) shown.
    pub panels: (bool, bool),
}

/// The colors of the laps, the reference first: white, then colors that
/// stay apart on a dark background.
pub const LAP_COLORS: [Color; 5] = [
    Color::from_rgb8(0xf4, 0xf4, 0xf5),
    Color::from_rgb8(0xf9, 0x73, 0x16),
    Color::from_rgb8(0x38, 0xbd, 0xf8),
    Color::from_rgb8(0xa3, 0xe6, 0x35),
    Color::from_rgb8(0xe8, 0x79, 0xf9),
];

const MAX_LAPS: usize = 5;

/// Laps within a metre of each other are of the same track: the window
/// stays where it was when the laps compared change.
fn same_length(a: f64, b: f64) -> bool {
    (a - b).abs() < 1.0
}

/// The laps and the stretch the AI is told about, in a line.
pub fn context_line(names: &[String], window: Option<(f64, f64)>, name: Option<&str>) -> String {
    let laps = if names.is_empty() {
        "周を選んでいません".to_string()
    } else {
        names.join("・")
    };
    match window {
        Some((a, b)) => match name {
            Some(n) => format!("{laps} · {n} {a:.0}–{b:.0} m"),
            None => format!("{laps} · {a:.0}–{b:.0} m"),
        },
        None => format!("{laps} · 1 周全体"),
    }
}

/// Metres shown either side of a stretch picked: some of the way in and
/// out of it.
fn margin(length: f64) -> f64 {
    (length * 0.15).max(20.0)
}

/// The stretch a window is on: the one under its middle, when the window
/// is no wider than that stretch picked with its margins.
pub fn stretch_named<'a>(
    spans: impl IntoIterator<Item = (&'a str, f64, f64)>,
    (a, b): (f64, f64),
) -> Option<&'a str> {
    let mid = (a + b) / 2.0;
    let (name, from, to) = spans
        .into_iter()
        .find(|(_, from, to)| mid >= *from && mid < *to)?;
    let widest = to - from + 2.0 * margin(to - from) + 1.0;
    (b - a <= widest).then_some(name)
}

/// The question about a stretch: where the difference comes from, and
/// what to try.
pub fn about_window(name: Option<&str>, (a, b): (f64, f64)) -> String {
    let at = match name {
        Some(n) => format!("{n}（{a:.0}–{b:.0} m）"),
        None => format!("{a:.0}–{b:.0} m の区間"),
    };
    format!("{at}で、基準の周との差はどこから来ている？次の走行で試すことは？")
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The kept sessions, newest first.
pub fn load_library(store: &SessionStore) -> Result<Vec<Entry>, String> {
    Ok(vr_lab::library::list(store, &Filter::default()))
}

pub fn open_session(store: &SessionStore, id: &str) -> Result<Box<SessionRecord>, String> {
    store.find(id).map(Box::new).map_err(err)
}

pub fn load_lap(store: &SessionStore, key: &Key) -> Result<Arc<LapData>, String> {
    vr_lab::lap::load(store, &key.session, key.lap, &Want::default())
        .map(Arc::new)
        .map_err(err)
}

pub fn previous(store: &SessionStore, r: &SessionRecord) -> Option<Box<SessionRecord>> {
    vr_lab::race::previous(store, r).map(Box::new)
}

pub fn load_sheet(store: &SessionStore, id: &str) -> Result<Box<Sheet>, String> {
    vr_lab::sheet::sheet(store, id).map(Box::new).map_err(err)
}

/// Runs blocking work off the interface's thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f)
        .await
        .expect("the work does not panic")
}

impl App {
    pub fn new(store: SessionStore) -> Self {
        // The expressions kept from before, drawn as they were left.
        let (math, error) = match vr_lab::math::load(store.dir()) {
            Ok(m) => (m, None),
            Err(e) => (Vec::new(), Some(format!("数式: {e}"))),
        };
        let channels = vr_lab::channels::DEFAULT
            .iter()
            .map(|s| s.to_string())
            .chain(math.iter().map(|d| d.name.clone()))
            .collect();
        let preset = math.is_empty().then_some(Preset::Driver);
        Self {
            store,
            library: None,
            filter: String::new(),
            record: None,
            opening: None,
            laps: Vec::new(),
            picked: Vec::new(),
            data: HashMap::new(),
            loading: HashSet::new(),
            tracks: HashMap::new(),
            channels,
            preset,
            view: None,
            window: (0.0, 1.0),
            cursor: None,
            graph_cache: Cache::new(),
            map_cache: Cache::new(),
            scatter_cache: Cache::new(),
            brake_cache: Cache::new(),
            exit_cache: Cache::new(),
            brake_zone: None,
            brake_corner: None,
            brake_cursor: None,
            trend_cache: Cache::new(),
            gaps_cache: Cache::new(),
            error,
            tag_input: String::new(),
            mode: Mode::Graphs,
            pair: Pair::Grip,
            sheet: None,
            math,
            math_input: String::new(),
            coach: Coach::default(),
            previous: None,
            pinned: None,
            by_loss: true,
            time_axis: false,
            ai: Ai::Closed,
            screen: Screen::Library,
            order: Order::Newest,
            panels: (true, true),
        }
    }

    /// The agent the coach asks.
    pub fn with_coach(mut self, connect: coach::Connect) -> Self {
        self.coach.connect = Some(connect);
        self
    }

    pub fn boot(store: SessionStore) -> (Self, Task<Message>) {
        let app = Self::new(store);
        let task = app.refresh();
        (app, task)
    }

    fn refresh(&self) -> Task<Message> {
        let store = self.store.clone();
        Task::perform(blocking(move || load_library(&store)), Message::Library)
    }

    /// The sessions the filter lets through (its words in the id, the
    /// track, the car or a tag), newest first as kept.
    pub fn shown_sessions(&self) -> Vec<&Entry> {
        let f = self.filter.to_lowercase();
        let mut shown: Vec<&Entry> = self
            .library
            .iter()
            .flatten()
            .filter(|e| {
                f.is_empty()
                    || [Some(&e.id), e.track.as_ref(), e.car.as_ref()]
                        .into_iter()
                        .flatten()
                        .chain(&e.tags)
                        .any(|s| s.to_lowercase().contains(&f))
            })
            .collect();
        if self.order == Order::Track {
            // Stable: equal times stay newest first.
            shown.sort_by(|a, b| {
                (&a.track, &a.car).cmp(&(&b.track, &b.car)).then_with(|| {
                    match (a.best_lap_s, b.best_lap_s) {
                        (Some(x), Some(y)) => x.total_cmp(&y),
                        (x, y) => y.is_some().cmp(&x.is_some()),
                    }
                })
            });
        }
        shown
    }

    /// Laps waiting to be read.
    pub fn pending(&self) -> Vec<Key> {
        self.loading.iter().cloned().collect()
    }

    fn load(&mut self, key: Key) -> Task<Message> {
        if self.data.contains_key(&key) || !self.loading.insert(key.clone()) {
            return Task::none();
        }
        let store = self.store.clone();
        Task::perform(
            blocking(move || {
                let r = load_lap(&store, &key);
                (key, r)
            }),
            |(k, r)| Message::Loaded(k, r),
        )
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Library(Ok(entries)) => {
                let first = entries.first().map(|e| e.id.clone());
                for e in &entries {
                    self.tracks.insert(e.id.clone(), e.track.clone());
                }
                self.library = Some(entries);
                if self.record.is_none()
                    && self.opening.is_none()
                    && let Some(id) = first
                {
                    return self.update(Message::Open(id));
                }
            }
            Message::Library(Err(e)) => self.error = Some(e),
            // Nothing to analyse before a session is opened.
            Message::Screen(Screen::Analysis)
                if self.record.is_none() && self.opening.is_none() => {}
            Message::Screen(screen) => self.screen = screen,
            Message::Order(order) => self.order = order,
            Message::Panel(Panel::Laps) => self.panels.0 = !self.panels.0,
            Message::Panel(Panel::Side) => self.panels.1 = !self.panels.1,
            Message::Filter(f) => self.filter = f,
            Message::Refresh => return self.refresh(),
            Message::Open(id) => {
                self.screen = Screen::Analysis;
                self.opening = Some(id.clone());
                let store = self.store.clone();
                return Task::perform(blocking(move || open_session(&store, &id)), Message::Opened);
            }
            Message::Opened(Ok(r)) => {
                self.opening = None;
                self.error = None;
                self.laps = r
                    .laps
                    .iter()
                    .map(|l| LapRow {
                        lap: l.lap,
                        time_s: l.time_s,
                        pit: l.pit,
                        invalid: l.invalid,
                    })
                    .collect();
                self.tracks.insert(r.id.clone(), r.track.clone());
                // The best lap against the next best: where the time is.
                let mut clean: Vec<&vr_engine::LapRecord> =
                    r.laps.iter().filter(|l| l.is_clean()).collect();
                clean.sort_by(|a, b| {
                    a.time_s
                        .unwrap_or(f64::MAX)
                        .total_cmp(&b.time_s.unwrap_or(f64::MAX))
                });
                self.picked = clean
                    .iter()
                    .take(2)
                    .map(|l| Key {
                        session: r.id.clone(),
                        lap: l.lap,
                    })
                    .collect();
                // The pinned lap of another run of the track against this
                // run's best.
                if let Some(p) = &self.pinned
                    && p.session != r.id
                    && self.tracks.get(&p.session) == Some(&r.track)
                {
                    self.picked.truncate(1);
                    self.picked.insert(0, p.clone());
                }
                let id = r.id.clone();
                self.record = Some(*r);
                self.gaps_cache.clear();
                // Each session has its own board.
                self.coach.board = vr_lab::board::Board::default();
                self.coach.before.clear();
                self.coach.panels.clear();
                self.coach.problems.clear();
                self.view = None;
                self.cursor = None;
                self.sheet = None;
                self.previous = None;
                let mut tasks: Vec<Task<Message>> = self
                    .picked
                    .clone()
                    .into_iter()
                    .map(|k| self.load(k))
                    .collect();
                let store = self.store.clone();
                let kept = vr_lab::board::path(store.dir(), &id);
                let board_of = id.clone();
                tasks.push(Task::perform(
                    blocking(move || {
                        let text = std::fs::read_to_string(kept).unwrap_or_default();
                        (board_of, vr_lab::board::Board::from_lines(&text))
                    }),
                    |(id, b)| Message::BoardKept(id, b),
                ));
                tasks.push(Task::perform(
                    blocking(move || {
                        let s = load_sheet(&store, &id);
                        (id, s)
                    }),
                    |(id, s)| Message::Sheet(id, s),
                ));
                if let Some(r) = self.record.clone() {
                    let store = self.store.clone();
                    tasks.push(Task::perform(
                        blocking(move || (r.id.clone(), previous(&store, &r))),
                        |(id, p)| Message::Previous(id, p),
                    ));
                }
                self.rebuild();
                return Task::batch(tasks);
            }
            Message::Opened(Err(e)) => {
                self.opening = None;
                self.error = Some(e);
            }
            Message::Toggle(lap) => {
                let Some(r) = &self.record else {
                    return Task::none();
                };
                let key = Key {
                    session: r.id.clone(),
                    lap,
                };
                if let Some(i) = self.picked.iter().position(|k| *k == key) {
                    self.picked.remove(i);
                    self.rebuild();
                } else if self.picked.len() < MAX_LAPS {
                    self.picked.push(key.clone());
                    let task = self.load(key);
                    self.rebuild();
                    return task;
                }
            }
            Message::Reference(key) => {
                if let Some(i) = self.picked.iter().position(|k| *k == key) {
                    let k = self.picked.remove(i);
                    self.picked.insert(0, k);
                    self.rebuild();
                }
            }
            Message::Inspect(lap) => {
                let Some(r) = &self.record else {
                    return Task::none();
                };
                let key = Key {
                    session: r.id.clone(),
                    lap,
                };
                self.mode = Mode::Graphs;
                self.picked.truncate(1);
                let task = if self.picked.first() == Some(&key) {
                    Task::none()
                } else {
                    self.picked.push(key.clone());
                    self.load(key)
                };
                self.rebuild();
                return task;
            }
            Message::Loaded(key, result) => {
                self.loading.remove(&key);
                match result {
                    Ok(d) => {
                        self.data.insert(key, d);
                    }
                    Err(e) => {
                        self.picked.retain(|k| *k != key);
                        self.coach.failed.insert(key);
                        self.error = Some(e);
                    }
                }
                self.rebuild();
                return self.refresh_panels();
            }
            Message::Graph(i) => match i {
                Interaction::Hover(m) => {
                    self.cursor = m;
                    // The answers beside the graphs point at the same place.
                    if let (Some(m), Ai::Side) = (m, self.ai) {
                        for p in self.coach.panels.values_mut() {
                            if m >= p.window.0 && m <= p.window.1 {
                                p.cursor = Some(m);
                            }
                        }
                    }
                }
                Interaction::Zoom { at, factor } => self.zoom(at, factor),
                Interaction::Pan(dm) => self.pan(dm),
                Interaction::Reset => self.reset(),
            },
            Message::Pick(m) => {
                self.cursor = Some(m);
                if self.zoomed() {
                    let half = (self.window.1 - self.window.0) / 2.0;
                    self.set_window(m - half, m + half);
                }
            }
            Message::BrakeZone(i) => {
                self.brake_zone = Some(i);
                self.brake_corner = None;
                self.brake_cursor = None;
                self.brake_cache.clear();
                self.exit_cache.clear();
            }
            // The plot shows the whole stop: only the pointer moves.
            Message::BrakeGraph(Interaction::Hover(at)) => self.brake_cursor = at,
            Message::BrakeGraph(_) => {}
            Message::Segment(i) => {
                if let Some(r) = self.view.as_ref().and_then(|v| v.rows.get(i)) {
                    let (a, b) = (r.segment.from_m, r.segment.to_m);
                    let pad = margin(b - a);
                    self.set_window(a - pad, b + pad);
                }
            }
            Message::Preset(p) => {
                self.preset = Some(p);
                self.channels = p.channels().iter().map(|s| s.to_string()).collect();
                self.rebuild();
            }
            Message::AddChannel(key) => {
                if !self.channels.contains(&key) {
                    self.channels.push(key);
                    self.preset = None;
                    self.rebuild();
                }
            }
            Message::RemoveChannel(key) => {
                self.channels.retain(|k| *k != key);
                self.preset = None;
                self.rebuild();
            }
            Message::TagInput(t) => self.tag_input = t,
            Message::AddTag => {
                let tag = std::mem::take(&mut self.tag_input);
                return self.tag(vec![tag], Vec::new());
            }
            Message::RemoveTag(tag) => return self.tag(Vec::new(), vec![tag]),
            Message::Tagged(Ok(r)) => {
                if let Some(lib) = &mut self.library
                    && let Some(e) = lib.iter_mut().find(|e| e.id == r.id)
                {
                    e.tags.clone_from(&r.tags);
                }
                if self.record.as_ref().is_some_and(|o| o.id == r.id) {
                    self.record = Some(*r);
                    self.gaps_cache.clear();
                }
            }
            Message::Tagged(Err(e)) => self.error = Some(e),
            Message::Mode(m) => {
                self.mode = m;
                // A tab is a look at the analysis: the board steps aside
                // for it and stays at hand.
                if self.ai == Ai::Full {
                    self.ai = Ai::Side;
                }
            }
            Message::Ai(a) => {
                self.ai = a;
                if a != Ai::Closed {
                    return iced::widget::operation::focus(AI_INPUT);
                }
            }
            Message::OpenInGraphs(surface) => return self.open_in_graphs(&surface),
            Message::ShowStretch(keys, (a, b)) => {
                let pad = margin(b - a);
                return self.show_in_graphs(keys, (a - pad, b + pad));
            }
            Message::ShowStop(keys, corner) => {
                if keys.is_empty() {
                    return Task::none();
                }
                self.brake_zone = None;
                self.brake_corner = corner;
                self.brake_cursor = None;
                let task = self.show_in_graphs(keys, (0.0, 1e9));
                self.mode = Mode::Brakes;
                return task;
            }
            Message::Unfold(surface) => {
                if !self.coach.unfolded.remove(&surface) {
                    self.coach.unfolded.insert(surface);
                }
            }
            Message::AskAbout(q) => {
                if self.ai == Ai::Closed {
                    self.ai = Ai::Side;
                }
                self.coach.input = q;
                return self.ask();
            }
            Message::Pair(p) => {
                self.pair = p;
                self.rebuild();
            }
            Message::Sheet(id, result) => {
                if self.record.as_ref().is_some_and(|r| r.id == id) {
                    match result {
                        Ok(s) => {
                            self.sheet = Some(*s);
                            self.trend_cache.clear();
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
            }
            Message::MathInput(t) => self.math_input = t,
            Message::AddMath => match vr_lab::math::definition(&self.math_input) {
                Ok(d) => {
                    self.math.retain(|m| m.name != d.name);
                    if !self.channels.contains(&d.name) {
                        self.channels.push(d.name.clone());
                    }
                    self.math.push(d);
                    self.math_input.clear();
                    self.preset = None;
                    self.error = None;
                    self.keep_math();
                    self.rebuild();
                }
                Err(e) => self.error = Some(format!("数式: {e}")),
            },
            Message::RemoveMath(name) => {
                self.math.retain(|m| m.name != name);
                self.channels.retain(|k| *k != name);
                self.keep_math();
                self.rebuild();
            }
            Message::ByLoss(on) => self.by_loss = on,
            Message::TimeAxis(on) => {
                self.time_axis = on;
                self.graph_cache.clear();
            }
            Message::ShowBrief(on) => self.coach.show_brief = on,
            Message::Nav(nav) => return self.nav(nav),
            Message::Pin(on) => {
                self.pinned = if on {
                    self.picked.first().cloned()
                } else {
                    None
                };
                // Let go of a lap of another session: it was only there
                // as the pin.
                let mine = |k: &Key| self.record.as_ref().is_some_and(|r| r.id == k.session);
                if !on && self.picked.first().is_some_and(|k| !mine(k)) {
                    self.picked.remove(0);
                    self.rebuild();
                }
            }
            Message::Previous(id, p) => {
                if self.record.as_ref().is_some_and(|r| r.id == id) {
                    self.previous = p.map(|b| *b);
                }
            }
            Message::CoachInput(t) => self.coach.input = t,
            Message::Ask => return self.ask(),
            Message::StopCoach => {
                if let Some(tx) = &self.coach.tx {
                    let _ = tx.send(AgentCmd::Cancel);
                }
            }
            Message::Coach(e) => return self.coached(e),
            Message::BoardGraph(id, i) => {
                // The panels of one answer look at the same place.
                for (_, p) in self.coach.panels.iter_mut().filter(|(k, _)| k.0 == id.0) {
                    p.interact(i);
                }
                // Beside the graphs, the graphs follow the answer's cursor.
                if let (Interaction::Hover(Some(m)), Ai::Side, Some(_)) = (i, self.ai, &self.view) {
                    self.cursor = Some(m.clamp(0.0, self.length()));
                }
            }
            Message::BoardAction(surface, id) => return self.board_action(&surface, &id),
            Message::ClosePanel(surface) => {
                if !self.coach.board.surfaces.iter().any(|s| s.id == surface) {
                    return Task::none();
                }
                self.remember();
                self.coach.board.surfaces.retain(|s| s.id != surface);
                self.keep_board();
                return self.refresh_panels();
            }
            Message::RaisePanel(surface) => {
                let b = &self.coach.board.surfaces;
                if let Some(i) = b.iter().position(|s| s.id == surface).filter(|i| *i > 0) {
                    self.remember();
                    let s = self.coach.board.surfaces.remove(i);
                    self.coach.board.surfaces.insert(0, s);
                    self.keep_board();
                }
            }
            Message::UndoBoard => {
                if self.coach.busy {
                    return Task::none();
                }
                if let Some(b) = self.coach.before.pop() {
                    self.coach.board = b;
                    self.keep_board();
                    return self.refresh_panels();
                }
            }
            Message::ShowLog(on) => self.coach.show_log = on,
            Message::BoardKept(id, board) => {
                if self.record.as_ref().is_some_and(|r| r.id == id) {
                    self.coach.board = board;
                    self.coach.panels.clear();
                    return self.refresh_panels();
                }
            }
            Message::AskThis(q) => {
                self.coach.input = q;
                return self.ask();
            }
        }
        Task::none()
    }

    fn tag(&self, add: Vec<String>, remove: Vec<String>) -> Task<Message> {
        let Some(id) = self.record.as_ref().map(|r| r.id.clone()) else {
            return Task::none();
        };
        let store = self.store.clone();
        Task::perform(
            blocking(move || {
                let add: Vec<&str> = add.iter().map(String::as_str).collect();
                let remove: Vec<&str> = remove.iter().map(String::as_str).collect();
                store.tag(&id, &add, &remove).map(Box::new).map_err(err)
            }),
            Message::Tagged,
        )
    }

    /// What the coach is told about the screen.
    pub fn brief(&self, question: &str) -> String {
        let empty = String::new();
        let id = self.record.as_ref().map_or(&empty, |r| &r.id);
        let laps = self.view.as_ref().map_or_else(Vec::new, |v| {
            v.keys
                .iter()
                .zip(&v.names)
                .map(|(k, name)| {
                    let time = self.data.get(k).and_then(|d| d.time_s);
                    (format!("{}:{}", k.session, k.lap), name.clone(), time)
                })
                .collect()
        });
        let zoomed = self.on_stretch();
        let context = vr_lab::coach::Context {
            screen: Some(self.screen_name()),
            session: id,
            track: self.record.as_ref().and_then(|r| r.track.as_deref()),
            car: self.record.as_ref().and_then(|r| r.car.as_deref()),
            laps,
            rows: self.view.as_ref().map_or(&[], |v| &v.rows),
            sheet: self.sheet.as_ref().filter(|s| s.session == *id),
            window: (zoomed && self.view.is_some()).then_some(self.window),
            setup_changes: self
                .setup_rows()
                .into_iter()
                .filter_map(|r| {
                    let before = r.before?;
                    let moved = r.delta.map_or(String::new(), |d| format!("（{d}）"));
                    Some(format!("{} {before} → {}{moved}", r.name, r.value))
                })
                .collect(),
            adjustments: self.view.as_ref().map_or_else(Vec::new, |v| {
                v.adjustments
                    .iter()
                    .map(|(m, what)| {
                        // `L2 BB 56.5 → 56` with where: `L2 1234 m BB …`.
                        match what.split_once(' ') {
                            Some((lap, rest)) => format!("{lap} {m:.0} m {rest}"),
                            None => format!("{m:.0} m {what}"),
                        }
                    })
                    .collect()
            }),
        };
        vr_lab::coach::brief(&context, question)
    }

    /// Sends the question with the brief; starts the agent the first time.
    fn ask(&mut self) -> Task<Message> {
        if self.coach.busy || self.record.is_none() {
            return Task::none();
        }
        let typed = std::mem::take(&mut self.coach.input);
        // Nothing typed asks about the stretch looked at, else the usual.
        let question = match typed.trim() {
            "" => self
                .selection_question()
                .unwrap_or_else(|| vr_lab::coach::DEFAULT_QUESTION.to_string()),
            t => t.to_string(),
        };
        self.put(question.clone(), self.brief(&question))
    }

    /// A button pressed on the board: what it asks, with its context.
    fn board_action(&mut self, surface: &str, id: &str) -> Task<Message> {
        let Some(s) = self.coach.board.surface(surface) else {
            return Task::none();
        };
        let Some(vr_lab::board::Node::Button { action, .. }) = s.components.get(id) else {
            return Task::none();
        };
        let e = &action.event;
        let shown = e.user_message.clone().unwrap_or_else(|| e.name.clone());
        let context = serde_json::to_string(&s.context(e)).unwrap_or_default();
        let question = format!(
            "ダッシュボードの操作: surfaceId={surface} name={} context={context}",
            e.name
        );
        let text = self.brief(&question);
        self.put(shown, text)
    }

    /// Sends a prompt; starts the agent the first time.
    fn put(&mut self, question: String, text: String) -> Task<Message> {
        if self.coach.busy || self.record.is_none() {
            return Task::none();
        }
        if self.coach.tx.is_none() && self.coach.connect.is_none() {
            self.coach.log.push((
                Who::Note,
                "AI コーチのエージェントが設定されていません".into(),
            ));
            return Task::none();
        }
        self.remember();
        self.coach
            .asked_with
            .insert(question.clone(), self.ai_context());
        self.coach.question = question.clone();
        self.coach.answer.clear();
        self.coach.applied = 0;
        self.coach.log.push((Who::User, question));
        self.coach.log.push((Who::Coach, String::new()));
        self.coach.turn += 1;
        self.coach.busy = true;
        if let Some(tx) = &self.coach.tx {
            self.send(tx.clone(), text);
            return Task::none();
        }
        self.coach.waiting = Some(text);
        match &self.coach.connect {
            Some(c) if !self.coach.started => {
                self.coach.started = true;
                Task::run(coach::stream(c.clone()), Message::Coach)
            }
            _ => Task::none(),
        }
    }

    fn send(&mut self, tx: UnboundedSender<AgentCmd>, text: String) {
        let turn = self.coach.turn;
        if tx
            .send(AgentCmd::Prompt {
                turn,
                text,
                keep: true,
            })
            .is_err()
        {
            self.coach.tx = None;
            self.coach.started = false;
            self.coach.busy = false;
            self.coach
                .log
                .push((Who::Note, "エージェントとの接続が切れました".into()));
        }
    }

    /// What the coach's session said.
    fn coached(&mut self, e: coach::Event) -> Task<Message> {
        let mine = |turn: Turn, c: &Coach| turn == c.turn;
        match e {
            coach::Event::Ready(tx) => {
                self.coach.tx = Some(tx.clone());
                if let Some(text) = self.coach.waiting.take() {
                    self.send(tx, text);
                }
            }
            coach::Event::Agent(AgentEvent::Ready { name }) => self.coach.agent = Some(name),
            coach::Event::Agent(AgentEvent::Chunk { turn, text }) if mine(turn, &self.coach) => {
                self.coach.answer.push_str(&text);
                return self.read_answer();
            }
            coach::Event::Agent(AgentEvent::Tool {
                turn, title, state, ..
            }) if mine(turn, &self.coach) => {
                self.coach.tool = match state {
                    ToolState::Running => title.or(self.coach.tool.take()),
                    ToolState::Done | ToolState::Failed => None,
                };
            }
            coach::Event::Agent(AgentEvent::Permission {
                title,
                allowed: false,
                ..
            }) => self
                .coach
                .log
                .push((Who::Note, format!("許可しませんでした: {title}"))),
            coach::Event::Agent(AgentEvent::TurnEnd { turn, .. }) if mine(turn, &self.coach) => {
                // The last line may end without a newline.
                self.coach.answer.push('\n');
                let task = self.read_answer();
                // An answer that built nothing leaves nothing to undo.
                if self.coach.before.last() == Some(&self.coach.board) {
                    self.coach.before.pop();
                }
                self.keep_board();
                self.coach.busy = false;
                self.coach.tool = None;
                // An answer cut off before a word leaves nothing to show.
                if matches!(self.coach.log.last(), Some((Who::Coach, said)) if said.is_empty()) {
                    self.coach.log.pop();
                }
                return task;
            }
            coach::Event::Agent(AgentEvent::TurnFailed { turn, error })
                if mine(turn, &self.coach) =>
            {
                self.coach.busy = false;
                self.coach.tool = None;
                self.coach.log.push((Who::Note, error));
            }
            coach::Event::Agent(AgentEvent::Closed { error }) => {
                self.coach.tx = None;
                self.coach.started = false;
                self.coach.busy = false;
                self.coach.tool = None;
                self.coach.waiting = None;
                self.coach.log.push((
                    Who::Note,
                    match error {
                        Some(e) => format!("エージェントが終了しました: {e}"),
                        None => "エージェントが終了しました".into(),
                    },
                ));
            }
            coach::Event::Agent(_) => {}
        }
        Task::none()
    }

    /// Puts the new messages of the answer on the board, and its words in
    /// the conversation.
    fn read_answer(&mut self) -> Task<Message> {
        let (messages, words) = vr_lab::board::split(&self.coach.answer);
        let fresh: Vec<_> = messages.into_iter().skip(self.coach.applied).collect();
        self.coach.applied += fresh.len();
        for m in fresh {
            let made = match &m {
                Ok(vr_lab::board::Envelope {
                    message: vr_lab::board::Msg::CreateSurface(c),
                    ..
                }) => Some(c.surface_id.clone()),
                _ => None,
            };
            match m.and_then(|e| self.coach.board.apply(e)) {
                Ok(()) => {
                    let asked = self.coach.question.clone();
                    if let Some(s) = made
                        .and_then(|id| self.coach.board.surfaces.iter_mut().find(|s| s.id == id))
                    {
                        s.question = Some(asked);
                    }
                }
                Err(e) => self
                    .coach
                    .log
                    .push((Who::Note, format!("パネルを作れません: {e}"))),
            }
        }
        match self
            .coach
            .log
            .iter_mut()
            .rev()
            .find(|(w, _)| *w != Who::Note)
        {
            Some((Who::Coach, said)) => *said = words,
            _ => self.coach.log.push((Who::Coach, words)),
        }
        self.refresh_panels()
    }

    /// Keeps the board of the open session for the next time it opens.
    /// Keeps the board as it is now for undo.
    fn remember(&mut self) {
        self.coach.before.push(self.coach.board.clone());
        let over = self.coach.before.len().saturating_sub(UNDO_DEPTH);
        self.coach.before.drain(..over);
    }

    fn keep_board(&mut self) {
        let Some(id) = self.record.as_ref().map(|r| r.id.clone()) else {
            return;
        };
        let path = vr_lab::board::path(self.store.dir(), &id);
        let kept = if self.coach.board.surfaces.is_empty() {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            std::fs::create_dir_all(path.parent().expect("boards/ has a parent"))
                .and_then(|()| std::fs::write(&path, self.coach.board.to_lines()))
        };
        if let Err(e) = kept {
            self.error = Some(format!("ダッシュボードを保存できません: {e}"));
        }
    }

    /// Makes the lap panels the board asks for, reading the laps they need.
    fn refresh_panels(&mut self) -> Task<Message> {
        let Some(session) = self.record.as_ref().map(|r| r.id.clone()) else {
            return Task::none();
        };
        let want = board::wanted(&self.coach.board, &session, &self.laps);
        let times = board::lap_times(&self.coach.board);
        self.coach.trends.retain(|id, _| times.contains(id));
        for id in times {
            self.coach.trends.entry(id).or_default();
        }
        let mut tasks = Vec::new();
        let mut load = Vec::new();
        self.coach
            .panels
            .retain(|id, _| want.iter().any(|(w, _)| w == id));
        self.coach.problems.clear();
        for (id, keys) in want {
            let keys = match keys {
                Ok(k) => k,
                Err(e) => {
                    // An old drawing of a panel asked again would mislead.
                    self.coach.panels.remove(&id);
                    self.coach.problems.insert(id, e);
                    continue;
                }
            };
            let Some(node) = self
                .coach
                .board
                .surface(&id.0)
                .and_then(|s| s.components.get(&id.1))
            else {
                continue;
            };
            if self
                .coach
                .panels
                .get(&id)
                .is_some_and(|p| p.keys == keys && p.node == *node)
            {
                continue;
            }
            if let Some(k) = keys.iter().find(|k| self.coach.failed.contains(*k)) {
                self.coach.panels.remove(&id);
                self.coach
                    .problems
                    .insert(id, format!("L{} を読めません", k.lap));
                continue;
            }
            let missing: Vec<Key> = keys
                .iter()
                .filter(|k| !self.data.contains_key(*k))
                .cloned()
                .collect();
            if !missing.is_empty() {
                self.coach.panels.remove(&id);
                load.extend(missing);
                continue;
            }
            let track = self.record.as_ref().and_then(|r| r.track.clone());
            match board::panel(
                node,
                keys,
                &self.data,
                &self.math,
                &session,
                track.as_deref(),
            ) {
                Ok(p) => {
                    self.coach.panels.insert(id, p);
                }
                Err(e) => {
                    self.coach.panels.remove(&id);
                    self.coach.problems.insert(id, e);
                }
            }
        }
        for k in load {
            tasks.push(self.load(k));
        }
        Task::batch(tasks)
    }

    /// The open session lap by lap.
    pub fn race_log(&self) -> Vec<vr_lab::race::LapLog> {
        self.record
            .as_ref()
            .map_or_else(Vec::new, vr_lab::race::log)
    }

    /// The setup of the open session against the last run's.
    pub fn setup_rows(&self) -> Vec<vr_lab::race::SetupRow> {
        let Some(now) = self.record.as_ref().and_then(|r| r.setup.as_ref()) else {
            return Vec::new();
        };
        vr_lab::race::setup_rows(now, self.previous.as_ref().and_then(|p| p.setup.as_ref()))
    }

    /// The stretches in the order listed: round the lap, or by what the
    /// first lap compared lost against the reference, most first (gains
    /// last, stretches with nothing to compare at the end).
    pub fn stretch_order(&self) -> Vec<usize> {
        let Some(v) = &self.view else {
            return Vec::new();
        };
        let mut order: Vec<usize> = (0..v.rows.len()).collect();
        if self.by_loss {
            let loss = |i: usize| {
                v.rows[i]
                    .laps
                    .get(1)
                    .map_or(f64::NEG_INFINITY, |l| l.delta_s)
            };
            order.sort_by(|a, b| loss(*b).total_cmp(&loss(*a)));
        }
        order
    }

    /// The reference lap kept across sessions.
    pub fn pinned(&self) -> Option<&Key> {
        self.pinned.as_ref()
    }

    pub fn coach(&self) -> &Coach {
        &self.coach
    }

    fn length(&self) -> f64 {
        self.view.as_ref().map_or(1.0, |v| v.length.max(1.0))
    }

    /// The laps and the stretch of an answer, in the graphs: what it
    /// says, where it can be checked and taken further.
    fn open_in_graphs(&mut self, surface: &str) -> Task<Message> {
        let (Some(s), Some(r)) = (self.coach.board.surface(surface), &self.record) else {
            return Task::none();
        };
        let Some((names, (a, b))) = board::focus_of(s) else {
            return Task::none();
        };
        let keys: Vec<Key> = names
            .iter()
            .filter_map(|n| board::key_of(&vr_lab::board::lap_ref(n).ok()?, &r.id, &self.laps))
            .take(MAX_LAPS)
            .collect();
        self.show_in_graphs(keys, (a, b))
    }

    /// These laps in the graphs, zoomed on this window; the board steps
    /// aside for them.
    fn show_in_graphs(&mut self, keys: Vec<Key>, (a, b): (f64, f64)) -> Task<Message> {
        if keys.is_empty() {
            return Task::none();
        }
        self.mode = Mode::Graphs;
        if self.ai == Ai::Full {
            self.ai = Ai::Side;
        }
        self.picked = keys.clone();
        let tasks: Vec<Task<Message>> = keys.into_iter().map(|k| self.load(k)).collect();
        self.rebuild();
        if self.view.is_some() {
            self.set_window(a, b);
            self.cursor = None;
        }
        Task::batch(tasks)
    }

    /// What the analysis shows, by name: the tab, or the AI's board.
    pub fn screen_name(&self) -> &'static str {
        if self.ai == Ai::Full {
            "AI のボード"
        } else {
            self.mode.label()
        }
    }

    /// Questions to start from, for what is on screen: the stretch zoomed
    /// on first, then what the tab is for.
    pub fn suggestions(&self) -> Vec<String> {
        let mut asks: Vec<String> = self.selection_question().into_iter().collect();
        let tab: &[&str] = match self.mode {
            Mode::Graphs | Mode::Scatter => &[
                "一番タイムを失っているコーナーを、ベストと比べて見せて",
                "ブレーキングを最速の周と比べて、どこを直せばいい？",
            ],
            Mode::Brakes => &[
                "このコーナーのブレーキと立ち上がりで、どこを直せばいい？",
                "ブレーキバランスは前後どちらに動かすべき？根拠と効果も",
            ],
            Mode::Sheet => &[
                "周回ごとのペースの落ち方と、その原因になりそうなもの",
                "タイヤ温度の推移と、前後のバランス",
            ],
            Mode::Race => &[
                "順位や差が動いた周に、何があった？",
                "前の車との差を詰めるには、どの区間で何を変える？",
            ],
            Mode::Setup => &[
                "前回からのセットアップ変更は、タイムと挙動にどう効いた？",
                "次に試すセットアップ変更を、理由と一緒に 1 つ",
            ],
        };
        asks.extend(tab.iter().map(|q| q.to_string()));
        asks.push("一番タイムを失っているコーナーを、ベストと比べて見せて".into());
        let mut seen = HashSet::new();
        asks.retain(|q| seen.insert(q.clone()));
        asks.truncate(3);
        asks
    }

    /// What goes to the AI with a question, in a line: the laps compared
    /// and the stretch looked at.
    pub fn ai_context(&self) -> String {
        let names = self.view.as_ref().map_or(&[][..], |v| &v.names[..]);
        let screen = self.screen_name();
        if !self.mode.on_distance() {
            // A table of every lap: no stretch to speak of.
            let laps = context_line(names, None, None);
            let laps = laps.trim_end_matches(" · 1 周全体");
            return format!("{screen} · {laps}");
        }
        let Some(v) = self.view.as_ref().filter(|_| self.zoomed()) else {
            return format!("{screen} · {}", context_line(names, None, None));
        };
        let spans = v
            .rows
            .iter()
            .map(|r| (r.segment.name.as_str(), r.segment.from_m, r.segment.to_m));
        let name = stretch_named(spans, self.window);
        format!(
            "{screen} · {}",
            context_line(names, Some(self.window), name)
        )
    }

    /// What an answer is about: its laps and stretch, named as the
    /// header names the view, so the two can be told apart at a glance.
    pub fn card_scope(&self, s: &vr_lab::board::Surface) -> Option<String> {
        let (laps, w) = board::focus_of(s)?;
        // `best` as the lap it is, as the panel's legend names it.
        let laps: Vec<String> = laps
            .iter()
            .map(|n| {
                self.record
                    .as_ref()
                    .and_then(|r| {
                        let k = board::key_of(&vr_lab::board::lap_ref(n).ok()?, &r.id, &self.laps)?;
                        Some(board::lap_name(&k, &r.id))
                    })
                    .unwrap_or_else(|| n.clone())
            })
            .collect();
        let name = self.view.as_ref().and_then(|v| {
            let spans = v
                .rows
                .iter()
                .map(|r| (r.segment.name.as_str(), r.segment.from_m, r.segment.to_m));
            stretch_named(spans, w)
        });
        Some(context_line(&laps, Some(w), name))
    }

    /// The question about the stretch zoomed on, named when it is one of
    /// the track's; none on the whole lap.
    pub fn selection_question(&self) -> Option<String> {
        let v = self.view.as_ref()?;
        if !self.on_stretch() {
            return None;
        }
        let spans = v
            .rows
            .iter()
            .map(|r| (r.segment.name.as_str(), r.segment.from_m, r.segment.to_m));
        Some(about_window(stretch_named(spans, self.window), self.window))
    }

    /// Whether the window shows less than the whole lap. A window within 2 %
    /// of the lap is the lap: the edges are rounding, not a choice.
    /// Zoomed on a tab that draws along the lap: a stretch to ask about.
    /// The tables (run sheet, race, setup) hold every lap whatever the
    /// zoom.
    pub fn on_stretch(&self) -> bool {
        self.mode.on_distance() && self.zoomed()
    }

    pub fn zoomed(&self) -> bool {
        self.window.1 - self.window.0 < self.length() * 0.98
    }

    fn set_window(&mut self, a: f64, b: f64) {
        let len = self.length();
        let span = (b - a).clamp(20.0, len);
        let a = a.clamp(0.0, (len - span).max(0.0));
        self.window = (a, a + span);
        self.graph_cache.clear();
        self.scatter_cache.clear();
    }

    /// Keeps the expressions for the next start and for `vr lab`.
    fn keep_math(&mut self) {
        if let Err(e) = vr_lab::math::save(self.store.dir(), &self.math) {
            self.error = Some(format!("数式を保存できません: {e}"));
        }
    }

    fn nav(&mut self, nav: Nav) -> Task<Message> {
        let (a, b) = self.window;
        let at = self.cursor.unwrap_or((a + b) / 2.0);
        match nav {
            Nav::Step(dm) => {
                let m = (at + dm).clamp(0.0, self.length());
                self.cursor = Some(m);
                // Out past either edge, the window follows by as much.
                self.pan((m - a).min(0.0) + (m - b).max(0.0));
                self.graph_cache.clear();
            }
            Nav::Zoom(f) => self.zoom(at, f),
            Nav::Reset => self.reset(),
            Nav::Mode(m) => return self.update(Message::Mode(m)),
            Nav::Ai => {
                let to = if self.ai == Ai::Closed {
                    Ai::Side
                } else {
                    self.ai
                };
                return self.update(Message::Ai(to));
            }
            Nav::Stretch(d) => {
                let Some(v) = &self.view else {
                    return Task::none();
                };
                let now = v
                    .rows
                    .iter()
                    .position(|r| at < r.segment.to_m)
                    .unwrap_or(v.rows.len().saturating_sub(1));
                let Some(i) = now.checked_add_signed(d as isize) else {
                    return Task::none();
                };
                if let Some(r) = v.rows.get(i) {
                    self.cursor = Some((r.segment.from_m + r.segment.to_m) / 2.0);
                    return self.update(Message::Segment(i));
                }
            }
        }
        Task::none()
    }

    fn zoom(&mut self, at: f64, factor: f64) {
        let (a, b) = self.window;
        self.set_window(at - (at - a) * factor, at + (b - at) * factor);
    }

    fn pan(&mut self, dm: f64) {
        let (a, b) = self.window;
        self.set_window(a + dm, b + dm);
    }

    fn reset(&mut self) {
        let len = self.length();
        self.window = (0.0, len);
        self.graph_cache.clear();
        self.scatter_cache.clear();
    }

    /// The grid rows in the window.
    fn window_rows(&self, v: &View) -> std::ops::Range<usize> {
        let g = &v.overlay.grid;
        let lo = g.partition_point(|m| *m < self.window.0);
        let hi = g.partition_point(|m| *m <= self.window.1);
        lo..hi.max(lo)
    }

    /// Each channel's spread over the window, lap by lap, the mean weighted
    /// by time: what the engineer reads off a stretch zoomed in on.
    pub fn window_stats(&self) -> Vec<(String, Vec<Option<Span>>)> {
        let Some(v) = &self.view else {
            return Vec::new();
        };
        let rows = self.window_rows(v);
        self.channels
            .iter()
            .map(|k| {
                let per_lap = v
                    .overlay
                    .laps
                    .iter()
                    .map(|l| {
                        let c = l.channels.get(k)?.get(rows.clone())?;
                        vr_lab::stats::span(l.time.get(rows.clone())?, c)
                    })
                    .collect();
                (k.clone(), per_lap)
            })
            .collect()
    }

    /// Each lap's time through the window.
    pub fn window_times(&self) -> Vec<Option<f64>> {
        let Some(v) = &self.view else {
            return Vec::new();
        };
        let rows = self.window_rows(v);
        v.overlay
            .laps
            .iter()
            .map(|l| {
                let (a, b) = (rows.start, rows.end.checked_sub(1)?);
                (b > a).then(|| l.time[b] - l.time[a])
            })
            .collect()
    }

    /// The points of the pair in the window, a series per lap, at most
    /// `max` each.
    pub fn scatter_points(&self, max: usize) -> Vec<Vec<(f64, f64)>> {
        let Some(v) = &self.view else {
            return Vec::new();
        };
        let rows = self.window_rows(v);
        let (kx, ky) = self.pair.keys();
        v.overlay
            .laps
            .iter()
            .map(|l| {
                let (Some(xs), Some(ys)) = (l.channels.get(kx), l.channels.get(ky)) else {
                    return Vec::new();
                };
                let all: Vec<(f64, f64)> = rows
                    .clone()
                    .filter_map(|i| {
                        let (x, y) = (*xs.get(i)?, *ys.get(i)?);
                        (x.is_finite() && y.is_finite() && self.pair.keeps(x)).then_some((x, y))
                    })
                    .collect();
                if all.len() <= max || max == 0 {
                    return all;
                }
                (0..max).map(|i| all[i * all.len() / max]).collect()
            })
            .collect()
    }

    /// The stop shown in the brake tab: the one picked, else the one the
    /// first lap compared loses most in (the reference's first alone).
    pub fn stop(&self) -> Option<usize> {
        let v = self.view.as_ref()?;
        if v.brakes.is_empty() {
            return None;
        }
        self.brake_zone
            .or_else(|| pick_stop(&v.brakes, &v.exits, self.brake_corner.as_deref()))
    }

    /// Puts the loaded laps on one distance again.
    fn rebuild(&mut self) {
        self.brake_cache.clear();
        self.exit_cache.clear();
        self.graph_cache.clear();
        self.map_cache.clear();
        self.scatter_cache.clear();
        let keys: Vec<Key> = self
            .picked
            .iter()
            .filter(|k| self.data.contains_key(*k))
            .cloned()
            .collect();
        if keys.is_empty() {
            self.view = None;
            return;
        }
        let mut need: Vec<&str> = self.channels.iter().map(String::as_str).collect();
        let (px, py) = self.pair.keys();
        need.extend(["speed_kmh", "brake_pct", "throttle_pct", px, py]);
        let raw = vr_lab::math::needs(&need, &self.math);
        let mut failed = None;
        let laps: Vec<LapData> = keys
            .iter()
            .map(|k| {
                let d = &self.data[k];
                let mut l = d.clone_without_channels();
                for c in &raw {
                    if let Some(v) = d.channels.get(c) {
                        l.channels.insert(c.clone(), v.clone());
                    }
                }
                if let Err(e) = vr_lab::math::apply(&mut l, &self.math) {
                    failed = Some(format!("数式: {e}"));
                }
                l
            })
            .collect();
        if let Some(e) = failed {
            self.error = Some(e);
        }
        let overlay = compare::overlay(&laps, 1.0);
        let delta = overlay
            .laps
            .iter()
            .map(|l| compare::delta(&overlay.laps[0], l))
            .collect();
        let reference = &self.data[&keys[0]];
        let track = self.tracks.get(&keys[0].session).cloned().flatten();
        let segments = compare::segments(track.as_deref(), reference.length_m);
        let rows = compare::by_segment(&overlay, &segments, 0);
        let ideal = compare::ideal(&rows);
        let Corners {
            stops: brakes,
            exits,
            balance,
            lines,
        } = {
            let laps: Vec<&LapData> = keys.iter().map(|k| self.data[k].as_ref()).collect();
            corners(&laps, &segments)
        };
        let shown: Vec<&LapData> = keys.iter().map(|k| self.data[k].as_ref()).collect();
        let tyres = vr_lab::tyres::tyres(&shown);
        let platform = vr_lab::platform::platform(&shown);
        let named = |r: &&SegmentRow| {
            !r.segment.name.ends_with("手前") && r.segment.name != vr_server::lake::START_STRAIGHT
        };
        let marks = rows
            .iter()
            .filter(named)
            .map(|r| (r.segment.name.clone(), r.segment.from_m))
            .collect();
        let labels = rows
            .iter()
            .filter(named)
            .map(|r| {
                (
                    r.segment.name.clone(),
                    (r.segment.from_m + r.segment.to_m) / 2.0,
                )
            })
            .collect();
        let stretches = rows
            .iter()
            .filter_map(|r| {
                let d = r.laps.get(1)?.delta_s;
                let strength = (d.abs() / 0.05).clamp(0.25, 1.0) as f32;
                let c = gain_color(d);
                Some((r.segment.from_m, r.segment.to_m, Color { a: strength, ..c }))
            })
            .collect();
        let names = keys
            .iter()
            .map(|k| {
                let mine = self.record.as_ref().is_some_and(|r| r.id == k.session);
                if mine {
                    format!("L{}", k.lap)
                } else {
                    format!("{} L{}", &k.session[..8.min(k.session.len())], k.lap)
                }
            })
            .collect();
        let adjustments = match &self.record {
            Some(r) => keys
                .iter()
                .filter(|k| k.session == r.id)
                .flat_map(|k| {
                    vr_lab::race::adjustments_on(r, &self.data[k])
                        .into_iter()
                        .map(move |(m, what)| (m, format!("L{} {what}", k.lap)))
                })
                .collect(),
            None => Vec::new(),
        };
        let length = overlay.grid.last().copied().unwrap_or(1.0).max(1.0);
        let same = self
            .view
            .as_ref()
            .is_some_and(|v| same_length(v.length, length));
        self.view = Some(View {
            keys,
            line: map::Line {
                distance: reference.distance.clone(),
                x: reference.x.clone(),
                y: reference.y.clone(),
            },
            overlay,
            delta,
            rows,
            ideal,
            length,
            names,
            marks,
            labels,
            adjustments,
            stretches,
            brakes,
            exits,
            balance,
            lines,
            tyres,
            platform,
        });
        if self
            .view
            .as_ref()
            .is_some_and(|v| self.brake_zone.is_some_and(|i| i >= v.brakes.len()))
        {
            self.brake_zone = None;
        }
        if !same {
            self.window = (0.0, length);
        }
    }

    /// The keys pressed outside the text boxes, as moves.
    pub fn subscription(&self) -> iced::Subscription<Message> {
        iced::keyboard::listen().filter_map(key_pressed)
    }

    pub fn title(&self) -> String {
        match &self.record {
            Some(r) => format!(
                "vr studio — {}",
                r.track.as_deref().unwrap_or(r.id.as_str())
            ),
            None => "vr studio".into(),
        }
    }
}

/// Channels of the four wheels drawn on one scale, to be compared.
fn share(key: &str) -> Option<&'static str> {
    let rest = ["lf_", "rf_", "lr_", "rr_"]
        .iter()
        .find_map(|p| key.strip_prefix(p))?;
    Some(match rest {
        "temp_i_c" | "temp_m_c" | "temp_o_c" | "core_c" | "surface_m_c" => "tyre_temp",
        "pressure_kpa" | "hot_kpa" => "pressure",
        "ride_mm" => "ride",
        "shock_mps" => "shock",
        "travel_mm" => "travel",
        "load_n" => "load",
        "brake_temp_c" => "brake_temp",
        "speed_kmh" => "wheel_speed",
        _ => return None,
    })
}

/// `+0.042`, `-0.010`, and `0.000` for what rounds to nothing.
pub fn signed(d: f64) -> String {
    if d.abs() < 0.0005 {
        "0.000".into()
    } else {
        format!("{d:+.3}")
    }
}

/// Red for time lost, green for time gained, grey within 5 ms.
fn gain_color(d: f64) -> Color {
    if d > 0.005 {
        Color::from_rgb8(0xf8, 0x71, 0x71)
    } else if d < -0.005 {
        Color::from_rgb8(0x4a, 0xde, 0x80)
    } else {
        Color::from_rgb8(0xa1, 0xa1, 0xaa)
    }
}

trait CloneWithout {
    fn clone_without_channels(&self) -> LapData;
}

impl CloneWithout for LapData {
    fn clone_without_channels(&self) -> LapData {
        LapData {
            session: self.session.clone(),
            lap: self.lap,
            time_s: self.time_s,
            length_m: self.length_m,
            source: self.source,
            distance: self.distance.clone(),
            time: self.time.clone(),
            channels: Default::default(),
            x: Vec::new(),
            y: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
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
        let ids = |app: &App| -> Vec<String> {
            app.shown_sessions().iter().map(|e| e.id.clone()).collect()
        };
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
        };
        app.library = Some(vec![
            e("new", "spa", None),
            e("mid", "monza", Some(110.0)),
            e("old", "spa", Some(140.0)),
            e("older", "spa", Some(139.0)),
            e("oldest", "spa", Some(139.0)),
            e("first", "monza", Some(109.0)),
        ]);
        let ids = |app: &App| -> Vec<String> {
            app.shown_sessions().iter().map(|e| e.id.clone()).collect()
        };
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
        assert_eq!(app.mode, Mode::Graphs, "no laps: nothing opens");
        let _ = app.update(Message::Ai(Ai::Full));
        let _ = app.update(Message::ShowStop(vec![key(3), key(2)], Some("T5".into())));
        assert_eq!((app.mode, app.ai), (Mode::Brakes, Ai::Side));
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
        // A corner it cannot find shows the stop lost most in.
        let worst = pick_stop(&v.brakes, &v.exits, None).unwrap();
        assert_eq!(pick_stop(&v.brakes, &v.exits, Some("nope")), Some(worst));
        let loss = |i: usize| corner_loss(&v.brakes[i].0, &v.exits).unwrap();
        assert!((0..v.brakes.len()).all(|i| loss(i) <= loss(worst)));
        assert_eq!(pick_stop(&[], &[], None), None);
        // A stop with its exit after it: the loss adds both.
        let (z, _) = &v.brakes[worst];
        let (e, eplot) = exit_of(z, &v.exits).unwrap();
        assert_eq!((e.corner.as_str(), e.from_m), (z.corner.as_str(), z.to_m));
        assert!((loss(worst) - z.laps[1].total_s - e.laps[1].total_s).abs() < 1e-12);
        assert_eq!(corner_loss(z, &[]), Some(z.laps[1].total_s));
        // How the car turns, in the same corners.
        let b = v.balance.as_ref().unwrap();
        assert_eq!(b.corners.len(), v.brakes.len());
        assert_eq!(b.corners[worst].corner, z.corner);
        // And the line through it, each lap's laid on the reference's.
        let line = line_of(z, &v.lines).unwrap();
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
        let mut clean: Vec<_> = record.laps.iter().filter(|l| l.is_clean()).collect();
        clean.sort_by(|a, b| a.time_s.unwrap().total_cmp(&b.time_s.unwrap()));
        assert!(clean.len() >= 6, "{clean:?}");
        let _ = app.update(Message::Opened(Ok(record.clone())));
        assert!(app.opening.is_none());
        assert_eq!(app.laps.len(), record.laps.len());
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
                .all(|(n, _)| !n.ends_with("手前") && n != "ホームストレート")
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
                    ..gain_color(d)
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
{"version":"1.0","updateComponents":{"surfaceId":"t1","components":[{"id":"root","component":"Column","children":["g","times","more"]},{"id":"g","component":"LapGraph","laps":["L2","best"],"channels":["speed_kmh"]},{"id":"times","component":"LapTimes"},{"id":"more","component":"Button","child":"more_label","action":{"event":{"name":"deeper","userMessage":"もっと詳しく","context":{"lap":{"@path":"/lap"}}}}},{"id":"more_label","component":"Text","text":"もっと詳しく"}]}}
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
        assert_eq!(p.keys[0], key(2));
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
        let _ = app.update(Message::Ai(Ai::Full));
        let _ = app.update(Message::Mode(Mode::Race));
        let _ = app.update(Message::Ai(Ai::Full));
        let _ = app.update(Message::OpenInGraphs("gone".into()));
        assert_eq!((app.mode, app.ai), (Mode::Race, Ai::Full));
        let _ = app.update(Message::OpenInGraphs("t1".into()));
        settle(&mut app);
        assert_eq!(app.picked, [key(3), best.clone()]);
        assert_eq!((app.mode, app.ai), (Mode::Graphs, Ai::Side));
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
            Some("L3・L1 · T1 手前 100–300 m")
        );
        // A corner of an answer's table: those laps, the corner with 20 m
        // either side.
        let _ = app.update(Message::Ai(Ai::Full));
        let _ = app.update(Message::ShowStretch(vec![best.clone()], (500.0, 600.0)));
        settle(&mut app);
        assert_eq!(app.picked, std::slice::from_ref(&best));
        assert_eq!(app.window, (480.0, 620.0));
        assert_eq!(app.ai, Ai::Side);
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
        // over the middle, the board keeps to itself.
        assert_eq!(app.ai, Ai::Side);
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
        let _ = app.update(Message::Ai(Ai::Full));
        let _ = app.update(Message::BoardGraph(
            id.clone(),
            Interaction::Hover(Some(150.0)),
        ));
        assert_eq!(app.cursor, Some(0.0));
        let _ = app.update(Message::Graph(Interaction::Hover(Some(200.0))));
        assert_eq!(app.coach().panels[&id].cursor, Some(150.0));
        let _ = app.update(Message::Ai(Ai::Side));
        let _ = app.update(Message::BoardGraph(
            id.clone(),
            Interaction::Hover(Some(150.0)),
        ));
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
        let _ = app.update(Message::ShowLog(true));
        assert!(app.coach().show_log);
        // Undo waits for the answer, then puts the panel back, kept again.
        let _ = app.update(Message::UndoBoard);
        assert!(app.coach().board.surfaces.is_empty(), "not while answering");
        app.coach.busy = false;
        let _ = app.update(Message::UndoBoard);
        assert_eq!(app.coach().board.surfaces[0].id, "t1");
        assert!(kept.exists(), "kept again");
        // A panel put first; the first stays where it is.
        app.coach
            .board
            .apply(
                serde_json::from_str(r#"{"version":"1.0","createSurface":{"surfaceId":"t2"}}"#)
                    .unwrap(),
            )
            .unwrap();
        let depth = app.coach().before.len();
        let _ = app.update(Message::RaisePanel("t1".into()));
        assert_eq!(app.coach().before.len(), depth, "already first");
        let _ = app.update(Message::RaisePanel("t2".into()));
        let ids = |app: &App| -> Vec<String> {
            app.coach()
                .board
                .surfaces
                .iter()
                .map(|s| s.id.clone())
                .collect()
        };
        assert_eq!(ids(&app), ["t2", "t1"]);
        assert_eq!(app.coach().before.len(), depth + 1);
        let _ = app.update(Message::UndoBoard);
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
        let _ = app.update(Message::Previous(ID.into(), Some(Box::new(before))));
        assert_eq!(app.setup_rows()[0].before.as_deref(), Some("old"));
        // The coach is told what changed in the garage.
        let b = app.brief("x");
        assert!(
            b.contains("セットアップ変更:\n- ArbBlades old → 3\n"),
            "{b}"
        );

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
        assert_eq!(marks[0].1, format!("L{lap} BB 56.5 → 56"));
        assert!(marks[0].0 > app.length() - 50.0, "{marks:?}");
        let b = app.brief("x");
        let told = format!("走行中の調整:\n- L{lap} {:.0} m BB 56.5 → 56\n", marks[0].0);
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
            format!("グラフ · {names} · {} {a:.0}–{b:.0} m", seg.name)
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
        let _ = app.update(Message::Ai(Ai::Full));
        let _ = app.update(Message::AskAbout("x".into()));
        assert_eq!(app.ai, Ai::Full, "a question keeps the board where it is");
        let _ = app.update(Message::Mode(Mode::Sheet));
        assert_eq!((app.mode, app.ai), (Mode::Sheet, Ai::Side));
        // A table holds every lap: zoomed or not, no stretch to ask about.
        assert!(app.zoomed());
        assert_eq!(app.ai_context(), format!("ランシート · {names}"));
        assert_eq!(app.selection_question(), None);
        assert!(!app.brief("x").contains(&format!("{a:.0}")));
        // Opening puts the cursor in the box to ask; closing does not.
        assert_eq!(app.update(Message::Ai(Ai::Closed)).units(), 0);
        assert_eq!(app.update(Message::Ai(Ai::Full)).units(), 1);
        let _ = app.update(Message::Ai(Ai::Closed));
        let _ = app.update(Message::Nav(Nav::Ai));
        assert_eq!(app.ai, Ai::Side);
        let _ = app.update(Message::Ai(Ai::Full));
        let _ = app.update(Message::Nav(Nav::Ai));
        assert_eq!(app.ai, Ai::Full, "/ does not shrink the board");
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
        let _ = app.update(Message::Ai(Ai::Full));
        assert_eq!(app.screen_name(), "AI のボード");
        let _ = app.update(Message::Ai(Ai::Closed));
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
        assert_eq!(Nav::of(&c("1"), false), Some(Nav::Mode(Mode::Graphs)));
        assert_eq!(Nav::of(&c("6"), false), Some(Nav::Mode(Mode::Setup)));
        assert_eq!(Nav::of(&c("/"), true), Some(Nav::Ai));
        assert_eq!(Nav::of(&c("0"), false), None);
        assert_eq!(Nav::of(&c("7"), false), None);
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
    fn deltas_round_to_milliseconds() {
        assert_eq!(signed(0.0004), "0.000");
        assert_eq!(signed(-0.0004), "0.000");
        assert_eq!(signed(0.0005), "+0.001");
        assert_eq!(signed(-0.042), "-0.042");
    }

    #[test]
    fn red_is_lost_and_green_gained_beyond_five_milliseconds() {
        let grey = gain_color(0.0);
        assert_eq!(gain_color(0.005), grey);
        assert_eq!(gain_color(-0.005), grey);
        assert_eq!(gain_color(0.006), Color::from_rgb8(0xf8, 0x71, 0x71));
        assert_eq!(gain_color(-0.006), Color::from_rgb8(0x4a, 0xde, 0x80));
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
            "L3 · 1200–1800 m"
        );
        assert_eq!(
            context_line(&names[..1], Some((1200.0, 1800.0)), Some("T4")),
            "L3 · T4 1200–1800 m"
        );
        assert_eq!(
            context_line(&[], None, None),
            "周を選んでいません · 1 周全体"
        );
        assert_eq!(
            about_window(Some("T1"), (100.0, 250.0)),
            "T1（100–250 m）で、基準の周との差はどこから来ている？次の走行で試すことは？"
        );
        assert_eq!(
            about_window(None, (100.0, 250.0)),
            "100–250 m の区間で、基準の周との差はどこから来ている？次の走行で試すことは？"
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
}
