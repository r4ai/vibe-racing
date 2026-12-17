//! The dashboard as panes: the board's layout handed to iced's pane grid,
//! and what the user drags there written back to the board, so the agent
//! and the next start see the same arrangement.

use iced::Task;
use iced::widget::pane_grid::{self, Configuration};
use vr_lab::layout::{Axis, Layout};

use super::{App, Message};

/// The board's layout as the pane grid is made from.
pub fn configuration(l: &Layout) -> Configuration<String> {
    match l {
        Layout::Panel(id) => Configuration::Pane(id.clone()),
        Layout::Split { axis, ratio, a, b } => Configuration::Split {
            axis: match axis {
                Axis::Row => pane_grid::Axis::Vertical,
                Axis::Column => pane_grid::Axis::Horizontal,
            },
            ratio: *ratio,
            a: Box::new(configuration(a)),
            b: Box::new(configuration(b)),
        },
    }
}

/// The pane grid as it stands, as the board keeps it.
pub fn layout(state: &pane_grid::State<String>) -> Option<Layout> {
    fn of(n: &pane_grid::Node, state: &pane_grid::State<String>) -> Option<Layout> {
        match n {
            pane_grid::Node::Pane(p) => state.get(*p).cloned().map(Layout::Panel),
            pane_grid::Node::Split {
                axis, ratio, a, b, ..
            } => Some(Layout::Split {
                axis: match axis {
                    pane_grid::Axis::Vertical => Axis::Row,
                    pane_grid::Axis::Horizontal => Axis::Column,
                },
                ratio: *ratio,
                a: Box::new(of(a, state)?),
                b: Box::new(of(b, state)?),
            }),
        }
    }
    of(state.layout(), state)
}

impl App {
    /// The panes made again where the board's layout moved away from them:
    /// an answer, an undo or another session.
    pub(super) fn sync_dash(&mut self) {
        let want = self.coach.board.layout.as_ref();
        let have = self.dash.as_ref().and_then(layout);
        if want != have.as_ref() {
            self.dash = want.map(|l| pane_grid::State::with_configuration(configuration(l)));
        }
    }

    /// The panes as dragged, onto the board, kept.
    fn dash_moved(&mut self) {
        if let Some(l) = self.dash.as_ref().and_then(layout) {
            self.coach.board.layout = Some(l);
            self.keep_board();
        }
    }

    pub(super) fn dash_drag(&mut self, e: pane_grid::DragEvent) -> Task<Message> {
        if let (pane_grid::DragEvent::Dropped { pane, target }, Some(d)) = (e, self.dash.as_mut()) {
            self.coach.before.push(self.coach.board.clone());
            d.drop(pane, target);
            self.dash_moved();
        }
        Task::none()
    }

    pub(super) fn dash_resize(&mut self, e: pane_grid::ResizeEvent) {
        if let Some(d) = self.dash.as_mut() {
            d.resize(e.split, e.ratio);
            self.dash_moved();
        }
    }

    pub(super) fn add_panel(&mut self, r: vr_lab::board::Ready) -> Task<Message> {
        self.remember();
        self.coach.board.add(r);
        self.keep_board();
        self.refresh_panels()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_board_and_the_panes_say_the_same() {
        let l = vr_lab::board::starter().layout.unwrap();
        let state = pane_grid::State::with_configuration(configuration(&l));
        assert_eq!(state.len(), 5);
        assert_eq!(layout(&state), Some(l));
    }
}
