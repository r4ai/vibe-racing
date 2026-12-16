//! Channels of laps stacked one above the other on one distance axis, the
//! way a data engineer reads them: a strip per channel, the time behind the
//! reference on top, one cursor through every strip.
//!
//! Wheel zooms around the pointer, dragging pans, a double click shows the
//! whole lap again.

use crate::paint;
use iced::mouse;
use iced::widget::canvas::{self, Cache, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};
use std::time::{Duration, Instant};

/// What the pointer asked of the graph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Interaction {
    /// The pointer is over this distance (metres), or left the graph.
    Hover(Option<f64>),
    /// Zoom by `factor` (< 1 is in) keeping `at` (metres) under the pointer.
    Zoom { at: f64, factor: f64 },
    /// Move the window by this many metres.
    Pan(f64),
    /// Show the whole lap.
    Reset,
    /// Take off the strip of this channel (its place in the strips' own
    /// list of channels): a click on its name.
    Remove(usize),
}

/// One strip: a channel of every lap.
#[derive(Debug, Clone)]
pub struct Strip<'a> {
    pub label: String,
    pub unit: &'static str,
    /// One series per lap, on the grid; same order as the laps' colors.
    pub series: Vec<&'a [f64]>,
    /// Fixed bounds (pedals 0〜100), else from the visible values.
    pub range: Option<(f64, f64)>,
    /// Values hold a step between rows (gear).
    pub stepped: bool,
    /// Draw a zero line (time behind, steering, lateral G).
    pub zero: bool,
    /// The color of the first series is the lap's at this place (the
    /// time behind starts at the first lap behind the reference).
    pub first_color: usize,
    /// The values under the cursor are told against the first series.
    pub against_first: bool,
    /// Strips with the same kind share one scale.
    pub share: Option<&'static str>,
    /// Its height against the others': speed and the time behind more,
    /// gear less.
    pub weight: f32,
    /// A pedal is on from this value: where each lap puts it on is marked,
    /// with how much later or earlier than the first lap.
    pub onset: Option<f64>,
    /// Its place in the channels drawn, for a strip that can be taken off.
    pub channel: Option<usize>,
}

/// The graph of one view: laps' colors, the grid, the strips.
pub struct Graph<'a, Message> {
    pub grid: &'a [f64],
    pub colors: &'a [Color],
    pub names: &'a [String],
    pub strips: Vec<Strip<'a>>,
    /// Metres shown.
    pub window: (f64, f64),
    pub cursor: Option<f64>,
    /// Stretches of the lap: name and start, drawn as faint marks.
    pub marks: &'a [(String, f64)],
    /// What the driver changed in the car and where, drawn in amber.
    pub events: &'a [(f64, String)],
    /// The place stepped to (a slide, a change up): shaded, or a line
    /// when it has no length, with where it stands among its kind.
    pub focus: Option<(f64, f64, &'a str)>,
    /// What the driver said and where ([`vr_lab::notes`]).
    pub notes: Vec<(f64, String)>,
    pub cache: &'a Cache,
    pub on: Box<dyn Fn(Interaction) -> Message + 'a>,
    /// The reference lap's time at each distance of the grid: drawn
    /// against it instead of distance.
    pub time: Option<&'a [f64]>,
}

/// Room for the labels at the left and the distances at the bottom.
const LEFT: f32 = 132.0;
const RIGHT: f32 = 12.0;
const BOTTOM: f32 = 20.0;
const GAP: f32 = 6.0;

#[derive(Debug, Default)]
pub struct State {
    drag: Option<(f32, (f64, f64))>,
    last_click: Option<Instant>,
    /// The strip whose name the pointer is on, when it can be taken off.
    over_name: Option<usize>,
}

/// Where each strip is drawn: the height less the gaps and the distances,
/// shared by weight.
fn strips_at(bounds: Size, weights: &[f32]) -> Vec<Rectangle> {
    let n = weights.len();
    if n == 0 {
        return Vec::new();
    }
    let room = (bounds.height - BOTTOM - GAP * (n as f32 - 1.0)).max(1.0);
    let total: f32 = weights.iter().map(|w| w.max(0.1)).sum();
    let mut y = 0.0;
    weights
        .iter()
        .map(|w| {
            let h = room * w.max(0.1) / total;
            let r = Rectangle {
                x: LEFT,
                y,
                width: (bounds.width - LEFT - RIGHT).max(1.0),
                height: h,
            };
            y += h + GAP;
            r
        })
        .collect()
}

/// Metres at a pixel column and back. With `warp` (the grid and the
/// reference lap's time at it) the columns go by that time instead, so a
/// slow corner takes the room it takes the driver.
#[derive(Debug, Clone, Copy)]
struct Axis<'a> {
    from: f64,
    to: f64,
    left: f32,
    width: f32,
    warp: Option<(&'a [f64], &'a [f64])>,
}

impl Axis<'_> {
    /// Where `m` metres falls along the axis: metres, or seconds.
    fn u(&self, m: f64) -> f64 {
        match self.warp {
            Some((grid, time)) => interp(grid, time, m),
            None => m,
        }
    }

    /// The window along the axis, in its own unit.
    fn units(&self) -> (f64, f64) {
        (self.u(self.from), self.u(self.to))
    }

    /// The column of a point along the axis in its own unit.
    fn ux(&self, u: f64) -> f32 {
        let (a, b) = self.units();
        self.left + ((u - a) / (b - a).max(1e-9)) as f32 * self.width
    }

    fn x(&self, m: f64) -> f32 {
        self.ux(self.u(m))
    }

    fn m(&self, x: f32) -> f64 {
        let (a, b) = self.units();
        let u = a + f64::from(x - self.left) / f64::from(self.width.max(1.0)) * (b - a);
        match self.warp {
            Some((grid, time)) => interp(time, grid, u),
            None => u,
        }
    }
}

/// `ys` at `x` along `xs` (rising), in a straight line between rows and
/// held past the ends; `x` itself where there are no rows.
fn interp(xs: &[f64], ys: &[f64], x: f64) -> f64 {
    let n = xs.len().min(ys.len());
    if n == 0 {
        return x;
    }
    let i = xs[..n].partition_point(|v| *v < x);
    if i == 0 {
        return ys[0];
    }
    if i == n {
        return ys[n - 1];
    }
    let (x0, x1) = (xs[i - 1], xs[i]);
    ys[i - 1] + (ys[i] - ys[i - 1]) * (x - x0) / (x1 - x0)
}

/// A round step for about `n` ticks over `span`.
pub fn nice_step(span: f64, n: f64) -> f64 {
    if span <= 0.0 || !span.is_finite() {
        return 1.0;
    }
    let raw = span / n.max(1.0);
    let p = 10f64.powf(raw.log10().floor());
    let f = raw / p;
    let k = if f < 1.5 {
        1.0
    } else if f < 3.5 {
        2.0
    } else if f < 7.5 {
        5.0
    } else {
        10.0
    };
    k * p
}

/// Round values inside `(a, b)`: two to four of them.
pub(crate) fn ticks((a, b): (f64, f64)) -> Vec<f64> {
    let step = nice_step(b - a, 3.0);
    // Whole steps counted from zero, so zero itself is exactly 0. The step
    // leaves room for six at most; eight bounds a step that rounded oddly.
    let first = (a / step).ceil();
    (0..8)
        .map(|i| (first + f64::from(i)) * step)
        .take_while(|v| *v <= b + step * 1e-9)
        .collect()
}

