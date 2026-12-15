//! The track as driven by the reference lap, seen from above: where the
//! cursor is, the stretch on screen, and the names of the corners.

use crate::paint;
use iced::mouse;
use iced::widget::canvas::{self, Cache, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Theme};

/// The line of the lap: metres east and north, at distances from the line.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Line {
    pub distance: Vec<f64>,
    pub x: Vec<f64>,
    pub y: Vec<f64>,
}

impl Line {
    pub fn is_empty(&self) -> bool {
        self.x.len() < 2
    }

    /// The point at `m` metres from the line.
    pub fn at(&self, m: f64) -> Option<(f64, f64)> {
        if self.is_empty() {
            return None;
        }
        let i = self
            .distance
            .partition_point(|d| *d < m)
            .min(self.x.len() - 1);
        Some((self.x[i], self.y[i]))
    }

    /// The distance of the point of the line nearest to `(x, y)`.
    pub fn nearest(&self, x: f64, y: f64) -> Option<f64> {
        let away = |i: usize| (self.x[i] - x).powi(2) + (self.y[i] - y).powi(2);
        (0..self.x.len())
            .min_by(|&a, &b| away(a).total_cmp(&away(b)))
            .and_then(|i| self.distance.get(i).copied())
    }
}

/// From metres to the pixels of the canvas, north up, keeping the shape.
#[derive(Debug, Clone, Copy)]
struct Fit {
    scale: f64,
    cx: f64,
    cy: f64,
    center: Point,
}

impl Fit {
    fn new(line: &Line, bounds: Rectangle, pad: f32) -> Option<Self> {
        if line.is_empty() {
            return None;
        }
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for (x, y) in line.x.iter().zip(&line.y) {
            x0 = x0.min(*x);
            x1 = x1.max(*x);
            y0 = y0.min(*y);
            y1 = y1.max(*y);
        }
        let w = f64::from((bounds.width - 2.0 * pad).max(1.0));
        let h = f64::from((bounds.height - 2.0 * pad).max(1.0));
        let scale = (w / (x1 - x0).max(1.0)).min(h / (y1 - y0).max(1.0));
        Some(Self {
            scale,
            cx: (x0 + x1) / 2.0,
            cy: (y0 + y1) / 2.0,
            center: Point::new(bounds.width / 2.0, bounds.height / 2.0),
        })
    }

    fn point(&self, x: f64, y: f64) -> Point {
        Point::new(
            self.center.x + ((x - self.cx) * self.scale) as f32,
            self.center.y - ((y - self.cy) * self.scale) as f32,
        )
    }

    fn metres(&self, p: Point) -> (f64, f64) {
        (
            self.cx + f64::from(p.x - self.center.x) / self.scale,
            self.cy - f64::from(p.y - self.center.y) / self.scale,
        )
    }
}

/// A channel along the lap in pieces of `step_m` for the map: each
/// piece's from, to and its mean level between the channel's lowest and
/// highest over the lap (0 to 1). `range` fixes the ends (pedals 0–100).
/// Empty without two known values that differ.
pub fn painted(
    distance: &[f64],
    values: &[f64],
    step_m: f64,
    range: Option<(f64, f64)>,
) -> Vec<(f64, f64, f32)> {
    let known = || values.iter().copied().filter(|v| v.is_finite());
    let (lo, hi) = range.unwrap_or_else(|| {
        (
            known().fold(f64::INFINITY, f64::min),
            known().fold(f64::NEG_INFINITY, f64::max),
        )
    });
    let (Some(&first), Some(&last)) = (distance.first(), distance.last()) else {
        return Vec::new();
    };
    if hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater) || step_m <= 0.0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    // A bound on the pieces, whatever the step: a lap is a few thousand
    // metres.
    let pieces = ((last - first) / step_m).ceil().min(100_000.0) as usize;
    for k in 0..pieces {
        let from = first + k as f64 * step_m;
        let to = (from + step_m).min(last);
        let (sum, n) = distance
            .iter()
            .zip(values)
            .filter(|(d, v)| **d >= from && **d <= to && v.is_finite())
            .fold((0.0, 0usize), |(s, n), (_, v)| (s + v, n + 1));
        if n > 0 {
            out.push((from, to, ((sum / n as f64 - lo) / (hi - lo)) as f32));
        }
    }
    out
}

