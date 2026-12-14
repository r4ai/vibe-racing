//! The AI dashboard: the agent answers a question by building panels, not
//! by writing a chat reply. Its answer is a stream of A2UI v1.0 messages
//! (<https://a2ui.org/specification/v1.0-a2ui/>): surfaces made of a flat
//! list of components that point at each other by id, with values bound to
//! a data model by JSON Pointer. The components come from our catalog
//! ([`CATALOG`]): a few layout pieces of A2UI's basic catalog, and pieces
//! that draw telemetry (lap graphs, scatters, the racing line), which the
//! studio fills from the laps themselves so the agent never sends samples.
//!
//! The same messages are what `vr lab board check` reads, so an agent can
//! test its answer before giving it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::layout::{Layout, Row};
use serde_json::Value;

/// The catalog our components are in.
pub const CATALOG_ID: &str = "vr:telemetry/1";
/// The A2UI version spoken.
pub const VERSION: &str = "1.0";
/// The fence an answer's messages are written in, one JSON per line.
pub const FENCE: &str = "```a2ui";

/// One A2UI message, as sent: `{"version": "1.0", "createSurface": {...}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub version: String,
    #[serde(flatten)]
    pub message: Msg,
}

/// What a message does to the board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Msg {
    CreateSurface(CreateSurface),
    UpdateComponents(UpdateComponents),
    UpdateDataModel(UpdateDataModel),
    DeleteSurface(DeleteSurface),
    ArrangeBoard(ArrangeBoard),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSurface {
    pub surface_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog_id: Option<String>,
    /// Our own metadata: the panel's title on the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateComponents {
    pub surface_id: String,
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateDataModel {
    pub surface_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub value: Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteSurface {
    pub surface_id: String,
}

/// Our own message: where the panels sit. The agent gives rows, top to
/// bottom; the studio keeps the exact tree the user dragged to. Panels left
/// out keep a place of their own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ArrangeBoard {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<Row>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
}

/// A component of a surface: its id and what it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Component {
    pub id: String,
    #[serde(flatten)]
    pub node: Node,
}

/// A literal, or a value of the data model: `{"@path": "/best"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Dyn {
    Path {
        #[serde(rename = "@path")]
        path: String,
    },
    Literal(Value),
}

/// Sent back to the agent when the driver presses a button.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub event: Event,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub name: String,
    /// What the button says it asks, shown on the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_message: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub context: BTreeMap<String, Dyn>,
}

/// The components of our catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "component")]
pub enum Node {
    Text {
        text: Dyn,
        /// `h2`, `body` (the default) or `caption`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        variant: Option<String>,
    },
    Row {
        children: Vec<String>,
    },
    Column {
        children: Vec<String>,
    },
    Card {
        child: String,
    },
    Divider {},
    Button {
        child: String,
        action: Action,
    },
    /// What to do: the answer's conclusion, first and large.
    Callout {
        text: Dyn,
        /// `action` (the default: what to try next run) or `warning`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<String>,
    },
    /// A number that matters, with what it is against.
    Stat {
        label: Dyn,
        value: Dyn,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        delta: Option<Dyn>,
        /// `good`, `bad` or none: the color of the delta.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tone: Option<String>,
        /// Where the number comes from: the `vr lab` command run.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
    /// Rows of cells; `rows` is a list of lists, or a path to one.
    Table {
        columns: Vec<String>,
        rows: Dyn,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
    /// The time each lap gained or lost against the first, corner by
    /// corner, worked out by the studio from the laps.
    CornerTable {
        laps: Vec<String>,
    },
    /// One stop of the brake analysis: the pedal of each lap from its
    /// brake point, the time lost in each part and what to do, worked out
    /// by the studio. The stop is the one for `corner` (`T5`,
    /// `T7 2 回目`), else the one the second lap loses most in.
    BrakeStop {
        laps: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        corner: Option<String>,
    },
    /// Which end of the car reaches its limit first under braking over
    /// every stop of the laps, and the brake bias that follows, with its
    /// assumptions and certainty. Worked out by the studio.
    BrakeBalance {
        laps: Vec<String>,
    },
    /// The exit after a stop (`corner`, else the one the second lap loses
    /// most in): each lap's throttle from back on, the time lost per part
    /// and what to do. Worked out by the studio.
    CornerExit {
        laps: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        corner: Option<String>,
    },
    /// How the car turns for its steering over the laps: understeer by
    /// part of the corner and speed band, and what the lean asks of the
    /// setup. Worked out by the studio.
    Understeer {
        laps: Vec<String>,
    },
    /// The platform over the laps: ride heights front and rear by speed
    /// band and the rake, the floor on the road, the dampers' speeds, and
    /// the changes. Worked out by the studio.
    Platform {
        laps: Vec<String>,
    },
    /// The changes up of the second lap (else the first) against the
    /// first, gear by gear, with where the next gear pulls harder and the
    /// limiter. Worked out by the studio.
    Shifts {
        laps: Vec<String>,
    },
    /// Each tyre over the laps: temperature across the tread against its
    /// window, pressure, wear, and the pressure, camber and balance changes
    /// they ask for. Worked out by the studio.
    TyreWindow {
        laps: Vec<String>,
    },
    /// The line through a corner (`corner`, else the one the second lap
    /// loses most in): the laps' lines from above laid on the first's,
    /// turn-in, apex, radius and metres inside its line. Worked out by the
    /// studio.
    CornerLine {
        laps: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        corner: Option<String>,
    },
    /// Laps overlaid against distance, the time behind on top.
    LapGraph {
        laps: Vec<String>,
        channels: Vec<String>,
        /// Metres shown; the whole lap when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<(f64, f64)>,
    },
    /// One channel against another, each lap in its color.
    Scatter {
        laps: Vec<String>,
        x: String,
        y: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<(f64, f64)>,
    },
    /// The racing line, the stretch of `window` marked.
    TrackMap {
        laps: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<(f64, f64)>,
    },
    /// The session's lap times over the run.
    LapTimes {},
    /// Where the time goes over the run: each stretch against the quickest
    /// any of the laps went through it, lap by lap, the costliest first.
    /// Every lap that counts for pace when `laps` is left out. Worked out
    /// by the studio.
    LossMap {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        laps: Vec<String>,
    },
    /// A number the studio works out from the laps itself over a stretch:
    /// the time through it, or a channel's min, max or mean there, each
    /// lap against the first. Surer than a number copied into a Stat.
    Measure {
        label: Dyn,
        laps: Vec<String>,
        /// `time`, `min`, `max` or `mean`.
        stat: String,
        /// The channel, for all but `time`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<String>,
        window: (f64, f64),
    },
    /// The setup of the session against the one before on the same car
    /// and track: what moved, or every item with `all`. From the records.
    SetupDiff {
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all: bool,
    },
    /// How long each lap spent at each level of a channel: throttle,
    /// brake or steering use at a glance. Worked out by the studio.
    Histogram {
        laps: Vec<String>,
        channel: String,
        /// Bands, 10 when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bins: Option<usize>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<(f64, f64)>,
    },
}

impl Node {
    /// The components this one shows inside it.
    pub fn children(&self) -> Vec<&str> {
        match self {
            Node::Row { children } | Node::Column { children } => {
                children.iter().map(String::as_str).collect()
            }
            Node::Card { child } | Node::Button { child, .. } => vec![child.as_str()],
            _ => Vec::new(),
        }
    }

    /// The laps it draws, as written.
    pub fn laps(&self) -> &[String] {
        match self {
            Node::LapGraph { laps, .. }
            | Node::Scatter { laps, .. }
            | Node::TrackMap { laps, .. }
            | Node::CornerTable { laps }
            | Node::BrakeStop { laps, .. }
            | Node::BrakeBalance { laps }
            | Node::CornerExit { laps, .. }
            | Node::Understeer { laps }
            | Node::CornerLine { laps, .. }
            | Node::TyreWindow { laps }
            | Node::Platform { laps }
            | Node::Shifts { laps }
            | Node::Measure { laps, .. }
            | Node::Histogram { laps, .. }
            | Node::LossMap { laps } => laps,
            _ => &[],
        }
    }
}

/// A lap as an answer names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LapRef {
    /// `L5`: a lap of the session open.
    Lap(i32),
    /// `best`: the session's best clean lap.
    Best,
    /// `<session>:<lap>`: a lap of another session.
    Of(String, i32),
}

/// The lap `best` names: the fastest of (lap, time, clean) where clean
/// means outside the pits and not taken away.
pub fn best(laps: impl IntoIterator<Item = (i32, Option<f64>, bool)>) -> Option<i32> {
    laps.into_iter()
        .filter(|l| l.2)
        .filter_map(|(lap, t, _)| Some((lap, t?)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(lap, _)| lap)
}

/// `L5`, `5`, `best` or `<session>:<lap>`.
pub fn lap_ref(s: &str) -> Result<LapRef, String> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("best") {
        return Ok(LapRef::Best);
    }
    let number = |n: &str| {
        n.parse::<i32>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or_else(|| format!("{s}: not a lap (L5, best or SESSION:LAP)"))
    };
    if let Some((session, lap)) = s.rsplit_once(':') {
        if session.is_empty() {
            return Err(format!("{s}: no session before the colon"));
        }
        return Ok(LapRef::Of(session.to_string(), number(lap)?));
    }
    let n = s.strip_prefix(['L', 'l']).unwrap_or(s);
    number(n).map(LapRef::Lap)
}

/// A surface on the board.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Surface {
    pub id: String,
    /// From the metadata's `title`.
    pub title: Option<String>,
    /// From the metadata's `question`: what was asked when it was made
    /// (the studio keeps it there when it saves the board).
    pub question: Option<String>,
    pub components: BTreeMap<String, Node>,
    pub data: Value,
}

