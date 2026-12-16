//! The studio: the kept sessions on the left, the laps of one in the middle
//! drawn on one distance, the track and the corners on the right.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::palette;
use crate::scale;
use iced::widget::canvas::{self, Cache};
use iced::widget::{Space, container, pane_grid, row, text};
use iced::{Center, Color, Element, Fill, Task, Theme};
use shadcn_iced::button::{self, Variant};
use shadcn_iced::prelude::*;
use shadcn_iced::{badge, font};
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

mod ai;
mod board;
mod colors;
mod corners;
mod dash;
mod export;
mod find;
mod view;

pub use corners::*;

pub use board::{LapPanel, PanelId};

/// A lap of a session.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub session: String,
    pub lap: i32,
}

/// Seconds a stretch loses or gains at which the map paints it fullest.
pub const LOSS_FULL_S: f64 = 0.05;

/// A lap in the list of the open session.
#[derive(Debug, Clone, PartialEq)]
pub struct LapRow {
    pub lap: i32,
    pub time_s: Option<f64>,
    pub pit: bool,
    pub invalid: bool,
    /// Counts for pace ([`vr_lab::sheet::counts`]): the best is of these.
    pub clean: bool,
    pub first: bool,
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
    /// Panels of the whole run at a glance, laid out by the user and the AI.
    Board,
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
    /// answers as a conversation, the analysis still in view. Its panels
    /// go on the dashboard.
    Side,
}

/// The id of the box the questions are typed in, focused when the AI
/// opens.
pub const AI_INPUT: &str = "ai-input";
/// The scroll of the list of laps.
pub const LAP_LIST: &str = "laps";

/// How far down the list of laps to scroll, as a share of the way, for
/// the first lap compared to show: a row `i` of `n` is in view at
/// `i / (n - 1)` whatever the height of the list. `None` with no lap of
/// the list compared.
pub fn lap_list_at(laps: &[LapRow], picked: &[i32]) -> Option<f32> {
    let i = laps.iter().position(|l| picked.contains(&l.lap))?;
    let last = laps.len().checked_sub(1).filter(|n| *n > 0)?;
    Some(i as f32 / last as f32)
}

/// The id of the box to go anywhere by name.
pub const FIND_INPUT: &str = "find-input";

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

    pub const ALL: [Mode; 7] = [
        Mode::Board,
        Mode::Graphs,
        Mode::Sheet,
        Mode::Scatter,
        Mode::Brakes,
        Mode::Race,
        Mode::Setup,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Mode::Board => "ダッシュボード",
            Mode::Graphs => "グラフ",
            Mode::Sheet => "ランシート",
            Mode::Scatter => "散布図",
            Mode::Brakes => "コーナー",
            Mode::Race => "レース",
            Mode::Setup => "セットアップ",
        }
    }
}

/// What the chart of the run sheet draws over the laps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Plot {
    #[default]
    Time,
    MinSpeed,
    TopSpeed,
    Fuel,
    FullThrottle,
    Tyres,
    Pressures,
    /// Metres the wheels locked or spun, all kinds.
    Slides,
    /// A column added to the sheet ([`App::columns`]), by its place.
    Column(usize),
}

impl Plot {
    pub const ALL: [Plot; 8] = [
        Plot::Time,
        Plot::MinSpeed,
        Plot::TopSpeed,
        Plot::Fuel,
        Plot::FullThrottle,
        Plot::Tyres,
        Plot::Pressures,
        Plot::Slides,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Plot::Time => "タイム",
            Plot::MinSpeed => "最低速度",
            Plot::TopSpeed => "最高速度",
            Plot::Fuel => "消費",
            Plot::FullThrottle => "全開",
            Plot::Tyres => "タイヤ温度",
            Plot::Pressures => "空気圧",
            Plot::Slides => "滑り",
            Plot::Column(_) => "列",
        }
    }

    pub fn unit(self) -> &'static str {
        match self {
            Plot::Time => "",
            Plot::MinSpeed | Plot::TopSpeed => "km/h",
            Plot::Fuel => "L",
            Plot::FullThrottle => "%",
            Plot::Tyres => "°C",
            Plot::Pressures => "kPa",
            Plot::Slides => "m",
            Plot::Column(_) => "",
        }
    }

    /// The figure of a lap, for one line (the tyres draw a line a wheel:
    /// `wheel` picks one).
    pub fn of(self, r: &vr_lab::sheet::SheetRow, wheel: usize) -> Option<f64> {
        match self {
            Plot::Time => r.time_s,
            Plot::MinSpeed => r.min_kmh,
            Plot::TopSpeed => r.top_kmh,
            Plot::Fuel => r.fuel_l,
            Plot::FullThrottle => r.full_throttle.map(|f| f * 100.0),
            Plot::Tyres => r.tyres_c.map(|t| t[wheel.min(3)]),
            Plot::Pressures => r.pressures_kpa.map(|p| p[wheel.min(3)]),
            Plot::Slides => r.slides_m.map(|m| m.iter().sum()),
            // Read off the column's own figures, not the row.
            Plot::Column(_) => None,
        }
    }

    /// A line a wheel, not one for the lap.
    pub fn by_wheel(self) -> bool {
        matches!(self, Plot::Tyres | Plot::Pressures)
    }

    /// The window to be in, shaded behind the lines: the hot pressure of
    /// a slick.
    pub fn window(self) -> Option<(f64, f64)> {
        (self == Plot::Pressures).then_some(vr_lab::tyres::TARGET_KPA)
    }
}

/// A column of the run sheet being picked: a channel, what is read of
/// it, and over which corner (the whole lap for none).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ColumnDraft {
    pub channel: Option<String>,
    pub stat: vr_lab::report::Stat,
    pub corner: Option<String>,
}

impl ColumnDraft {
    /// The column, once a channel is picked.
    pub fn column(&self) -> Option<vr_lab::report::Column> {
        Some(vr_lab::report::Column {
            channel: self.channel.clone()?,
            stat: self.stat,
            corner: self.corner.clone(),
        })
    }
}

/// What the map of the graphs is colored by: the time lost in each
/// stretch, or a channel of the reference lap along it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Paint {
    #[default]
    Loss,
    Speed,
    Throttle,
    Brake,
    Gear,
    /// Where the wheels lock on the brake or the rears spin on the throttle.
    Slip,
}

