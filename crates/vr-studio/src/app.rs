//! The studio: the kept sessions on the left, the laps of one in the middle
//! drawn on one distance, the track and the corners on the right.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use iced::widget::canvas::{self, Cache};
use iced::widget::{Space, column, container, row, text};
use iced::{Center, Color, Element, Fill, Task, Theme};
use shadcn_iced::button::{self, Variant};
use shadcn_iced::prelude::*;
use shadcn_iced::sidebar::{self, item, unlabeled_group};
use shadcn_iced::{badge, font, style};
use vr_engine::SessionRecord;
use vr_engine::render::fmt_lap;
use vr_lab::compare::{self, Ideal, Overlay, SegmentRow};
use vr_lab::lap::{LapData, Want};
use vr_lab::library::{Entry, Filter};
use vr_server::SessionStore;

use crate::graph::{self, Graph, Interaction, Strip};
use crate::map::{self, Map};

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
    /// Each stretch in the color of what the first lap compared lost or
    /// gained there.
    pub stretches: Vec<(f64, f64, Color)>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Library(Result<Vec<Entry>, String>),
    Filter(String),
    Refresh,
    Open(String),
    Opened(Result<Box<SessionRecord>, String>),
    Toggle(i32),
    Reference(Key),
    Loaded(Key, Result<Arc<LapData>, String>),
    Graph(Interaction),
    Pick(f64),
    Segment(usize),
    Preset(Preset),
    AddChannel(String),
    RemoveChannel(String),
    TagInput(String),
    AddTag,
    RemoveTag(String),
    Tagged(Result<Box<SessionRecord>, String>),
}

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
    error: Option<String>,
    tag_input: String,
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
    vr_lab::lap::load(store, &key.session, key.lap, &Want::all())
        .map(Arc::new)
        .map_err(err)
}

/// Runs blocking work off the interface's thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f)
        .await
        .expect("the work does not panic")
}

impl App {
    pub fn new(store: SessionStore) -> Self {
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
            channels: vr_lab::channels::DEFAULT
                .iter()
                .map(|s| s.to_string())
                .collect(),
            preset: Some(Preset::Driver),
            view: None,
            window: (0.0, 1.0),
            cursor: None,
            graph_cache: Cache::new(),
            map_cache: Cache::new(),
            error: None,
            tag_input: String::new(),
        }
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
            Message::Filter(f) => self.filter = f,
            Message::Refresh => return self.refresh(),
            Message::Open(id) => {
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
                self.record = Some(*r);
                self.view = None;
                self.cursor = None;
                let tasks: Vec<Task<Message>> = self
                    .picked
                    .clone()
                    .into_iter()
                    .map(|k| self.load(k))
                    .collect();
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
            Message::Loaded(key, result) => {
                self.loading.remove(&key);
                match result {
                    Ok(d) => {
                        self.data.insert(key, d);
                    }
                    Err(e) => {
                        self.picked.retain(|k| *k != key);
                        self.error = Some(e);
                    }
                }
                self.rebuild();
            }
            Message::Graph(i) => match i {
                Interaction::Hover(m) => self.cursor = m,
                Interaction::Zoom { at, factor } => self.zoom(at, factor),
                Interaction::Pan(dm) => self.pan(dm),
                Interaction::Reset => self.reset(),
            },
            Message::Pick(m) => {
                self.cursor = Some(m);
                let half = (self.window.1 - self.window.0) / 2.0;
                let span = self.length();
                if half * 2.0 < span * 0.98 {
                    self.set_window(m - half, m + half);
                }
            }
            Message::Segment(i) => {
                if let Some(r) = self.view.as_ref().and_then(|v| v.rows.get(i)) {
                    let (a, b) = (r.segment.from_m, r.segment.to_m);
                    let pad = ((b - a) * 0.15).max(20.0);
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
                }
            }
            Message::Tagged(Err(e)) => self.error = Some(e),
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

    fn length(&self) -> f64 {
        self.view.as_ref().map_or(1.0, |v| v.length.max(1.0))
    }

    fn set_window(&mut self, a: f64, b: f64) {
        let len = self.length();
        let span = (b - a).clamp(20.0, len);
        let a = a.clamp(0.0, (len - span).max(0.0));
        self.window = (a, a + span);
        self.graph_cache.clear();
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
    }

    /// Puts the loaded laps on one distance again.
    fn rebuild(&mut self) {
        self.graph_cache.clear();
        self.map_cache.clear();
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
        need.extend(["speed_kmh", "brake_pct", "throttle_pct"]);
        let laps: Vec<LapData> = keys
            .iter()
            .map(|k| {
                let d = &self.data[k];
                let mut l = LapData {
                    channels: Default::default(),
                    x: Vec::new(),
                    y: Vec::new(),
                    ..(**d).clone_without_channels()
                };
                for c in &need {
                    if let Some(v) = d.channels.get(*c) {
                        l.channels.insert(c.to_string(), v.clone());
                    }
                }
                l
            })
            .collect();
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
        let length = overlay.grid.last().copied().unwrap_or(1.0).max(1.0);
        let same = self
            .view
            .as_ref()
            .is_some_and(|v| (v.length - length).abs() < 1.0);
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
            stretches,
        });
        if !same {
            self.window = (0.0, length);
        }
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