impl Surface {
    /// What `d` says, as text: a literal, or the data model's value at its
    /// path (empty where there is none).
    pub fn text(&self, d: &Dyn) -> String {
        match d {
            Dyn::Path { path } => self.data.pointer(path).map(show).unwrap_or_default(),
            Dyn::Literal(v) => show(v),
        }
    }

    /// The value `d` stands for.
    pub fn value<'a>(&'a self, d: &'a Dyn) -> Option<&'a Value> {
        match d {
            Dyn::Path { path } => self.data.pointer(path),
            Dyn::Literal(v) => Some(v),
        }
    }

    /// The table's cells as text.
    pub fn cells(&self, rows: &Dyn) -> Vec<Vec<String>> {
        let Some(Value::Array(rows)) = self.value(rows) else {
            return Vec::new();
        };
        rows.iter()
            .map(|r| match r {
                Value::Array(cells) => cells.iter().map(show).collect(),
                other => vec![show(other)],
            })
            .collect()
    }

    /// The button's context, its bindings read: what goes back to the agent.
    pub fn context(&self, e: &Event) -> BTreeMap<String, Value> {
        e.context
            .iter()
            .map(|(k, d)| (k.clone(), self.value(d).cloned().unwrap_or(Value::Null)))
            .collect()
    }

    /// Whether the components make a tree from `root`: every child there,
    /// none shown twice. The renderer waits for `root` (A2UI buffers until
    /// it comes), so a missing root is not an error, only not drawable.
    pub fn check(&self) -> Result<(), String> {
        let Some(_) = self.components.get("root") else {
            return Ok(());
        };
        let mut seen = std::collections::BTreeSet::new();
        let mut todo = vec!["root"];
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                return Err(format!("{}: {id} is shown twice", self.id));
            }
            let node = self
                .components
                .get(id)
                .ok_or_else(|| format!("{}: no component {id}", self.id))?;
            todo.extend(node.children());
        }
        Ok(())
    }
}

/// A value as the board writes it: strings as they are, whole numbers
/// without decimals, others to three places at most.
pub fn show(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Number(n) => match n.as_f64() {
            // Whole numbers lose their dot with the zeros.
            Some(f) => {
                let t = format!("{f:.3}");
                match t.trim_end_matches('0').trim_end_matches('.') {
                    // A little below zero is still zero.
                    "-0" => "0".to_string(),
                    t => t.to_string(),
                }
            }
            None => n.to_string(),
        },
        other => other.to_string(),
    }
}

/// The dashboard: surfaces in the order they came, and where each sits.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Board {
    pub surfaces: Vec<Surface>,
    /// Always the layout of exactly the surfaces there are.
    pub layout: Option<Layout>,
}

impl Board {
    pub fn surface(&self, id: &str) -> Option<&Surface> {
        self.surfaces.iter().find(|s| s.id == id)
    }

    fn surface_mut(&mut self, id: &str) -> Result<&mut Surface, String> {
        self.surfaces
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| format!("no surface {id}"))
    }

    /// The layout made to fit the surfaces after one came or went.
    fn refit(&mut self) {
        let ids: Vec<&str> = self.surfaces.iter().map(|s| s.id.as_str()).collect();
        self.layout = Layout::fit(self.layout.take(), &ids);
    }

    /// The panels put where `a` says; every panel it names must be there,
    /// once.
    fn arrange(&mut self, a: ArrangeBoard) -> Result<(), String> {
        let laid = match a.layout {
            Some(l) => Some(l),
            None => Layout::rows(&a.rows),
        };
        let named = laid.as_ref().map(Layout::panels).unwrap_or_default();
        for (k, id) in named.iter().enumerate() {
            if self.surface(id).is_none() {
                return Err(format!("arrangeBoard: no surface {id}"));
            }
            if named[..k].contains(id) {
                return Err(format!("arrangeBoard: {id} twice"));
            }
        }
        self.layout = laid;
        self.refit();
        Ok(())
    }

    /// Applies one message. A surface made again starts afresh: an answer
    /// asked again replaces its old panel in place.
    pub fn apply(&mut self, e: Envelope) -> Result<(), String> {
        if e.version != VERSION {
            return Err(format!("version {} (expected {VERSION})", e.version));
        }
        match e.message {
            Msg::CreateSurface(c) => {
                if let Some(cat) = c.catalog_id.as_deref().filter(|c| *c != CATALOG_ID) {
                    return Err(format!("catalog {cat} (expected {CATALOG_ID})"));
                }
                let meta = |k: &str| {
                    c.metadata
                        .as_ref()
                        .and_then(|m| m.get(k))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                };
                let fresh = Surface {
                    id: c.surface_id.clone(),
                    title: meta("title"),
                    question: meta("question"),
                    ..Default::default()
                };
                match self.surfaces.iter_mut().find(|s| s.id == c.surface_id) {
                    Some(s) => *s = fresh,
                    None => self.surfaces.push(fresh),
                }
                self.refit();
            }
            Msg::UpdateComponents(u) => {
                // All or nothing: a wrong update leaves the panel as it was.
                let s = self.surface_mut(&u.surface_id)?;
                let mut next = s.clone();
                for c in u.components {
                    if c.id.is_empty() {
                        return Err(format!("{}: a component without an id", s.id));
                    }
                    next.components.insert(c.id, c.node);
                }
                next.check()?;
                *s = next;
            }
            Msg::UpdateDataModel(u) => {
                let s = self.surface_mut(&u.surface_id)?;
                set(&mut s.data, u.path.as_deref().unwrap_or("/"), u.value)?;
            }
            Msg::DeleteSurface(d) => {
                let before = self.surfaces.len();
                self.surfaces.retain(|s| s.id != d.surface_id);
                if self.surfaces.len() == before {
                    return Err(format!("no surface {}", d.surface_id));
                }
                self.refit();
            }
            Msg::ArrangeBoard(a) => self.arrange(a)?,
        }
        Ok(())
    }
}