/// The ticks of a strip: a stepped channel (a gear) has whole ones only.
pub(crate) fn strip_ticks(range: (f64, f64), stepped: bool) -> Vec<f64> {
    let mut t = ticks(range);
    if stepped {
        t.retain(|v| v.fract().abs() < 1e-9);
    }
    t
}

/// A tick with the places its step needs.
pub(crate) fn tick_text(v: f64, ticks: &[f64]) -> String {
    let step = match ticks {
        [a, b, ..] => (b - a).abs(),
        _ => 1.0,
    };
    // Five figures in thousands, so the column of ticks stays narrow:
    // `10k`, `7.5k`.
    let (v, step, k) = if ticks.iter().any(|t| t.abs() >= 10_000.0) {
        (v / 1000.0, step / 1000.0, "k")
    } else {
        (v, step, "")
    };
    // As many places as the step has: 2.5 a step reads 7.5, not 8.
    let places = (0..6)
        .find(|p| {
            // Whole to a millionth: counted in millionths, none left over.
            ((step * 10f64.powi(*p) * 1e6).round() as i64) % 1_000_000 == 0
        })
        .unwrap_or(6) as usize;
    format!("{v:.places$}{k}")
}

/// A tick of lap times, in seconds, as a lap time: `1:29.6`.
pub(crate) fn lap_text(v: f64, ticks: &[f64]) -> String {
    let m = (v / 60.0).floor();
    let secs = tick_text(v - m * 60.0, ticks);
    let pad = if secs.split('.').next().is_some_and(|w| w.len() < 2) {
        "0"
    } else {
        ""
    };
    format!("{m:.0}:{pad}{secs}")
}

/// The bounds of the visible values, a little wider.
fn bounds_of(strip: &Strip<'_>, lo: usize, hi: usize) -> (f64, f64) {
    if let Some(r) = strip.range {
        return r;
    }
    let (mut a, mut b) = (f64::INFINITY, f64::NEG_INFINITY);
    for s in &strip.series {
        for v in s.get(lo..hi.min(s.len())).unwrap_or_default() {
            if v.is_finite() {
                a = a.min(*v);
                b = b.max(*v);
            }
        }
    }
    if !a.is_finite() {
        return (0.0, 1.0);
    }
    if strip.zero {
        a = a.min(0.0);
        b = b.max(0.0);
    }
    if b > a {
        let pad = (b - a) * 0.08;
        (a - pad, b + pad)
    } else {
        (a - 1.0, b + 1.0)
    }
}

/// The grid rows in the window.
fn rows_in(grid: &[f64], (from, to): (f64, f64)) -> (usize, usize) {
    let lo = grid.partition_point(|g| *g < from).saturating_sub(1);
    let hi = (grid.partition_point(|g| *g <= to) + 1).min(grid.len());
    (lo, hi)
}

/// A pixel column of a line: the first, lowest, highest and last value.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Column {
    x: f32,
    first: f32,
    min: f32,
    max: f32,
    last: f32,
}

/// The columns of a series in the window; `None` where it is unknown.
fn columns(
    grid: &[f64],
    values: &[f64],
    (lo, hi): (usize, usize),
    axis: Axis<'_>,
    y: impl Fn(f64) -> f32,
) -> Vec<Option<Column>> {
    let mut out: Vec<Option<Column>> = Vec::new();
    for i in lo..hi.min(values.len()).min(grid.len()) {
        let v = values[i];
        if !v.is_finite() {
            if out.last().is_some_and(Option::is_some) {
                out.push(None);
            }
            continue;
        }
        let x = axis.x(grid[i]).round();
        let py = y(v);
        match out.last_mut() {
            Some(Some(c)) if c.x == x => {
                c.min = c.min.min(py);
                c.max = c.max.max(py);
                c.last = py;
            }
            _ => out.push(Some(Column {
                x,
                first: py,
                min: py,
                max: py,
                last: py,
            })),
        }
    }
    out
}

/// The line of a series in a strip: at most four points per pixel column,
/// so a lap of 5000 points draws as fast as one of 500.
fn line(
    grid: &[f64],
    values: &[f64],
    rows: (usize, usize),
    axis: Axis<'_>,
    y: impl Fn(f64) -> f32,
    stepped: bool,
) -> Path {
    let cols = columns(grid, values, rows, axis, y);
    Path::new(|p| {
        let mut pen: Option<f32> = None;
        for c in &cols {
            let Some(c) = c else {
                pen = None;
                continue;
            };
            match pen {
                None => p.move_to(Point::new(c.x, c.first)),
                Some(last) => {
                    if stepped {
                        p.line_to(Point::new(c.x, last));
                    }
                    p.line_to(Point::new(c.x, c.first));
                }
            }
            p.line_to(Point::new(c.x, c.min));
            p.line_to(Point::new(c.x, c.max));
            p.line_to(Point::new(c.x, c.last));
            pen = Some(c.last);
        }
    })
}

/// The first row of the grid at or after `m` metres.
/// The multiples of `step` inside `(a, b)`, at most 64 of them.
fn steps_over((a, b): (f64, f64), step: f64) -> Vec<f64> {
    let first = (a / step).ceil() as i64;
    (0..64)
        .map(|k| (first + k) as f64 * step)
        .take_while(|m| *m <= b)
        .collect()
}

/// A tick's number: whole at steps of 1 or more, else to the step's
/// first decimal that moves.
fn tick(u: f64, step: f64) -> String {
    let digits = (-step.log10().floor()).clamp(0.0, 3.0) as usize;
    format!("{u:.digits$}")
}

/// Where a pedal goes on within rows: the rows where it reaches `on`
/// from below.
pub fn onsets(grid: &[f64], values: &[f64], on: f64, (lo, hi): (usize, usize)) -> Vec<f64> {
    let hi = hi.min(values.len()).min(grid.len());
    (lo.max(1)..hi)
        .filter(|&i| values[i - 1] < on && values[i] >= on)
        .map(|i| grid[i])
        .collect()
}

/// Metres a pedal is put on before (-) or after (+) the reference's
/// nearest, when that one is within [`ONSET_REACH`]: `None` where the
/// reference has none near.
pub fn onset_gap(reference: &[f64], at: f64) -> Option<f64> {
    reference
        .iter()
        .map(|r| at - r)
        .filter(|d| d.abs() <= ONSET_REACH)
        .min_by(|a, b| a.abs().total_cmp(&b.abs()))
}

/// How far apart two laps' brake points can be and still be the same
/// corner's.
pub const ONSET_REACH: f64 = 60.0;

/// `2 m 遅い`, `3 m 早い`, as the stretch table says it (a sign is easy
/// to read the wrong way); nothing when the same to the metre, which
/// would only be noise to read.
pub fn gap_text(d: f64) -> Option<String> {
    let m = d.round();
    (m != 0.0).then(|| format!("{:.0} m {}", m.abs(), if m > 0.0 { "遅い" } else { "早い" }))
}

fn first_from(grid: &[f64], m: f64) -> usize {
    grid.partition_point(|g| *g < m)
}

