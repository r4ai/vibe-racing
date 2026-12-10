//! Channels of laps stacked one above the other on one distance axis, the
//! way a data engineer reads them: a strip per channel, the time behind the
//! reference on top, one cursor through every strip.
//!
//! Wheel zooms around the pointer, dragging pans, a double click shows the
//! whole lap again.

use iced::mouse;
use iced::widget::canvas::{self, Cache, Frame, Geometry, LineDash, Path, Stroke, Text};
use iced::{Color, Pixels, Point, Rectangle, Renderer, Size, Theme, alignment};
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
}

/// One strip: a channel of every lap.
#[derive(Debug, Clone)]
pub struct Strip<'a> {
    pub label: String,
    pub unit: &'static str,
    /// One series per lap, on the grid; same order as the laps' colors.
    pub series: Vec<&'a [f64]>,
    /// Fixed bounds (pedals 0–100), else from the visible values.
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
    pub cache: &'a Cache,
    pub on: Box<dyn Fn(Interaction) -> Message + 'a>,
}

/// Room for the labels at the left and the distances at the bottom.
const LEFT: f32 = 112.0;
const RIGHT: f32 = 12.0;
const BOTTOM: f32 = 20.0;
const GAP: f32 = 6.0;

#[derive(Debug, Default)]
pub struct State {
    drag: Option<(f32, (f64, f64))>,
    last_click: Option<Instant>,
}

/// Where each strip is drawn.
fn strips_at(bounds: Size, n: usize) -> Vec<Rectangle> {
    if n == 0 {
        return Vec::new();
    }
    let h = (bounds.height - BOTTOM - GAP * (n as f32 - 1.0)).max(1.0) / n as f32;
    (0..n)
        .map(|i| Rectangle {
            x: LEFT,
            y: i as f32 * (h + GAP),
            width: (bounds.width - LEFT - RIGHT).max(1.0),
            height: h,
        })
        .collect()
}

/// Metres at a pixel column and back.
#[derive(Debug, Clone, Copy)]
struct Axis {
    from: f64,
    to: f64,
    left: f32,
    width: f32,
}

impl Axis {
    fn x(&self, m: f64) -> f32 {
        self.left + ((m - self.from) / (self.to - self.from).max(1e-9)) as f32 * self.width
    }

