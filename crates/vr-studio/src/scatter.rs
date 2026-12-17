//! One channel against another, every lap in its color: the G-G diagram
//! (how much of the grip a lap uses), steering against speed, brake
//! against speed. Only the stretch in the graphs' window is drawn, so a
//! corner zoomed on in the graphs is the corner seen here.

use crate::paint;
use iced::mouse;
use iced::widget::canvas::{self, Cache, Frame, Geometry, Path, Stroke, Text};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme};

use crate::graph::{lap_text, tick_text, ticks};

/// The unit of lap times up the side: ticks read `1:29.6`.
pub const LAP: &str = "lap";

/// Words beside a point of a chart.
pub type Mark = ((f64, f64), String);

/// The scatter of a pair of channels.
pub struct Scatter<'a> {
    /// A series per lap, the reference first; same order as `colors`.
    pub series: Vec<Vec<(f64, f64)>>,
    pub colors: &'a [Color],
    /// Name and unit across and up.
    pub x: (String, &'static str),
    pub y: (String, &'static str),
    /// Both axes on one scale, centred on zero (G-G).
    pub same_scale: bool,
    /// Few points in order (laps of a run): larger, and this many of the
    /// first series joined by lines to read the trend.
    pub joined: usize,
    /// Up from zero, for what cannot go under it (a gap).
    pub from_zero: bool,
    /// A range of values shaded across: the window to be in.
    pub band: Option<(f64, f64)>,
    /// The least span of the values shown, centred on them: a metre of
    /// noise does not fill the chart as a trend would.
    pub span: Option<f64>,
    /// The joined series drawn dashed: the rear wheels against the front.
    pub dashed: std::ops::Range<usize>,
    /// Names written at the last point of the first joined series, with
    /// the value there ("右後 92"): the line reads without the legend.
    pub ends: &'a [&'a str],
    /// Names written above the first point of each series where given:
    /// who a run of the gaps was to.
    pub starts: Vec<String>,
    /// Words written beside a point: what a lap held at the edge took.
    pub marks: Vec<Mark>,
    /// Lines up the chart at a value across, named at the top: where a
    /// stop split the run.
    pub rules: Vec<(f64, String)>,
    pub cache: &'a Cache,
}

/// Where the words of each mark go, from its point and its length in
/// characters: beside the point, under one in the top half and over one
/// lower down; a mark running into one before it at the same height (laps
/// side by side) a row further off. Kept inside `area`.
pub fn mark_places(marks: &[(Point, usize)], area: Rectangle) -> Vec<Point> {
    const ROW: f32 = 14.0;
    let mut taken: Vec<(f32, f32, f32)> = Vec::new();
    marks
        .iter()
        .map(|&(p, chars)| {
            let x = p.x + 6.0;
            let wide = chars as f32 * crate::scale::TICK * 0.62;
            let rows = taken
                .iter()
                .filter(|(x0, x1, y)| x < *x1 && x + wide > *x0 && (*y - p.y).abs() < 1.0)
                .count() as f32;
            taken.push((x, x + wide, p.y));
            let y = if p.y < area.y + area.height / 2.0 {
                p.y + 6.0 + rows * ROW
            } else {
                p.y - 18.0 - rows * ROW
            };
            Point::new(x, y.clamp(area.y, area.y + area.height - ROW))
        })
        .collect()
}

/// Whole numbers across `width` pixels, one at least every 60 px apart.
fn whole_ticks((lo, hi): (f64, f64), width: f32) -> Vec<f64> {
    let step = crate::graph::nice_step(hi - lo, f64::from(width / 60.0)).max(1.0);
    let first = (lo / step).ceil();
    (0..)
        .map(|i| (first + f64::from(i)) * step)
        .take_while(|v| *v <= hi)
        .take(64)
        .collect()
}

const LEFT: f32 = 56.0;
const RIGHT: f32 = 16.0;
const TOP: f32 = 12.0;
const BOTTOM: f32 = 36.0;
/// Room on the right for the names at the lines' ends.
const ENDS: f32 = 64.0;
/// Rows of the names at the ends at least this far apart.
const END_GAP: f32 = 13.0;