/// A stretch of the lap, from and to metres.
pub type Run = (f64, f64);

/// The stretches of `grid` (metres) where `rows` holds, each from its
/// first row to a row's step past its last: as long as its rows count.
pub fn runs(grid: &[f64], rows: &[bool]) -> Vec<(f64, f64)> {
    let step = vr_lab::compare::step(grid);
    let n = grid.len().min(rows.len());
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for i in 0..=n {
        match (start, i < n && rows[i]) {
            (None, true) => start = Some(i),
            (Some(a), false) => {
                out.push((grid[a], grid[i - 1] + step));
                start = None;
            }
            _ => {}
        }
    }
    out
}

/// Metres a kind must slide in a stretch to be named there: less is a
/// wheel twitching over a kerb, not a lock or a spin to act on.
pub const SLIDE_M: f64 = 5.0;

/// Metres of `runs` inside `from..to`: a run across an edge counts only
/// its part inside.
pub fn metres_in(runs: &[Run], from: f64, to: f64) -> f64 {
    runs.iter()
        .map(|&(a, b)| (b.min(to) - a.max(from)).max(0.0))
        .sum()
}

/// `前輪ロック 6 m · 空転 5 m`: what slid in `from..to`, a kind a part,
/// metres rounded; [`SLIDE_M`] or more counts, so empty where nothing did
/// worth acting on.
pub fn slid_in(kinds: &[(&str, Option<Vec<Run>>)], from: f64, to: f64) -> String {
    kinds
        .iter()
        .filter_map(|(name, runs)| {
            let m = metres_in(runs.as_deref()?, from, to);
            (m >= SLIDE_M).then(|| format!("{name} {m:.0} m"))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The run after `at` (the first to start past it), else the first again:
/// a press at a time steps through a lap's slides, round and round.
pub fn next_run(runs: &[Run], at: f64) -> Option<Run> {
    runs.iter()
        .copied()
        .find(|r| r.0 > at)
        .or_else(|| runs.first().copied())
}

/// Where `gears` changes up from `gear` to the next, at the first point
/// in the next gear: runs of no length, for [`next_run`] to step through.
pub fn changes_up(grid: &[f64], gears: &[f64], gear: i8) -> Vec<Run> {
    let g = f64::from(gear);
    (1..grid.len().min(gears.len()))
        .filter(|&i| gears[i - 1].round() == g && gears[i].round() == g + 1.0)
        .map(|i| (grid[i], grid[i]))
        .collect()
}

/// Metres after a change up read for where the revs land.
pub const LANDING_M: f64 = 20.0;

/// The revs of a change up at `at`: the highest within [`LANDING_M`]
/// before it (the revs fall a point before the gear reads the next), and
/// the lowest they fall to within as far after.
pub fn change_revs(grid: &[f64], rpm: &[f64], at: f64) -> Option<(f64, f64)> {
    let n = grid.len().min(rpm.len());
    let i = (1..n).find(|&i| grid[i] >= at)?;
    let before = (0..i)
        .rev()
        .take_while(|&j| grid[j] >= at - LANDING_M)
        .map(|j| rpm[j])
        .fold(rpm[i - 1], f64::max);
    let after = (i..n)
        .take_while(|&j| grid[j] <= at + LANDING_M)
        .map(|j| rpm[j])
        .fold(f64::INFINITY, f64::min);
    Some((before, after))
}

/// Where a step stands among its kind: "空転 3 回中 2 回目・25 m".
pub fn step_label(kind: &str, runs: &[Run], run: Run) -> String {
    let at = runs.iter().position(|r| *r == run).map_or(0, |k| k + 1);
    format!(
        "{kind} {} 回中 {at} 回目・{:.0} m",
        runs.len(),
        run.1 - run.0
    )
}

/// Where a change up stands among the lap's and the revs it went
/// through: "2→3 速 5 回中 1 回目・8468→7057 rpm".
pub fn change_label(gear: i8, runs: &[Run], run: Run, revs: Option<(f64, f64)>) -> String {
    let at = runs.iter().position(|r| *r == run).map_or(0, |k| k + 1);
    let head = format!("{gear}→{} 速 {} 回中 {at} 回目", gear + 1, runs.len());
    match revs {
        Some((from, to)) => format!("{head}・{from:.0}→{to:.0} rpm"),
        None => head,
    }
}

/// The kinds of [`slides`], in their order.
pub const SLIDES: [&str; 3] = ["前輪ロック", "後輪ロック", "空転"];

/// Where a lap's wheels slide: the fronts or the rears locking on the
/// brake ([`vr_lab::brake::LOCK_SLIP`]), the rears spinning on the
/// throttle. Each with its stretches; None for a kind whose
/// wheel speeds are not recorded.
pub fn slides(lap: &vr_lab::Aligned, grid: &[f64]) -> [(&'static str, Option<Vec<Run>>); 3] {
    use vr_lab::brake::{LOCK_SLIP, locking};
    let [front, rear, spin] = SLIDES;
    [
        (front, locking(lap, ["lf", "rf"], LOCK_SLIP)),
        (rear, locking(lap, ["lr", "rr"], LOCK_SLIP)),
        (spin, vr_lab::exit::spinning(lap)),
    ]
    .map(|(name, rows)| (name, rows.map(|r| runs(grid, &r))))
}

pub struct Map<'a, Message> {
    pub line: &'a Line,
    /// Metres shown in the graphs.
    pub window: (f64, f64),
    /// Each lap's position at the cursor, in its color.
    pub cursor: Option<f64>,
    pub color: Color,
    /// Corner names and where they are (metres).
    pub labels: &'a [(String, f64)],
    /// Stretches drawn in their own color over the track: from, to.
    pub stretches: std::borrow::Cow<'a, [(f64, f64, Color)]>,
    /// Their width: wider than the track for short marks (the slides).
    pub stretch_width: f32,
    /// Where the driver said something (metres): a small ring each.
    pub notes: std::borrow::Cow<'a, [f64]>,
    pub cache: &'a Cache,
    /// A click: the distance of the nearest point of the line.
    pub on_pick: Box<dyn Fn(f64) -> Message + 'a>,
}

const PAD: f32 = 18.0;

impl<Message> canvas::Program<Message> for Map<'_, Message> {
    type State = ();

    fn update(
        &self,
        _state: &mut (),
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) = event else {
            return None;
        };
        let p = cursor.position_in(bounds)?;
        let fit = Fit::new(self.line, bounds, PAD)?;
        let (x, y) = fit.metres(p);
        let m = self.line.nearest(x, y)?;
        Some(canvas::Action::publish((self.on_pick)(m)).and_capture())
    }

    fn mouse_interaction(
        &self,
        _state: &(),
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if cursor.is_over(bounds) && !self.line.is_empty() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let t = shadcn_iced::tokens(theme).palette;
        let Some(fit) = Fit::new(self.line, bounds, PAD) else {
            let mut f = Frame::new(renderer, bounds.size());
            f.fill_text(paint::middle(paint::centred(paint::text(
                "走行ラインがありません",
                Point::new(bounds.width / 2.0, bounds.height / 2.0),
                t.muted_foreground,
                crate::scale::NOTE,
            ))));
            return vec![f.into_geometry()];
        };
        let l = self.line;
        let track = self.cache.draw(renderer, bounds.size(), |f| {
            let path = Path::new(|p| {
                p.move_to(fit.point(l.x[0], l.y[0]));
                for i in 1..l.x.len() {
                    p.line_to(fit.point(l.x[i], l.y[i]));
                }
            });
            f.stroke(
                &path,
                Stroke::default()
                    .with_color(paint::fade(t.foreground, 0.35))
                    .with_width(5.0),
            );
            for (a, b, color) in self.stretches.iter() {
                let idx: Vec<usize> = (0..l.x.len())
                    .filter(|&i| l.distance.get(i).is_some_and(|d| d >= a && d <= b))
                    .collect();
                // A mark of one point (a slide of a metre or two): a dot.
                if let [i] = idx[..] {
                    let at = fit.point(l.x[i], l.y[i]);
                    f.fill(&Path::circle(at, self.stretch_width / 2.0), *color);
                    continue;
                }
                if idx.is_empty() {
                    continue;
                }
                let part = Path::new(|p| {
                    p.move_to(fit.point(l.x[idx[0]], l.y[idx[0]]));
                    for &i in &idx[1..] {
                        p.line_to(fit.point(l.x[i], l.y[i]));
                    }
                });
                // Round ends: pieces next to each other join without a seam.
                f.stroke(
                    &part,
                    Stroke::default()
                        .with_color(*color)
                        .with_width(self.stretch_width)
                        .with_line_cap(canvas::LineCap::Round),
                );
            }
            // The start line.
            let start = fit.point(l.x[0], l.y[0]);
            f.fill(&Path::circle(start, 4.0), t.foreground);
            // Each name outside the loop, away from the middle of the map,
            // so it sits off the line and off the dots on it.
            let (cx, cy) = (bounds.width / 2.0, bounds.height / 2.0);
            for (name, m) in self.labels {
                if let Some((x, y)) = l.at(*m) {
                    let p = fit.point(x, y);
                    let y = if p.y < cy { p.y - 18.0 } else { p.y + 4.0 };
                    let label = |x| {
                        paint::text(
                            name.clone(),
                            Point::new(x, y),
                            t.muted_foreground,
                            crate::scale::TICK,
                        )
                    };
                    f.fill_text(if p.x < cx {
                        paint::right(label(p.x - 8.0))
                    } else {
                        label(p.x + 8.0)
                    });
                }
            }
        });
        let mut over = Frame::new(renderer, bounds.size());
        // The stretch shown in the graphs.
        let (a, b) = self.window;
        let shown: Vec<usize> = (0..l.x.len())
            .filter(|&i| l.distance.get(i).is_some_and(|d| *d >= a && *d <= b))
            .collect();
        if shown.len() > 1 && (b - a) < l.distance.last().copied().unwrap_or(0.0) * 0.98 {
            let path = Path::new(|p| {
                p.move_to(fit.point(l.x[shown[0]], l.y[shown[0]]));
                for &i in &shown[1..] {
                    p.line_to(fit.point(l.x[i], l.y[i]));
                }
            });
            over.stroke(
                &path,
                Stroke::default()
                    .with_color(paint::fade(t.foreground, 0.5))
                    .with_width(9.0),
            );
        }
        for (x, y) in self.notes.iter().filter_map(|m| l.at(*m)) {
            let p = fit.point(x, y);
            over.fill(&Path::circle(p, 7.5), t.background);
            over.stroke(
                &Path::circle(p, 6.0),
                Stroke::default()
                    .with_color(crate::palette::COLD)
                    .with_width(2.5),
            );
        }
        if let Some((x, y)) = self.cursor.and_then(|m| l.at(m)) {
            let p = fit.point(x, y);
            over.fill(&Path::circle(p, 6.0), t.background);
            over.fill(&Path::circle(p, 4.5), self.color);
        }
        vec![track, over.into_geometry()]
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_lap_slides_where_its_wheels_lock_or_spin() {
        let ch = |v: [f64; 4]| v.to_vec();
        let lap = vr_lab::Aligned {
            session: "s".into(),
            lap: 1,
            time_s: None,
            time: vec![0.0, 0.1, 0.2, 0.3],
            channels: [
                ("speed_kmh", ch([100.0; 4])),
                ("brake_pct", ch([50.0, 50.0, 0.0, 0.0])),
                ("throttle_pct", ch([0.0, 0.0, 100.0, 100.0])),
                ("lf_speed_kmh", ch([50.0, 100.0, 100.0, 100.0])),
                ("lr_speed_kmh", ch([100.0, 50.0, 100.0, 120.0])),
                ("rr_speed_kmh", ch([100.0, 100.0, 100.0, 120.0])),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
        };
        let g = [0.0, 10.0, 20.0, 30.0];
        assert_eq!(
            slides(&lap, &g),
            [
                ("前輪ロック", Some(vec![(0.0, 10.0)])),
                ("後輪ロック", Some(vec![(10.0, 20.0)])),
                ("空転", Some(vec![(30.0, 40.0)])),
            ]
        );
        let bare = vr_lab::Aligned {
            channels: Default::default(),
            ..lap
        };
        assert_eq!(slides(&bare, &g).map(|(_, r)| r), [None, None, None]);
    }

    #[test]
    fn a_stretch_counts_the_slides_inside_it() {
        let runs = [(0.0, 10.0), (15.0, 25.0), (40.0, 41.0)];
        assert_eq!(metres_in(&runs, 5.0, 20.0), 10.0);
        assert_eq!(metres_in(&runs, 10.0, 15.0), 0.0);
        assert_eq!(metres_in(&runs, 0.0, 100.0), 21.0);
        let kinds = [
            ("前輪ロック", Some(runs.to_vec())),
            ("後輪ロック", None),
            ("空転", Some(vec![(15.0, 20.0)])),
        ];
        assert_eq!(slid_in(&kinds, 5.0, 20.0), "前輪ロック 10 m · 空転 5 m");
        assert_eq!(slid_in(&kinds, 20.0, 30.0), "前輪ロック 5 m");
        assert_eq!(slid_in(&kinds, 15.0, 19.9), "");
        assert_eq!(slid_in(&kinds, 30.0, 40.0), "");
    }

    #[test]
    fn a_press_steps_to_the_next_slide_then_round() {
        let runs = [(10.0, 20.0), (50.0, 55.0)];
        // From the start of the lap, the first.
        assert_eq!(next_run(&runs, f64::NEG_INFINITY), Some((10.0, 20.0)));
        // From inside the first (where it is shown), the next.
        assert_eq!(next_run(&runs, 15.0), Some((50.0, 55.0)));
        // One starting just where the window is: not yet passed.
        assert_eq!(next_run(&runs, 49.0), Some((50.0, 55.0)));
        assert_eq!(next_run(&runs, 50.0), Some((10.0, 20.0)));
        // Past the last: round to the first.
        assert_eq!(next_run(&runs, 60.0), Some((10.0, 20.0)));
        assert_eq!(next_run(&[], 0.0), None);
    }

    #[test]
    fn a_change_up_reads_the_revs_before_and_where_they_land() {
        let grid = [0.0, 10.0, 20.0, 30.0, 40.0, 50.0];
        let rpm = [8000.0, 8400.0, 7200.0, 7000.0, 6900.0, 7300.0];
        // Changed at 20 m: 8400 before; the lowest up to 40 m is 6900.
        assert_eq!(change_revs(&grid, &rpm, 20.0), Some((8400.0, 6900.0)));
        // Within 20 m either side only: the peak at 10 m before a change
        // at 30 m (the revs fell first), 50 m after it not read.
        assert_eq!(change_revs(&grid, &rpm, 30.0), Some((8400.0, 6900.0)));
        // 0 m is 25 m before a change at 25 m: not read.
        let early = [9000.0, 8400.0, 7200.0, 7000.0, 6900.0, 7300.0];
        assert_eq!(change_revs(&grid, &early, 25.0), Some((8400.0, 6900.0)));
        assert_eq!(change_revs(&grid, &rpm, 60.0), None);
        assert_eq!(change_revs(&grid, &rpm[..2], 20.0), None);
        // Points 30 m apart: none within 20 m before, the point before the
        // change read; after, only the change's own point.
        let sparse = [10.0, 30.0, 60.0, 90.0, 120.0];
        let fall = [9000.0, 8000.0, 7000.0, 6500.0, 5000.0];
        assert_eq!(change_revs(&sparse, &fall, 60.0), Some((8000.0, 7000.0)));
    }

    #[test]
    fn a_step_says_where_it_stands_among_its_kind() {
        let runs = [(10.0, 20.0), (50.0, 75.0), (90.0, 91.0)];
        assert_eq!(
            step_label("空転", &runs, (50.0, 75.0)),
            "空転 3 回中 2 回目・25 m"
        );
        assert_eq!(
            change_label(2, &runs, (90.0, 91.0), Some((8468.4, 7057.0))),
            "2→3 速 3 回中 3 回目・8468→7057 rpm"
        );
        assert_eq!(
            change_label(4, &runs, (10.0, 20.0), None),
            "4→5 速 3 回中 1 回目"
        );
    }

    #[test]
    fn a_change_up_is_where_the_next_gear_begins() {
        let grid = [0.0, 10.0, 20.0, 30.0, 40.0, 50.0];
        let gears = [2.0, 3.0, 3.0, 2.0, 2.0, 3.0];
        assert_eq!(changes_up(&grid, &gears, 2), [(10.0, 10.0), (50.0, 50.0)]);
        // Down, or up two, or another gear: none.
        assert_eq!(changes_up(&grid, &gears, 3), []);
        assert_eq!(changes_up(&grid, &[2.0, 4.0], 2), []);
        // Shorter gears than grid: as far as both go.
        assert_eq!(changes_up(&grid, &[2.0, 3.0], 2), [(10.0, 10.0)]);
    }

    #[test]
    fn rows_that_hold_make_stretches_of_the_grid() {
        let g = [0.0, 2.0, 4.0, 6.0, 8.0];
        assert_eq!(
            runs(&g, &[true, true, false, true, false]),
            vec![(0.0, 4.0), (6.0, 8.0)]
        );
        // Held to the end: a step past the last row.
        assert_eq!(
            runs(&g, &[false, false, false, true, true]),
            vec![(6.0, 10.0)]
        );
        assert_eq!(runs(&g, &[false; 5]), vec![]);
        // Fewer rows than metres: only those.
        assert_eq!(runs(&g, &[false, true]), vec![(2.0, 4.0)]);
        assert_eq!(runs(&[], &[]), vec![]);
    }

    #[test]
    fn a_channel_is_painted_in_pieces_by_its_level() {
        let d = [0.0, 5.0, 10.0, 15.0, 20.0];
        let v = [0.0, 10.0, 20.0, 30.0, 40.0];
        // Pieces of 10 m: rows at their edges count in both.
        assert_eq!(
            painted(&d, &v, 10.0, None),
            vec![(0.0, 10.0, 0.25), (10.0, 20.0, 0.75)]
        );
        // The levels are from the lowest, wherever it is.
        let up = [10.0, 20.0, 30.0, 40.0, 50.0];
        assert_eq!(painted(&d, &up, 10.0, None), painted(&d, &v, 10.0, None));
        // Fixed ends: 0–80 halves the levels.
        assert_eq!(
            painted(&d, &v, 20.0, Some((0.0, 80.0))),
            vec![(0.0, 20.0, 0.25)]
        );
        // The last piece stops at the end.
        assert_eq!(painted(&d, &v, 15.0, None)[1], (15.0, 20.0, 0.875));
        // A piece with no value is left out.
        let gap = [0.0, 10.0, f64::NAN, f64::NAN, 40.0];
        assert_eq!(
            painted(&d, &gap, 5.0, None),
            vec![(0.0, 5.0, 0.125), (5.0, 10.0, 0.25), (15.0, 20.0, 1.0)]
        );
        // A lap read from 100 m: the pieces cover 100–120 m, no more.
        let late = d.map(|x| x + 100.0);
        assert_eq!(
            painted(&late, &v, 10.0, None),
            vec![(100.0, 110.0, 0.25), (110.0, 120.0, 0.75)]
        );
        assert!(painted(&d, &[1.0; 5], 10.0, None).is_empty());
        assert!(painted(&[], &[], 10.0, None).is_empty());
        assert!(painted(&d, &v, 0.0, None).is_empty());
    }

    use super::*;

    fn square() -> Line {
        Line {
            distance: vec![0.0, 100.0, 200.0, 300.0],
            x: vec![0.0, 100.0, 100.0, 0.0],
            y: vec![0.0, 0.0, 100.0, 100.0],
        }
    }

    #[test]
    fn a_point_of_the_line_is_found_by_distance_and_back() {
        let l = square();
        assert_eq!(l.at(150.0), Some((100.0, 100.0)));
        assert_eq!(l.at(1e9), Some((0.0, 100.0)));
        assert_eq!(l.nearest(90.0, 95.0), Some(200.0));
        assert!(Line::default().at(0.0).is_none());
    }

    #[test]
    fn the_track_fits_the_canvas_north_up() {
        let l = square();
        let b = Rectangle::new(Point::ORIGIN, iced::Size::new(240.0, 140.0));
        let f = Fit::new(&l, b, 20.0).unwrap();
        // 100 m in 100 px of height: the narrower side decides.
        assert_eq!(f.point(0.0, 100.0), Point::new(70.0, 20.0));
        assert_eq!(f.point(100.0, 0.0), Point::new(170.0, 120.0));
        let (x, y) = f.metres(Point::new(170.0, 120.0));
        assert!((x - 100.0).abs() < 1e-9 && y.abs() < 1e-9);
    }

    #[test]
    fn a_line_needs_two_points_and_finds_the_first_at_or_after() {
        let l = square();
        assert_eq!(l.at(100.0), Some((100.0, 0.0)));
        assert_eq!(l.at(99.0), Some((100.0, 0.0)));
        let two = Line {
            distance: vec![0.0, 1.0],
            x: vec![0.0, 1.0],
            y: vec![0.0, 0.0],
        };
        assert!(!two.is_empty());
        let one = Line {
            distance: vec![0.0],
            x: vec![0.0],
            y: vec![0.0],
        };
        assert!(one.is_empty());
        assert_eq!(l.nearest(10.0, 90.0), Some(300.0));
        assert_eq!(l.nearest(95.0, 10.0), Some(100.0));
        // On the line between two corners, the nearer one.
        assert_eq!(l.nearest(70.0, 0.0), Some(100.0));
        assert_eq!(Line::default().nearest(0.0, 0.0), None);
    }

    #[test]
    fn a_small_track_is_drawn_larger() {
        // 100 m in 200 px: two pixels a metre.
        let b = Rectangle::new(Point::ORIGIN, iced::Size::new(240.0, 240.0));
        let f = Fit::new(&square(), b, 20.0).unwrap();
        assert_eq!(f.point(0.0, 100.0), Point::new(20.0, 20.0));
        assert_eq!(f.point(100.0, 0.0), Point::new(220.0, 220.0));
        assert_eq!(f.metres(Point::new(220.0, 20.0)), (100.0, 100.0));
        assert_eq!(f.metres(Point::new(70.0, 170.0)), (25.0, 25.0));
    }

    #[test]
    fn a_track_away_from_the_origin_fits_around_its_middle() {
        // 200 m east-west, 50 m north-south, around (1100, 2025).
        let l = Line {
            distance: vec![0.0, 1.0, 2.0],
            x: vec![1000.0, 1200.0, 1100.0],
            y: vec![2000.0, 2050.0, 2025.0],
        };
        let b = Rectangle::new(Point::ORIGIN, iced::Size::new(240.0, 140.0));
        let f = Fit::new(&l, b, 20.0).unwrap();
        // 200 m in 200 px of width: the wider side decides here.
        assert_eq!(f.point(1100.0, 2025.0), Point::new(120.0, 70.0));
        assert_eq!(f.point(1000.0, 2000.0), Point::new(20.0, 95.0));
        assert_eq!(f.point(1200.0, 2050.0), Point::new(220.0, 45.0));
        let (x, y) = f.metres(Point::new(220.0, 45.0));
        assert!((x - 1200.0).abs() < 1e-9 && (y - 2050.0).abs() < 1e-9);
        assert!(Fit::new(&Line::default(), b, 20.0).is_none());
    }

    #[test]
    fn a_click_picks_the_nearest_point_of_the_line() {
        let l = square();
        let cache = Cache::new();
        let map = Map {
            line: &l,
            window: (0.0, 300.0),
            cursor: None,
            color: Color::WHITE,
            labels: &[],
            stretches: std::borrow::Cow::Borrowed(&[]),
            stretch_width: 3.0,
            notes: Default::default(),
            cache: &cache,
            on_pick: Box::new(|m| m),
        };
        let b = Rectangle::new(Point::new(10.0, 10.0), iced::Size::new(240.0, 140.0));
        let press = canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left));
        // (70, 20) in the canvas is the north-west corner: 300 m.
        let at = mouse::Cursor::Available(Point::new(80.0, 30.0));
        let (m, _, status) = canvas::Program::update(&map, &mut (), &press, b, at)
            .unwrap()
            .into_inner();
        assert_eq!(m, Some(300.0));
        assert_eq!(status, iced::event::Status::Captured);
        let away = mouse::Cursor::Available(Point::new(0.0, 0.0));
        assert!(canvas::Program::update(&map, &mut (), &press, b, away).is_none());
        let moved = canvas::Event::Mouse(mouse::Event::CursorMoved {
            position: Point::new(80.0, 30.0),
        });
        assert!(canvas::Program::update(&map, &mut (), &moved, b, at).is_none());
    }
}
