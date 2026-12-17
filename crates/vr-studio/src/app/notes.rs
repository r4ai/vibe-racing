//! What the driver said and the targets set for the next run: kept with
//! the session, placed on the corners and measured against the laps.

use super::*;

impl App {
    pub(super) fn add_note(&mut self) {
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

    pub(super) fn keep_notes(&mut self) {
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

    pub(super) fn load_notes(&mut self, session: &str) -> Vec<vr_lab::notes::Note> {
        vr_lab::notes::load(self.store.dir(), session).unwrap_or_else(|e| {
            self.error = Some(e);
            Vec::new()
        })
    }

    pub(super) fn load_targets(&mut self, session: &str) -> Vec<String> {
        vr_lab::targets::load(self.store.dir(), session).unwrap_or_else(|e| {
            self.error = Some(e);
            Vec::new()
        })
    }

    pub(super) fn keep_targets(&mut self) {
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
}