/// The value of a series at `m` metres: the nearest row of the grid.
pub fn value_at(grid: &[f64], values: &[f64], m: f64) -> Option<f64> {
    if grid.is_empty() {
        return None;
    }
    let i = first_from(grid, m).min(grid.len() - 1);
    let i = if i > 0 && (m - grid[i - 1]).abs() < (grid[i] - m).abs() {
        i - 1
    } else {
        i
    };
    values.get(i).copied().filter(|v| v.is_finite())
}

/// [`short`] with its sign: `+1.2`, `-0.40`.
/// The value under the cursor, with its difference to the first lap's;
/// whole numbers where the values step (gear).
fn told(v: Option<f64>, base: Option<f64>, stepped: bool) -> String {
    let num = |v: f64| if stepped { format!("{v:.0}") } else { short(v) };
    let signed = |d: f64| {
        let t = num(d);
        if t.starts_with('-') {
            t
        } else {
            format!("+{t}")
        }
    };
    match (v, base) {
        (None, _) => "--".to_string(),
        (Some(v), Some(b)) => format!("{} {}", num(v), signed(v - b)),
        (Some(v), None) => num(v),
    }
}

/// `187.4`, `0.62`, `5`: as many places as a number of that size needs.
pub fn short(v: f64) -> String {
    let a = v.abs();
    // Nothing is nothing: a pedal off reads 0, not 0.00.
    if a == 0.0 {
        "0".into()
    } else {
        let t = if a >= 100.0 {
            format!("{v:.0}")
        } else if a >= 10.0 {
            format!("{v:.1}")
        } else {
            format!("{v:.2}")
        };
        // Rounded to nothing, it has no sign: not -0.00.
        match t.strip_prefix('-') {
            Some(u) if u.chars().all(|c| c == '0' || c == '.') => u.to_string(),
            _ => t,
        }
    }
}

impl<Message> Graph<'_, Message> {
    fn axis(&self, bounds: Size) -> Axis<'_> {
        Axis {
            from: self.window.0,
            to: self.window.1,
            left: LEFT,
            width: (bounds.width - LEFT - RIGHT).max(1.0),
            warp: self.time.map(|t| (self.grid, t)),
        }
    }

    /// The unit along the bottom.
    fn unit(&self) -> &'static str {
        if self.time.is_some() { "s" } else { "m" }
    }
}