impl Paint {
    pub const ALL: [Paint; 6] = [
        Paint::Loss,
        Paint::Speed,
        Paint::Throttle,
        Paint::Brake,
        Paint::Gear,
        Paint::Slip,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Paint::Loss => "ロス",
            Paint::Speed => "速度",
            Paint::Throttle => "アクセル",
            Paint::Brake => "ブレーキ",
            Paint::Gear => "ギア",
            Paint::Slip => "滑り",
        }
    }

    /// The channel and its fixed ends, if any (pedals 0〜100).
    pub fn channel(self) -> Option<(&'static str, Option<(f64, f64)>)> {
        match self {
            Paint::Loss | Paint::Slip => None,
            Paint::Speed => Some(("speed_kmh", None)),
            Paint::Throttle => Some(("throttle_pct", Some((0.0, 100.0)))),
            Paint::Brake => Some(("brake_pct", Some((0.0, 100.0)))),
            Paint::Gear => Some(("gear", None)),
        }
    }

    /// The channels the paint reads, besides the speed and the pedals the
    /// graphs always load: the slides need each wheel's speed and the yaw.
    pub fn needs(self) -> &'static [&'static str] {
        match self {
            Paint::Loss | Paint::Speed | Paint::Throttle | Paint::Brake => &[],
            Paint::Gear => &["gear"],
            Paint::Slip => &[
                "lf_speed_kmh",
                "rf_speed_kmh",
                "lr_speed_kmh",
                "rr_speed_kmh",
                "yaw_dps",
            ],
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
    /// Revs against speed, a color a gear: each gear a line of its ratio,
    /// its top where the driver changes up and its foot where it lands.
    Gearing,
}

impl Pair {
    pub const ALL: [Pair; 4] = [Pair::Grip, Pair::Steering, Pair::Braking, Pair::Gearing];

    pub fn label(self) -> &'static str {
        match self {
            Pair::Grip => "G-G",
            Pair::Steering => "速度と舵角",
            Pair::Braking => "ブレーキと減速G",
            Pair::Gearing => "速度と回転数",
        }
    }

    /// The channels across and up.
    pub fn keys(self) -> (&'static str, &'static str) {
        match self {
            Pair::Grip => ("lat_g", "long_g"),
            Pair::Steering => ("speed_kmh", "steer_deg"),
            Pair::Braking => ("brake_pct", "long_g"),
            Pair::Gearing => ("speed_kmh", "rpm"),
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

/// A note being written: what it is about, and the words.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteDraft {
    pub tag: vr_lab::notes::Tag,
    pub text: String,
}

/// Metres either side of a note shown on the graphs.
const NOTE_AROUND: f64 = 100.0;

/// The stretch of the lap a place is in: the last whose start is not
/// past it.
pub fn stretch_at(marks: &[(String, f64)], at: f64) -> Option<&str> {
    marks
        .iter()
        .take_while(|(_, from)| *from <= at)
        .last()
        .map(|(n, _)| n.as_str())
}

/// How long a tab of the report is given to be drawn before its picture.
const REPORT_SETTLE_MS: u64 = 300;

/// The tabs of the debrief report, in its order.
pub const REPORT_TABS: [Mode; 5] = [
    Mode::Board,
    Mode::Sheet,
    Mode::Brakes,
    Mode::Race,
    Mode::Setup,
];

/// A report being taken, a tab at a time.
#[derive(Debug, Clone)]
pub struct Report {
    pub back: Mode,
    pub left: Vec<Mode>,
    pub pages: Vec<iced::window::Screenshot>,
}

/// A place stepped to on the graphs: a slide or a change up of the laps
/// shown then, with where it stands among its kind.
#[derive(Debug, Clone, PartialEq)]
pub struct Focus {
    pub keys: Vec<Key>,
    pub from: f64,
    pub to: f64,
    pub label: String,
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
    /// Each lap's color, the same as on the board.
    pub colors: Vec<iced::Color>,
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
    /// The changes up of the first lap compared (else the reference)
    /// against the reference's, and where the next gear pulls harder.
    pub gearing: Option<vr_lab::shift::Shifts>,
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
    /// The laps of a session kept as traces: where each gear pulls.
    Traces(String, Arc<Vec<vr_engine::LapTrace>>),
    /// The column being picked for the run sheet; `None` closes the picker.
    ColumnDraft(Option<ColumnDraft>),
    /// Adds the column picked to the run sheet.
    AddColumn,
    RemoveColumn(usize),
    /// A column read off the laps of a session's sheet.
    ColumnValues(String, Result<Box<vr_lab::report::Values>, String>),
    /// Every corner of a session's sheet over its counted laps.
    Spreads(String, Vec<vr_lab::report::CornerSpread>),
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
    /// The best counted lap of another run of the car on the track as
    /// the reference, beside the laps of this run shown.
    ReferenceFrom(String),
    /// Another lap of the run the reference is from.
    ReferenceLap(i32),
    /// The car of the race to compare the player's laps with, by number;
    /// `None` lets it go.
    Rival(Option<String>),
    /// Lists the stretches by time lost, or round the lap.
    ByLoss(bool),
    /// What the map of the graphs is colored by.
    Paint(Paint),
    /// What the run sheet's chart draws.
    Plot(Plot),
    /// The run sheet a column a corner, not a sector.
    CornerColumns(bool),
    /// The corners of the run sheet as time lost to their best.
    CornerGaps(bool),
    /// The corner tab's traces over the metres of the track, not the time
    /// from each lap's own brake point or pickup.
    CornerAlong(bool),
    /// The corners of the run sheet alone, entry to exit.
    CornerAlone(bool),
    /// Graphs against the reference lap's time, not distance.
    TimeAxis(bool),
    Nav(Nav),
    /// The last run of the same car on the same track, for the setup.
    Previous(String, Option<Box<SessionRecord>>),
    /// The run sheet of that run, for the session open.
    PreviousSheet(String, Option<Box<Sheet>>),
    /// The other runs of the car on the track, for this session.
    RunsLike(String, Vec<SessionRecord>),
    /// The setup tab compares with this run.
    CompareWith(String),
    CoachInput(String),
    /// Opens the AI beside the analysis or over it, or puts it away.
    Ai(Ai),
    /// Shows an answer's laps and stretch in the graphs.
    OpenInGraphs(String),
    /// Shows these laps through this stretch in the graphs, with some of
    /// the way in and out: a corner of an answer's table.
    ShowStretch(Vec<Key>, (f64, f64)),
    /// A lap's slides on the graphs and the map, zoomed on a stretch.
    ShowSlides(Vec<Key>, (f64, f64)),
    /// The laps shown, as CSV beside the sessions.
    ExportCsv,
    /// The whole session as a MoTeC log, for i2.
    ExportLd,
    ExportedLd(Result<std::path::PathBuf, String>),
    /// A file held over the window, or taken away again.
    Hover(bool),
    /// A file dropped on the window, to keep as sessions.
    Import(std::path::PathBuf),
    /// The sessions kept from a file, and what to say of it.
    Imported(std::path::PathBuf, Result<Taken, String>),
    /// What was said of a file taken in, put away.
    Notice(Option<String>),
    /// The corners read off the track opened to name, or put away.
    CornersOpen(bool),
    /// A corner's name as it is being written.
    CornerName(usize, String),
    /// Keeps the names written for the corners read off the track.
    CornersName,
    /// Joins a corner read off the track with the one after it.
    CornerJoin(usize),
    /// The corner whose line the pointer is over in the editor, shown on
    /// the graphs and the map.
    CornerHover(Option<usize>),
    /// Takes a corner read off the track out: not one.
    CornerDrop(usize),
    /// Reads the corners off the run's best lap again: asked first
    /// (`false`), as the names and joins go; then done (`true`).
    CornersAgain(bool),
    /// The corners as they now are, or why they did not change.
    CornersChanged(Result<(), String>),
    /// A note opened to write, or put away.
    NoteOpen(bool),
    NoteTag(vr_lab::notes::Tag),
    NoteText(String),
    /// Keeps the note written, on the reference lap at the cursor.
    NoteAdd,
    NoteRemove(usize),
    /// Keeps a thing to try next run with the open session
    /// ([`vr_lab::targets`]).
    KeepTarget(String),
    /// How the brake point and the lowest speed moved at each follow-up's
    /// corner: the session, the run compared with, a follow-up each.
    Moves(String, String, Vec<Option<String>>),
    DropTarget(usize),
    /// The graphs on where a note was said.
    ShowNote(usize),
    /// Shows the next place the reference lap slides this way (a kind of
    /// [`crate::map::SLIDES`]), round to the first after the last.
    NextSlide(usize),
    /// Shows in the graphs the next place the lap read in the setup tab
    /// changes up from this gear, with the run up to it.
    NextChange(i8),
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
    /// Puts the board back as it was before the last change.
    UndoBoard,
    /// A panel of the dashboard picked up, moved or let go.
    DashDrag(pane_grid::DragEvent),
    /// A border between panels of the dashboard dragged.
    DashResize(pane_grid::ResizeEvent),
    /// Puts a ready-made panel on the dashboard.
    AddPanel(vr_lab::board::Ready),
    /// Opens (with what is typed) or closes the box to go anywhere by name.
    Find(Option<String>),
    /// Takes a picture of the window, to save as a PNG.
    Snap,
    /// The picture taken, saved.
    Snapped(iced::window::Screenshot),
    /// A picture of each tab of the debrief, as the pages of one PDF.
    Report,
    /// A page of the report taken.
    ReportPage(iced::window::Screenshot),
    /// Goes to the hit of the box at this place, the first on Enter.
    FindGo(usize),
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
    /// Opens the box to go anywhere by name (Ctrl+K).
    Find,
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
            if modifiers.command() && key.as_ref() == iced::keyboard::Key::Character("k") {
                return Some(Message::Nav(Nav::Find));
            }
            if modifiers.command() && key.as_ref() == iced::keyboard::Key::Character("s") {
                return Some(Message::Snap);
            }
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
    /// The set last picked, to go back to once strips came off.
    last_preset: Preset,
    view: Option<View>,
    window: (f64, f64),
    /// The place last stepped to on the graphs, for the laps then shown.
    focus: Option<Focus>,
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
    colors: colors::Colors,
    /// The last run of the open session's car on its track.
    previous: Option<SessionRecord>,
    /// The run sheet of the previous run: each corner's best then.
    pub previous_sheet: Option<Box<Sheet>>,
    /// The other runs of the car on the track, newest first: what the
    /// setup tab can compare with ([`vr_lab::race::runs_like`]).
    pub runs_like: Vec<SessionRecord>,
    /// The run compared with by default: the last before with a setup.
    pub default_previous: Option<String>,
    /// The open session's laps as traces, once read: what the shifts
    /// are read against.
    traces: Option<(String, Arc<Vec<vr_engine::LapTrace>>)>,
    /// A reference lap kept across sessions of its track.
    pinned: Option<Key>,
    /// The stretches by time lost instead of round the lap.
    pub by_loss: bool,
    pub paint: Paint,
    pub plot: Plot,
    pub corner_columns: bool,
    pub corner_gaps: bool,
    pub corner_along: bool,
    pub corner_alone: bool,
    /// Columns added to the run sheet, kept from session to session.
    pub columns: Vec<vr_lab::report::Column>,
    /// Their figures for the sheet open, in the order of `columns`.
    pub column_values: Vec<vr_lab::report::Values>,
    /// The column being picked; `None` when the picker is closed.
    pub column_draft: Option<ColumnDraft>,
    /// Each corner of the sheet open over its counted laps
    /// ([`vr_lab::report::corner_spread`]), read after the sheet.
    pub spreads: Vec<vr_lab::report::CornerSpread>,
    /// What the driver said about the open session ([`vr_lab::notes`]).
    pub notes: Vec<vr_lab::notes::Note>,
    /// A note being written, at the cursor of the graphs.
    pub note_draft: Option<NoteDraft>,
    /// The names of the corners read off the track, as being written.
    pub corner_draft: Option<Vec<String>>,
    /// Whether reading the corners again was pressed once: the next press
    /// does it.
    pub corners_asked: bool,
    /// The lap the corners read off the open run's track came from.
    pub corners_from: Option<vr_lab::track::ReadOff>,
    /// The corner pointed at in the editor ([`Message::CornerHover`]).
    pub corner_hover: Option<usize>,
    /// What is set to try after the open session ([`vr_lab::targets`]).
    pub targets: Vec<String>,
    /// What was set after the run compared with: read against this one.
    pub previous_targets: Vec<String>,
    /// What the driver said in the run compared with.
    pub previous_notes: Vec<vr_lab::notes::Note>,
    /// The car of the race the laps are compared with, by number.
    pub rival: Option<String>,
    /// The follow-ups measured against a run ([`Message::Moves`]).
    moves: Option<(String, Vec<Option<String>>)>,
    pub time_axis: bool,
    /// Where the AI is shown.
    pub ai: Ai,
    /// The dashboard's panels as the pane grid holds them: the board's
    /// layout, made again when that changes.
    pub dash: Option<pane_grid::State<String>>,
    /// What is typed in the box to go anywhere by name, while it is open.
    pub find: Option<String>,
    /// The last picture of the screen saved, to say where it went.
    saved: Option<std::path::PathBuf>,
    /// A file held over the window, or one being taken in.
    drop: Option<Dropping>,
    /// The files dropped that are being taken in, and the sessions kept
    /// from those done: the first is opened once all are in.
    taking: Vec<std::path::PathBuf>,
    taken: Vec<String>,
    /// What came in from the files dropped last.
    notice: Option<String>,
    /// The report being taken: the tab to come back to, the tabs left
    /// and the pages so far.
    pub report: Option<Report>,
    pub screen: Screen,
    pub order: Order,
    /// The lap list and the side panel (map, stretches) shown.
    pub panels: (bool, bool),
}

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
            Some(n) => format!("{laps} · {n} {a:.0}〜{b:.0} m"),
            None => format!("{laps} · {a:.0}〜{b:.0} m"),
        },
        None => format!("{laps} · 1 周全体"),
    }
}