/// Heights for labels wanted at `ys`, pushed apart to `gap` at least and
/// kept inside `lo..=hi`; same order as `ys`.
pub fn spread(ys: &[f32], gap: f32, lo: f32, hi: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..ys.len()).collect();
    order.sort_by(|a, b| ys[*a].total_cmp(&ys[*b]));
    let mut out = ys.to_vec();
    // Down from the top, then back up from the bottom when it ran over.
    let mut last = f32::NEG_INFINITY;
    for &i in &order {
        out[i] = out[i].max(lo).max(last + gap);
        last = out[i];
    }
    let mut next = f32::INFINITY;
    for &i in order.iter().rev() {
        out[i] = out[i].min(hi).min(next - gap);
        next = out[i];
    }
    out
}

/// Directions the grip envelope is taken in: every 10 degrees.
pub const ENVELOPE_BINS: usize = 36;

/// The edge of the grip a lap used: in each direction around zero, the
/// point furthest out, in order of angle. Directions never reached are
/// left out, so a lap that only brakes and turns left is drawn open where
/// it never went.
pub fn envelope(points: &[(f64, f64)], bins: usize) -> Vec<(f64, f64)> {
    let mut best: Vec<Option<(f64, (f64, f64))>> = vec![None; bins];
    for &(x, y) in points {
        if !(x.is_finite() && y.is_finite()) || bins == 0 {
            continue;
        }
        let r = x.hypot(y);
        let turn = y.atan2(x).rem_euclid(std::f64::consts::TAU) / std::f64::consts::TAU;
        let i = ((turn * bins as f64) as usize).min(bins - 1);
        if best[i].is_none_or(|(b, _)| r > b) {
            best[i] = Some((r, (x, y)));
        }
    }
    best.into_iter().flatten().map(|(_, p)| p).collect()
}

