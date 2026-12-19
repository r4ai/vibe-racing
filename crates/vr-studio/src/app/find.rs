//! Go anywhere by name (Ctrl+K): a tab, a lap, a corner, a channel, a
//! panel for the dashboard, or a question for the AI. What a logger's
//! software reaches through menus and worksheets, one box away.

use iced::Task;
use vr_lab::board::Ready;

use super::{App, Message, Mode};
use vr_engine::render::fmt_lap;

/// Where a hit takes the user.
#[derive(Debug, Clone, PartialEq)]
pub enum Go {
    Tab(Mode),
    /// Puts the lap in the comparison, or takes it out.
    Lap(i32),
    /// The stretch of the graphs, by its index.
    Stretch(usize),
    Channel(String),
    Panel(Ready),
    Ask(String),
}

/// A line of the list: what it says, what kind of thing it is, where to.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub label: String,
    pub kind: &'static str,
    pub go: Go,
}

/// The displayed results stay mounted through the dialog's exit animation.
/// Select from this snapshot even if more telemetry arrived since typing.
#[derive(Default)]
pub(super) struct Menu {
    pub open: bool,
    pub query: String,
    pub hits: Vec<Hit>,
}

/// How many lines the list shows.
pub const SHOWN: usize = 8;

/// Whether `label` has every word of `query`, case left aside.
fn matches(label: &str, query: &str) -> bool {
    let label = label.to_lowercase();
    query
        .to_lowercase()
        .split_whitespace()
        .all(|w| label.contains(w))
}

impl App {
    /// What `query` names, the tabs and laps first, then corners, panels
    /// and channels; asking the AI last, when there is anything to ask.
    pub fn hits(&self, query: &str) -> Vec<Hit> {
        let q = query.trim();
        let mut out = Vec::new();
        for m in Mode::ALL {
            out.push(Hit {
                label: m.label().into(),
                kind: "タブ",
                go: Go::Tab(m),
            });
        }
        for l in &self.laps {
            let shown = self.picked.iter().any(|k| k.lap == l.lap);
            out.push(Hit {
                label: format!("L{} {}", l.lap, l.time_s.map_or("--".into(), fmt_lap)),
                kind: if shown {
                    "比較から外す"
                } else {
                    "比較に追加"
                },
                go: Go::Lap(l.lap),
            });
        }
        if let Some(v) = &self.view {
            for (i, r) in v.rows.iter().enumerate() {
                out.push(Hit {
                    label: r.segment.name.clone(),
                    kind: "区間",
                    go: Go::Stretch(i),
                });
            }
        }
        for r in Ready::ALL {
            out.push(Hit {
                label: r.title().into(),
                kind: "パネル",
                go: Go::Panel(r),
            });
        }
        for c in vr_lab::channels::all() {
            out.push(Hit {
                label: format!("{} {}", c.label, c.key),
                kind: "チャンネル",
                go: Go::Channel(c.key.clone()),
            });
        }
        out.retain(|h| q.is_empty() || matches(&h.label, q));
        // A name typed whole comes before the names it begins.
        let whole = |h: &Hit| h.label.to_lowercase() != q.to_lowercase();
        out.sort_by_key(whole);
        out.truncate(SHOWN - usize::from(!q.is_empty()));
        if !q.is_empty() {
            out.push(Hit {
                label: q.to_string(),
                kind: "AI に聞く",
                go: Go::Ask(q.to_string()),
            });
        }
        out
    }

    /// Goes where the hit says, and closes the box.
    pub(super) fn go(&mut self, go: Go) -> Task<Message> {
        self.find.open = false;
        match go {
            Go::Tab(m) => self.update(Message::Mode(m)),
            Go::Lap(n) => {
                let t = self.update(Message::Toggle(n));
                if !self.mode.beside() {
                    self.mode = Mode::Graphs;
                }
                t
            }
            Go::Stretch(i) => {
                self.mode = Mode::Graphs;
                self.update(Message::Segment(i))
            }
            Go::Channel(key) => {
                self.mode = Mode::Graphs;
                self.update(Message::AddChannel(key))
            }
            Go::Panel(r) => {
                self.mode = Mode::Board;
                self.update(Message::AddPanel(r))
            }
            Go::Ask(q) => self.update(Message::AskAbout(q)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_found_whatever_the_case() {
        assert!(matches("速度 speed_kmh", "SPEED"));
        assert!(matches("左前 タイヤ温度 lf_temp_m_c", "タイヤ 左前"));
        assert!(!matches("速度 speed_kmh", "speed brake"));
        assert!(matches("anything", "  "));
    }
}