impl Board {
    /// The board as messages that make it again: each surface made, its
    /// components, its data. What is kept between runs of the studio.
    pub fn messages(&self) -> Vec<Envelope> {
        let env = |message| Envelope {
            version: VERSION.into(),
            message,
        };
        let mut out = Vec::new();
        for s in &self.surfaces {
            let mut meta = serde_json::Map::new();
            for (k, v) in [("title", &s.title), ("question", &s.question)] {
                if let Some(v) = v {
                    meta.insert(k.into(), Value::String(v.clone()));
                }
            }
            out.push(env(Msg::CreateSurface(CreateSurface {
                surface_id: s.id.clone(),
                catalog_id: Some(CATALOG_ID.into()),
                metadata: (!meta.is_empty()).then_some(Value::Object(meta)),
            })));
            out.push(env(Msg::UpdateComponents(UpdateComponents {
                surface_id: s.id.clone(),
                components: s
                    .components
                    .iter()
                    .map(|(id, node)| Component {
                        id: id.clone(),
                        node: node.clone(),
                    })
                    .collect(),
            })));
            out.push(env(Msg::UpdateDataModel(UpdateDataModel {
                surface_id: s.id.clone(),
                path: None,
                value: s.data.clone(),
            })));
        }
        if let Some(l) = &self.layout {
            out.push(env(Msg::ArrangeBoard(ArrangeBoard {
                rows: Vec::new(),
                layout: Some(l.clone()),
            })));
        }
        out
    }

    /// The board kept for a session, as JSON lines.
    pub fn to_lines(&self) -> String {
        self.messages()
            .iter()
            .filter_map(|m| serde_json::to_string(m).ok())
            .map(|l| l + "\n")
            .collect()
    }

    /// A kept board read again; lines that no longer apply are left out.
    pub fn from_lines(text: &str) -> Board {
        let mut b = Board::default();
        for l in text.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(e) = serde_json::from_str::<Envelope>(l) {
                let _ = b.apply(e);
            }
        }
        b
    }
}

/// A panel ready to put on the dashboard without asking: what the menu
/// offers and what a session opens with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ready {
    LossMap,
    LapTimes,
    TyreWindow,
    BrakeBalance,
    Understeer,
    Platform,
    Shifts,
    SetupDiff,
}

impl Ready {
    pub const ALL: [Ready; 8] = [
        Ready::LossMap,
        Ready::LapTimes,
        Ready::TyreWindow,
        Ready::BrakeBalance,
        Ready::Understeer,
        Ready::Platform,
        Ready::Shifts,
        Ready::SetupDiff,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Ready::LossMap => "どこで遅いか",
            Ready::LapTimes => "ラップタイム",
            Ready::TyreWindow => "タイヤ",
            Ready::BrakeBalance => "ブレーキバランス",
            Ready::Understeer => "アンダー / オーバー",
            Ready::Platform => "車高とダンパー",
            Ready::Shifts => "シフトアップ",
            Ready::SetupDiff => "セットアップの変更",
        }
    }

    /// The surface id it is put under, when free.
    fn id(self) -> &'static str {
        match self {
            Ready::LossMap => "loss",
            Ready::LapTimes => "times",
            Ready::TyreWindow => "tyres",
            Ready::BrakeBalance => "brakes",
            Ready::Understeer => "balance",
            Ready::Platform => "platform",
            Ready::Shifts => "shifts",
            Ready::SetupDiff => "setup",
        }
    }

    fn root(self) -> Node {
        let best = || vec!["best".to_string()];
        match self {
            Ready::LossMap => Node::LossMap { laps: Vec::new() },
            Ready::LapTimes => Node::LapTimes {},
            Ready::TyreWindow => Node::TyreWindow { laps: best() },
            Ready::BrakeBalance => Node::BrakeBalance { laps: best() },
            Ready::Understeer => Node::Understeer { laps: best() },
            Ready::Platform => Node::Platform { laps: best() },
            Ready::Shifts => Node::Shifts { laps: best() },
            Ready::SetupDiff => Node::SetupDiff { all: false },
        }
    }
}

impl Board {
    /// Puts `r` on the board where there is most room, under its own id or
    /// the first `id2`, `id3`, … free. Its id.
    pub fn add(&mut self, r: Ready) -> String {
        let id = std::iter::once(r.id().to_string())
            .chain((2..).map(|n| format!("{}{n}", r.id())))
            .find(|id| self.surface(id).is_none())
            .expect("an id is free");
        self.surfaces.push(Surface {
            id: id.clone(),
            title: Some(r.title().into()),
            components: [("root".to_string(), r.root())].into(),
            ..Default::default()
        });
        self.refit();
        id
    }
}

impl Board {
    /// The panels and where they sit, in a line for the agent:
    /// `loss「どこで遅いか」、times「ラップタイム」 · 並び [loss |60% times]`.
    pub fn summary(&self) -> Option<String> {
        let names: Vec<String> = self
            .surfaces
            .iter()
            .map(|s| match &s.title {
                Some(t) => format!("{}「{t}」", s.id),
                None => s.id.clone(),
            })
            .collect();
        let layout = self.layout.as_ref()?;
        Some(format!("{} · 並び {}", names.join("、"), layout.describe()))
    }
}

/// The dashboard a session opens with before anything is asked: where the
/// time goes on top, wide; under it the run, the tyres, the brakes and what
/// moved in the setup.
pub fn starter() -> Board {
    let mut b = Board::default();
    for r in [
        Ready::LossMap,
        Ready::LapTimes,
        Ready::TyreWindow,
        Ready::BrakeBalance,
        Ready::SetupDiff,
    ] {
        b.add(r);
    }
    // The loss map wide on the left with the tyres under it; on the right
    // the run, then the small panels: what moved and the brakes. Each
    // column one edge down the board, and no panel much taller than what
    // it holds.
    let p = |id: &str| Box::new(Layout::Panel(id.into()));
    let split = |axis, ratio, a, b| Box::new(Layout::Split { axis, ratio, a, b });
    use crate::layout::Axis::{Column, Row};
    b.arrange(ArrangeBoard {
        rows: Vec::new(),
        layout: Some(*split(
            Row,
            0.6,
            split(Column, 0.62, p("loss"), p("tyres")),
            split(
                Column,
                0.55,
                p("times"),
                split(Column, 0.5, p("setup"), p("brakes")),
            ),
        )),
    })
    .expect("the starter names its own panels");
    b
}

/// Where the board of a session is kept, beside its sessions.
pub fn path(dir: &std::path::Path, session: &str) -> std::path::PathBuf {
    dir.join("boards").join(format!("{session}.jsonl"))
}

/// Puts `value` at `path` (a JSON Pointer) in `data`, making the objects
/// on the way; `null` takes the key away.
pub fn set(data: &mut Value, path: &str, value: Value) -> Result<(), String> {
    if path.is_empty() || path == "/" {
        *data = value;
        return Ok(());
    }
    let Some(rest) = path.strip_prefix('/') else {
        return Err(format!("{path}: a path starts with /"));
    };
    let keys: Vec<String> = rest
        .split('/')
        .map(|k| k.replace("~1", "/").replace("~0", "~"))
        .collect();
    let (last, way) = keys.split_last().expect("split gives one key at least");
    let mut at = data;
    for k in way {
        if !at.is_object() {
            *at = Value::Object(Default::default());
        }
        at = at
            .as_object_mut()
            .expect("made an object above")
            .entry(k.clone())
            .or_insert(Value::Null);
    }
    if !at.is_object() {
        *at = Value::Object(Default::default());
    }
    let map = at.as_object_mut().expect("made an object above");
    if value.is_null() {
        map.remove(last);
    } else {
        map.insert(last.clone(), value);
    }
    Ok(())
}