/// Metres shown either side of a stretch picked: some of the way in and
/// out of it.
/// Metres shown before a change up (the pull in the gear) and after it.
const CHANGE_BEFORE: f64 = 80.0;
const CHANGE_AFTER: f64 = 40.0;

/// A stretch with its margins either side.
fn around((from, to): (f64, f64)) -> (f64, f64) {
    let pad = margin(to - from);
    (from - pad, to + pad)
}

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
        Some(n) => format!("{n}（{a:.0}〜{b:.0} m）"),
        None => format!("{a:.0}〜{b:.0} m の区間"),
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
    vr_lab::race::last_run(store, r).map(Box::new)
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
    /// Shows corner `k` of the sheet in the graphs: `lap` over the clean
    /// lap fastest there; the corner alone (entry to exit) with `alone`,
    /// else from the exit before. `None` while no lap's length is known.
    pub(super) fn corner_stretch(
        &self,
        s: &Sheet,
        lap: i32,
        k: usize,
        alone: bool,
    ) -> Option<Message> {
        let length = self
            .data
            .iter()
            .find(|(key, _)| key.session == s.session)
            .map(|(_, d)| d.length_m)?;
        let (from, to) = if alone {
            *s.bend_spans.get(k)?
        } else {
            let from = *s.corner_starts.get(k)?;
            (from, s.corner_starts.get(k + 1).copied().unwrap_or(1.0))
        };
        let part = |r: &vr_lab::sheet::SheetRow| {
            if alone {
                r.bends.clone()
            } else {
                r.corners.clone()
            }
        };
        let best = if alone {
            &s.best_bends
        } else {
            &s.best_corners
        };
        let best = best.get(k).copied().flatten();
        let fastest = s
            .rows
            .iter()
            .find(|r| r.clean && best.is_some() && part(r).get(k).copied().flatten() == best)
            .map(|r| r.lap);
        let key = |lap| Key {
            session: s.session.clone(),
            lap,
        };
        let mut keys: Vec<Key> = fastest.into_iter().map(key).collect();
        if fastest != Some(lap) {
            keys.push(key(lap));
        }
        Some(Message::ShowStretch(keys, (from * length, to * length)))
    }

    /// The note written, kept on the first lap shown of this session, at
    /// the cursor or else the middle of the window.
    /// The corners of the open run's track when they were read off its
    /// laps (none written in the program): the ones the driver may name.
    pub fn read_corners(&self) -> Option<&'static [vr_engine::tracks::Bend]> {
        let track = self.record.as_ref()?.track.as_deref()?;
        let length = self.view.as_ref()?.length;
        vr_engine::tracks::read_off(track, length)
            .then(|| vr_engine::tracks::bends(track, length))
            .flatten()
    }

    /// The corner pointed at in the open editor.
    pub fn corner_pointed(&self) -> Option<&'static vr_engine::tracks::Bend> {
        self.corner_draft.as_ref()?;
        self.read_corners()?.get(self.corner_hover?)
    }

    /// The lap of the open run the corners are read again off: the
    /// reference of the graphs when it is one of the run's, else none (its
    /// best).
    pub fn corners_lap(&self) -> Option<i32> {
        let id = &self.record.as_ref()?.id;
        self.picked
            .first()
            .filter(|k| k.session == *id)
            .map(|k| k.lap)
    }

    /// Makes `edits` to the corners read off the open run's track.
    fn change_corners(&self, edits: &[vr_lab::track::Edit]) -> Result<(), String> {
        let track = self.record.as_ref().and_then(|r| r.track.as_deref());
        let (Some(track), Some(v)) = (track, &self.view) else {
            return Ok(());
        };
        vr_lab::track::change(&self.store, track, v.length, edits).map(|_| ())
    }

    fn add_note(&mut self) {
        let (Some(d), Some(v), Some(r)) = (&self.note_draft, &self.view, &self.record) else {
            return;
        };
        let Some(lap) = v.keys.iter().find(|k| k.session == r.id).map(|k| k.lap) else {
            return;
        };
        let at_m = self.cursor.unwrap_or((self.window.0 + self.window.1) / 2.0);
        self.notes.push(vr_lab::notes::Note {
            lap,
            at_m: at_m.round(),
            tag: d.tag,
            text: d.text.trim().to_string(),
        });
        vr_lab::notes::sort(&mut self.notes);
        self.note_draft = None;
        self.keep_notes();
    }

    fn keep_notes(&mut self) {
        let Some(r) = &self.record else { return };
        if let Err(e) = vr_lab::notes::save(self.store.dir(), &r.id, &self.notes) {
            self.error = Some(format!("メモを保存できません: {e}"));
        }
    }

    /// The notes of the laps shown, where they were said: their marks on
    /// the graphs.
    pub fn note_marks(&self) -> Vec<(f64, String)> {
        let (Some(v), Some(r)) = (&self.view, &self.record) else {
            return Vec::new();
        };
        self.notes
            .iter()
            .filter(|n| v.keys.iter().any(|k| k.session == r.id && k.lap == n.lap))
            .map(|n| {
                let head = format!("L{} {}", n.lap, n.tag.label());
                let words = if n.text.is_empty() {
                    head
                } else {
                    format!("{head} {}", n.text)
                };
                (n.at_m, words)
            })
            .collect()
    }

    /// Where a place on the graphs is: its stretch, and in a corner the
    /// part of it against the reference lap's apex (`T4 立ち上がり`).
    pub fn place_of(&self, at: f64) -> Option<String> {
        let v = self.view.as_ref()?;
        let corner = stretch_at(&v.marks, at)?;
        let k = v.marks.iter().position(|(n, _)| n == corner)?;
        let lap = self.data.get(v.keys.first()?)?;
        let from = v.marks[k].1;
        let to = v.marks.get(k + 1).map_or(lap.length_m, |m| m.1);
        let range = (from / lap.length_m, to / lap.length_m);
        let apex = vr_lab::report::figure(lap, "speed_kmh", vr_lab::report::Stat::MinAt, range);
        Some(match apex {
            Some(a) => {
                // The throttle going on past the apex: the way out.
                let on = vr_lab::report::figure(
                    lap,
                    "throttle_pct",
                    vr_lab::report::Stat::OnAt,
                    (a / lap.length_m, range.1),
                );
                format!("{corner} {}", vr_lab::notes::phase(at, a, on))
            }
            None => corner.to_string(),
        })
    }

    /// What the driver said on a lap of this run, a line a note: where
    /// (`T4 進入`, else the metres), the tag and the words.
    pub fn lap_notes(&self, lap: i32) -> Vec<String> {
        self.notes
            .iter()
            .filter(|n| n.lap == lap)
            .map(|n| {
                let place = self
                    .place_of(n.at_m)
                    .unwrap_or_else(|| format!("{:.0} m", n.at_m));
                format!("{place} {} {}", n.tag.label(), n.text)
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    /// What the driver said in a corner, this run's then the run compared
    /// with's: where (`L3 進入`, `前回 L4 旋回中`), the tag and the words.
    pub fn corner_notes(&self, corner: &str) -> Vec<(String, &'static str, String)> {
        let Some(v) = &self.view else {
            return Vec::new();
        };
        let vs = self.versus();
        let told = |who: &str, n: &vr_lab::notes::Note| {
            let place = self.place_of(n.at_m).unwrap_or_default();
            let phase = place.strip_prefix(corner).unwrap_or("").trim();
            let head = [who.to_string(), format!("L{}", n.lap), phase.to_string()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            (head, n.tag.label(), n.text.clone())
        };
        let here = |n: &&vr_lab::notes::Note| stretch_at(&v.marks, n.at_m) == Some(corner);
        self.notes
            .iter()
            .filter(here)
            .map(|n| told("", n))
            .chain(
                self.previous_notes
                    .iter()
                    .filter(here)
                    .map(|n| told(&vs, n)),
            )
            .collect()
    }

    /// The next tab of the report shown and its picture asked for once it
    /// is drawn; none left, the pages written as one PDF and the tab the
    /// report began on shown again.
    pub(super) fn report_next(&mut self) -> Task<Message> {
        let Some(r) = &mut self.report else {
            return Task::none();
        };
        if let Some(m) = r.left.pop() {
            self.mode = m;
            // In a block: the timer is made where the runtime runs it.
            return Task::perform(
                async {
                    tokio::time::sleep(std::time::Duration::from_millis(REPORT_SETTLE_MS)).await;
                },
                |()| (),
            )
            .then(|_| iced::window::latest())
            .and_then(iced::window::screenshot)
            .map(Message::ReportPage);
        }
        let Some(r) = self.report.take() else {
            return Task::none();
        };
        self.mode = r.back;
        let pictures: Vec<crate::pdf::Picture> = r
            .pages
            .iter()
            .map(|s| crate::pdf::Picture {
                width: s.size.width,
                height: s.size.height,
                rgba: &s.rgba,
            })
            .collect();
        if pictures.is_empty() {
            return Task::none();
        }
        let session = self.record.as_ref().map_or("studio", |r| r.id.as_str());
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
        let name = export::named(session, "report", &stamp, "pdf");
        match export::save_bytes(
            &self.store.dir().join(export::DIR),
            &name,
            &crate::pdf::write(&pictures),
        ) {
            Ok(path) => self.saved = Some(path),
            Err(e) => self.error = Some(e),
        }
        Task::none()
    }

    fn load_notes(&mut self, session: &str) -> Vec<vr_lab::notes::Note> {
        vr_lab::notes::load(self.store.dir(), session).unwrap_or_else(|e| {
            self.error = Some(e);
            Vec::new()
        })
    }

    fn load_targets(&mut self, session: &str) -> Vec<String> {
        vr_lab::targets::load(self.store.dir(), session).unwrap_or_else(|e| {
            self.error = Some(e);
            Vec::new()
        })
    }

    fn keep_targets(&mut self) {
        let Some(r) = &self.record else { return };
        if let Err(e) = vr_lab::targets::save(self.store.dir(), &r.id, &self.targets) {
            self.error = Some(format!("課題を保存できません: {e}"));
        }
    }

    /// How far each corner's times stray this run
    /// ([`vr_lab::pace::corner_spread`]).
    pub fn corner_spread(&self) -> Vec<Option<f64>> {
        self.sheet
            .as_ref()
            .map_or_else(Vec::new, |s| vr_lab::pace::corner_spread(&s.rows))
    }

    /// What was set to try after the run compared with, read against
    /// this one ([`vr_lab::targets::follow`]); empty until both sheets
    /// are read.
    pub fn follow_ups(&self) -> Vec<vr_lab::targets::FollowUp> {
        let (Some(r), Some(now), Some(before)) = (&self.record, &self.sheet, &self.previous_sheet)
        else {
            return Vec::new();
        };
        if now.session != r.id || self.previous_targets.is_empty() {
            return Vec::new();
        }
        let mut f = vr_lab::targets::follow(
            &self.previous_targets,
            &now.corner_names,
            &vr_lab::outing::outing(before),
            &vr_lab::outing::outing(now),
            &self.corner_spread(),
        );
        if let Some((_, moves)) = self
            .moves
            .as_ref()
            .filter(|(b, m)| *b == before.session && m.len() == f.len())
        {
            for (f, m) in f.iter_mut().zip(moves) {
                f.moved.clone_from(m);
            }
        }
        f
    }

    /// Measures the follow-ups' corners in both runs' laps, off the
    /// interface's thread.
    pub(super) fn measure_targets(&self) -> Task<Message> {
        let follow = self.follow_ups();
        let (Some(r), Some(now), Some(before)) = (&self.record, &self.sheet, &self.previous_sheet)
        else {
            return Task::none();
        };
        if follow.is_empty() {
            return Task::none();
        }
        let (store, id) = (self.store.clone(), r.id.clone());
        let (now, before) = (now.clone(), (**before).clone());
        Task::perform(
            blocking(move || {
                let mut f = follow;
                let want = vr_lab::lap::Want::only(&vr_lab::targets::MEASURED);
                vr_lab::targets::measure(&before, &now, &mut f, |s, n| {
                    vr_lab::lap::load(&store, s, n, &want).ok()
                });
                (id, before.session, f.into_iter().map(|f| f.moved).collect())
            }),
            |(id, before, moves)| Message::Moves(id, before, moves),
        )
    }

    /// A lap as the screen names it: `L5` in this run; in another, the
    /// run by when it began (`前回` for the last), `12/11 14:40 L3`.
    pub fn lap_label(&self, k: &Key) -> String {
        if self.record.as_ref().is_some_and(|r| r.id == k.session) {
            return format!("L{}", k.lap);
        }
        if self.default_previous.as_deref() == Some(k.session.as_str()) {
            return format!("前回 L{}", k.lap);
        }
        match self.runs_like.iter().find(|o| o.id == k.session) {
            Some(o) => format!("{} L{}", view::short_time(o.started_ms), k.lap),
            None => format!("{} L{}", &k.session[..8.min(k.session.len())], k.lap),
        }
    }

    /// The player's laps against the car picked in the race.
    pub fn rival_pace(&self) -> Option<vr_lab::race::Rival> {
        vr_lab::race::rival(self.record.as_ref()?, self.rival.as_deref()?)
    }

    /// The laps shown as the screen names them; this run's as 今回 L3
    /// when a lap of another run is beside them.
    pub fn lap_names(&self, keys: &[Key]) -> Vec<String> {
        let mine = |k: &Key| self.record.as_ref().is_some_and(|r| r.id == k.session);
        let mixed = keys.iter().any(|k| !mine(k));
        keys.iter()
            .map(|k| {
                if mixed && mine(k) {
                    format!("今回 L{}", k.lap)
                } else {
                    self.lap_label(k)
                }
            })
            .collect()
    }

    /// What the run compared with is called: 前回 for the last before,
    /// else when it began (`12/10 14:40`).
    pub fn versus(&self) -> String {
        match (&self.previous, &self.default_previous) {
            (Some(p), Some(d)) if p.id != *d => view::short_time(p.started_ms),
            _ => "前回".into(),
        }
    }

    /// The run compared with and this one, a line a figure
    /// ([`vr_lab::outing::lines`]); empty until both sheets are read.
    pub fn outing_lines(&self) -> Vec<vr_lab::outing::Line> {
        let (Some(r), Some(now), Some(before)) = (&self.record, &self.sheet, &self.previous_sheet)
        else {
            return Vec::new();
        };
        if now.session != r.id {
            return Vec::new();
        }
        let runs = [vr_lab::outing::outing(before), vr_lab::outing::outing(now)];
        vr_lab::outing::lines(&runs, &[])
    }

    /// A press on a lap's slides on the sheet: that lap alone, its slides
    /// painted, on the corner it slid most in.
    pub(super) fn slide_stretch(&self, s: &Sheet, lap: i32) -> Option<Message> {
        let (k, _) = s.rows.iter().find(|r| r.lap == lap)?.slid_most?;
        let length = self
            .data
            .iter()
            .find(|(key, _)| key.session == s.session)
            .map(|(_, d)| d.length_m)?;
        let from = *s.corner_starts.get(k)?;
        let to = s.corner_starts.get(k + 1).copied().unwrap_or(1.0);
        let key = Key {
            session: s.session.clone(),
            lap,
        };
        Some(Message::ShowSlides(vec![key], (from * length, to * length)))
    }

    /// Reads every corner of the sheet open over its counted laps, off the
    /// interface's thread, each lap loaded once.
    fn read_spreads(&self) -> Task<Message> {
        let Some(sheet) = self.sheet.clone() else {
            return Task::none();
        };
        let store = self.store.clone();
        Task::perform(
            blocking(move || {
                let names: Vec<&str> = sheet.corner_names.iter().map(String::as_str).collect();
                let spreads = vr_lab::report::spreads(&store, &sheet, &names);
                (sheet.session, spreads)
            }),
            |(id, s)| Message::Spreads(id, s),
        )
    }

    /// Reads a column off the laps of the sheet open, off the interface's
    /// thread.
    fn read_column(&self, c: vr_lab::report::Column) -> Task<Message> {
        let Some(sheet) = self.sheet.clone() else {
            return Task::none();
        };
        let store = self.store.clone();
        Task::perform(
            blocking(move || {
                let v = vr_lab::report::column(&store, &sheet, &c)
                    .map(Box::new)
                    .map_err(err);
                (sheet.session, v)
            }),
            |(id, v)| Message::ColumnValues(id, v),
        )
    }

    /// The best of the session open among the laps that count for pace:
    /// the header, the lap list and the run sheet agree.
    pub fn best_s(&self) -> Option<f64> {
        self.laps
            .iter()
            .filter(|l| l.clean)
            .filter_map(|l| l.time_s)
            .min_by(f64::total_cmp)
    }

    pub fn new(store: SessionStore) -> Self {
        // The expressions kept from before, drawn as they were left.
        let (math, error) = match vr_lab::math::load(store.dir()) {
            Ok(m) => (m, None),
            Err(e) => (Vec::new(), Some(format!("数式: {e}"))),
        };
        // The columns added to the run sheet before, read again.
        let (columns, error) = match vr_lab::report::load(store.dir()) {
            Ok(c) => (c, error),
            Err(e) => (Vec::new(), error.or(Some(format!("ランシートの列: {e}")))),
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
            last_preset: Preset::Driver,
            view: None,
            window: (0.0, 1.0),
            focus: None,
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
            mode: Mode::Board,
            pair: Pair::Grip,
            sheet: None,
            math,
            math_input: String::new(),
            coach: Coach::default(),
            colors: colors::Colors::default(),
            previous: None,
            previous_sheet: None,
            runs_like: Vec::new(),
            default_previous: None,
            traces: None,
            pinned: None,
            by_loss: true,
            paint: Paint::default(),
            plot: Plot::default(),
            corner_columns: false,
            corner_gaps: false,
            corner_along: false,
            corner_alone: false,
            columns,
            column_values: Vec::new(),
            spreads: Vec::new(),
            column_draft: None,
            notes: Vec::new(),
            note_draft: None,
            corner_draft: None,
            corners_asked: false,
            corners_from: None,
            corner_hover: None,
            targets: Vec::new(),
            previous_targets: Vec::new(),
            previous_notes: Vec::new(),
            rival: None,
            moves: None,
            time_axis: false,
            ai: Ai::Closed,
            dash: None,
            find: None,
            saved: None,
            drop: None,
            taking: Vec::new(),
            taken: Vec::new(),
            notice: None,
            report: None,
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

    /// Scrolls the list of laps to the first lap compared of this run.
    fn reveal_laps(&self) -> Task<Message> {
        let Some(r) = &self.record else {
            return Task::none();
        };
        let picked: Vec<i32> = self
            .picked
            .iter()
            .filter(|k| k.session == r.id)
            .map(|k| k.lap)
            .collect();
        match lap_list_at(&self.laps, &picked) {
            Some(y) => iced::widget::operation::snap_to(
                LAP_LIST,
                iced::widget::scrollable::RelativeOffset {
                    x: None,
                    y: Some(y),
                },
            ),
            None => Task::none(),
        }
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
        let task = self.step(message);
        self.recolor();
        self.sync_dash();
        task
    }

    /// Gives each lap compared on screen its color: the tab's first, then
    /// the board's in its panels' order. The loss map's run of laps is not
    /// a pick, so it takes none.
    fn recolor(&mut self) {
        let mut ids: Vec<&PanelId> = self.coach.panels.keys().collect();
        ids.sort();
        let views = std::iter::once(&self.picked).chain(
            ids.into_iter()
                .map(|id| &self.coach.panels[id])
                .filter(|p| !matches!(p.node, vr_lab::board::Node::LossMap { .. }))
                .map(|p| &p.keys),
        );
        let mut shown: Vec<Key> = Vec::new();
        for k in views.flat_map(|keys| keys.iter().skip(1)) {
            if !shown.contains(k) {
                shown.push(k.clone());
            }
        }
        self.colors.assign(&shown);
        if let Some(v) = self.view.as_mut() {
            let c = self.colors.of(&v.keys);
            if c != v.colors {
                v.colors = c;
                for cache in [
                    &self.graph_cache,
                    &self.scatter_cache,
                    &self.brake_cache,
                    &self.exit_cache,
                ] {
                    cache.clear();
                }
            }
        }
        for p in self.coach.panels.values_mut() {
            let c = self.colors.of(&p.keys);
            if c != p.colors {
                p.colors = c;
                p.cache.clear();
            }
        }
    }

    fn step(&mut self, message: Message) -> Task<Message> {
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
                    .zip(vr_lab::sheet::counts(&r))
                    .enumerate()
                    .map(|(k, (l, clean))| LapRow {
                        lap: l.lap,
                        time_s: l.time_s,
                        pit: l.pit,
                        invalid: l.invalid,
                        clean,
                        first: k == 0,
                    })
                    .collect();
                self.tracks.insert(r.id.clone(), r.track.clone());
                // The best lap against the next best: where the time is.
                // A short run with fewer than two laps that count fills
                // up with its fastest other timed laps.
                let mut clean: Vec<&LapRow> =
                    self.laps.iter().filter(|l| l.time_s.is_some()).collect();
                clean.sort_by(|a, b| {
                    b.clean.cmp(&a.clean).then(
                        a.time_s
                            .unwrap_or(f64::MAX)
                            .total_cmp(&b.time_s.unwrap_or(f64::MAX)),
                    )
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
                self.notes = self.load_notes(&id);
                self.note_draft = None;
                self.targets = self.load_targets(&id);
                self.previous_targets.clear();
                self.previous_notes.clear();
                self.rival = None;
                self.moves = None;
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
                self.traces = None;
                self.previous = None;
                self.previous_sheet = None;
                self.runs_like.clear();
                self.default_previous = None;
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
                let (pool_store, pool_id) = (store.clone(), id.clone());
                tasks.push(Task::perform(
                    blocking(move || {
                        let t = vr_lab::shift::pool(&pool_store, &pool_id);
                        (pool_id, Arc::new(t))
                    }),
                    |(id, t)| Message::Traces(id, t),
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
                    let like = r.clone();
                    tasks.push(Task::perform(
                        blocking(move || (r.id.clone(), previous(&store, &r))),
                        |(id, p)| Message::Previous(id, p),
                    ));
                    let store = self.store.clone();
                    tasks.push(Task::perform(
                        blocking(move || (like.id.clone(), vr_lab::race::runs_like(&store, &like))),
                        |(id, runs)| Message::RunsLike(id, runs),
                    ));
                }
                tasks.push(self.reveal_laps());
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
                    if let (Some(m), Ai::Side, false) = (m, self.ai, self.mode == Mode::Board) {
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
                Interaction::Remove(k) => {
                    if let Some(key) = self.channels.get(k).cloned() {
                        let math = self.math.iter().any(|m| m.name == key);
                        return self.update(if math {
                            Message::RemoveMath(key)
                        } else {
                            Message::RemoveChannel(key)
                        });
                    }
                }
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
                self.last_preset = p;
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
                // The list is drawn anew on the graphs and corner tabs.
                return self.reveal_laps();
            }
            Message::Ai(a) => {
                self.ai = a;
                if a != Ai::Closed {
                    return iced::widget::operation::focus(AI_INPUT);
                }
            }
            Message::OpenInGraphs(surface) => return self.open_in_graphs(&surface),
            Message::NextSlide(kind) => self.next_slide(kind),
            Message::NextChange(gear) => return self.next_change(gear),
            Message::ShowStretch(keys, (a, b)) => {
                let pad = margin(b - a);
                return self.show_in_graphs(keys, (a - pad, b + pad));
            }
            Message::CornerHover(k) => {
                if self.corner_hover != k {
                    self.corner_hover = k;
                    self.graph_cache.clear();
                    self.map_cache.clear();
                }
            }
            Message::CornersOpen(on) => {
                self.corners_asked = false;
                self.corner_hover = None;
                self.corner_draft = on
                    .then(|| self.read_corners())
                    .flatten()
                    .map(|b| b.iter().map(|b| b.name.to_string()).collect());
            }
            Message::CornerName(k, name) => {
                if let Some(n) = self.corner_draft.as_mut().and_then(|d| d.get_mut(k)) {
                    *n = name;
                }
            }
            Message::CornersName => {
                let (Some(draft), Some(bends)) = (&self.corner_draft, self.read_corners()) else {
                    return Task::none();
                };
                let edits: Vec<vr_lab::track::Edit> = bends
                    .iter()
                    .zip(draft)
                    .filter(|(b, n)| b.name != n.trim())
                    .map(|(b, n)| vr_lab::track::Edit::Name(b.name.into(), n.trim().into()))
                    .collect();
                let done = self.change_corners(&edits);
                if done.is_ok() {
                    self.corner_draft = None;
                }
                return self.update(Message::CornersChanged(done));
            }
            Message::CornerJoin(k) => {
                let Some(bends) = self.read_corners() else {
                    return Task::none();
                };
                let (Some(a), Some(b)) = (bends.get(k), bends.get(k + 1)) else {
                    return Task::none();
                };
                let edit = vr_lab::track::Edit::Merge(a.name.into(), b.name.into());
                let done = self.change_corners(&[edit]);
                let now = self.read_corners().and_then(|b| b.get(k)).map(|b| b.name);
                if let (Ok(()), Some(d), Some(now)) = (&done, &mut self.corner_draft, now) {
                    // The names being written stay; the joined one goes,
                    // and an untouched name becomes the joined one's.
                    if d[k] == a.name {
                        d[k] = now.to_string();
                    }
                    d.remove(k + 1);
                }
                return self.update(Message::CornersChanged(done));
            }
            Message::CornersAgain(false) => self.corners_asked = true,
            Message::CornersAgain(true) => {
                let Some(r) = self.record.clone() else {
                    return Task::none();
                };
                self.corner_draft = None;
                self.corners_asked = false;
                let store = self.store.clone();
                let lap = self.corners_lap();
                return Task::perform(
                    blocking(move || vr_lab::track::again(&store, &r, lap).map(|_| ())),
                    Message::CornersChanged,
                );
            }
            Message::CornerDrop(k) => {
                let Some(b) = self.read_corners().and_then(|b| b.get(k)) else {
                    return Task::none();
                };
                let done = self.change_corners(&[vr_lab::track::Edit::Drop(b.name.into())]);
                if let (Ok(()), Some(d)) = (&done, &mut self.corner_draft) {
                    d.remove(k);
                }
                return self.update(Message::CornersChanged(done));
            }
            Message::CornersChanged(Err(e)) => self.error = Some(e),
            Message::CornersChanged(Ok(())) => {
                // Every stretch and the sheet's corners are cut anew.
                self.gaps_cache.clear();
                self.rebuild();
                let Some(id) = self.record.as_ref().map(|r| r.id.clone()) else {
                    return Task::none();
                };
                let store = self.store.clone();
                return Task::perform(
                    blocking(move || {
                        let s = load_sheet(&store, &id);
                        (id, s)
                    }),
                    |(id, s)| Message::Sheet(id, s),
                );
            }
            Message::NoteOpen(on) => {
                self.note_draft = on.then(|| NoteDraft {
                    tag: vr_lab::notes::Tag::Under,
                    text: String::new(),
                });
            }
            Message::NoteTag(tag) => {
                if let Some(d) = &mut self.note_draft {
                    d.tag = tag;
                }
            }
            Message::NoteText(t) => {
                if let Some(d) = &mut self.note_draft {
                    d.text = t;
                }
            }
            Message::NoteAdd => self.add_note(),
            Message::NoteRemove(k) => {
                if k < self.notes.len() {
                    self.notes.remove(k);
                    self.keep_notes();
                }
            }
            Message::KeepTarget(t) => {
                let t = t.trim().to_string();
                if !t.is_empty() && !self.targets.contains(&t) {
                    self.targets.push(t);
                    self.keep_targets();
                }
            }
            Message::DropTarget(k) => {
                if k < self.targets.len() {
                    self.targets.remove(k);
                    self.keep_targets();
                }
            }
            Message::ShowNote(k) => {
                let (Some(n), Some(r)) = (self.notes.get(k), &self.record) else {
                    return Task::none();
                };
                let key = Key {
                    session: r.id.clone(),
                    lap: n.lap,
                };
                let (at, around) = (n.at_m, (n.at_m - NOTE_AROUND, n.at_m + NOTE_AROUND));
                let shown = self.view.as_ref().is_some_and(|v| v.keys.contains(&key));
                let task = if shown && self.mode == Mode::Graphs {
                    self.set_window(around.0, around.1);
                    Task::none()
                } else {
                    self.show_in_graphs(vec![key], around)
                };
                self.cursor = Some(at);
                return task;
            }
            Message::ShowSlides(keys, at) => {
                self.paint = Paint::Slip;
                self.map_cache.clear();
                return self.show_in_graphs(keys, around(at));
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
            Message::Traces(id, t) => {
                if self.record.as_ref().is_some_and(|r| r.id == id) {
                    self.traces = Some((id, t));
                    self.rebuild();
                    // Shifts panels read the laps again with the session's.
                    self.coach
                        .panels
                        .retain(|_, p| !matches!(p.node, vr_lab::board::Node::Shifts { .. }));
                    return self.refresh_panels();
                }
            }
            Message::Sheet(id, result) => {
                if self.record.as_ref().is_some_and(|r| r.id == id) {
                    match result {
                        Ok(s) => {
                            self.sheet = Some(*s);
                            self.trend_cache.clear();
                            // The columns added, read again off this
                            // session's laps; a corner this track does
                            // not have is left out here, kept for the next.
                            self.column_values.clear();
                            let here = |c: &vr_lab::report::Column| {
                                self.sheet.as_ref().is_some_and(|s| {
                                    vr_lab::report::range(s, c.corner.as_deref()).is_some()
                                })
                            };
                            let mut tasks: Vec<_> = self
                                .columns
                                .clone()
                                .into_iter()
                                .filter(here)
                                .map(|c| self.read_column(c))
                                .collect();
                            tasks.push(self.measure_targets());
                            self.spreads.clear();
                            tasks.push(self.read_spreads());
                            return Task::batch(tasks);
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
            }
            Message::Spreads(id, spreads) => {
                if self.sheet.as_ref().is_some_and(|s| s.session == id) {
                    self.spreads = spreads;
                }
            }
            Message::ColumnDraft(d) => self.column_draft = d,
            Message::AddColumn => {
                let Some(d) = self.column_draft.take() else {
                    return Task::none();
                };
                let Some(c) = d.column() else {
                    self.column_draft = Some(d);
                    return Task::none();
                };
                if !self.columns.contains(&c) {
                    self.columns.push(c.clone());
                    self.keep_columns();
                    return self.read_column(c);
                }
            }
            Message::RemoveColumn(k) => {
                if k < self.columns.len() {
                    // The chart of that column goes back to the times; one
                    // after it keeps its column.
                    self.plot = match self.plot {
                        Plot::Column(j) => match j.cmp(&k) {
                            std::cmp::Ordering::Equal => Plot::Time,
                            std::cmp::Ordering::Greater => Plot::Column(j - 1),
                            std::cmp::Ordering::Less => Plot::Column(j),
                        },
                        p => p,
                    };
                    self.trend_cache.clear();
                    let c = self.columns.remove(k);
                    self.column_values.retain(|v| v.column != c);
                    self.keep_columns();
                }
            }
            Message::ColumnValues(id, result) => {
                if self.sheet.as_ref().is_some_and(|s| s.session == id) {
                    match result {
                        Ok(v) if self.columns.contains(&v.column) => {
                            self.column_values.retain(|o| o.column != v.column);
                            self.column_values.push(*v);
                            let order = |v: &vr_lab::report::Values| {
                                self.columns.iter().position(|c| *c == v.column)
                            };
                            let mut values = std::mem::take(&mut self.column_values);
                            values.sort_by_key(order);
                            self.column_values = values;
                        }
                        Ok(_) => {}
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
            Message::CornerColumns(on) => self.corner_columns = on,
            Message::CornerGaps(on) => self.corner_gaps = on,
            Message::CornerAlong(on) => {
                // The cursor was read on the other axis.
                self.corner_along = on;
                self.brake_cursor = None;
                self.brake_cache.clear();
                self.exit_cache.clear();
            }
            Message::CornerAlone(on) => self.corner_alone = on,
            Message::Plot(p) => {
                self.plot = p;
                self.trend_cache.clear();
            }
            Message::Paint(p) => {
                self.paint = p;
                self.map_cache.clear();
                // Load what it reads, where the graphs do not show it.
                if p.needs()
                    .iter()
                    .any(|c| !self.channels.iter().any(|s| s == c))
                {
                    self.rebuild();
                }
            }
            Message::TimeAxis(on) => {
                self.time_axis = on;
                self.graph_cache.clear();
            }
            Message::ShowBrief(on) => self.coach.show_brief = on,
            // Escape closes the box before it shows the whole lap.
            Message::Nav(Nav::Reset) if self.find.is_some() => self.find = None,
            Message::Nav(Nav::Find) => return self.update(Message::Find(Some(String::new()))),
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
            Message::Rival(number) => self.rival = number,
            Message::ReferenceFrom(other) => {
                let (Some(r), Some(o)) = (
                    self.record.as_ref(),
                    self.runs_like.iter().find(|o| o.id == other),
                ) else {
                    return Task::none();
                };
                let Some((lap, _)) = vr_lab::race::best_counted(o) else {
                    return Task::none();
                };
                let id = r.id.clone();
                // This run's laps shown stay; none, its best.
                let mut keys = vec![Key {
                    session: other,
                    lap,
                }];
                keys.extend(self.picked.iter().filter(|k| k.session == id).cloned());
                if keys.len() == 1 {
                    let best =
                        vr_lab::board::best(self.laps.iter().map(|l| (l.lap, l.time_s, l.clean)));
                    keys.extend(best.map(|lap| Key { session: id, lap }));
                }
                let window = self.window;
                return self.show_in_graphs(keys, window);
            }
            Message::ReferenceLap(lap) => {
                let mine = self.record.as_ref().map(|r| r.id.clone());
                let mut keys = self.picked.clone();
                match keys.first_mut() {
                    Some(k) if Some(&k.session) != mine.as_ref() => k.lap = lap,
                    _ => return Task::none(),
                }
                let window = self.window;
                return self.show_in_graphs(keys, window);
            }
            Message::RunsLike(id, runs) => {
                if self.record.as_ref().is_some_and(|r| r.id == id) {
                    // Their track known, a lap of one names its corners.
                    for o in &runs {
                        self.tracks.entry(o.id.clone()).or_insert(o.track.clone());
                    }
                    self.runs_like = runs;
                }
            }
            Message::CompareWith(other) => {
                let (Some(r), Some(p)) = (
                    self.record.as_ref(),
                    self.runs_like.iter().find(|o| o.id == other),
                ) else {
                    return Task::none();
                };
                let id = r.id.clone();
                self.previous = Some(p.clone());
                self.previous_sheet = None;
                self.previous_targets = self.load_targets(&other);
                self.previous_notes = self.load_notes(&other);
                let store = self.store.clone();
                return Task::perform(
                    blocking(move || load_sheet(&store, &other).ok()),
                    move |s| Message::PreviousSheet(id.clone(), s),
                );
            }
            Message::Previous(id, p) => {
                if self.record.as_ref().is_some_and(|r| r.id == id) {
                    self.previous = p.map(|b| *b);
                    self.default_previous = self.previous.as_ref().map(|p| p.id.clone());
                    (self.previous_targets, self.previous_notes) = match &self.default_previous {
                        Some(p) => {
                            let p = p.clone();
                            (self.load_targets(&p), self.load_notes(&p))
                        }
                        None => (Vec::new(), Vec::new()),
                    };
                    if let Some(before) = self.previous.as_ref().map(|p| p.id.clone()) {
                        let store = self.store.clone();
                        return Task::perform(
                            blocking(move || load_sheet(&store, &before).ok()),
                            move |s| Message::PreviousSheet(id.clone(), s),
                        );
                    }
                }
            }
            Message::PreviousSheet(id, s) => {
                if self.record.as_ref().is_some_and(|r| r.id == id) {
                    self.previous_sheet = s;
                    return self.measure_targets();
                }
            }
            Message::Moves(id, before, moves) => {
                if self.record.as_ref().is_some_and(|r| r.id == id) {
                    self.moves = Some((before, moves));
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
                // On the dashboard every panel points at the same place on
                // the lap, as one worksheet of a logger's software does.
                if let (Interaction::Hover(Some(m)), Mode::Board) = (i, self.mode) {
                    for (_, p) in self.coach.panels.iter_mut().filter(|(k, _)| k.0 != id.0) {
                        if m >= p.window.0 && m <= p.window.1 {
                            p.cursor = Some(m);
                        }
                    }
                }
                // And looks at the same stretch: a zoom, pan or reset of one
                // panel's lap moves every panel's with it.
                let moved = matches!(
                    i,
                    Interaction::Zoom { .. } | Interaction::Pan(_) | Interaction::Reset
                );
                let window = self.coach.panels.get(&id).map(|p| p.window);
                if let (true, Mode::Board, Some((a, b))) = (moved, self.mode, window) {
                    for (_, p) in self.coach.panels.iter_mut().filter(|(k, _)| k.0 != id.0) {
                        p.set_window(a, b);
                    }
                }
                // Beside the graphs, the graphs follow the answer's cursor.
                if let (Interaction::Hover(Some(m)), Ai::Side, Some(_), false) =
                    (i, self.ai, &self.view, self.mode == Mode::Board)
                {
                    self.cursor = Some(m.clamp(0.0, self.length()));
                }
            }
            Message::BoardAction(surface, id) => return self.board_action(&surface, &id),
            Message::ClosePanel(surface) => {
                if !self.coach.board.surfaces.iter().any(|s| s.id == surface) {
                    return Task::none();
                }
                self.remember();
                let _ = self.coach.board.apply(vr_lab::board::Envelope {
                    version: vr_lab::board::VERSION.into(),
                    message: vr_lab::board::Msg::DeleteSurface(vr_lab::board::DeleteSurface {
                        surface_id: surface,
                    }),
                });
                self.keep_board();
                return self.refresh_panels();
            }
            Message::DashDrag(e) => return self.dash_drag(e),
            Message::DashResize(e) => self.dash_resize(e),
            Message::AddPanel(r) => return self.add_panel(r),
            Message::Snap => {
                return iced::window::latest()
                    .and_then(iced::window::screenshot)
                    .map(Message::Snapped);
            }
            Message::ExportCsv => {
                let Some(v) = &self.view else {
                    return Task::none();
                };
                let mut keys: Vec<&str> = v
                    .overlay
                    .laps
                    .iter()
                    .flat_map(|l| l.channels.keys().map(String::as_str))
                    .collect();
                keys.sort_unstable();
                keys.dedup();
                let text = vr_lab::compare::csv(&v.overlay, &v.names, &keys);
                let session = self.record.as_ref().map_or("studio", |r| r.id.as_str());
                let laps: Vec<String> = v.keys.iter().map(|k| format!("L{}", k.lap)).collect();
                let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
                let name = export::named(session, &laps.join("-"), &stamp, "csv");
                match export::save_text(&self.store.dir().join(export::DIR), &name, &text) {
                    Ok(path) => self.saved = Some(path),
                    Err(e) => self.error = Some(e),
                }
            }
            Message::ExportLd => {
                let Some(r) = &self.record else {
                    return Task::none();
                };
                let (store, id) = (self.store.clone(), r.id.clone());
                let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
                return Task::perform(
                    blocking(move || {
                        let log = vr_lab::ld::session(&store, &id, vr_lab::ld::HZ)
                            .map_err(|e| format!("MoTeC 形式で保存できません: {e}"))?;
                        export::save_log(
                            &store.dir().join(export::DIR),
                            &export::named(&id, "motec", &stamp, "ld"),
                            &vr_lab::ld::write(&log),
                            &vr_lab::ld::ldx(&log),
                        )
                    }),
                    Message::ExportedLd,
                );
            }
            Message::ExportedLd(done) => match done {
                Ok(path) => self.saved = Some(path),
                Err(e) => self.error = Some(e),
            },
            Message::Notice(n) => self.notice = n,
            Message::Hover(over) => self.drop = over.then_some(Dropping::Over),
            Message::Import(path) => {
                // A log and its beacons dropped together are one file.
                let path = log_of(path);
                if self.taking.contains(&path) {
                    return Task::none();
                }
                if self.taking.is_empty() {
                    self.error = None;
                    self.notice = None;
                }
                self.taking.push(path.clone());
                self.drop = Some(Dropping::Taking);
                let store = self.store.clone();
                let from = path.clone();
                return Task::perform(blocking(move || import(&store, &from)), move |r| {
                    Message::Imported(path.clone(), r)
                });
            }
            Message::Imported(path, done) => {
                self.taking.retain(|p| *p != path);
                match done {
                    Ok(t) => {
                        self.taken.extend(t.ids);
                        self.notice = Some(match self.notice.take() {
                            Some(n) => format!("{n}\n{}", t.said),
                            None => t.said,
                        });
                    }
                    Err(e) => self.error = Some(e),
                }
                if !self.taking.is_empty() {
                    return Task::none();
                }
                self.drop = None;
                let open = std::mem::take(&mut self.taken)
                    .into_iter()
                    .next()
                    .map(Message::Open);
                return Task::batch([
                    self.refresh(),
                    open.map_or(Task::none(), |m| self.update(m)),
                ]);
            }
            Message::Report => {
                if self.record.is_none() || self.report.is_some() {
                    return Task::none();
                }
                // The corner tab needs laps shown.
                let left = REPORT_TABS
                    .into_iter()
                    .filter(|m| *m != Mode::Brakes || self.view.is_some())
                    .rev()
                    .collect();
                self.report = Some(Report {
                    back: self.mode,
                    left,
                    pages: Vec::new(),
                });
                return self.report_next();
            }
            Message::ReportPage(shot) => {
                if let Some(r) = &mut self.report {
                    r.pages.push(shot);
                }
                return self.report_next();
            }
            Message::Snapped(shot) => {
                let session = self.record.as_ref().map_or("studio", |r| r.id.as_str());
                let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
                let name = export::name(session, &format!("{:?}", self.mode), &stamp);
                match export::save(&self.store.dir().join(export::DIR), &name, &shot) {
                    Ok(path) => self.saved = Some(path),
                    Err(e) => self.error = Some(e),
                }
            }
            Message::Find(q) => {
                let open = self.find.is_none() && q.is_some();
                self.find = q;
                if open {
                    return iced::widget::operation::focus(FIND_INPUT);
                }
            }
            Message::FindGo(i) => {
                let q = self.find.clone().unwrap_or_default();
                if let Some(h) = self.hits(&q).into_iter().nth(i) {
                    return self.go(h.go);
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
            Message::BoardKept(id, board) => {
                if self.record.as_ref().is_some_and(|r| r.id == id) {
                    // Nothing kept: the run at a glance to start from.
                    self.coach.board = if board.surfaces.is_empty() {
                        vr_lab::board::starter()
                    } else {
                        board
                    };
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

    fn length(&self) -> f64 {
        self.view.as_ref().map_or(1.0, |v| v.length.max(1.0))
    }

    /// What the analysis shows, by name: the tab, or the AI's board.
    pub fn screen_name(&self) -> &'static str {
        self.mode.label()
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

    /// The window on the reference lap's next slide of `kind`, with some
    /// of the way in and out; from the whole lap, its first.
    fn next_slide(&mut self, kind: usize) {
        let Some(v) = self.view.as_ref() else {
            return;
        };
        let Some(lap) = v.overlay.laps.first() else {
            return;
        };
        let kinds = crate::map::slides(lap, &v.overlay.grid);
        let Some((_, Some(runs))) = kinds.get(kind) else {
            return;
        };
        if let Some((from, to)) = crate::map::next_run(runs, self.step_from()) {
            self.focus = Some(Focus {
                keys: v.keys.clone(),
                from,
                to,
                label: crate::map::step_label(crate::map::SLIDES[kind], runs, (from, to)),
            });
            let (a, b) = around((from, to));
            self.set_window(a, b);
        }
    }

    /// The place stepped to, while the laps it was on are shown; while a
    /// corner's line is pointed at in the editor, that corner.
    pub fn focus_shown(&self) -> Option<(f64, f64, &str)> {
        let v = self.view.as_ref()?;
        if let Some(b) = self.corner_pointed() {
            return Some((b.from * v.length, b.to * v.length, b.name));
        }
        self.focus
            .as_ref()
            .filter(|f| f.keys == v.keys)
            .map(|f| (f.from, f.to, f.label.as_str()))
    }

    /// Where a press steps on from: the middle of the window, or before
    /// the lap when the whole of it is shown.
    fn step_from(&self) -> f64 {
        let (a, b) = self.window;
        if b - a >= self.length() {
            f64::NEG_INFINITY
        } else {
            (a + b) / 2.0
        }
    }

    /// The graphs on the next change up from `gear` of the lap the setup
    /// tab reads (the second shown, else the first): the run up to it and
    /// a little after.
    fn next_change(&mut self, gear: i8) -> Task<Message> {
        let Some(v) = self.view.as_ref() else {
            return Task::none();
        };
        let read = usize::from(v.overlay.laps.len() > 1);
        let Some(gears) = v
            .overlay
            .laps
            .get(read)
            .and_then(|l| l.channels.get("gear"))
        else {
            return Task::none();
        };
        let runs = crate::map::changes_up(&v.overlay.grid, gears, gear);
        // On from the change the window shows (as far into it as a change
        // is put), or from the start when the graphs are not open.
        let at = if self.mode == Mode::Graphs && self.step_from().is_finite() {
            self.window.0 + CHANGE_BEFORE
        } else {
            f64::NEG_INFINITY
        };
        let Some((m, _)) = crate::map::next_run(&runs, at) else {
            return Task::none();
        };

        // A change up read by its revs: their trace shown with the rest.
        if !self.channels.iter().any(|c| c == "rpm") {
            self.channels.push("rpm".into());
        }
        let task = self.show_in_graphs(self.picked.clone(), (m - CHANGE_BEFORE, m + CHANGE_AFTER));
        // Read once the revs are among the channels of the laps shown.
        self.focus = self.view.as_ref().map(|v| {
            let revs = v.overlay.laps.get(read).and_then(|l| {
                let rpm = l.channels.get("rpm")?;
                crate::map::change_revs(&v.overlay.grid, rpm, m)
            });
            Focus {
                keys: v.keys.clone(),
                from: m,
                to: m,
                label: crate::map::change_label(gear, &runs, (m, m), revs),
            }
        });
        task
    }

    fn set_window(&mut self, a: f64, b: f64) {
        let len = self.length();
        let span = (b - a).clamp(20.0, len);
        let a = a.clamp(0.0, (len - span).max(0.0));
        self.window = (a, a + span);
        self.graph_cache.clear();
        self.scatter_cache.clear();
    }

    /// Keeps the columns of the run sheet for the next start and for
    /// `vr lab sheet`.
    fn keep_columns(&mut self) {
        if let Err(e) = vr_lab::report::save(self.store.dir(), &self.columns) {
            self.error = Some(format!("ランシートの列を保存できません: {e}"));
        }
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
            Nav::Find => return self.update(Message::Find(Some(String::new()))),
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
                        let time = l.time.get(rows.clone())?;
                        if vr_lab::channels::sided(k) {
                            vr_lab::stats::size_span(time, c)
                        } else {
                            vr_lab::stats::span(time, c)
                        }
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

    /// The points of every lap shown in the window, a series a gear from
    /// 1st, for the revs against speed: at most `max` all told.
    pub fn gear_points(&self, max: usize) -> Vec<(i8, Vec<(f64, f64)>)> {
        let Some(v) = &self.view else {
            return Vec::new();
        };
        let rows = self.window_rows(v);
        let (kx, ky) = Pair::Gearing.keys();
        let mut by: std::collections::BTreeMap<i8, Vec<(f64, f64)>> = Default::default();
        for l in &v.overlay.laps {
            let (Some(xs), Some(ys), Some(gs)) = (
                l.channels.get(kx),
                l.channels.get(ky),
                l.channels.get("gear"),
            ) else {
                continue;
            };
            for i in rows.clone() {
                let (Some(x), Some(y), Some(g)) = (xs.get(i), ys.get(i), gs.get(i)) else {
                    continue;
                };
                if x.is_finite() && y.is_finite() && *g >= 1.0 {
                    by.entry(g.round() as i8).or_default().push((*x, *y));
                }
            }
        }
        let total: usize = by.values().map(Vec::len).sum();
        by.into_iter()
            .map(|(g, all)| {
                // Each gear thinned alike, so a gear held long does not
                // crowd out the rest.
                let keep = if max == 0 {
                    all.len()
                } else {
                    (all.len() * max / total).clamp(1, all.len())
                };
                let pts = (0..keep).map(|i| all[i * all.len() / keep]).collect();
                (g, pts)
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
            .or_else(|| pick_stop(&v.brakes, &v.rows, self.brake_corner.as_deref()))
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
        if self.pair == Pair::Gearing {
            need.push("gear");
        }
        need.extend(self.paint.needs());
        let math = vr_lab::math::reached(&need, &self.math);
        let raw = vr_lab::math::needs(&need, &math);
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
                if let Err(e) = vr_lab::math::apply(&mut l, &math) {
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
        let pool = self
            .traces
            .as_ref()
            .map(|(id, t)| (id.as_str(), t.as_slice()));
        let gearing = vr_lab::shift::gearing(&shown, usize::from(shown.len() > 1), pool);
        let named = |r: &&SegmentRow| {
            vr_lab::compare::straight_into(&r.segment.name).is_none()
                && r.segment.name != vr_server::lake::START_STRAIGHT
        };
        let marks = rows
            .iter()
            .filter(named)
            .map(|r| (r.segment.name.clone(), r.segment.from_m))
            .collect();
        let labels = board::corner_labels(&rows);
        let stretches = rows
            .iter()
            .filter_map(|r| {
                let d = r.laps.get(1)?.delta_s;
                let strength = (d.abs() / LOSS_FULL_S).clamp(0.25, 1.0) as f32;
                let c = palette::gain(d);
                Some((r.segment.from_m, r.segment.to_m, Color { a: strength, ..c }))
            })
            .collect();
        let names = self.lap_names(&keys);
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
            colors: Vec::new(),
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
            gearing,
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
        // Which lap the corners read off the track came from (its file is
        // written as the laps load).
        let track = self.record.as_ref().and_then(|r| r.track.clone());
        self.corners_from = track
            .filter(|_| self.read_corners().is_some())
            .and_then(|t| vr_lab::track::kept_from(&self.store, &t, length));
    }

    /// The keys pressed outside the text boxes, as moves.
    pub fn subscription(&self) -> iced::Subscription<Message> {
        iced::Subscription::batch([
            iced::keyboard::listen().filter_map(key_pressed),
            iced::window::events().filter_map(dropped),
        ])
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

/// Where a file brought to the window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropping {
    /// Held over it: let go, it is taken in.
    Over,
    /// Let go, and being read.
    Taking,
}

/// A file brought over the window, let go or taken away.
fn dropped((_, event): (iced::window::Id, iced::window::Event)) -> Option<Message> {
    match event {
        iced::window::Event::FileHovered(_) => Some(Message::Hover(true)),
        iced::window::Event::FilesHoveredLeft => Some(Message::Hover(false)),
        iced::window::Event::FileDropped(path) => Some(Message::Import(path)),
        _ => None,
    }
}

/// The log a dropped file belongs to: the `.ld` of a MoTeC `.ldx`.
fn log_of(path: std::path::PathBuf) -> std::path::PathBuf {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ldx"))
    {
        path.with_extension("ld")
    } else {
        path
    }
}

/// Keeps the sessions of a recorded file: a MoTeC log (with the .ldx
/// beside it) read here, an iRacing .ibt by `vr sessions import` (the
/// studio reads no game's files itself).
pub fn import(store: &SessionStore, path: &std::path::Path) -> Result<Taken, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    let (ids, unread) = match ext.as_deref() {
        Some("ld") => {
            let done = vr_server::import_motec(store, path, IMPORT_HZ)
                .map_err(|e| format!("{name}: {e}"))?;
            (done.ids, Some((done.read, done.unread)))
        }
        Some("ibt") => (import_ibt(store, path, &vr_program())?, None),
        _ => {
            return Err(format!(
                "{name}: 取り込めるのは MoTeC の .ld と iRacing の .ibt です"
            ));
        }
    };
    let laps: usize = ids
        .iter()
        .filter_map(|id| store.find(id).ok())
        .map(|r| r.laps_completed)
        .sum();
    Ok(Taken {
        said: taken_said(&name, ids.len(), laps, unread),
        ids,
    })
}

/// The sessions kept from a dropped file, and what to say of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Taken {
    pub ids: Vec<String>,
    pub said: String,
}

/// Names of channels not read said at most, the rest counted.
const UNREAD_SAID: usize = 6;

/// What came in from `name`: sessions and laps, and of a log the
/// channels read and those left, so the mapping can be checked.
fn taken_said(
    name: &str,
    sessions: usize,
    laps: usize,
    unread: Option<(usize, Vec<String>)>,
) -> String {
    let mut s = if sessions == 0 {
        format!("{name}: 取り込める周がありません")
    } else {
        format!("{name}: {sessions} セッション・{laps} 周")
    };
    if let Some((read, left)) = unread {
        s += &format!("。読んだチャンネル {read}");
        if !left.is_empty() {
            let more = left.len().saturating_sub(UNREAD_SAID);
            s += &format!(
                "、使っていないもの {}: {}{}",
                left.len(),
                left[..left.len().min(UNREAD_SAID)].join(", "),
                if more > 0 {
                    format!(" ほか {more}")
                } else {
                    String::new()
                }
            );
        }
    }
    s
}

/// The `vr` beside this program, else the one on the path.
fn vr_program() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .map(|e| e.with_file_name(format!("vr{}", std::env::consts::EXE_SUFFIX)))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| std::path::PathBuf::from("vr"))
}

/// `vr sessions import <path>` into `store`: the ids it printed, or what
/// it said went wrong.
fn import_ibt(
    store: &SessionStore,
    path: &std::path::Path,
    vr: &std::path::Path,
) -> Result<Vec<String>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let out = std::process::Command::new(vr)
        .env("VR_SESSIONS", store.dir())
        .env("VR_LOG", "warn")
        .args(["sessions", "import"])
        .arg(path)
        .output()
        .map_err(|e| format!("{name}: vr を起動できません（{e}）"))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{name}: {}", why.trim()));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect())
}

/// Samples a second read from an imported log, as `vr sessions import`.
const IMPORT_HZ: f64 = 60.0;

/// Channels of the four wheels drawn on one scale, to be compared.
fn share(key: &str) -> Option<&'static str> {
    let rest = vr_lab::lap::WHEELS
        .iter()
        .find_map(|(p, _)| key.strip_prefix(p))?;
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

pub use crate::num::{signed, signed_to};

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
mod tests;