    fn m(&self, x: f32) -> f64 {
        self.from + f64::from((x - self.left) / self.width.max(1.0)) * (self.to - self.from)
    }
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
fn ticks((a, b): (f64, f64)) -> Vec<f64> {
    let step = nice_step(b - a, 3.0);
    let mut v = (a / step).ceil() * step;
    let mut out = Vec::new();
    while v <= b + step * 1e-9 && out.len() < 8 {
        out.push(if v.abs() < step * 1e-9 { 0.0 } else { v });
        v += step;
    }
    out
}

/// A tick with the places its step needs.
fn tick_text(v: f64, ticks: &[f64]) -> String {
    let step = match ticks {
        [a, b, ..] => (b - a).abs(),
        _ => 1.0,
    };
    let places = if step >= 1.0 {
        0
    } else {
        (-step.log10()).ceil().max(0.0) as usize
    };
    format!("{v:.places$}")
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
    if (b - a).abs() < 1e-9 {
        return (a - 1.0, b + 1.0);
    }
    let pad = (b - a) * 0.08;
    (a - pad, b + pad)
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
    axis: Axis,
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
    axis: Axis,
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

/// The value of a series at `m` metres: the nearest row of the grid.
pub fn value_at(grid: &[f64], values: &[f64], m: f64) -> Option<f64> {
    if grid.is_empty() {
        return None;
    }
    let i = grid.partition_point(|g| *g < m).min(grid.len() - 1);
    let i = if i > 0 && (m - grid[i - 1]).abs() < (grid[i] - m).abs() {
        i - 1
    } else {
        i
    };
    values.get(i).copied().filter(|v| v.is_finite())
}

/// `187.4`, `0.62`, `5`: as many places as a number of that size needs.
pub fn short(v: f64) -> String {
    let a = v.abs();
    if a >= 100.0 {
        format!("{v:.0}")
    } else if a >= 10.0 {
        format!("{v:.1}")
    } else {
        format!("{v:.2}")
    }
}

impl<Message> Graph<'_, Message> {
    fn axis(&self, bounds: Size) -> Axis {
        Axis {
            from: self.window.0,
            to: self.window.1,
            left: LEFT,
            width: (bounds.width - LEFT - RIGHT).max(1.0),
        }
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
        match e {
            mouse::Event::CursorMoved { .. } => {
                if let (Some((x0, window)), Some(p)) = (state.drag, cursor.position_in(bounds)) {
                    let per_px = (window.1 - window.0) / f64::from(axis.width.max(1.0));
                    let target = window.0 - f64::from(p.x - x0) * per_px;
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
        } else if cursor.is_over(bounds) {
            mouse::Interaction::Crosshair
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _state: &State,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let t = shadcn_iced::tokens(theme).palette;
        let size = bounds.size();
        let axis = self.axis(size);
        let rects = strips_at(size, self.strips.len());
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
        let small = Pixels(11.0);

        let traces = self.cache.draw(renderer, size, |frame: &mut Frame| {
            let faint = Color { a: 0.5, ..t.border };
            // Distances along the bottom, and lines through every strip.
            let span = self.window.1 - self.window.0;
            let step = nice_step(span, f64::from(axis.width / 90.0));
            let mut m = (self.window.0 / step).ceil() * step;
            while m <= self.window.1 {
                let x = axis.x(m);
                for r in &rects {
                    frame.stroke(
                        &Path::line(Point::new(x, r.y), Point::new(x, r.y + r.height)),
                        Stroke::default().with_color(faint).with_width(1.0),
                    );
                }
                frame.fill_text(Text {
                    content: format!("{m:.0}"),
                    position: Point::new(x, size.height - BOTTOM + 4.0),
                    color: t.muted_foreground,
                    size: small,
                    align_x: alignment::Horizontal::Center.into(),
                    ..Text::default()
                });
                m += step;
            }
            frame.fill_text(Text {
                content: "m".into(),
                position: Point::new(LEFT - 8.0, size.height - BOTTOM + 4.0),
                color: t.muted_foreground,
                size: small,
                align_x: alignment::Horizontal::Right.into(),
                ..Text::default()
            });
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
                        Stroke {
                            line_dash: LineDash {
                                segments: &[3.0, 4.0],
                                offset: 0,
                            },
                            ..Stroke::default()
                                .with_color(Color {
                                    a: 0.35,
                                    ..t.muted_foreground
                                })
                                .with_width(1.0)
                        },
                    );
                    frame.fill_text(Text {
                        content: name.clone(),
                        position: Point::new(x + 3.0, first.y + 2.0),
                        color: Color {
                            a: 0.7,
                            ..t.muted_foreground
                        },
                        size: Pixels(10.0),
                        ..Text::default()
                    });
                }
            }
            for ((strip, r), range) in self.strips.iter().zip(&rects).zip(&ranges) {
                frame.stroke(
                    &Path::rectangle(Point::new(r.x, r.y), r.size()),
                    Stroke::default().with_color(t.border).with_width(1.0),
                );
                // Round values at the left, with faint lines; zero stronger.
                let ticks = ticks(*range);
                for v in &ticks {
                    let y = y_of(r, *range, *v);
                    let strong = strip.zero && v.abs() < 1e-9;
                    frame.stroke(
                        &Path::line(Point::new(r.x, y), Point::new(r.x + r.width, y)),
                        Stroke::default()
                            .with_color(if strong {
                                t.muted_foreground
                            } else {
                                Color {
                                    a: 0.25,
                                    ..t.border
                                }
                            })
                            .with_width(1.0),
                    );
                    frame.fill_text(Text {
                        content: tick_text(*v, &ticks),
                        position: Point::new(LEFT - 6.0, y),
                        color: t.muted_foreground,
                        size: Pixels(10.0),
                        align_x: alignment::Horizontal::Right.into(),
                        align_y: alignment::Vertical::Center,
                        ..Text::default()
                    });
                }
                frame.fill_text(Text {
                    content: strip.label.clone(),
                    position: Point::new(6.0, r.y + r.height / 2.0 - 7.0),
                    color: t.foreground,
                    size: Pixels(12.0),
                    max_width: LEFT - 46.0,
                    ..Text::default()
                });
                if !strip.unit.is_empty() {
                    frame.fill_text(Text {
                        content: strip.unit.to_string(),
                        position: Point::new(6.0, r.y + r.height / 2.0 + 8.0),
                        color: t.muted_foreground,
                        size: Pixels(10.0),
                        ..Text::default()
                    });
                }
                frame.with_clip(*r, |f| {
                    // The reference last, on top.
                    // The reference first and thin, the laps compared over it.
                    for (k, series) in strip.series.iter().enumerate() {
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
            }
        });

        // The cursor and the values under it: drawn every time.
        let mut over = Frame::new(renderer, size);
        if let Some(m) = self
            .cursor
            .filter(|m| *m >= self.window.0 && *m <= self.window.1)
        {
            let x = axis.x(m);
            for ((strip, r), range) in self.strips.iter().zip(&rects).zip(&ranges) {
                over.stroke(
                    &Path::line(Point::new(x, r.y), Point::new(x, r.y + r.height)),
                    Stroke::default()
                        .with_color(Color {
                            a: 0.8,
                            ..t.foreground
                        })
                        .with_width(1.0),
                );
                // Each lap's value, in its color, at the top of the strip.
                let mut at_x = r.x + 6.0;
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
                    let content = match (k, v) {
                        (_, None) => "--".to_string(),
                        (0, Some(v)) => short(v),
                        (_, Some(v)) if !strip.against_first => short(v),
                        (_, Some(v)) => {
                            let base = value_at(self.grid, strip.series[0], m);
                            match base {
                                Some(b) => format!("{} ({:+})", short(v), short(v - b)),
                                None => short(v),
                            }
                        }
                    };
                    let width = content.chars().count() as f32 * 6.4 + 14.0;
                    over.fill_rectangle(
                        Point::new(at_x - 3.0, r.y + 3.0),
                        Size::new(width, 15.0),
                        Color {
                            a: 0.85,
                            ..t.background
                        },
                    );
                    over.fill_text(Text {
                        content,
                        position: Point::new(at_x, r.y + 4.0),
                        color,
                        size: small,
                        ..Text::default()
                    });
                    at_x += width;
                }
            }
            // Over the distances printed there.
            over.fill_rectangle(
                Point::new(x - 34.0, size.height - BOTTOM + 1.0),
                Size::new(68.0, BOTTOM - 1.0),
                t.background,
            );
            over.fill_text(Text {
                content: format!("{m:.0} m"),
                position: Point::new(x, size.height - BOTTOM + 4.0),
                color: t.foreground,
                size: small,
                align_x: alignment::Horizontal::Center.into(),
                ..Text::default()
            });
        }
        vec![traces, over.into_geometry()]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(tick_text(t[1], &t), "0.1");
        assert_eq!(tick_text(100.0, &[0.0, 50.0]), "100");
    }

    #[test]
    fn numbers_keep_the_places_their_size_needs() {
        assert_eq!(short(187.44), "187");
        assert_eq!(short(-12.34), "-12.3");
        assert_eq!(short(0.623), "0.62");
    }

    #[test]
    fn strips_share_the_height_and_the_window_maps_both_ways() {
        let r = strips_at(Size::new(500.0, 320.0), 3);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].x, LEFT);
        assert!((r[2].y + r[2].height - (320.0 - BOTTOM)).abs() < 0.01);
        let a = Axis {
            from: 100.0,
            to: 200.0,
            left: 10.0,
            width: 100.0,
        };
        assert_eq!(a.x(150.0), 60.0);
        assert_eq!(a.m(60.0), 150.0);
        assert_eq!(rows_in(&[0.0, 1.0, 2.0, 3.0, 4.0], (1.5, 2.5)), (1, 4));
    }

    #[test]
    fn many_rows_in_one_pixel_column_keep_their_lowest_and_highest() {
        let a = Axis {
            from: 0.0,
            to: 10.0,
            left: 0.0,
            width: 2.0,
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
}