/// The messages of an answer: every complete line inside its ```a2ui
/// fences, and the words around them. A line still being written (no
/// newline yet) waits, so an answer can be drawn as it streams in.
pub fn split(answer: &str) -> (Vec<Result<Envelope, String>>, String) {
    let mut messages = Vec::new();
    let mut words = String::new();
    let mut inside = false;
    let mut rest = "";
    for chunk in answer.split_inclusive('\n') {
        // The last line, not yet ended, waits.
        let Some(line) = chunk.strip_suffix('\n') else {
            rest = chunk;
            break;
        };
        let trimmed = line.trim();
        if !inside && trimmed == FENCE {
            inside = true;
        } else if inside && trimmed == "```" {
            inside = false;
        } else if inside {
            if !trimmed.is_empty() {
                messages.push(
                    serde_json::from_str::<Envelope>(trimmed)
                        .map_err(|e| format!("{e}: {trimmed}")),
                );
            }
        } else {
            words.push_str(line);
            words.push('\n');
        }
    }
    if !inside {
        words.push_str(rest);
    }
    (messages, words.trim().to_string())
}

/// The messages of an answer, or of bare JSON lines when it has no
/// ```a2ui fence.
fn lines(answer: &str) -> Vec<Result<Envelope, String>> {
    if answer.lines().any(|l| l.trim() == FENCE) {
        return split(&format!("{answer}\n")).0;
    }
    answer
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str::<Envelope>(l).map_err(|e| format!("{e}: {l}")))
        .collect()
}

/// Checks an answer the way the studio reads it: every message applies,
/// laps are named in a way the studio finds, channels are ones it has
/// (`known`), and every surface has its root. The board it makes, or
/// everything wrong.
pub fn check(answer: &str, known: &[String]) -> Result<Board, Vec<String>> {
    let mut board = Board::default();
    let mut wrong = Vec::new();
    let messages = lines(answer);
    if messages.is_empty() {
        wrong.push("no A2UI messages".to_string());
    }
    for (n, m) in messages.into_iter().enumerate() {
        if let Err(e) = m.and_then(|e| board.apply(e)) {
            wrong.push(format!("message {}: {e}", n + 1));
        }
    }
    for s in &board.surfaces {
        if !s.components.contains_key("root") {
            wrong.push(format!("{}: no root", s.id));
        }
        for (id, node) in &s.components {
            for lap in node.laps() {
                if let Err(e) = lap_ref(lap) {
                    wrong.push(format!("{}/{id}: {e}", s.id));
                }
            }
            let channels: Vec<&String> = match node {
                Node::LapGraph { channels, .. } => channels.iter().collect(),
                Node::Scatter { x, y, .. } => vec![x, y],
                Node::Measure { channel, .. } => channel.iter().collect(),
                Node::Histogram { channel, .. } => vec![channel],
                _ => Vec::new(),
            };
            if let Node::Measure {
                stat,
                channel,
                window: (a, b),
                ..
            } = node
            {
                if !crate::compare::STATS.contains(&stat.as_str()) {
                    wrong.push(format!(
                        "{}/{id}: stat {stat} is not time, min, max or mean",
                        s.id
                    ));
                } else if stat != "time" && channel.is_none() {
                    wrong.push(format!("{}/{id}: {stat} needs a channel", s.id));
                }
                if stat == "mean" && channel.as_deref().is_some_and(crate::compare::stepped) {
                    wrong.push(format!("{}/{id}: no mean of steps; use min or max", s.id));
                }
                if a >= b {
                    wrong.push(format!(
                        "{}/{id}: window runs backwards; split one over the line in two",
                        s.id
                    ));
                }
            }
            for c in channels {
                if !known.contains(c) {
                    wrong.push(format!("{}/{id}: no channel {c} (vr lab channels)", s.id));
                }
            }
            if let Node::Histogram { bins: Some(n), .. } = node
                && !(2..=40).contains(n)
            {
                wrong.push(format!("{}/{id}: bins {n} is not 2 to 40", s.id));
            }
            if node.laps().len() > 5 && !matches!(node, Node::LossMap { .. }) {
                wrong.push(format!("{}/{id}: at most 5 laps", s.id));
            }
        }
    }
    if wrong.is_empty() {
        Ok(board)
    } else {
        Err(wrong)
    }
}

/// The laps a board names that `has` says are not there, as
/// `surface/component: name: no such lap`. Names that are not laps at all
/// are [`check`]'s to tell.
pub fn missing(board: &Board, has: impl Fn(&LapRef) -> bool) -> Vec<String> {
    let mut out = Vec::new();
    for s in &board.surfaces {
        for (id, node) in &s.components {
            for lap in node.laps() {
                if lap_ref(lap).is_ok_and(|r| !has(&r)) {
                    out.push(format!("{}/{id}: {lap}: no such lap", s.id));
                }
            }
        }
    }
    out
}

/// The catalog in A2UI's catalog shape: each component's properties.
pub fn catalog() -> Value {
    let text = serde_json::json!({"type": ["string", "number", "object"], "description": "a literal or {\"@path\": \"/pointer\"}"});
    let ids = serde_json::json!({"type": "array", "items": {"type": "string"}});
    let laps = serde_json::json!({"type": "array", "items": {"type": "string"}, "maxItems": 5, "description": "L5, best or SESSION:LAP; the first is the reference"});
    let window = serde_json::json!({"type": "array", "items": {"type": "number"}, "minItems": 2, "maxItems": 2, "description": "metres from the line"});
    let component = |name: &str, about: &str, props: Value, required: &[&str]| {
        let mut p = props;
        p["component"] = serde_json::json!({"const": name});
        p["id"] = serde_json::json!({"type": "string"});
        let mut req = vec!["id", "component"];
        req.extend(required);
        (
            name.to_string(),
            serde_json::json!({"description": about, "type": "object", "properties": p, "required": req}),
        )
    };
    let components: serde_json::Map<String, Value> = [
        component("Text", "words; variant h2, body or caption", serde_json::json!({"text": text, "variant": {"enum": ["h2", "body", "caption"]}}), &["text"]),
        component("Row", "children side by side", serde_json::json!({"children": ids}), &["children"]),
        component("Column", "children one under another", serde_json::json!({"children": ids}), &["children"]),
        component("Card", "a child on a raised area", serde_json::json!({"child": {"type": "string"}}), &["child"]),
        component("Divider", "a line", serde_json::json!({}), &[]),
        component("Button", "sends action.event (name, context) back to the agent", serde_json::json!({"child": {"type": "string"}, "action": {"type": "object"}}), &["child", "action"]),
        component("Stat", "a number that matters; tone colors the delta", serde_json::json!({"label": text, "value": text, "delta": text, "tone": {"enum": ["good", "bad"]}}), &["label", "value"]),
        component("Table", "rows of cells: a list of lists, or a path to one", serde_json::json!({"columns": {"type": "array", "items": {"type": "string"}}, "rows": {"type": ["array", "object"]}}), &["columns", "rows"]),
        component("LapGraph", "laps against distance: the time behind the first, then each channel", serde_json::json!({"laps": laps, "channels": {"type": "array", "items": {"type": "string"}}, "window": window}), &["laps", "channels"]),
        component("Scatter", "channel x against channel y, each lap in its color", serde_json::json!({"laps": laps, "x": {"type": "string"}, "y": {"type": "string"}, "window": window}), &["laps", "x", "y"]),
        component("TrackMap", "the racing line of the first lap, window marked", serde_json::json!({"laps": laps, "window": window}), &["laps"]),
        component("LapTimes", "the session's lap times over the run", serde_json::json!({}), &[]),
        component("LossMap", "where the time goes over the run: each stretch against the quickest any lap went through it, lap by lap, costliest first; every lap that counts for pace when laps is left out; computed by the studio", serde_json::json!({"laps": {"type": "array", "items": {"type": "string"}}}), &[]),
        component("Callout", "the conclusion: what to try next run; first in a surface", serde_json::json!({"text": text, "tone": {"enum": ["action", "warning"]}}), &["text"]),
        component("Measure", "a number the studio works out over window: time through it, or channel min/max/mean; each lap against the first", serde_json::json!({"label": text, "laps": laps, "stat": {"enum": crate::compare::STATS}, "channel": {"type": "string"}, "window": window}), &["label", "laps", "stat", "window"]),
        component("Histogram", "share of time at each level of a channel (bins, 10 by default) over window, each lap; computed by the studio", serde_json::json!({"laps": laps, "channel": {"type": "string"}, "bins": {"type": "integer", "minimum": 2, "maximum": 40}, "window": window}), &["laps", "channel"]),
        component("SetupDiff", "the setup against the session before on the same car and track: what moved (all: every item); from the records", serde_json::json!({"all": {"type": "boolean"}}), &[]),
        component("CornerTable", "time gained or lost per corner against the first lap, computed by the studio", serde_json::json!({"laps": laps}), &["laps"]),
        component("BrakeStop", "one braking zone (corner, else the worst): each lap's pedal from its brake point, time lost per part (before, onset, hold, release, turn-in) and what to do; computed by the studio", serde_json::json!({"laps": laps, "corner": {"type": "string"}}), &["laps"]),
        component("BrakeBalance", "which axle reaches the limit first under braking over every stop, and the brake bias step that follows with its assumptions and certainty; computed by the studio", serde_json::json!({"laps": laps}), &["laps"]),
        component("CornerExit", "the exit after a braking zone (corner, else the worst): each lap's throttle from back on, time lost per part (to back on, to full, straight), lifts, rear spin, exit speed and what to do; computed by the studio", serde_json::json!({"laps": laps, "corner": {"type": "string"}}), &["laps"]),
        component("Platform", "ride heights front and rear by speed band and the rake, metres with the floor on the road, the dampers' speeds (rebound/bump, slow/fast) over the laps, and the changes; computed by the studio", serde_json::json!({"laps": laps}), &["laps"]),
        component("Shifts", "the changes up of the second lap (else the first) against the first, gear by gear: rpm and km/h, where the next gear begins to pull harder (from the session's laps), early or late, time on the limiter and changes down past it; computed by the studio", serde_json::json!({"laps": laps}), &["laps"]),
        component("TyreWindow", "each tyre over the laps: outer/middle/inner temperature against its window, pressure, wear, and the pressure, camber and balance changes the spread asks for; computed by the studio", serde_json::json!({"laps": laps}), &["laps"]),
        component("CornerLine", "the line through a corner (corner, else the worst): the laps' lines from above laid on the first's, where each turns in, its apex and tightest radius, metres inside or outside the first's line and what to do; computed by the studio", serde_json::json!({"laps": laps, "corner": {"type": "string"}}), &["laps"]),
        component("Understeer", "how the car turns for its steering over the laps: understeer (steering degrees per G) by part of the corner (entry, middle, power) and speed band, and the setup change its lean asks for; computed by the studio", serde_json::json!({"laps": laps}), &["laps"]),
    ]
    .into_iter()
    .collect();
    serde_json::json!({
        "catalogId": CATALOG_ID,
        "instructions": PRIMER,
        "components": components,
        "functions": {},
    })
}

