//! The stretch of the lap in view: stepping, zooming and panning it, and
//! the figures of the laps inside it.

use super::*;

impl App {
    /// The window on the reference lap's next slide of `kind`, with some
    /// of the way in and out; from the whole lap, its first.
    pub(super) fn next_slide(&mut self, kind: usize) {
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
    pub(super) fn step_from(&self) -> f64 {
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
    pub(super) fn next_change(&mut self, gear: i8) -> Task<Message> {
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

    pub(super) fn set_window(&mut self, a: f64, b: f64) {
        let len = self.length();
        let span = (b - a).clamp(20.0, len);
        let a = a.clamp(0.0, (len - span).max(0.0));
        self.window = (a, a + span);
        self.graph_cache.clear();
        self.scatter_cache.clear();
    }

    pub(super) fn nav(&mut self, nav: Nav) -> Task<Message> {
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

    pub(super) fn zoom(&mut self, at: f64, factor: f64) {
        let (a, b) = self.window;
        self.set_window(at - (at - a) * factor, at + (b - at) * factor);
    }

    pub(super) fn pan(&mut self, dm: f64) {
        let (a, b) = self.window;
        self.set_window(a + dm, b + dm);
    }

    pub(super) fn reset(&mut self) {
        let len = self.length();
        self.window = (0.0, len);
        self.graph_cache.clear();
        self.scatter_cache.clear();
    }

    /// The grid rows in the window.
    pub(super) fn window_rows(&self, v: &View) -> std::ops::Range<usize> {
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
}