    pub fn view(&self) -> Element<'_, Message> {
        let main: Element<'_, Message> = match (&self.library, &self.record) {
            (None, _) => container(text("読み込み中…").style(muted))
                .center(Fill)
                .into(),
            (Some(l), _) if l.is_empty() => container(
                empty("保存したセッションがありません")
                    .icon(lucide::FOLDER_OPEN)
                    .description(
                        "走行を残すと、ここに並びます。ゲームなしで試すには vr serve --game demo --keep-sessions",
                    ),
            )
            .center(Fill)
            .into(),
            (_, None) => container(text("セッションを選んでください").style(muted))
                .center(Fill)
                .into(),
            (_, Some(r)) => self.session(r),
        };
        sidebar::layout(self.sidebar(), main)
    }

    fn sidebar(&self) -> sidebar::Sidebar<'_, Message> {
        let f = self.filter.to_lowercase();
        let open = self.record.as_ref().map(|r| r.id.as_str());
        // One group per track, newest first; each session by its start.
        let mut groups: Vec<(String, sidebar::Group<'_, Message>)> = Vec::new();
        for e in self.library.iter().flatten().filter(|e| {
            f.is_empty()
                || [Some(&e.id), e.track.as_ref(), e.car.as_ref()]
                    .into_iter()
                    .flatten()
                    .chain(&e.tags)
                    .any(|s| s.to_lowercase().contains(&f))
        }) {
            let track = e.track.clone().unwrap_or_else(|| "--".into());
            let when = vr_engine::fmt_utc(e.started_ms);
            let it = item(when.get(5..16).unwrap_or(&when).to_string())
                .active(open == Some(e.id.as_str()))
                .badge(match e.best_lap_s {
                    Some(b) => fmt_lap(b),
                    None => format!("{}周", e.laps),
                })
                .on_press(Message::Open(e.id.clone()));
            match groups.iter_mut().find(|(t, _)| *t == track) {
                Some((_, g)) => {
                    let taken = std::mem::replace(g, unlabeled_group());
                    *g = taken.item(it);
                }
                None => groups.push((track.clone(), sidebar::group(track).item(it))),
            }
        }
        let header = column![
            row![
                lucide::CHART_SPLINE.sized(18),
                text("vr studio")
                    .size(style::text::BASE)
                    .font(font::semibold()),
                Space::new().width(Fill),
                icon_button(lucide::REFRESH_CW)
                    .variant(Variant::Ghost)
                    .size(button::Size::Icon)
                    .on_press(Message::Refresh),
            ]
            .spacing(8)
            .align_y(Center),
            input("コース・車・タグで絞り込む", &self.filter).on_input(Message::Filter),
        ]
        .spacing(10);
        let total: u64 = self.library.iter().flatten().map(|e| e.bytes).sum();
        let bar = sidebar::sidebar().width(260.0);
        let bar = groups.into_iter().fold(bar, |b, (_, g)| b.group(g));
        bar.header(header).footer(
            text(format!(
                "{} セッション · {}",
                self.library.as_ref().map_or(0, Vec::len),
                vr_server::lake::size_text(total)
            ))
            .size(style::text::XS)
            .style(muted),
        )
    }

    fn session<'a>(&'a self, r: &'a SessionRecord) -> Element<'a, Message> {
        let best = r.best_lap_s();
        let mut tags = row![].spacing(6).align_y(Center);
        for t in &r.tags {
            tags = tags.push(
                badge(t.as_str())
                    .variant(badge::Variant::Secondary)
                    .on_press(Message::RemoveTag(t.clone())),
            );
        }
        tags = tags.push(
            container(
                input("タグを追加", &self.tag_input)
                    .on_input(Message::TagInput)
                    .on_submit(Message::AddTag),
            )
            .width(140),
        );
        let facts = [
            ("ベスト", best.map_or("--".into(), fmt_lap)),
            (
                "理論ベスト",
                self.view
                    .as_ref()
                    .and_then(|v| v.ideal.as_ref())
                    .map_or("--".into(), |i| fmt_lap(i.time_s)),
            ),
            ("周", r.laps_completed.to_string()),
        ];
        let facts = facts.into_iter().fold(row![].spacing(20), |row, (k, v)| {
            row.push(
                column![
                    text(k).size(style::text::XS).style(muted),
                    text(v).size(style::text::LG).font(font::semibold()),
                ]
                .spacing(2),
            )
        });
        let header = row![
            column![
                text(r.track.as_deref().unwrap_or("--"))
                    .size(style::text::XL)
                    .font(font::semibold()),
                text(format!(
                    "{} · {} · {}",
                    r.car.as_deref().unwrap_or("--"),
                    vr_engine::fmt_utc(r.started_ms),
                    r.game
                ))
                .size(style::text::SM)
                .style(muted),
                tags,
            ]
            .spacing(6),
            Space::new().width(Fill),
            facts,
        ]
        .align_y(Center)
        .padding([16, 20]);

        let body = row![
            container(self.lap_list()).width(300).height(Fill),
            vertical_separator(),
            container(self.graphs()).width(Fill).height(Fill),
            vertical_separator(),
            container(self.side()).width(330).height(Fill),
        ]
        .height(Fill);

        let mut page = column![header, separator()];
        if let Some(e) = &self.error {
            page = page.push(
                container(
                    alert("読めませんでした")
                        .icon(lucide::CIRCLE_ALERT)
                        .description(e.clone())
                        .variant(shadcn_iced::alert::Variant::Destructive),
                )
                .padding([8, 20]),
            );
        }
        page.push(body).into()
    }

    fn lap_list(&self) -> Element<'_, Message> {
        let colors = LAP_COLORS;
        let best = self
            .laps
            .iter()
            .filter(|l| !l.pit && !l.invalid)
            .filter_map(|l| l.time_s)
            .min_by(f64::total_cmp);
        let session = self
            .record
            .as_ref()
            .map(|r| r.id.clone())
            .unwrap_or_default();
        let mut list = column![
            row![
                text("周").size(style::text::SM).font(font::medium()),
                Space::new().width(Fill),
                text(format!("{} / {} を比較", self.picked.len(), MAX_LAPS))
                    .size(style::text::XS)
                    .style(muted),
            ]
            .padding([0, 4])
        ]
        .spacing(2);
        for l in &self.laps {
            let key = Key {
                session: session.clone(),
                lap: l.lap,
            };
            let at = self.picked.iter().position(|k| *k == key);
            let swatch: Element<'_, Message> = match at {
                Some(i) => container(Space::new().width(10).height(10))
                    .style(move |_: &Theme| container::Style {
                        background: Some(colors[i % colors.len()].into()),
                        border: iced::border::rounded(2),
                        ..Default::default()
                    })
                    .into(),
                None => Space::new().width(10).height(10).into(),
            };
            let delta = match (l.time_s, best) {
                (Some(t), Some(b)) if (t - b).abs() < 1e-6 => "最速".to_string(),
                (Some(t), Some(b)) => format!("{:+.3}", t - b),
                _ => String::new(),
            };
            let mut line = row![
                checkbox(at.is_some()).on_toggle({
                    let lap = l.lap;
                    move |_| Message::Toggle(lap)
                }),
                swatch,
                text(format!("L{}", l.lap))
                    .size(style::text::SM)
                    .font(font::medium())
                    .width(34),
                text(l.time_s.map_or("--".into(), fmt_lap))
                    .size(style::text::SM)
                    .font(font::mono())
                    .width(66),
                text(delta).size(style::text::XS).style(muted).width(52),
                Space::new().width(Fill),
            ]
            .spacing(8)
            .align_y(Center);
            if l.pit {
                line = line.push(badge("PIT").variant(badge::Variant::Outline));
            } else if l.invalid {
                line = line.push(badge("無効").variant(badge::Variant::Outline));
            }
            if let Some(i) = at {
                line = line.push(if i == 0 {
                    Element::from(badge("基準"))
                } else {
                    button("基準に")
                        .variant(Variant::Ghost)
                        .size(button::Size::Sm)
                        .on_press(Message::Reference(key.clone()))
                        .into()
                });
            }
            if self.loading.contains(&key) {
                line = line.push(spinner());
            }
            list = list.push(container(line).padding([4, 6]));
        }
        scroll_area(list.padding(10)).height(Fill).into()
    }

    fn graphs(&self) -> Element<'_, Message> {
        let picker = {
            let mut s = select(None::<String>, Message::AddChannel).placeholder("チャンネルを追加");
            for c in vr_lab::channels::all() {
                if !self.channels.contains(&c.key) {
                    s = s.option(c.key.clone(), format!("{} · {}", c.group.label(), c.label));
                }
            }
            s.width(220)
        };
        let mut chips = row![].spacing(6).align_y(Center);
        for key in &self.channels {
            let info = vr_lab::channels::info(key);
            chips = chips.push(
                badge(info.label)
                    .variant(badge::Variant::Outline)
                    .on_press(Message::RemoveChannel(key.clone())),
            );
        }
        let presets = toggle_group(
            &self.preset.into_iter().collect::<Vec<_>>(),
            Message::Preset,
        )
        .size(shadcn_iced::toggle::Size::Sm);
        let presets = Preset::ALL
            .into_iter()
            .fold(presets, |g, p| g.label(p, p.label()));
        let bar = column![
            row![presets, Space::new().width(Fill), picker]
                .spacing(8)
                .align_y(Center),
            chips.wrap(),
        ]
        .spacing(8)
        .padding([10, 12]);

        let Some(v) = &self.view else {
            let note = if self.loading.is_empty() {
                "左の一覧から周を選んでください"
            } else {
                "周を読み込み中…"
            };
            return column![bar, container(text(note).style(muted)).center(Fill)].into();
        };
        let mut strips = Vec::new();
        if v.keys.len() > 1 {
            strips.push(Strip {
                label: "タイム差".into(),
                unit: "s（+ 遅い）",
                series: v.delta[1..].iter().map(Vec::as_slice).collect::<Vec<_>>(),
                range: None,
                stepped: false,
                zero: true,
                first_color: 1,
                against_first: false,
                share: None,
            });
        }
        for key in &self.channels {
            let info = vr_lab::channels::info(key);
            let series: Vec<&[f64]> = v
                .overlay
                .laps
                .iter()
                .map(|l| l.channels.get(key).map_or(&[][..], Vec::as_slice))
                .collect();
            if series.iter().all(|s| s.is_empty()) {
                continue;
            }
            strips.push(Strip {
                label: info.label,
                unit: info.unit,
                series,
                range: matches!(key.as_str(), "throttle_pct" | "brake_pct" | "clutch_pct")
                    .then_some((-4.0, 104.0)),
                stepped: key == "gear",
                zero: matches!(key.as_str(), "steer_deg" | "lat_g" | "long_g" | "yaw_dps")
                    || key.ends_with("_shock_mps"),
                first_color: 0,
                against_first: true,
                share: share(key),
            });
        }
        let graph = Graph {
            grid: &v.overlay.grid,
            colors: &LAP_COLORS[..v.keys.len().min(LAP_COLORS.len())],
            names: &v.names,
            strips,
            window: self.window,
            cursor: self.cursor,
            marks: &v.marks,
            cache: &self.graph_cache,
            on: Box::new(Message::Graph),
        };
        column![
            bar,
            container(canvas::Canvas::new(graph).width(Fill).height(Fill)).padding([4, 8]),
        ]
        .into()
    }

    fn side(&self) -> Element<'_, Message> {
        let Some(v) = &self.view else {
            return Space::new().into();
        };
        let colors = LAP_COLORS;
        let map = Map {
            line: &v.line,
            window: self.window,
            cursor: self.cursor,
            color: colors[1],
            labels: &v.labels,
            stretches: &v.stretches,
            cache: &self.map_cache,
            on_pick: Box::new(Message::Pick),
        };
        let mut head = row![text("区間").size(style::text::XS).style(muted).width(Fill)].spacing(6);
        for (k, name) in v.names.iter().enumerate().skip(1).take(3) {
            head = head.push(
                text(name.clone())
                    .size(style::text::XS)
                    .color(colors[k])
                    .width(62),
            );
        }
        let mut table = column![head].spacing(2);
        // The three stretches the first lap compared lost most in.
        let mut worst: Vec<(usize, f64)> = v
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.laps.get(1).map(|l| (i, l.delta_s)))
            .filter(|(_, d)| *d > 0.005)
            .collect();
        worst.sort_by(|a, b| b.1.total_cmp(&a.1));
        worst.truncate(3);
        for (i, r) in v.rows.iter().enumerate() {
            let mut line = row![
                iced::widget::mouse_area(
                    text(r.segment.name.clone())
                        .size(style::text::SM)
                        .width(Fill)
                )
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::Segment(i))
            ]
            .spacing(6)
            .align_y(Center);
            for l in r.laps.iter().skip(1).take(3) {
                line = line.push(
                    text(signed(l.delta_s))
                        .size(style::text::SM)
                        .font(font::mono())
                        .color(gain_color(l.delta_s))
                        .width(62),
                );
            }
            let mut cell = column![line].spacing(1);
            if let (Some(base), Some(first)) = (r.laps.first(), r.laps.get(1)) {
                let note = how(first, base);
                if !note.is_empty() {
                    cell = cell.push(text(note).size(style::text::XS).style(muted));
                }
            }
            let hot = worst.iter().any(|(w, _)| *w == i);
            table = table.push(container(cell).padding([3, 6]).width(Fill).style(
                move |_: &Theme| container::Style {
                    background: hot.then(|| Color::from_rgba8(0xf8, 0x71, 0x71, 0.12).into()),
                    border: iced::border::rounded(4),
                    ..Default::default()
                },
            ));
        }
        let total = v.delta.iter().skip(1).take(3).enumerate().fold(
            row![
                text("合計")
                    .size(style::text::SM)
                    .font(font::medium())
                    .width(Fill)
            ]
            .spacing(6),
            |row, (k, d)| {
                let end = d.last().copied().unwrap_or(f64::NAN);
                row.push(
                    text(signed(end))
                        .size(style::text::SM)
                        .font(font::mono())
                        .color(colors[k + 1])
                        .width(62),
                )
            },
        );
        let readout = self.cursor.map(|m| {
            let name = v
                .rows
                .iter()
                .find(|r| m >= r.segment.from_m && m < r.segment.to_m)
                .map_or(String::new(), |r| r.segment.name.clone());
            text(format!("{m:.0} m · {name}"))
                .size(style::text::XS)
                .style(muted)
        });
        let mut col = column![
            container(canvas::Canvas::new(map).width(Fill).height(Fill))
                .height(280)
                .padding(8),
        ];
        if let Some(r) = readout {
            col = col.push(container(r).padding([0, 12]));
        }
        let mut summary = column![table, separator(), total].spacing(6).padding(12);
        if let Some(i) = &v.ideal {
            let mut count: Vec<(i32, usize)> = Vec::new();
            for (_, lap) in &i.from {
                match count.iter_mut().find(|(l, _)| l == lap) {
                    Some((_, n)) => *n += 1,
                    None => count.push((*lap, 1)),
                }
            }
            let parts: Vec<String> = count.iter().map(|(l, n)| format!("L{l} {n}区間")).collect();
            summary = summary.push(
                text(format!(
                    "理論ベスト {}（{}）",
                    fmt_lap(i.time_s),
                    parts.join("、")
                ))
                .size(style::text::XS)
                .style(muted),
            );
        }
        col.push(separator())
            .push(scroll_area(summary).height(Fill))
            .into()
    }
}

fn muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(shadcn_iced::tokens(theme).palette.muted_foreground),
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

/// `ブレーキ +8 m · 最低 -3 km/h · 全開 +5 m`: how the lap drove a stretch
/// against the reference; only what differs.
pub fn how(lap: &compare::SegmentLap, reference: &compare::SegmentLap) -> String {
    let mut out = Vec::new();
    if let (Some(a), Some(b)) = (lap.brake_m, reference.brake_m)
        && (a - b).abs() >= 2.0
    {
        out.push(format!("ブレーキ {:+.0} m", a - b));
    }
    if let (Some(a), Some(b)) = (lap.min_kmh, reference.min_kmh)
        && (a - b).abs() >= 0.5
    {
        out.push(format!("最低 {:+.1} km/h", a - b));
    }
    if let (Some(a), Some(b)) = (lap.throttle_m, reference.throttle_m)
        && (a - b).abs() >= 2.0
    {
        out.push(format!("全開 {:+.0} m", a - b));
    }
    out.join(" · ")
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

#[allow(unused)]
fn _uses(_: &graph::Interaction) {}
