//! A corner's lines from above and each lap's distance from the
//! reference's line along it. Drawing only: what is drawn is worked out
//! and tested in `vr_lab::line`.

use crate::paint;
use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path, Stroke};
use iced::{Color, Point, Rectangle, Renderer, Theme};

const PAD: f32 = 16.0;

/// The laps' lines through a corner, laid on the reference's, from above:
/// where each starts to turn (a ring) and its tightest point (a dot).
pub struct Lines<'a> {
    pub drawn: &'a [(Vec<f64>, Vec<f64>)],
    /// Per lap: turn-in and apex on its line.
    pub marks: Vec<[Option<(f64, f64)>; 2]>,
    pub colors: &'a [Color],
}

fn finite(p: &(&f64, &f64)) -> bool {
    p.0.is_finite() && p.1.is_finite()
}

impl<Message> canvas::Program<Message> for Lines<'_> {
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
        let mut f = Frame::new(renderer, bounds.size());
        let (mut x0, mut x1, mut y0, mut y1) = (f64::MAX, f64::MIN, f64::MAX, f64::MIN);
        for (x, y) in self
            .drawn
            .iter()
            .flat_map(|(x, y)| x.iter().zip(y))
            .filter(finite)
        {
            x0 = x0.min(*x);
            x1 = x1.max(*x);
            y0 = y0.min(*y);
            y1 = y1.max(*y);
        }
        if x0 > x1 {
            return vec![f.into_geometry()];
        }
        let w = f64::from((bounds.width - 2.0 * PAD).max(1.0));
        let h = f64::from((bounds.height - 2.0 * PAD).max(1.0));
        let scale = (w / (x1 - x0).max(1.0)).min(h / (y1 - y0).max(1.0));
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        let at = |x: f64, y: f64| {
            Point::new(
                bounds.width / 2.0 + ((x - cx) * scale) as f32,
                bounds.height / 2.0 - ((y - cy) * scale) as f32,
            )
        };
        let color = |i: usize| {
            self.colors
                .get(i % self.colors.len().max(1))
                .copied()
                .unwrap_or(t.foreground)
        };
        // The reference on top: the others are read against it.
        for (i, (x, y)) in self.drawn.iter().enumerate().rev() {
            let pts: Vec<Point> = x
                .iter()
                .zip(y)
                .filter(finite)
                .map(|(x, y)| at(*x, *y))
                .collect();
            if pts.len() < 2 {
                continue;
            }
            let line = Path::new(|p| {
                p.move_to(pts[0]);
                for q in &pts[1..] {
                    p.line_to(*q);
                }
            });
            f.stroke(
                &line,
                Stroke::default()
                    .with_color(color(i))
                    .with_width(if i == 0 { 2.5 } else { 1.5 }),
            );
            if i == 0 {
                // Which way the car goes: a word at the start.
                f.fill_text(paint::middle(paint::text(
                    "入口",
                    Point::new(pts[0].x + 6.0, pts[0].y),
                    t.muted_foreground,
                    crate::scale::TICK,
                )));
            }
        }
        for (i, [turn_in, apex]) in self.marks.iter().enumerate() {
            if let Some((x, y)) = turn_in {
                f.stroke(
                    &Path::circle(at(*x, *y), 4.5),
                    Stroke::default().with_color(color(i)).with_width(1.5),
                );
            }
            if let Some((x, y)) = apex {
                f.fill(&Path::circle(at(*x, *y), 3.5), color(i));
            }
        }
        vec![f.into_geometry()]
    }
}

/// Each lap's metres inside the reference's line (up) along the corner,
/// with the reference's turn-in and apex marked.
pub struct Offsets<'a> {
    pub grid: &'a [f64],
    pub inside: &'a [Vec<f64>],
    pub colors: &'a [Color],
    /// The reference's turn-in and apex, metres.
    pub marks: [Option<f64>; 2],
}

impl<Message> canvas::Program<Message> for Offsets<'_> {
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
        let mut f = Frame::new(renderer, bounds.size());
        let (Some(&a), Some(&b)) = (self.grid.first(), self.grid.last()) else {
            return vec![f.into_geometry()];
        };
        if b <= a {
            return vec![f.into_geometry()];
        }
        // At least a metre either way, so that noise does not look large.
        let top = self
            .inside
            .iter()
            .flatten()
            .filter(|v| v.is_finite())
            .fold(1.0_f64, |m, v| m.max(v.abs()))
            .ceil();
        let (left, right, up, down) = (44.0, 8.0, 8.0, 18.0);
        let (w, h) = (
            (bounds.width - left - right).max(1.0),
            (bounds.height - up - down).max(1.0),
        );
        let at = |m: f64, v: f64| {
            Point::new(
                left + ((m - a) / (b - a)) as f32 * w,
                up + h / 2.0 - (v / top) as f32 * h / 2.0,
            )
        };
        let faint = paint::fade(t.foreground, 0.12);
        let label = |f: &mut Frame, s: String, p: Point| {
            f.fill_text(paint::middle(paint::right(paint::text(
                s,
                p,
                t.muted_foreground,
                crate::scale::TICK,
            ))));
        };
        for v in [top, 0.0, -top] {
            let p = at(a, v);
            f.stroke(
                &Path::line(p, Point::new(left + w, p.y)),
                Stroke::default()
                    .with_color(if v == 0.0 {
                        paint::fade(t.foreground, 0.3)
                    } else {
                        faint
                    })
                    .with_width(1.0),
            );
            label(
                &mut f,
                format!("{} m", crate::num::signed_to(v, 0)),
                Point::new(left - 6.0, p.y),
            );
        }
        f.fill_text(paint::text(
            "内側",
            Point::new(left + 4.0, up),
            t.muted_foreground,
            crate::scale::TICK,
        ));
        f.fill_text(paint::text(
            "外側",
            Point::new(left + 4.0, up + h - 14.0),
            t.muted_foreground,
            crate::scale::TICK,
        ));
        for (m, word) in self.marks.iter().zip(["切り始め", "頂点"]) {
            if let Some(m) = m.filter(|m| *m >= a && *m <= b) {
                let p = at(m, 0.0);
                f.stroke(
                    &Path::line(Point::new(p.x, up), Point::new(p.x, up + h)),
                    paint::dashed(Stroke::default().with_color(paint::fade(t.foreground, 0.35))),
                );
                f.fill_text(paint::centred(paint::text(
                    word,
                    Point::new(p.x, up + h + 3.0),
                    t.muted_foreground,
                    crate::scale::TICK,
                )));
            }
        }
        for (i, v) in self.inside.iter().enumerate().skip(1).rev() {
            let color = self
                .colors
                .get(i % self.colors.len().max(1))
                .copied()
                .unwrap_or(t.foreground);
            let mut path = canvas::path::Builder::new();
            let mut on = false;
            for (m, v) in self.grid.iter().zip(v) {
                if v.is_finite() {
                    let p = at(*m, v.clamp(-top, top));
                    if on {
                        path.line_to(p);
                    } else {
                        path.move_to(p);
                    }
                    on = true;
                } else {
                    on = false;
                }
            }
            f.stroke(
                &path.build(),
                Stroke::default().with_color(color).with_width(1.5),
            );
        }
        vec![f.into_geometry()]
    }
}