/// The values shown across and up, a little wider than the points.
pub fn bounds(series: &[Vec<(f64, f64)>], same_scale: bool) -> ((f64, f64), (f64, f64)) {
    let points = || series.iter().flatten();
    let (mut x0, mut x1, mut y0, mut y1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for (x, y) in points() {
        x0 = x0.min(*x);
        x1 = x1.max(*x);
        y0 = y0.min(*y);
        y1 = y1.max(*y);
    }
    if !x0.is_finite() {
        return ((0.0, 1.0), (0.0, 1.0));
    }
    if same_scale {
        let r = x0.abs().max(x1.abs()).max(y0.abs()).max(y1.abs()).max(0.1) * 1.1;
        return ((-r, r), (-r, r));
    }
    let pad = |a: f64, b: f64| {
        if b > a {
            let p = (b - a) * 0.05;
            (a - p, b + p)
        } else {
            (a - 1.0, b + 1.0)
        }
    };
    (pad(x0, x1), pad(y0, y1))
}

/// A range of what cannot go under zero, starting there.
pub fn from_zero((lo, hi): (f64, f64)) -> (f64, f64) {
    (lo.min(0.0), hi)
}

/// A range up that shows the whole of `band` too, a little past it.
pub fn with_band((lo, hi): (f64, f64), band: Option<(f64, f64)>) -> (f64, f64) {
    match band {
        Some((a, b)) => {
            let pad = (b - a).abs() * 0.25;
            (lo.min(a - pad), hi.max(b + pad))
        }
        None => (lo, hi),
    }
}

/// A range widened about its middle to `span` at least.
pub fn at_least((lo, hi): (f64, f64), span: Option<f64>) -> (f64, f64) {
    match span {
        Some(w) if hi - lo < w => {
            let mid = (lo + hi) / 2.0;
            (mid - w / 2.0, mid + w / 2.0)
        }
        _ => (lo, hi),
    }
}

/// The least span worth a chart of a figure in `unit`: under it the
/// laps are the same. None where any difference reads.
pub fn least_span(unit: &str) -> Option<f64> {
    match unit {
        "m" | "kPa" => Some(5.0),
        "km/h" | "°C" | "%" => Some(2.0),
        "L" => Some(0.1),
        // Laps a second apart fill the chart; a tenth of noise does not.
        LAP => Some(1.0),
        _ => None,
    }
}

/// Where the points go: inside the room for the labels, and square when
/// both axes share a scale.
pub fn area(size: Size, same_scale: bool) -> Rectangle {
    let w = (size.width - LEFT - RIGHT).max(1.0);
    let h = (size.height - TOP - BOTTOM).max(1.0);
    if same_scale {
        let side = w.min(h);
        return Rectangle {
            x: LEFT + (w - side) / 2.0,
            y: TOP + (h - side) / 2.0,
            width: side,
            height: side,
        };
    }
    Rectangle {
        x: LEFT,
        y: TOP,
        width: w,
        height: h,
    }
}

/// The pixel of a value in `area` for the bounds `(bx, by)`.
pub fn place(area: Rectangle, (bx, by): ((f64, f64), (f64, f64)), (x, y): (f64, f64)) -> Point {
    let fx = (x - bx.0) / (bx.1 - bx.0);
    let fy = (y - by.0) / (by.1 - by.0);
    Point::new(
        area.x + fx as f32 * area.width,
        area.y + area.height - fy as f32 * area.height,
    )
}

impl<Message> canvas::Program<Message> for Scatter<'_> {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let t = shadcn_iced::tokens(theme).palette;
        let geometry = self.cache.draw(renderer, bounds.size(), |f: &mut Frame| {
            let mut a = area(bounds.size(), self.same_scale);
            if !self.ends.is_empty() {
                a.width = (a.width - ENDS).max(1.0);
            }
            let (bx, by) = self::bounds(&self.series, self.same_scale);
            let by = at_least(with_band(by, self.band), self.span);
            let b = (bx, if self.from_zero { from_zero(by) } else { by });
            let faint = paint::fade(t.foreground, 0.12);
            // The window, under everything.
            if let Some((lo, hi)) = self.band {
                let (top, bottom) = (place(a, b, (b.0.0, hi)), place(a, b, (b.0.0, lo)));
                f.fill_rectangle(
                    Point::new(a.x, top.y),
                    Size::new(a.width, bottom.y - top.y),
                    paint::fade(crate::palette::GAIN, 0.10),
                );
            }
            let label = |f: &mut Frame, s: String, p: Point, x: fn(Text) -> Text| {
                f.fill_text(paint::middle(x(paint::text(
                    s,
                    p,
                    t.muted_foreground,
                    crate::scale::TICK,
                ))));
            };
            // A stop: a line up the chart, its name at the top.
            for (x, name) in &self.rules {
                let p = place(a, b, (*x, b.1.0));
                f.stroke(
                    &Path::line(Point::new(p.x, a.y), Point::new(p.x, a.y + a.height)),
                    Stroke::default()
                        .with_color(paint::fade(crate::palette::COLD, 0.6))
                        .with_width(1.0),
                );
                label(f, name.clone(), Point::new(p.x, a.y - 8.0), paint::centred);
            }
            // The laps of a run: each lap where there is room.
            let tx = if self.joined > 0 {
                whole_ticks(b.0, a.width)
            } else {
                ticks(b.0)
            };
            for v in &tx {
                let p = place(a, b, (*v, b.1.0));
                f.stroke(
                    &Path::line(Point::new(p.x, a.y), Point::new(p.x, a.y + a.height)),
                    Stroke::default().with_color(faint).with_width(1.0),
                );
                label(
                    f,
                    tick_text(*v, &tx),
                    Point::new(p.x, a.y + a.height + 10.0),
                    paint::centred,
                );
            }
            let ty = ticks(b.1);
            for v in &ty {
                let p = place(a, b, (b.0.0, *v));
                f.stroke(
                    &Path::line(Point::new(a.x, p.y), Point::new(a.x + a.width, p.y)),
                    Stroke::default().with_color(faint).with_width(1.0),
                );
                label(
                    f,
                    if self.y.1 == LAP {
                        lap_text(*v, &ty)
                    } else {
                        tick_text(*v, &ty)
                    },
                    Point::new(a.x - 6.0, p.y),
                    paint::right,
                );
            }
            let unit = |(n, u): &(String, &str)| {
                if u.is_empty() || *u == LAP {
                    n.clone()
                } else {
                    format!("{n} ({u})")
                }
            };
            label(
                f,
                unit(&self.x),
                Point::new(a.x + a.width / 2.0, a.y + a.height + 26.0),
                paint::centred,
            );
            f.fill_text(paint::text(
                unit(&self.y),
                Point::new(a.x + 6.0, a.y + 8.0),
                t.muted_foreground,
                crate::scale::TICK,
            ));
            if self.same_scale {
                // Rings of 1 G and 2 G where they fit.
                let c = place(a, b, (0.0, 0.0));
                for g in [1.0, 2.0, 3.0] {
                    let r = place(a, b, (g, 0.0)).x - c.x;
                    if g < b.0.1 {
                        f.stroke(
                            &Path::circle(c, r),
                            Stroke::default().with_color(faint).with_width(1.0),
                        );
                        // Named where it crosses up and right, off the axes.
                        let at = std::f32::consts::FRAC_PI_4;
                        f.fill_text(paint::text(
                            format!("{g:.0} G"),
                            Point::new(c.x + r * at.cos() + 3.0, c.y - r * at.sin() - 12.0),
                            t.muted_foreground,
                            crate::scale::TICK,
                        ));
                    }
                }
            }
            // The reference under the others.
            for (i, s) in self.series.iter().enumerate() {
                let color = paint::fade(
                    self.colors.get(i).copied().unwrap_or(t.foreground),
                    match (self.joined > 0, i < self.joined, i) {
                        (true, true, _) => 1.0,
                        (true, false, _) => 0.6,
                        (false, _, 0) => 0.35,
                        (false, _, _) => 0.55,
                    },
                );
                if i < self.joined && s.len() > 1 {
                    let line = Path::new(|p| {
                        p.move_to(place(a, b, s[0]));
                        for v in &s[1..] {
                            p.line_to(place(a, b, *v));
                        }
                    });
                    let stroke = Stroke::default().with_color(color).with_width(1.5);
                    f.stroke(
                        &line,
                        if self.dashed.contains(&i) {
                            paint::dashed(stroke)
                        } else {
                            stroke
                        },
                    );
                }
                let dots = Path::new(|p| {
                    for v in s {
                        p.circle(place(a, b, *v), if self.joined > 0 { 3.0 } else { 1.6 });
                    }
                });
                f.fill(&dots, color);
                if self.same_scale {
                    let edge = envelope(s, ENVELOPE_BINS);
                    if edge.len() > 2 {
                        let line = Path::new(|p| {
                            p.move_to(place(a, b, edge[0]));
                            for v in &edge[1..] {
                                p.line_to(place(a, b, *v));
                            }
                            p.close();
                        });
                        f.stroke(
                            &line,
                            Stroke::default()
                                .with_color(paint::fade(color, 0.9))
                                .with_width(1.5),
                        );
                    }
                }
            }
            // The names over the first points, each in its line's color.
            for (i, name) in self.starts.iter().enumerate() {
                let Some(s) = self.series.get(i).filter(|s| !s.is_empty()) else {
                    continue;
                };
                if name.is_empty() {
                    continue;
                }
                let p = place(a, b, s[0]);
                // On the side the line leaves free: under a line going up.
                let up = s.get(1).is_some_and(|n| place(a, b, *n).y < p.y);
                let y = if up { p.y + 4.0 } else { p.y - 16.0 };
                f.fill_text(paint::text(
                    name.clone(),
                    Point::new(p.x + 6.0, y.clamp(a.y, a.y + a.height - 14.0)),
                    self.colors.get(i).copied().unwrap_or(t.foreground),
                    crate::scale::TICK,
                ));
            }
            // The marks beside their points.
            let at: Vec<(Point, usize)> = self
                .marks
                .iter()
                .map(|(at, said)| (place(a, b, *at), said.chars().count()))
                .collect();
            for ((_, said), p) in self.marks.iter().zip(mark_places(&at, a)) {
                f.fill_text(paint::text(
                    said.clone(),
                    p,
                    t.muted_foreground,
                    crate::scale::TICK,
                ));
            }
            // The names at the lines' ends, each in its line's color.
            let last: Vec<(usize, (f64, f64))> = self
                .ends
                .iter()
                .enumerate()
                .filter_map(|(i, _)| self.series.get(i)?.last().map(|v| (i, *v)))
                .collect();
            let ys: Vec<f32> = last.iter().map(|(_, v)| place(a, b, *v).y).collect();
            let at = spread(&ys, END_GAP, a.y, a.y + a.height);
            for ((i, v), y) in last.iter().zip(at) {
                f.fill_text(paint::middle(paint::text(
                    format!("{} {}", self.ends[*i], tick_text(v.1, &ty)),
                    Point::new(a.x + a.width + 8.0, y),
                    self.colors.get(*i).copied().unwrap_or(t.foreground),
                    crate::scale::TICK,
                )));
            }
        });
        vec![geometry]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_sit_beside_their_points_and_step_off_one_another() {
        let area = Rectangle::new(Point::ORIGIN, Size::new(400.0, 200.0));
        // Ten characters are 68.2 px wide at the tick size.
        let wide = 10.0 * crate::scale::TICK * 0.62;
        let p = |x: f32, y: f32| (Point::new(x, y), 10);
        let at = mark_places(
            &[
                p(100.0, 10.0),
                // Runs into the first: a row under it.
                p(130.0, 10.0),
                // Starts where the first ends: no row more.
                p(100.0 + wide, 10.0),
                // A pixel lower: its own row.
                p(130.0, 11.0),
                // In the lower half: over its point.
                p(100.0, 100.0),
                p(120.0, 100.0),
            ],
            area,
        );
        let ys: Vec<f32> = at.iter().map(|p| p.y).collect();
        assert_eq!(ys, [16.0, 30.0, 30.0, 17.0, 82.0, 68.0]);
        assert_eq!(at[0].x, 106.0);
        // Kept inside: over the top, under the bottom.
        let low = Rectangle::new(Point::new(0.0, 10.0), Size::new(400.0, 40.0));
        let at = mark_places(
            &[
                p(10.0, 30.0),
                p(10.0, 30.0),
                p(10.0, 12.0),
                p(10.0, 12.0),
                p(10.0, 12.0),
            ],
            low,
        );
        let ys: Vec<f32> = at.iter().map(|p| p.y).collect();
        assert_eq!(ys, [12.0, 10.0, 18.0, 32.0, 36.0]);
        // Ending where one before starts: no row more either.
        let at = mark_places(&[p(200.0, 10.0), p(200.0 - wide, 10.0)], area);
        assert_eq!((at[0].y, at[1].y), (16.0, 16.0));
        // A pixel further on, they meet.
        let at = mark_places(&[p(200.0, 10.0), p(201.0 - wide, 10.0)], area);
        assert_eq!(at[1].y, 30.0);
    }

    #[test]
    fn laps_are_ticked_whole_where_there_is_room() {
        assert_eq!(
            whole_ticks((0.6, 6.4), 1200.0),
            [1.0, 2.0, 3.0, 4.0, 5.0, 6.0]
        );
        assert_eq!(whole_ticks((0.6, 6.4), 200.0), [2.0, 4.0, 6.0]);
        assert_eq!(
            whole_ticks((1.0, 3.0), 60.0),
            [2.0],
            "one, at least a lap apart"
        );
        assert_eq!(whole_ticks((0.6, 40.4), 1200.0)[..3], [2.0, 4.0, 6.0]);
        assert_eq!(
            whole_ticks((100.0, 140.0), 240.0),
            [100.0, 110.0, 120.0, 130.0, 140.0],
            "far from zero: the step is of the range"
        );
    }

    #[test]
    fn a_point_just_below_a_full_turn_falls_in_the_last_direction() {
        // -1e-300 radians rounds up to a whole turn.
        assert_eq!(envelope(&[(1.0, -1e-300)], 8), vec![(1.0, -1e-300)]);
        assert_eq!(envelope(&[(1.0, -1e-300)], 1), vec![(1.0, -1e-300)]);
        assert!(envelope(&[(1.0, 0.0)], 0).is_empty());
    }

    #[test]
    fn a_range_is_at_least_its_span() {
        assert_eq!(at_least((1021.0, 1022.0), Some(5.0)), (1019.0, 1024.0));
        assert_eq!(at_least((0.0, 5.0), Some(5.0)), (0.0, 5.0), "as wide");
        // As wide, and left exactly as it is: widening it about its middle
        // would move its ends by a rounding.
        assert_eq!(at_least((0.1, 5.1), Some(5.0)), (0.1, 5.1));
        assert_eq!(at_least((0.0, 6.0), Some(5.0)), (0.0, 6.0));
        // Wider than the span by its difference, though not by its ratio.
        assert_eq!(at_least((10.0, 20.0), Some(5.0)), (10.0, 20.0));
        assert_eq!(at_least((1.0, 1.0), None), (1.0, 1.0));
        assert_eq!(
            ["m", "kPa", "km/h", "°C", "%", "L", LAP, "s", ""].map(least_span),
            [
                Some(5.0),
                Some(5.0),
                Some(2.0),
                Some(2.0),
                Some(2.0),
                Some(0.1),
                Some(1.0),
                None,
                None
            ]
        );
    }

    #[test]
    fn gaps_are_read_from_zero() {
        assert_eq!(from_zero((0.1, 3.0)), (0.0, 3.0));
        assert_eq!(from_zero((-0.1, 3.0)), (-0.1, 3.0));
    }

    #[test]
    fn points_get_a_little_room_and_a_flat_series_some() {
        let s = vec![vec![(0.0, 10.0), (100.0, 30.0)], vec![(50.0, 20.0)]];
        assert_eq!(bounds(&s, false), ((-5.0, 105.0), (9.0, 31.0)));
        let flat = vec![vec![(5.0, 2.0), (5.0, 2.0)]];
        assert_eq!(bounds(&flat, false), ((4.0, 6.0), (1.0, 3.0)));
        assert_eq!(bounds(&[], false), ((0.0, 1.0), (0.0, 1.0)));
        assert_eq!(bounds(&[Vec::new()], true), ((0.0, 1.0), (0.0, 1.0)));
    }

    #[test]
    fn grip_is_drawn_round_on_one_scale() {
        let s = vec![vec![(-1.5, 0.5), (0.2, -1.0)], vec![(1.0, 0.8)]];
        let ((x0, x1), (y0, y1)) = bounds(&s, true);
        assert!((x1 - 1.65).abs() < 1e-12 && x0 == -x1 && (y0, y1) == (x0, x1));
        let tiny = vec![vec![(0.01, 0.0)]];
        let ((_, r), _) = bounds(&tiny, true);
        assert!((r - 0.11).abs() < 1e-12, "{r}");
        let up = vec![vec![(0.0, -2.0)]];
        assert!((bounds(&up, true).0.1 - 2.2).abs() < 1e-12);
        let right = vec![vec![(0.0, 0.0), (3.0, 0.0)]];
        assert!((bounds(&right, true).0.1 - 3.3).abs() < 1e-12);
    }

    #[test]
    fn names_at_the_ends_are_pushed_apart_inside_the_chart() {
        // Apart already: left where they are.
        assert_eq!(super::spread(&[50.0, 10.0], 13.0, 0.0, 100.0), [50.0, 10.0]);
        // Close: the lower one pushed down by the gap, in the order given.
        assert_eq!(super::spread(&[20.0, 15.0], 13.0, 0.0, 100.0), [28.0, 15.0]);
        // Exactly the gap apart: kept.
        assert_eq!(super::spread(&[10.0, 23.0], 13.0, 0.0, 100.0), [10.0, 23.0]);
        // At the bottom: pushed back up from it.
        assert_eq!(
            super::spread(&[98.0, 99.0, 100.0], 13.0, 0.0, 100.0),
            [74.0, 87.0, 100.0]
        );
        // Over the top: down to it.
        assert_eq!(super::spread(&[-5.0], 13.0, 0.0, 100.0), [0.0]);
    }

    #[test]
    fn the_area_leaves_room_for_labels_and_is_square_on_one_scale() {
        let a = area(Size::new(472.0, 248.0), false);
        assert_eq!(
            a,
            Rectangle::new(Point::new(56.0, 12.0), Size::new(400.0, 200.0))
        );
        let sq = area(Size::new(472.0, 248.0), true);
        assert_eq!(
            sq,
            Rectangle::new(Point::new(156.0, 12.0), Size::new(200.0, 200.0))
        );
        let tall = area(Size::new(272.0, 448.0), true);
        assert_eq!(
            tall,
            Rectangle::new(Point::new(56.0, 112.0), Size::new(200.0, 200.0))
        );
        let none = area(Size::new(10.0, 10.0), false);
        assert_eq!((none.width, none.height), (1.0, 1.0));
    }

    #[test]
    fn a_value_lands_on_its_pixel() {
        let a = Rectangle::new(Point::new(10.0, 20.0), Size::new(100.0, 50.0));
        let b = ((2.0, 6.0), (1.0, 3.0));
        assert_eq!(place(a, b, (3.0, 2.0)), Point::new(35.0, 45.0));
        assert_eq!(place(a, b, (2.0, 1.0)), Point::new(10.0, 70.0));
        assert_eq!(place(a, b, (6.0, 3.0)), Point::new(110.0, 20.0));
    }

    #[test]
    fn the_envelope_is_the_furthest_point_in_each_direction() {
        let pts = [
            (1.0, 0.0),
            (2.0, 0.1),
            (0.0, 1.5),
            (0.1, 0.5),
            (-1.0, 0.0),
            (0.0, -2.0),
            (f64::NAN, 3.0),
            (0.0, f64::INFINITY),
        ];
        // East, north, west and south, in order of angle.
        assert_eq!(
            envelope(&pts, 4),
            [(2.0, 0.1), (0.0, 1.5), (-1.0, 0.0), (0.0, -2.0)]
        );
        // Finer: the two points to the east fall apart.
        let e = envelope(&pts, 360);
        assert_eq!(e.first(), Some(&(1.0, 0.0)));
        assert_eq!(e.len(), 6);
        // Just below east comes last.
        assert_eq!(
            envelope(&[(1.0, 0.0), (1.0, -0.01)], 4),
            [(1.0, 0.0), (1.0, -0.01)]
        );
        assert_eq!(envelope(&[(1.0, -0.01)], 4), [(1.0, -0.01)]);
        assert!(envelope(&pts, 0).is_empty());
        assert!(envelope(&[], 4).is_empty());
        // A tie keeps the first.
        assert_eq!(
            envelope(&[(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)], 1),
            [(1.0, 0.0)]
        );
    }

    #[test]
    fn values_are_placed_up_and_across() {
        let a = Rectangle::new(Point::new(10.0, 20.0), Size::new(100.0, 50.0));
        let b = ((0.0, 10.0), (-1.0, 1.0));
        assert_eq!(place(a, b, (0.0, -1.0)), Point::new(10.0, 70.0));
        assert_eq!(place(a, b, (10.0, 1.0)), Point::new(110.0, 20.0));
        assert_eq!(place(a, b, (2.5, 0.5)), Point::new(35.0, 32.5));
    }

    #[test]
    fn a_band_is_kept_in_view() {
        assert_eq!(with_band((182.0, 186.0), None), (182.0, 186.0));
        assert_eq!(
            with_band((182.0, 186.0), Some((180.0, 190.0))),
            (177.5, 192.5)
        );
        assert_eq!(
            with_band((170.0, 200.0), Some((180.0, 190.0))),
            (170.0, 200.0)
        );
    }
}