impl<Message> canvas::Program<Message> for Graph<'_, Message> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let axis = self.axis(bounds.size());
        let publish = |i| Some(canvas::Action::publish((self.on)(i)));
        let canvas::Event::Mouse(e) = event else {
            return None;
        };
        let inside = cursor.position_in(bounds);
        // The strip whose name is under the pointer, if it can go.
        let name_at = |p: Point| {
            let weights: Vec<f32> = self.strips.iter().map(|s| s.weight).collect();
            let rects = strips_at(bounds.size(), &weights);
            (p.x < LEFT)
                .then(|| {
                    rects
                        .iter()
                        .position(|r| p.y >= r.y && p.y < r.y + r.height)
                })
                .flatten()
                .filter(|k| self.strips[*k].channel.is_some())
        };
        match e {
            mouse::Event::CursorMoved { .. } => {
                let over = inside.and_then(name_at);
                if over != state.over_name {
                    state.over_name = over;
                    if state.drag.is_none() {
                        return Some(canvas::Action::request_redraw());
                    }
                }
                if let (Some((x0, window)), Some(p)) = (state.drag, cursor.position_in(bounds)) {
                    let start = Axis {
                        from: window.0,
                        to: window.1,
                        ..axis
                    };
                    let target = start.m(LEFT - (p.x - x0));
                    return publish(Interaction::Pan(target - self.window.0));
                }
                match inside {
                    Some(p) if p.x >= LEFT => publish(Interaction::Hover(Some(axis.m(p.x)))),
                    _ if self.cursor.is_some() => publish(Interaction::Hover(None)),
                    _ => None,
                }
            }
            mouse::Event::CursorLeft => {
                state.drag = None;
                state.over_name = None;
                publish(Interaction::Hover(None))
            }
            mouse::Event::WheelScrolled { delta } => {
                let p = inside?;
                let lines = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => *y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 40.0,
                };
                let factor = 0.8f64.powf(f64::from(lines));
                Some(
                    canvas::Action::publish((self.on)(Interaction::Zoom {
                        at: axis.m(p.x.max(LEFT)),
                        factor,
                    }))
                    .and_capture(),
                )
            }
            mouse::Event::ButtonPressed(mouse::Button::Left) => {
                let p = inside?;
                if let Some(c) = name_at(p).and_then(|k| self.strips[k].channel) {
                    state.over_name = None;
                    return Some(
                        canvas::Action::publish((self.on)(Interaction::Remove(c))).and_capture(),
                    );
                }
                let now = Instant::now();
                if state
                    .last_click
                    .is_some_and(|t| now.duration_since(t) < Duration::from_millis(350))
                {
                    state.last_click = None;
                    state.drag = None;
                    return publish(Interaction::Reset);
                }
                state.last_click = Some(now);
                state.drag = Some((p.x, self.window));
                Some(canvas::Action::capture())
            }
            mouse::Event::ButtonReleased(mouse::Button::Left) => {
                state.drag.take().map(|_| canvas::Action::capture())
            }
            _ => None,
        }
    }

    fn mouse_interaction(
        &self,
        state: &State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if state.drag.is_some() {
            mouse::Interaction::Grabbing
        } else if state.over_name.is_some() {
            mouse::Interaction::Pointer
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let t = shadcn_iced::tokens(theme).palette;
        let size = bounds.size();
        let axis = self.axis(size);
        let weights: Vec<f32> = self.strips.iter().map(|s| s.weight).collect();
        let rects = strips_at(size, &weights);
        let rows = rows_in(self.grid, self.window);
        let mut ranges: Vec<(f64, f64)> = self
            .strips
            .iter()
            .map(|s| bounds_of(s, rows.0, rows.1))
            .collect();
        // Strips of one kind (four tyres) share one scale, to be compared.
        for (i, s) in self.strips.iter().enumerate() {
            let Some(kind) = s.share else { continue };
            let (a, b) = self
                .strips
                .iter()
                .zip(&ranges)
                .filter(|(o, _)| o.share == Some(kind))
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), (_, r)| {
                    (a.min(r.0), b.max(r.1))
                });
            ranges[i] = (a, b);
        }
        let y_of = |r: &Rectangle, (a, b): (f64, f64), v: f64| -> f32 {
            r.y + r.height - ((v - a) / (b - a).max(1e-12)) as f32 * r.height
        };

        let traces = self.cache.draw(renderer, size, |frame: &mut Frame| {
            let faint = paint::fade(t.border, 0.5);
            // Distances along the bottom, and lines through every strip.
            let units = axis.units();
            let step = nice_step(units.1 - units.0, f64::from(axis.width / 90.0));
            for u in steps_over(units, step) {
                let x = axis.ux(u);
                for r in &rects {
                    frame.stroke(
                        &Path::line(Point::new(x, r.y), Point::new(x, r.y + r.height)),
                        Stroke::default().with_color(faint).with_width(1.0),
                    );
                }
            }
            frame.fill_text(paint::right(paint::text(
                self.unit(),
                Point::new(LEFT - 8.0, size.height - BOTTOM + 4.0),
                t.muted_foreground,
                crate::scale::TICK,
            )));
            // Where each stretch begins.
            for (name, at) in self.marks {
                if *at < self.window.0 || *at > self.window.1 {
                    continue;
                }
                let x = axis.x(*at);
                if let Some(first) = rects.first() {
                    let last = rects.last().unwrap_or(first);
                    frame.stroke(
                        &Path::line(Point::new(x, first.y), Point::new(x, last.y + last.height)),
                        paint::dashed(
                            Stroke::default()
                                .with_color(paint::fade(t.muted_foreground, 0.35))
                                .with_width(1.0),
                        ),
                    );
                    frame.fill_text(paint::text(
                        name.clone(),
                        Point::new(x + 3.0, first.y + 2.0),
                        paint::fade(t.muted_foreground, 0.7),
                        crate::scale::TICK,
                    ));
                }
            }
            let amber = crate::palette::MARK;
            for (at, what) in self.events {
                if *at < self.window.0 || *at > self.window.1 {
                    continue;
                }
                let x = axis.x(*at);
                if let (Some(first), Some(last)) = (rects.first(), rects.last()) {
                    frame.stroke(
                        &Path::line(Point::new(x, first.y), Point::new(x, last.y + last.height)),
                        Stroke::default()
                            .with_color(paint::fade(amber, 0.7))
                            .with_width(1.0),
                    );
                    frame.fill_text(paint::text(
                        what.clone(),
                        Point::new(x + 3.0, first.y + 14.0),
                        amber,
                        crate::scale::TICK,
                    ));
                }
            }
            for (at, what) in &self.notes {
                if *at < self.window.0 || *at > self.window.1 {
                    continue;
                }
                let x = axis.x(*at);
                if let (Some(first), Some(last)) = (rects.first(), rects.last()) {
                    let color = crate::palette::COLD;
                    frame.stroke(
                        &Path::line(Point::new(x, first.y), Point::new(x, last.y + last.height)),
                        paint::dashed(
                            Stroke::default()
                                .with_color(paint::fade(color, 0.8))
                                .with_width(1.0),
                        ),
                    );
                    frame.fill_text(paint::text(
                        what.clone(),
                        Point::new(x + 3.0, first.y + 38.0),
                        color,
                        crate::scale::TICK,
                    ));
                }
            }
            if let (Some((from, to, what)), Some(first), Some(last)) =
                (self.focus, rects.first(), rects.last())
                && to >= self.window.0
                && from <= self.window.1
            {
                let a = axis.x(from.max(self.window.0));
                let b = axis.x(to.min(self.window.1));
                let (top, bottom) = (first.y, last.y + last.height);
                if b - a >= 2.0 {
                    frame.fill_rectangle(
                        Point::new(a, top),
                        Size::new(b - a, bottom - top),
                        paint::fade(t.foreground, 0.08),
                    );
                } else {
                    frame.stroke(
                        &Path::line(Point::new(a, top), Point::new(a, bottom)),
                        Stroke::default()
                            .with_color(paint::fade(t.foreground, 0.6))
                            .with_width(1.0),
                    );
                }
                frame.fill_text(paint::text(
                    what.to_string(),
                    Point::new(a + 4.0, top + 26.0),
                    t.foreground,
                    crate::scale::TICK,
                ));
            }
            for ((strip, r), range) in self.strips.iter().zip(&rects).zip(&ranges) {
                frame.stroke(
                    &Path::rectangle(Point::new(r.x, r.y), r.size()),
                    Stroke::default().with_color(t.border).with_width(1.0),
                );
                // Round values at the left, with faint lines; zero stronger.
                let ticks = strip_ticks(*range, strip.stepped);
                // A label stays inside its strip, clear of the one before:
                // the edge ticks of two strips would otherwise touch.
                let mut last_label = f32::NEG_INFINITY;
                for v in &ticks {
                    let y = y_of(r, *range, *v);
                    let strong = strip.zero && v.abs() < 1e-9;
                    frame.stroke(
                        &Path::line(Point::new(r.x, y), Point::new(r.x + r.width, y)),
                        Stroke::default()
                            .with_color(if strong {
                                t.muted_foreground
                            } else {
                                paint::fade(t.border, 0.25)
                            })
                            .with_width(1.0),
                    );
                    let at = y.clamp(r.y + 6.0, (r.y + r.height - 6.0).max(r.y + 6.0));
                    if (at - last_label).abs() < 11.0 {
                        continue;
                    }
                    last_label = at;
                    frame.fill_text(paint::middle(paint::right(paint::text(
                        tick_text(*v, &ticks),
                        Point::new(LEFT - 6.0, at),
                        t.muted_foreground,
                        crate::scale::TICK,
                    ))));
                }
                // The name at the top left; the values under the cursor go
                // below it, off the traces.
                frame.fill_text(paint::narrow(
                    paint::text(
                        strip.label.clone(),
                        Point::new(6.0, r.y + 2.0),
                        t.foreground,
                        crate::scale::NOTE,
                    ),
                    LEFT - 46.0,
                ));
                if !strip.unit.is_empty() {
                    frame.fill_text(paint::text(
                        strip.unit.to_string(),
                        Point::new(6.0, r.y + 17.0),
                        t.muted_foreground,
                        crate::scale::TICK,
                    ));
                }
                frame.with_clip(*r, |f| {
                    // The laps compared first, the reference last and thin
                    // on top: where they run together it still shows.
                    let n = strip.series.len();
                    for k in (1..n).chain((n > 0).then_some(0)) {
                        let series = &strip.series[k];
                        let color = self
                            .colors
                            .get(k + strip.first_color)
                            .copied()
                            .unwrap_or(t.foreground);
                        let path = line(
                            self.grid,
                            series,
                            rows,
                            axis,
                            |v| y_of(r, *range, v),
                            strip.stepped,
                        );
                        f.stroke(
                            &path,
                            Stroke::default().with_color(color).with_width(
                                if k == 0 && strip.first_color == 0 {
                                    1.1
                                } else {
                                    1.6
                                },
                            ),
                        );
                    }
                });
                // Where each lap puts the pedal on: a tick in its color at
                // the top, and, zoomed in, how far from the first lap's.
                if let Some(on) = strip.onset {
                    let first: Vec<f64> = strip
                        .series
                        .first()
                        .map(|v| onsets(self.grid, v, on, rows))
                        .unwrap_or_default();
                    let near = self.window.1 - self.window.0 <= 800.0;
                    for (k, series) in strip.series.iter().enumerate() {
                        let color = self
                            .colors
                            .get(k + strip.first_color)
                            .copied()
                            .unwrap_or(t.foreground);
                        for at in onsets(self.grid, series, on, rows) {
                            if at < self.window.0 || at > self.window.1 {
                                continue;
                            }
                            let x = axis.x(at);
                            frame.fill(
                                &Path::new(|p| {
                                    p.move_to(Point::new(x - 4.0, r.y));
                                    p.line_to(Point::new(x + 4.0, r.y));
                                    p.line_to(Point::new(x, r.y + 6.0));
                                    p.close();
                                }),
                                color,
                            );
                            frame.stroke(
                                &Path::line(Point::new(x, r.y), Point::new(x, r.y + r.height)),
                                Stroke::default()
                                    .with_color(paint::fade(color, 0.35))
                                    .with_width(1.0),
                            );
                            let gap = (k > 0 && near)
                                .then(|| onset_gap(&first, at))
                                .flatten()
                                .and_then(gap_text);
                            if let Some(g) = gap {
                                let wide: f32 = g
                                    .chars()
                                    .map(|c| if c.is_ascii() { 6.0 } else { 10.0 })
                                    .sum();
                                // Right of the mark, or left where the
                                // strip ends first.
                                let left = x + 5.0 + wide > r.x + r.width;
                                let at = Point::new(
                                    if left { x - 5.0 - wide } else { x + 5.0 },
                                    r.y + r.height * 0.5 - 6.0 + 14.0 * (k - 1) as f32,
                                );
                                // On a chip of the background, to be read
                                // over the traces it crosses.
                                frame.fill_rectangle(
                                    Point::new(at.x - 2.0, at.y - 1.0),
                                    Size::new(wide + 4.0, 13.0),
                                    paint::fade(t.background, 0.85),
                                );
                                frame.fill_text(paint::text(g, at, color, crate::scale::TICK));
                            }
                        }
                    }
                }
            }
        });

        // The cursor and the values under it: drawn every time, with the
        // distances along the bottom, which give way to the cursor's own.
        let mut over = Frame::new(renderer, size);
        let cursor_x = self
            .cursor
            .filter(|m| *m >= self.window.0 && *m <= self.window.1)
            .map(|m| axis.x(m));
        let units = axis.units();
        let step = nice_step(units.1 - units.0, f64::from(axis.width / 90.0));
        for u in steps_over(units, step) {
            let x = axis.ux(u);
            // Clear of the cursor's distance and of the unit at the left.
            if cursor_x.is_some_and(|c| (c - x).abs() < 60.0) || x < LEFT + 14.0 {
                continue;
            }
            over.fill_text(paint::centred(paint::text(
                tick(u, step),
                Point::new(x, size.height - BOTTOM + 4.0),
                t.muted_foreground,
                crate::scale::TICK,
            )));
        }
        if let Some(m) = self
            .cursor
            .filter(|m| *m >= self.window.0 && *m <= self.window.1)
        {
            let x = axis.x(m);
            for ((strip, r), range) in self.strips.iter().zip(&rects).zip(&ranges) {
                over.stroke(
                    &Path::line(Point::new(x, r.y), Point::new(x, r.y + r.height)),
                    Stroke::default()
                        .with_color(paint::fade(t.foreground, 0.8))
                        .with_width(1.0),
                );
                // Each lap's value, in its color, in the label column.
                let mut at_y = r.y + 31.0;
                for (k, series) in strip.series.iter().enumerate() {
                    let color = self
                        .colors
                        .get(k + strip.first_color)
                        .copied()
                        .unwrap_or(t.foreground);
                    let v = value_at(self.grid, series, m);
                    if let Some(v) = v {
                        let y = y_of(r, *range, v);
                        if (r.y..=r.y + r.height).contains(&y) {
                            over.fill(&Path::circle(Point::new(x, y), 2.5), color);
                        }
                    }
                    let base = (k > 0 && strip.against_first)
                        .then(|| value_at(self.grid, strip.series[0], m))
                        .flatten();
                    let content = told(v, base, strip.stepped);
                    if at_y + 11.0 <= r.y + r.height {
                        over.fill_text(paint::text(
                            content,
                            Point::new(6.0, at_y),
                            color,
                            crate::scale::TICK,
                        ));
                    }
                    at_y += 12.0;
                }
            }
            over.fill_text(paint::centred(paint::text(
                format!("{} {}", tick(axis.u(m), step / 10.0), self.unit()),
                Point::new(x, size.height - BOTTOM + 4.0),
                t.foreground,
                crate::scale::TICK,
            )));
        }
        // A strip that can go says so by its name: a faint ×, full where
        // the pointer is (a click there takes it off).
        for (k, r) in rects.iter().enumerate() {
            if self.strips[k].channel.is_some() {
                let hot = state.over_name == Some(k);
                // Between the name and the axis's numbers, clear of both.
                over.fill_text(paint::right(paint::text(
                    "×",
                    Point::new(LEFT - 40.0, r.y + 1.0),
                    if hot {
                        t.foreground
                    } else {
                        t.muted_foreground
                    },
                    if hot { 16.0 } else { 13.0 },
                )));
            }
        }
        vec![traces, over.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_under_the_cursor_are_told_against_the_first() {
        assert_eq!(told(None, Some(1.0), false), "--");
        assert_eq!(told(Some(231.4), Some(232.5), false), "231 -1.10");
        assert_eq!(told(Some(231.4), None, false), "231");
        assert_eq!(told(Some(5.0), Some(6.0), true), "5 -1");
        assert_eq!(told(Some(6.0), Some(6.0), true), "6 +0");
        assert_eq!(told(Some(1.234), Some(1.634), false), "1.23 -0.40");
        assert_eq!(told(Some(1.234), Some(0.0), false), "1.23 +1.23");
        assert_eq!(told(Some(4.0), Some(3.0), true), "4 +1");
    }

    #[test]
    fn distances_are_the_steps_inside_the_window() {
        assert_eq!(steps_over((150.0, 400.0), 100.0), [200.0, 300.0, 400.0]);
        assert_eq!(steps_over((-50.0, 50.0), 50.0), [-50.0, 0.0, 50.0]);
        assert_eq!(steps_over((0.0, 1e9), 1.0).len(), 64);
    }

    #[test]
    fn lap_times_read_as_lap_times() {
        let t = [89.4, 89.6];
        assert_eq!(lap_text(89.6, &t), "1:29.6");
        assert_eq!(lap_text(65.0, &t), "1:05.0");
        assert_eq!(lap_text(60.0, &t), "1:00.0");
        assert_eq!(lap_text(119.8, &t), "1:59.8");
        assert_eq!(lap_text(125.0, &[120.0, 125.0]), "2:05");
        assert_eq!(lap_text(130.0, &[120.0, 130.0]), "2:10");
        assert_eq!(lap_text(59.5, &t), "0:59.5");
    }

    #[test]
    fn ticks_are_round() {
        assert_eq!(nice_step(4600.0, 10.0), 500.0);
        assert_eq!(nice_step(120.0, 6.0), 20.0);
        assert_eq!(nice_step(7.0, 10.0), 0.5);
        assert_eq!(nice_step(0.0, 10.0), 1.0);
        assert_eq!(nice_step(f64::INFINITY, 10.0), 1.0);
        // Each round number from where it is nearer.
        let steps = [14.0, 15.0, 34.0, 35.0, 74.0, 75.0].map(|s| nice_step(s, 10.0));
        assert_eq!(steps, [1.0, 2.0, 2.0, 5.0, 5.0, 10.0]);
        assert_eq!(nice_step(3.0, 0.5), 2.0, "at least one tick");
    }

    #[test]
    fn the_value_under_the_cursor_is_the_nearest_row() {
        let grid = [0.0, 1.0, 2.0];
        let v = [10.0, 20.0, f64::NAN];
        assert_eq!(value_at(&grid, &v, 0.4), Some(10.0));
        assert_eq!(value_at(&grid, &v, 0.6), Some(20.0));
        assert_eq!(value_at(&grid, &v, 1.4), Some(20.0));
        assert_eq!(first_from(&grid, 1.0), 1);
        assert_eq!(first_from(&grid, 1.1), 2);
        assert_eq!(value_at(&grid, &v, 1.9), None);
        assert_eq!(value_at(&grid, &v, 9.0), None);
        assert_eq!(value_at(&[], &v, 1.0), None);
    }

    #[test]
    fn ticks_are_round_values_inside_the_bounds() {
        assert_eq!(ticks((-4.0, 104.0)), [0.0, 50.0, 100.0]);
        assert_eq!(ticks((62.5, 288.0)), [100.0, 200.0]);
        let t = ticks((-0.04, 0.19));
        assert_eq!(t, [0.0, 0.1]);
        assert_eq!(ticks((-0.31, 0.31)), [-0.2, 0.0, 0.2]);
        // A gear from 5 to 7 is ticked at its gears, not between them.
        assert_eq!(ticks((5.0, 7.0)), [5.0, 5.5, 6.0, 6.5, 7.0]);
        assert_eq!(strip_ticks((5.0, 7.0), true), [5.0, 6.0, 7.0]);
        assert_eq!(strip_ticks((5.0, 7.0), false).len(), 5);
        assert_eq!(tick_text(t[1], &t), "0.1");
        assert_eq!(tick_text(100.0, &[0.0, 50.0]), "100");
    }

    #[test]
    fn numbers_keep_the_places_their_size_needs() {
        assert_eq!(short(187.44), "187");
        assert_eq!(short(-12.34), "-12.3");
        assert_eq!(short(0.623), "0.62");
        assert_eq!(short(0.0), "0");
        assert_eq!(short(-0.0), "0");
        assert_eq!(short(0.004), "0.00");
        assert_eq!(short(-0.004), "0.00", "no sign on nothing");
        assert_eq!(short(-0.006), "-0.01");
        assert_eq!(short(-99.96), "-100.0");
        assert_eq!(told(Some(0.004), Some(0.008), false), "0.00 +0.00");
    }

    #[test]
    fn strips_share_the_height_and_the_window_maps_both_ways() {
        let r = strips_at(Size::new(500.0, 320.0), &[1.0; 3]);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].x, LEFT);
        assert!((r[2].y + r[2].height - (320.0 - BOTTOM)).abs() < 0.01);
        let a = Axis {
            from: 100.0,
            to: 200.0,
            left: 10.0,
            width: 100.0,
            warp: None,
        };
        assert_eq!(a.x(150.0), 60.0);
        assert_eq!(a.m(60.0), 150.0);
        assert_eq!(rows_in(&[0.0, 1.0, 2.0, 3.0, 4.0], (1.5, 2.5)), (1, 4));
    }

    #[test]
    fn against_time_a_slow_stretch_takes_its_time() {
        assert_eq!(interp(&[0.0, 10.0, 20.0], &[0.0, 1.0, 3.0], 5.0), 0.5);
        assert_eq!(interp(&[0.0, 10.0, 20.0], &[0.0, 1.0, 3.0], 15.0), 2.0);
        assert_eq!(interp(&[0.0, 10.0, 20.0], &[0.0, 1.0, 3.0], 10.0), 1.0);
        assert_eq!(interp(&[0.0, 10.0, 20.0], &[0.0, 1.0, 3.0], -1.0), 0.0);
        assert_eq!(interp(&[0.0, 10.0, 20.0], &[0.0, 1.0, 3.0], 25.0), 3.0);
        assert_eq!(interp(&[], &[], 7.0), 7.0);
        // Where the axis stands still, the first of the repeated points.
        assert_eq!(
            interp(&[0.0, 10.0, 10.0, 20.0], &[0.0, 1.0, 2.0, 3.0], 10.0),
            1.0
        );
        // 10 s for the first 100 m, 20 s for the next.
        let grid = [0.0, 100.0, 200.0];
        let time = [0.0, 10.0, 30.0];
        let a = Axis {
            from: 0.0,
            to: 200.0,
            left: 0.0,
            width: 300.0,
            warp: Some((&grid, &time)),
        };
        assert_eq!(a.units(), (0.0, 30.0));
        assert_eq!((a.x(100.0), a.x(200.0)), (100.0, 300.0));
        assert_eq!((a.m(100.0), a.m(200.0)), (100.0, 150.0));
        assert_eq!(a.ux(15.0), 150.0);
        assert_eq!(tick(12.345, 0.1), "12.3");
        assert_eq!(tick(12.6, 5.0), "13");
        assert_eq!(tick(1.23456, 0.0001), "1.235");
    }

    #[test]
    fn many_rows_in_one_pixel_column_keep_their_lowest_and_highest() {
        let a = Axis {
            from: 0.0,
            to: 10.0,
            left: 0.0,
            width: 2.0,
            warp: None,
        };
        let grid = [0.0, 1.0, 2.0, 3.0, 6.0, 7.0, 8.0];
        let v = [1.0, 5.0, 3.0, f64::NAN, 2.0, 4.0, 0.0];
        let c = columns(&grid, &v, (0, 7), a, |v| v as f32);
        assert_eq!(c.len(), 4, "{c:?}");
        let first = c[0].unwrap();
        assert_eq!(
            (first.x, first.first, first.min, first.max, first.last),
            (0.0, 1.0, 1.0, 5.0, 3.0)
        );
        assert_eq!(c[1], None, "a gap breaks the line");
        assert_eq!(c[2].unwrap().x, 1.0);
        assert_eq!(c[3].unwrap().x, 2.0);
    }

    fn strip(series: Vec<&[f64]>) -> Strip<'_> {
        Strip {
            label: "x".into(),
            unit: "",
            series,
            range: None,
            stepped: false,
            zero: false,
            first_color: 0,
            against_first: false,
            share: None,
            weight: 1.0,
            onset: None,
            channel: None,
        }
    }

    #[test]
    fn pedal_onsets_are_where_it_reaches_the_threshold_from_below() {
        let g = [0.0, 10.0, 20.0, 30.0, 40.0, 50.0, 60.0];
        let b = [0.0, 4.9, 5.0, 80.0, 0.0, 5.0, 5.0];
        assert_eq!(onsets(&g, &b, 5.0, (0, 7)), [20.0, 50.0]);
        assert_eq!(
            onsets(&g, &b, 5.0, (3, 7)),
            [50.0],
            "rows before lo left out"
        );
        assert_eq!(onsets(&g, &b, 5.0, (0, 5)), [20.0], "rows from hi left out");
        assert_eq!(
            onsets(&g, &b, 5.0, (2, 7)),
            [20.0, 50.0],
            "row lo against the one before"
        );
        assert_eq!(onsets(&g, &b[..3], 5.0, (0, 7)), [20.0], "a short series");
        assert_eq!(
            onsets(&g, &[5.0, 9.0], 5.0, (0, 7)),
            Vec::<f64>::new(),
            "on from the start"
        );
    }

    #[test]
    fn a_brake_point_is_told_against_the_nearest_of_the_reference() {
        let r = [100.0, 400.0];
        assert_eq!(onset_gap(&r, 102.0), Some(2.0));
        assert_eq!(onset_gap(&r, 397.0), Some(-3.0));
        assert_eq!(onset_gap(&r, 160.0), Some(60.0), "at the reach");
        assert_eq!(onset_gap(&r, 160.5), None, "beyond it");
        assert_eq!(onset_gap(&r, 40.0), Some(-60.0));
        assert_eq!(onset_gap(&[], 1.0), None);
        assert_eq!(onset_gap(&[0.0, 50.0], 30.0), Some(-20.0), "the nearer");
        assert_eq!(gap_text(2.4).as_deref(), Some("2 m 遅い"));
        assert_eq!(gap_text(-2.6).as_deref(), Some("3 m 早い"));
        assert_eq!(gap_text(0.6).as_deref(), Some("1 m 遅い"));
        assert_eq!(gap_text(0.4), None);
        assert_eq!(gap_text(-0.4), None);
    }

    #[test]
    fn a_strip_shows_the_visible_values_with_a_little_room() {
        let a = [100.0, 1.0, 3.0, 100.0];
        let b = [f64::NAN, 2.0];
        let s = strip(vec![&a, &b]);
        let (lo, hi) = bounds_of(&s, 1, 3);
        assert!(
            (lo - 0.84).abs() < 1e-9 && (hi - 3.16).abs() < 1e-9,
            "{lo} {hi}"
        );
        let zero = Strip {
            zero: true,
            ..strip(vec![&a])
        };
        let (lo, hi) = bounds_of(&zero, 1, 3);
        assert!(
            (lo + 0.24).abs() < 1e-9 && (hi - 3.24).abs() < 1e-9,
            "{lo} {hi}"
        );
        let below = [-3.0, -1.0];
        let (lo, hi) = bounds_of(
            &Strip {
                zero: true,
                ..strip(vec![&below])
            },
            0,
            9,
        );
        assert!(
            (lo + 3.24).abs() < 1e-9 && (hi - 0.24).abs() < 1e-9,
            "{lo} {hi}"
        );
        let flat = [5.0, 5.0];
        assert_eq!(bounds_of(&strip(vec![&flat]), 0, 2), (4.0, 6.0));
        let none = [f64::NAN];
        assert_eq!(bounds_of(&strip(vec![&none]), 0, 1), (0.0, 1.0));
        let fixed = Strip {
            range: Some((0.0, 100.0)),
            ..strip(vec![&a])
        };
        assert_eq!(bounds_of(&fixed, 0, 4), (0.0, 100.0));
    }

    #[test]
    fn the_rows_of_a_window_reach_one_past_each_edge() {
        let g = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
        assert_eq!(rows_in(&g, (2.0, 4.0)), (1, 6));
        assert_eq!(rows_in(&g, (0.0, 6.0)), (0, 7));
        assert_eq!(rows_in(&g, (2.5, 3.5)), (2, 5));
    }

    #[test]
    fn strips_fill_the_height_less_the_gaps_and_the_distances() {
        let r = strips_at(Size::new(1000.0, 220.0), &[1.0; 2]);
        assert_eq!(
            r[0],
            Rectangle::new(Point::new(LEFT, 0.0), Size::new(856.0, 97.0))
        );
        assert_eq!(
            r[1],
            Rectangle::new(Point::new(LEFT, 103.0), Size::new(856.0, 97.0))
        );
        assert!(strips_at(Size::new(1000.0, 220.0), &[]).is_empty());
        let tiny = strips_at(Size::new(10.0, 10.0), &[1.0; 2]);
        assert_eq!((tiny[0].width, tiny[0].height), (1.0, 0.5));
        // By weight: 200 px of room as 2 : 1 : 0.5 (a weight of nothing
        // still gets a little).
        let w = strips_at(Size::new(1000.0, 232.0), &[2.0, 1.0, 0.5]);
        let at: Vec<(f32, f32)> = w.iter().map(|r| (r.y, r.height)).collect();
        let want = [
            (0.0, 114.285_71),
            (120.285_71, 57.142_857),
            (183.428_57, 28.571_428),
        ];
        for (a, b) in at.iter().zip(want) {
            assert!(
                (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3,
                "{at:?}"
            );
        }
        assert_eq!(
            strips_at(Size::new(1000.0, 220.0), &[0.0, 0.1])[0].height,
            97.0
        );
    }

    #[test]
    fn a_window_of_no_width_does_not_divide_by_zero() {
        let a = Axis {
            from: 5.0,
            to: 5.0,
            left: 10.0,
            width: 0.0,
            warp: None,
        };
        assert_eq!(a.x(5.0), 10.0);
        assert_eq!(a.m(10.0), 5.0);
        let b = Axis {
            from: 100.0,
            to: 300.0,
            left: 112.0,
            width: 200.0,
            warp: None,
        };
        assert_eq!((b.x(100.0), b.x(300.0)), (112.0, 312.0));
        assert_eq!((b.m(112.0), b.m(312.0)), (100.0, 300.0));
    }

    #[test]
    fn halfway_between_two_rows_is_the_later_one() {
        let grid = [0.0, 2.0, 4.0];
        let v = [10.0, 20.0, 30.0];
        assert_eq!(value_at(&grid, &v, 1.0), Some(20.0));
        assert_eq!(value_at(&grid, &v, 0.9), Some(10.0));
        assert_eq!(value_at(&grid, &v, 3.1), Some(30.0));
        assert_eq!(value_at(&grid, &v, -5.0), Some(10.0));
        assert_eq!(value_at(&grid, &[10.0], 4.0), None);
    }

    #[test]
    fn places_change_at_ten_and_a_hundred() {
        assert_eq!(short(100.0), "100");
        assert_eq!(short(99.96), "100.0");
        assert_eq!(short(10.0), "10.0");
        assert_eq!(short(9.999), "10.00");
        assert_eq!(short(-100.0), "-100");
        assert_eq!(tick_text(0.25, &[0.0, 0.05]), "0.25");
        assert_eq!(tick_text(2.0, &[1.0]), "2");
        assert_eq!(tick_text(2.0, &[0.0, 1.0]), "2");
        assert_eq!(tick_text(1.5, &[1.0, 1.5]), "1.5");
        // Engine speed in thousands.
        let rpm = [7000.0, 8000.0, 9000.0, 10_000.0];
        assert_eq!(tick_text(10_000.0, &rpm), "10k");
        assert_eq!(tick_text(7000.0, &rpm), "7k");
        assert_eq!(tick_text(7500.0, &[7500.0, 10_000.0, 12_500.0]), "7.5k");
        assert_eq!(tick_text(-10_000.0, &[-10_000.0, 0.0]), "-10k");
        assert_eq!(tick_text(9000.0, &[8000.0, 9000.0]), "9000");
        assert_eq!(ticks((0.0, 1e9)).len(), 6);
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Got {
        I(Interaction),
    }

    fn act(
        g: &Graph<'_, Got>,
        state: &mut State,
        e: mouse::Event,
        at: Point,
    ) -> Option<(Option<Got>, iced::event::Status)> {
        let b = Rectangle::new(
            Point::new(0.0, 0.0),
            Size::new(LEFT + 1000.0 + RIGHT, 300.0),
        );
        canvas::Program::update(
            g,
            state,
            &canvas::Event::Mouse(e),
            b,
            mouse::Cursor::Available(at),
        )
        .map(|a| {
            let (m, _, s) = a.into_inner();
            (m, s)
        })
    }

    #[test]
    fn a_strip_that_can_go_is_taken_off_by_its_name() {
        use iced::event::Status::{Captured, Ignored};
        let cache = Cache::new();
        let a = [1.0, 2.0];
        // 300 px high: 274 px for two strips, 137 px each and 6 between.
        let g = Graph {
            grid: &[0.0, 1.0],
            colors: &[],
            names: &[],
            strips: vec![
                strip(vec![&a]),
                Strip {
                    channel: Some(3),
                    ..strip(vec![&a])
                },
            ],
            window: (0.0, 1.0),
            cursor: None,
            marks: &[],
            events: &[],
            focus: None,
            notes: Vec::new(),
            cache: &cache,
            on: Box::new(Got::I),
            time: None,
        };
        let mut st = State::default();
        let moved = mouse::Event::CursorMoved {
            position: Point::ORIGIN,
        };
        let press = mouse::Event::ButtonPressed(mouse::Button::Left);
        assert_eq!(
            act(&g, &mut st, moved, Point::new(10.0, 143.0)),
            Some((None, Ignored))
        );
        assert_eq!(st.over_name, Some(1));
        assert_eq!(
            act(&g, &mut st, moved, Point::new(10.0, 200.0)),
            None,
            "the same name"
        );
        assert_eq!(
            act(&g, &mut st, press, Point::new(10.0, 200.0)),
            Some((Some(Got::I(Interaction::Remove(3))), Captured))
        );
        assert_eq!(st.over_name, None);
        // The first strip stays; past the names, on the plot, too.
        act(&g, &mut st, moved, Point::new(10.0, 50.0));
        assert_eq!(st.over_name, None);
        act(&g, &mut st, moved, Point::new(LEFT, 200.0));
        assert_eq!(st.over_name, None);
        act(&g, &mut st, moved, Point::new(10.0, 142.0));
        assert_eq!(st.over_name, None, "between the strips");
        act(&g, &mut st, moved, Point::new(10.0, 290.0));
        assert_eq!(st.over_name, None, "under the strips, on the axis");
        assert_eq!(
            act(&g, &mut st, press, Point::new(10.0, 50.0)),
            Some((None, Captured)),
            "a drag, as on the plot"
        );
    }

    #[test]
    fn the_pointer_hovers_zooms_pans_and_resets() {
        use iced::event::Status::{Captured, Ignored};
        let cache = Cache::new();
        // 1000 px of plot for 0〜1000 m: a metre a pixel.
        let mut g = Graph {
            grid: &[],
            colors: &[],
            names: &[],
            strips: Vec::new(),
            window: (0.0, 1000.0),
            cursor: None,
            marks: &[],
            events: &[],
            focus: None,
            notes: Vec::new(),
            cache: &cache,
            on: Box::new(Got::I),
            time: None,
        };
        assert_eq!(g.unit(), "m");
        g.time = Some(&[0.0]);
        assert_eq!(g.unit(), "s");
        g.time = None;
        let mut st = State::default();
        let moved = mouse::Event::CursorMoved {
            position: Point::ORIGIN,
        };
        assert_eq!(
            act(&g, &mut st, moved, Point::new(LEFT + 250.0, 50.0)),
            Some((Some(Got::I(Interaction::Hover(Some(250.0)))), Ignored))
        );
        assert_eq!(
            act(&g, &mut st, moved, Point::new(LEFT - 1.0, 50.0)),
            None,
            "over the labels"
        );
        g.cursor = Some(250.0);
        assert_eq!(
            act(&g, &mut st, moved, Point::new(LEFT - 1.0, 50.0)),
            Some((Some(Got::I(Interaction::Hover(None))), Ignored))
        );
        let wheel = |y| mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Lines { x: 0.0, y },
        };
        let Some((Some(Got::I(Interaction::Zoom { at, factor })), Captured)) =
            act(&g, &mut st, wheel(1.0), Point::new(LEFT + 400.0, 50.0))
        else {
            panic!("a zoom, captured");
        };
        assert!((at - 400.0).abs() < 1e-3 && factor == 0.8, "{at} {factor}");
        let pixels = mouse::Event::WheelScrolled {
            delta: mouse::ScrollDelta::Pixels { x: 0.0, y: -80.0 },
        };
        let Some((Some(Got::I(Interaction::Zoom { at, factor })), _)) =
            act(&g, &mut st, pixels, Point::new(5.0, 50.0))
        else {
            panic!("a zoom");
        };
        assert_eq!(at, 0.0, "from the labels, at the left edge");
        assert!((factor - 1.5625).abs() < 1e-12, "{factor}");
        assert_eq!(
            act(&g, &mut st, wheel(1.0), Point::new(5.0, 900.0)),
            None,
            "outside"
        );

        // Press, drag 100 px to the left: the window moves 100 m on.
        let press = mouse::Event::ButtonPressed(mouse::Button::Left);
        let release = mouse::Event::ButtonReleased(mouse::Button::Left);
        assert_eq!(
            act(&g, &mut st, press, Point::new(LEFT + 500.0, 50.0)),
            Some((None, Captured))
        );
        g.window = (50.0, 1050.0);
        assert_eq!(
            act(&g, &mut st, moved, Point::new(LEFT + 400.0, 50.0)),
            Some((Some(Got::I(Interaction::Pan(50.0))), Ignored)),
            "from where the drag began, not from the window now"
        );
        assert_eq!(
            act(&g, &mut st, release, Point::new(LEFT + 400.0, 50.0)),
            Some((None, Captured))
        );
        assert_eq!(
            act(&g, &mut st, release, Point::new(LEFT + 400.0, 50.0)),
            None
        );
        // A second click soon after: the whole lap.
        assert_eq!(
            act(&g, &mut st, press, Point::new(LEFT + 400.0, 50.0)),
            Some((Some(Got::I(Interaction::Reset)), Ignored))
        );
        assert!(st.drag.is_none() && st.last_click.is_none());
        // A click long after the last is a new drag.
        st.last_click = Instant::now().checked_sub(Duration::from_millis(400));
        assert_eq!(
            act(&g, &mut st, press, Point::new(LEFT + 400.0, 50.0)),
            Some((None, Captured))
        );
        assert!(st.drag.is_some());
        assert_eq!(
            act(&g, &mut st, mouse::Event::CursorLeft, Point::new(0.0, 0.0)),
            Some((Some(Got::I(Interaction::Hover(None))), Ignored))
        );
        assert!(st.drag.is_none());
        // Zoomed to 500 m over the 1000 px: half a metre a pixel.
        st.last_click = None;
        g.window = (1000.0, 1500.0);
        let _ = act(&g, &mut st, press, Point::new(LEFT + 500.0, 50.0));
        assert_eq!(
            act(&g, &mut st, moved, Point::new(LEFT + 400.0, 50.0)),
            Some((Some(Got::I(Interaction::Pan(50.0))), Ignored))
        );
        st.drag = None;
        assert_eq!(
            act(&g, &mut st, press, Point::new(5.0, 900.0)),
            None,
            "outside"
        );
        let right = mouse::Event::ButtonPressed(mouse::Button::Right);
        assert_eq!(act(&g, &mut st, right, Point::new(LEFT + 1.0, 50.0)), None);
    }
}