/// What the agent is told about the board: how to answer, and the
/// catalog's pieces. Kept short; `vr lab board catalog` has the schema.
pub const PRIMER: &str = "\
【ダッシュボードで答える】
答えはチャットの文章ではなく、ダッシュボードのパネルとして組み立てる。
パネルは A2UI v1.0 のメッセージで書く。```a2ui の囲みに 1 行 1 メッセージの JSON。
囲みの外の文章は 1〜2 文の要約だけ。
1. {\"version\":\"1.0\",\"createSurface\":{\"surfaceId\":\"英数字と_\",\"catalogId\":\"vr:telemetry/1\",\"metadata\":{\"title\":\"パネルの見出し\"}}}
2. {\"version\":\"1.0\",\"updateComponents\":{\"surfaceId\":\"…\",\"components\":[{\"id\":\"root\",\"component\":\"Column\",\"children\":[…]}, …]}}
3. 必要なら {\"version\":\"1.0\",\"updateDataModel\":{\"surfaceId\":\"…\",\"path\":\"/x\",\"value\":…}} と {\"@path\":\"/x\"} で値を参照
部品: Text{text,variant:h2|body|caption} Row{children} Column{children} Card{child} Divider{}
Button{child,action:{event:{name,userMessage,context}}}（押すと name と context があなたに届く）
Callout{text,tone:action|warning}（各パネルの先頭に「次の走行で試すこと」を 1 つ。根拠より先に結論）
Stat{label,value,delta,tone:good|bad,source} Table{columns:[…],rows:[[…]],source}（source に数を出した `vr lab` コマンドを書く）
CornerTable{laps}（コーナーごとの損。画面が周から計算するので、数を写すより確か）
BrakeStop{laps,corner}（1 つのブレーキの踏み方を重ね、踏み込み・保持・抜きなどの区間ごとの損と直し方を画面が計算。corner は `vr lab brake` のコーナー名）
CornerExit{laps,corner}（そのコーナーの立ち上がり: アクセルを戻す所・全開までの時間・踏み直し・後輪の空転・立ち上がりの速度と、区間ごとの損。`vr lab exits` のコーナー名）
Platform{laps}（速度帯ごとの前後の車高とレーキ、底づき、ダンパー速度の分布と提案。`vr lab platform` と同じ数）
Shifts{laps}（ギアごとのシフトアップの回転数・速度、次のギアが上回る逆転点との差、リミッター。`vr lab shifts` と同じ数）
TyreWindow{laps}（タイヤごとの外・中・内の温度と窓、空気圧、摩耗、空気圧・キャンバーの提案。`vr lab tyres` と同じ数）
CornerLine{laps,corner}（そのコーナーのライン: 上から見た線、切り始め・頂点・最小半径、基準のラインより内か外か。`vr lab lines` のコーナー名）
Understeer{laps}（進入・旋回・立ち上がり × 低速・中速・高速のアンダーステアの量と、そこから出るセットアップの提案。画面が計算。`vr lab balance` と同じ数）
BrakeBalance{laps}（前後どちらが先に限界か、ブレーキバランスの提案と前提・確度。画面が全部のブレーキから計算）
Measure{label,laps,stat:time|min|max|mean,channel,window:[m,m]}（区間の通過時間や最低速を画面が周から計算。Stat に数を写すより、これを使う。window は前向きに、ラインをまたぐなら 2 つに分ける）
LapGraph{laps:[\"L3\",\"best\",\"SESSION:LAP\"],channels:[…],window:[m,m]}（タイム差と波形。データは画面が周から描く）
Scatter{laps,x,y,window} TrackMap{laps,window} LapTimes{}（周回タイムの推移）
LossMap{laps}（区間 × 周で、全周の最速区間からの損。どこで何周も落としているかが一目でわかる。laps を省くとペースに数える全周）
SetupDiff{all}（前回の同じ車・コースからのセットアップ変更。画面が記録から出す）
Histogram{laps,channel,bins,window}（その値で過ごした時間の割合。スロットルの使い方やステアの量を周で比べる）
laps の先頭が基準（白）。基準はふつう best。符号は「+ が遅い」にそろえ、単位を必ず付ける。
推測は「推測:」と書き、データで確かめたことと分ける。1 周の比較だけで決めつけず、他の周でも同じかを CornerTable などで示す。
チャンネル名は `vr lab channels`、数値は `vr lab` で確かめてから書く。`vr lab board check --session <id>` に答えを渡すと、周があるかまで検査できる。
同じ surfaceId で作り直すと、そのパネルを置き換える。
相談に「ダッシュボード:」があれば、そこにあるパネルと同じものは作らない。直すなら同じ surfaceId で作り直す。
並べ方を変えるときは {\"version\":\"1.0\",\"arrangeBoard\":{\"rows\":[{\"panels\":[\"a\",\"b\"],\"widths\":[2,1],\"height\":2},{\"panels\":[\"c\"]}]}}。
上の行から順に、行の中は左から。widths と height は比（省くと 1）。書かなかったパネルは空いている所に入る。
";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn msg(v: Value) -> Envelope {
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn a_surface_is_built_from_its_messages() {
        let mut b = Board::default();
        b.apply(msg(json!({"version": "1.0", "createSurface": {
            "surfaceId": "t1", "catalogId": CATALOG_ID, "metadata": {"title": "T1 の比較"}}})))
            .unwrap();
        b.apply(msg(json!({"version": "1.0", "updateComponents": {"surfaceId": "t1", "components": [
            {"id": "root", "component": "Column", "children": ["head", "graph"]},
            {"id": "head", "component": "Stat", "label": "T1 の損", "value": {"@path": "/loss"}, "tone": "bad"},
            {"id": "graph", "component": "LapGraph", "laps": ["L2", "best"], "channels": ["speed_kmh"], "window": [800.0, 1100.0]}
        ]}})))
        .unwrap();
        b.apply(msg(json!({"version": "1.0", "updateDataModel": {"surfaceId": "t1", "path": "/loss", "value": 0.127}})))
            .unwrap();
        let s = b.surface("t1").unwrap();
        assert_eq!(s.title.as_deref(), Some("T1 の比較"));
        let Node::Stat { label, value, .. } = &s.components["head"] else {
            panic!("a stat");
        };
        assert_eq!(
            (s.text(label), s.text(value)),
            ("T1 の損".into(), "0.127".into())
        );
        assert_eq!(s.components["graph"].laps(), ["L2", "best"]);
        assert_eq!(s.components["root"].children(), ["head", "graph"]);
        // Made again: afresh, in the same place.
        b.apply(msg(
            json!({"version": "1.0", "createSurface": {"surfaceId": "x"}}),
        ))
        .unwrap();
        b.apply(msg(
            json!({"version": "1.0", "createSurface": {"surfaceId": "t1"}}),
        ))
        .unwrap();
        let ids: Vec<&str> = b.surfaces.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["t1", "x"]);
        assert!(b.surfaces[0].components.is_empty() && b.surfaces[0].title.is_none());
        b.apply(msg(
            json!({"version": "1.0", "deleteSurface": {"surfaceId": "t1"}}),
        ))
        .unwrap();
        assert_eq!(b.surfaces.len(), 1);
    }

    #[test]
    fn wrong_messages_say_why() {
        let mut b = Board::default();
        let err = |b: &mut Board, v| b.apply(msg(v)).unwrap_err();
        assert_eq!(
            err(
                &mut b,
                json!({"version": "0.9", "createSurface": {"surfaceId": "a"}})
            ),
            "version 0.9 (expected 1.0)"
        );
        assert_eq!(
            err(
                &mut b,
                json!({"version": "1.0", "createSurface": {"surfaceId": "a", "catalogId": "basic"}})
            ),
            "catalog basic (expected vr:telemetry/1)"
        );
        assert_eq!(
            err(
                &mut b,
                json!({"version": "1.0", "deleteSurface": {"surfaceId": "a"}})
            ),
            "no surface a"
        );
        assert_eq!(
            err(
                &mut b,
                json!({"version": "1.0", "updateDataModel": {"surfaceId": "a", "value": 1}})
            ),
            "no surface a"
        );
        b.apply(msg(
            json!({"version": "1.0", "createSurface": {"surfaceId": "a"}}),
        ))
        .unwrap();
        let comps = |c: Value| json!({"version": "1.0", "updateComponents": {"surfaceId": "a", "components": c}});
        assert_eq!(
            err(
                &mut b,
                comps(json!([{"id": "root", "component": "Row", "children": ["gone"]}]))
            ),
            "a: no component gone"
        );
        assert_eq!(
            err(
                &mut b,
                comps(json!([
                    {"id": "root", "component": "Row", "children": ["t", "t"]},
                    {"id": "t", "component": "Divider"}
                ]))
            ),
            "a: t is shown twice"
        );
        assert_eq!(
            err(&mut b, comps(json!([{"id": "", "component": "Divider"}]))),
            "a: a component without an id"
        );
        assert!(
            b.surfaces[0].components.is_empty(),
            "nothing of a wrong update stays"
        );
        // Children before their root wait for it.
        b.apply(msg(comps(json!([{"id": "t", "component": "Divider"}]))))
            .unwrap();
        assert!(
            serde_json::from_value::<Envelope>(comps(json!([{"id": "x", "component": "Nope"}])))
                .is_err()
        );
        assert!(err(&mut b, json!({"version": "1.0", "updateDataModel": {"surfaceId": "a", "path": "x", "value": 1}}))
            .starts_with("x: a path starts with /"));
    }

    #[test]
    fn the_data_model_takes_values_at_paths() {
        let mut d = json!({});
        set(&mut d, "/a/b", json!(1)).unwrap();
        set(&mut d, "/a/c~1d", json!("x")).unwrap();
        set(&mut d, "/e~0", json!(true)).unwrap();
        assert_eq!(d, json!({"a": {"b": 1, "c/d": "x"}, "e~": true}));
        set(&mut d, "/a/b", Value::Null).unwrap();
        assert_eq!(d, json!({"a": {"c/d": "x"}, "e~": true}));
        set(&mut d, "/e~/f", json!(2)).unwrap();
        assert_eq!(
            d["e~"],
            json!({"f": 2}),
            "a value on the way becomes an object"
        );
        set(&mut d, "/", json!([1])).unwrap();
        assert_eq!(d, json!([1]));
        set(&mut d, "/k", json!(3)).unwrap();
        assert_eq!(d, json!({"k": 3}));
        set(&mut d, "", json!(4)).unwrap();
        assert_eq!(d, json!(4));
    }

    #[test]
    fn values_read_as_the_board_writes_them() {
        assert_eq!(show(&json!(null)), "");
        assert_eq!(show(&json!("P2")), "P2");
        assert_eq!(show(&json!(5)), "5");
        assert_eq!(show(&json!(5.0)), "5");
        assert_eq!(show(&json!(-0.0004)), "0", "a little below zero");
        assert_eq!(show(&json!(-0.001)), "-0.001");
        assert_eq!(show(&json!(-0.25)), "-0.25");
        assert_eq!(show(&json!(89.4004)), "89.4");
        assert_eq!(show(&json!(1e16)), "10000000000000000");
        assert_eq!(show(&json!(true)), "true");
        let s = Surface {
            data: json!({"rows": [["T1", 0.1], "x"], "n": 3}),
            ..Default::default()
        };
        let path = |p: &str| Dyn::Path { path: p.into() };
        assert_eq!(s.cells(&path("/rows")), [vec!["T1", "0.1"], vec!["x"]]);
        assert!(s.cells(&path("/n")).is_empty());
        assert!(s.cells(&path("/none")).is_empty());
        assert_eq!(s.text(&path("/none")), "");
        let e: Event = serde_json::from_value(json!({
            "name": "zoom", "context": {"lap": {"@path": "/n"}, "at": 900, "gone": {"@path": "/x"}}
        }))
        .unwrap();
        assert_eq!(
            s.context(&e),
            BTreeMap::from([
                ("at".into(), json!(900)),
                ("gone".into(), Value::Null),
                ("lap".into(), json!(3)),
            ])
        );
    }

    #[test]
    fn laps_are_named_three_ways() {
        assert_eq!(lap_ref("L5"), Ok(LapRef::Lap(5)));
        assert_eq!(lap_ref(" l12 "), Ok(LapRef::Lap(12)));
        assert_eq!(lap_ref("3"), Ok(LapRef::Lap(3)));
        assert_eq!(lap_ref("Best"), Ok(LapRef::Best));
        assert_eq!(
            lap_ref("20261211-090000-race:4"),
            Ok(LapRef::Of("20261211-090000-race".into(), 4))
        );
        assert_eq!(
            lap_ref("L0").unwrap_err(),
            "L0: not a lap (L5, best or SESSION:LAP)"
        );
        assert!(lap_ref("Lx").is_err());
        assert!(lap_ref("s:x").is_err());
        assert_eq!(
            lap_ref(":3").unwrap_err(),
            ":3: no session before the colon"
        );
    }

    #[test]
    fn an_answer_is_split_into_messages_and_words() {
        let answer = "T1 の進入が早いです。\n```a2ui\n\
            {\"version\":\"1.0\",\"createSurface\":{\"surfaceId\":\"a\"}}\n\
            \n\
            not json\n\
            ```\n比べてください。\n```a2ui\n{\"version\":\"1.0\",\"delete";
        let (messages, words) = split(answer);
        assert_eq!(messages.len(), 2, "the line being written waits");
        assert!(
            matches!(&messages[0], Ok(Envelope { message: Msg::CreateSurface(c), .. }) if c.surface_id == "a")
        );
        assert!(messages[1].as_ref().unwrap_err().ends_with(": not json"));
        assert_eq!(words, "T1 の進入が早いです。\n比べてください。");
        let (none, words) = split("ただの答え");
        assert!(none.is_empty());
        assert_eq!(words, "ただの答え");
    }

    #[test]
    fn an_answer_is_checked_as_the_studio_reads_it() {
        let known = vec!["speed_kmh".to_string(), "brake_pct".to_string()];
        let good = r#"{"version":"1.0","createSurface":{"surfaceId":"a"}}
{"version":"1.0","updateComponents":{"surfaceId":"a","components":[{"id":"root","component":"LapGraph","laps":["best","L2"],"channels":["speed_kmh"]}]}}"#;
        let b = check(good, &known).unwrap();
        assert_eq!(b.surfaces[0].components.len(), 1);
        // Five laps, a mean of a level, and what cards and buttons hold.
        let more = r#"{"version":"1.0","createSurface":{"surfaceId":"a"}}
{"version":"1.0","updateComponents":{"surfaceId":"a","components":[{"id":"root","component":"Column","children":["g","m","c","b"]},{"id":"g","component":"LapGraph","laps":["best","L2","L3","L4","L5"],"channels":["speed_kmh"]},{"id":"m","component":"Measure","label":"v","laps":["best"],"stat":"mean","channel":"speed_kmh","window":[10,20]},{"id":"c","component":"Card","child":"t"},{"id":"t","component":"Text","text":"x"},{"id":"b","component":"Button","child":"bt","action":{"event":{"name":"go"}}},{"id":"bt","component":"Text","text":"go"}]}}"#;
        assert_eq!(check(more, &known).unwrap().surfaces[0].components.len(), 7);
        let held = |kind: &str| {
            let extra = if kind == "Button" {
                r#","action":{"event":{"name":"go"}}"#
            } else {
                ""
            };
            check(
                &format!(
                    "{{\"version\":\"1.0\",\"createSurface\":{{\"surfaceId\":\"a\"}}}}\n{{\"version\":\"1.0\",\"updateComponents\":{{\"surfaceId\":\"a\",\"components\":[{{\"id\":\"root\",\"component\":\"{kind}\",\"child\":\"nope\"{extra}}}]}}}}"
                ),
                &known,
            )
            .unwrap_err()
        };
        assert_eq!(
            held("Card"),
            ["message 2: a: no component nope", "a: no root"]
        );
        assert_eq!(
            held("Button"),
            ["message 2: a: no component nope", "a: no root"]
        );
        let graph = r#"{"version":"1.0","createSurface":{"surfaceId":"a"}}
{"version":"1.0","updateComponents":{"surfaceId":"a","components":[{"id":"root","component":"LapGraph","laps":["best"],"channels":["speed_kmh","q"]}]}}"#;
        assert_eq!(
            check(graph, &known).unwrap_err(),
            ["a/root: no channel q (vr lab channels)"]
        );
        let fenced = format!("答え\n```a2ui\n{good}\n```");
        assert!(check(&fenced, &known).is_ok(), "fenced too");
        let bad = r#"{"version":"1.0","createSurface":{"surfaceId":"a"}}
{"version":"1.0","createSurface":{"surfaceId":"b"}}
{"version":"1.0","updateComponents":{"surfaceId":"a","components":[{"id":"root","component":"Scatter","laps":["L1","x","L2","L3","L4","L5"],"x":"speed_kmh","y":"nope"}]}}
{"version":"1.0","deleteSurface":{"surfaceId":"c"}}"#;
        assert_eq!(
            check(bad, &known).unwrap_err(),
            [
                "message 4: no surface c",
                "a/root: x: not a lap (L5, best or SESSION:LAP)",
                "a/root: no channel nope (vr lab channels)",
                "a/root: at most 5 laps",
                "b: no root",
            ]
        );
        assert_eq!(check("  \n", &known).unwrap_err(), ["no A2UI messages"]);
        let laps = r#"{"version":"1.0","createSurface":{"surfaceId":"l"}}
{"version":"1.0","updateComponents":{"surfaceId":"l","components":[{"id":"root","component":"TrackMap","laps":["L1","best","L9","x","other:2"]}]}}"#;
        let board = check(laps, &known).unwrap_err();
        assert_eq!(board, ["l/root: x: not a lap (L5, best or SESSION:LAP)"]);
        let b = Board::from_lines(laps);
        let has = |r: &LapRef| matches!(r, LapRef::Lap(1) | LapRef::Best);
        assert_eq!(
            missing(&b, has),
            ["l/root: L9: no such lap", "l/root: other:2: no such lap"]
        );
        let measures = r#"{"version":"1.0","createSurface":{"surfaceId":"m"}}
{"version":"1.0","updateComponents":{"surfaceId":"m","components":[{"id":"root","component":"Column","children":["h1","h40","t","v","w","x","y","z"]},{"id":"h1","component":"Histogram","laps":["best"],"channel":"speed_kmh","bins":1},{"id":"h40","component":"Histogram","laps":["best"],"channel":"speed_kmh","bins":40},{"id":"t","component":"Measure","label":"T5","laps":["best","L2"],"stat":"time","window":[10,20]},{"id":"v","component":"Measure","label":"v","laps":["best"],"stat":"min","channel":"speed_kmh","window":[10,20]},{"id":"w","component":"Measure","label":"w","laps":["best"],"stat":"min","window":[10,20]},{"id":"x","component":"Measure","label":"x","laps":["best"],"stat":"p50","channel":"q","window":[10,20]},{"id":"y","component":"Measure","label":"y","laps":["best"],"stat":"mean","channel":"gear","window":[20,20]},{"id":"z","component":"Histogram","laps":["best"],"channel":"q","bins":41}]}}"#;
        assert_eq!(
            check(measures, &known).unwrap_err(),
            [
                "m/h1: bins 1 is not 2 to 40",
                "m/w: min needs a channel",
                "m/x: stat p50 is not time, min, max or mean",
                "m/x: no channel q (vr lab channels)",
                "m/y: no mean of steps; use min or max",
                "m/y: window runs backwards; split one over the line in two",
                "m/y: no channel gear (vr lab channels)",
                "m/z: no channel q (vr lab channels)",
                "m/z: bins 41 is not 2 to 40",
            ]
        );
        let c = catalog();
        assert_eq!(c["catalogId"], CATALOG_ID);
        let names: Vec<&String> = c["components"].as_object().unwrap().keys().collect();
        assert_eq!(names.len(), 26);
        assert_eq!(
            c["components"]["Shifts"]["required"],
            json!(["id", "component", "laps"])
        );
        assert_eq!(
            c["components"]["BrakeStop"]["required"],
            json!(["id", "component", "laps"])
        );
        assert_eq!(
            c["components"]["LapGraph"]["required"],
            json!(["id", "component", "laps", "channels"])
        );
        assert_eq!(
            c["components"]["Divider"]["properties"]["component"]["const"],
            "Divider"
        );
    }

    #[test]
    fn a_board_is_kept_as_messages_and_read_again() {
        let mut b = Board::default();
        b.apply(msg(json!({"version": "1.0", "createSurface": {"surfaceId": "a", "metadata": {"title": "T", "question": "Q"}}})))
            .unwrap();
        b.apply(msg(
            json!({"version": "1.0", "updateComponents": {"surfaceId": "a", "components": [
                {"id": "root", "component": "Column", "children": ["c", "t"]},
                {"id": "c", "component": "Callout", "text": "T5 で 2 m 奥まで"},
                {"id": "t", "component": "CornerTable", "laps": ["best", "L2"]},
                {"id": "b", "component": "BrakeStop", "laps": ["best", "L2"], "corner": "T5"},
                {"id": "f", "component": "BrakeBalance", "laps": ["best", "L2"]}
            ]}}),
        ))
        .unwrap();
        b.apply(msg(json!({"version": "1.0", "updateDataModel": {"surfaceId": "a", "path": "/x", "value": 1}})))
            .unwrap();
        b.apply(msg(
            json!({"version": "1.0", "createSurface": {"surfaceId": "plain"}}),
        ))
        .unwrap();
        assert_eq!(b.surfaces[0].question.as_deref(), Some("Q"));
        assert_eq!(b.surfaces[0].components["t"].laps(), ["best", "L2"]);
        assert_eq!(b.surfaces[0].components["b"].laps(), ["best", "L2"]);
        assert_eq!(b.surfaces[0].components["f"].laps(), ["best", "L2"]);
        let lines = b.to_lines();
        assert_eq!(
            lines.lines().count(),
            7,
            "each surface in three, then where they sit"
        );
        assert!(lines.ends_with('\n'));
        assert_eq!(Board::from_lines(&lines), b);
        assert_eq!(
            Board::from_lines(
                "junk\n\n{\"version\":\"1.0\",\"createSurface\":{\"surfaceId\":\"z\"}}\n"
            )
            .surfaces
            .len(),
            1
        );
        assert_eq!(
            path(std::path::Path::new("/s"), "id"),
            std::path::Path::new("/s/boards/id.jsonl")
        );
    }

    #[test]
    fn messages_keep_their_shape_when_written() {
        let line = r#"{"version":"1.0","updateComponents":{"surfaceId":"a","components":[{"id":"root","component":"Button","child":"l","action":{"event":{"name":"more","context":{"lap":{"@path":"/lap"}}}}},{"id":"l","component":"Text","text":"もっと"},{"id":"m","component":"LapTimes"}]}}"#;
        let e: Envelope = serde_json::from_str(line).unwrap();
        assert_eq!(serde_json::to_string(&e).unwrap(), line);
    }

    #[test]
    fn the_panels_sit_where_the_agent_or_the_user_put_them() {
        use crate::layout::Axis;
        let mut b = Board::default();
        for id in ["a", "b", "c"] {
            b.apply(msg(
                json!({"version": "1.0", "createSurface": {"surfaceId": id}}),
            ))
            .unwrap();
        }
        // Each new panel takes half of the largest.
        assert_eq!(
            b.layout.as_ref().map(Layout::describe).as_deref(),
            Some("[[a /50% c] |50% b]")
        );
        b.apply(msg(json!({"version": "1.0", "arrangeBoard": {"rows": [
            {"panels": ["c"], "height": 3}, {"panels": ["a", "b"]}]}})))
            .unwrap();
        assert_eq!(
            b.layout.as_ref().map(Layout::describe).as_deref(),
            Some("[c /75% [a |50% b]]")
        );
        // A panel left out of the rows keeps a place; one not there or
        // named twice is refused and nothing moves.
        let before = b.layout.clone();
        let wrong = |b: &mut Board, rows: Value| {
            b.apply(msg(
                json!({"version": "1.0", "arrangeBoard": {"rows": rows}}),
            ))
            .unwrap_err()
        };
        assert_eq!(
            wrong(&mut b, json!([{"panels": ["a", "z"]}])),
            "arrangeBoard: no surface z"
        );
        assert_eq!(
            wrong(&mut b, json!([{"panels": ["a"]}, {"panels": ["a"]}])),
            "arrangeBoard: a twice"
        );
        assert_eq!(b.layout, before);
        b.apply(msg(
            json!({"version": "1.0", "arrangeBoard": {"rows": [{"panels": ["b", "a"]}]}}),
        ))
        .unwrap();
        assert_eq!(
            b.layout.as_ref().map(Layout::describe).as_deref(),
            Some("[[b /50% c] |50% a]")
        );
        // A panel gone gives its room to its neighbour; the layout is kept
        // with the board, exactly as dragged.
        b.apply(msg(
            json!({"version": "1.0", "deleteSurface": {"surfaceId": "c"}}),
        ))
        .unwrap();
        assert_eq!(
            b.layout,
            Some(Layout::Split {
                axis: Axis::Row,
                ratio: 0.5,
                a: Box::new(Layout::Panel("b".into())),
                b: Box::new(Layout::Panel("a".into())),
            })
        );
        if let Some(Layout::Split { ratio, .. }) = &mut b.layout {
            *ratio = 0.3;
        }
        assert_eq!(Board::from_lines(&b.to_lines()), b);
        b.apply(msg(
            json!({"version": "1.0", "deleteSurface": {"surfaceId": "a"}}),
        ))
        .unwrap();
        b.apply(msg(
            json!({"version": "1.0", "deleteSurface": {"surfaceId": "b"}}),
        ))
        .unwrap();
        assert_eq!(b.layout, None);
        assert_eq!(b.to_lines(), "");
    }

    #[test]
    fn a_session_opens_on_where_the_time_goes() {
        let b = starter();
        let ids: Vec<&str> = b.surfaces.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["loss", "times", "tyres", "brakes", "setup"]);
        assert_eq!(
            b.layout.as_ref().map(Layout::describe).as_deref(),
            Some("[[loss /62% tyres] |60% [times /55% [setup /50% brakes]]]")
        );
        assert_eq!(
            b.surface("loss").unwrap().title.as_deref(),
            Some("どこで遅いか")
        );
        assert_eq!(
            b.summary().as_deref(),
            Some(
                "loss「どこで遅いか」、times「ラップタイム」、tyres「タイヤ」、brakes「ブレーキバランス」、setup「セットアップの変更」 · 並び [[loss /62% tyres] |60% [times /55% [setup /50% brakes]]]"
            )
        );
        assert_eq!(Board::default().summary(), None);
        assert_eq!(
            b.surface("loss").unwrap().components["root"],
            Node::LossMap { laps: vec![] }
        );
        // It passes the agent's own check: a loss map may name more laps
        // than the five of a chart.
        let mut answer = String::from("```a2ui\n");
        for m in b.messages() {
            answer += &serde_json::to_string(&m).unwrap();
            answer += "\n";
        }
        answer += "```\n";
        assert_eq!(check(&answer, &[]).map(|b| b.surfaces.len()), Ok(5));
        let many = (1..=8).map(|n| format!("L{n}")).collect::<Vec<_>>();
        let wide = format!(
            "```a2ui\n{}\n{}\n```",
            json!({"version": "1.0", "createSurface": {"surfaceId": "m"}}),
            json!({"version": "1.0", "updateComponents": {"surfaceId": "m", "components": [
                {"id": "root", "component": "LossMap", "laps": many}]}})
        );
        assert!(check(&wide, &[]).is_ok());
    }

    #[test]
    fn a_ready_panel_goes_where_there_is_room_under_a_free_id() {
        let mut b = Board::default();
        assert_eq!(b.add(Ready::TyreWindow), "tyres");
        assert_eq!(b.add(Ready::TyreWindow), "tyres2");
        assert_eq!(b.add(Ready::LapTimes), "times");
        assert_eq!(
            b.layout.as_ref().map(Layout::describe).as_deref(),
            Some("[[tyres /50% times] |50% tyres2]")
        );
        let s = b.surface("tyres2").unwrap();
        assert_eq!(s.title.as_deref(), Some("タイヤ"));
        assert_eq!(s.question, None, "nobody asked for it");
        assert!(s.check().is_ok());
        let titles: Vec<&str> = Ready::ALL.iter().map(|r| r.title()).collect();
        assert_eq!(titles.len(), 8);
        for r in Ready::ALL {
            let mut b = Board::default();
            let id = b.add(r);
            assert_eq!(b.surface(&id).unwrap().components["root"], r.root());
        }
    }
}
