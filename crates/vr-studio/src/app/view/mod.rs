//! How the studio looks: layout and styling only. What it shows is worked
//! out in the parent module and tested there; the look is reviewed with
//! `cargo run -p vr-studio --example screens`.

use super::*;
use crate::graph;
use crate::scatter::Scatter;
use shadcn_iced::input_group::{group_icon_button, input_group};

mod ai;
mod corner;
mod graphs;
mod library;
mod race;
mod setup;
mod sheet;

use self::{ai::*, corner::*, graphs::*, setup::*, sheet::*};

impl App {
    pub fn view(&self) -> Element<'_, Message> {
        match (&self.library, &self.record, self.screen) {
            (None, _, _) => container(text("読み込み中…").style(muted))
                .center(Fill)
                .into(),
            (_, Some(r), Screen::Analysis) => self.session(r),
            (_, None, Screen::Analysis) if self.opening.is_some() => {
                container(row![spinner(), text("開いています…").style(muted)].spacing(8))
                    .center(Fill)
                    .into()
            }
            _ => self.library_view(),
        }
    }

    fn middle(&self) -> Element<'_, Message> {
        match self.mode {
            Mode::Board => self.dashboard(),
            Mode::Graphs => self.graphs(),
            Mode::Sheet => self.sheet_view(),
            Mode::Scatter => self.scatter_view(),
            Mode::Brakes => self.brakes_view(),
            Mode::Race => self.race_view(),
            Mode::Setup => self.setup_view(),
        }
    }
}

/// A number in as few characters as tell it: `273`, `89`, `-0.1`.
fn short0(v: f64) -> String {
    if v.abs() >= 10.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    }
}

fn muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(shadcn_iced::tokens(theme).palette.muted_foreground),
    }
}

/// A few words under a table, and how to read it all one hover away.
pub(super) fn read_as<'a>(
    short: impl Into<String>,
    long: impl Into<String>,
) -> Element<'a, Message> {
    tooltip(
        row![
            lucide::INFO.sized(12).style(muted),
            text(short.into()).size(style::text::XS).style(muted),
        ]
        .spacing(4)
        .align_y(Center),
        long.into(),
    )
    .into()
}

/// A legend's entry: a short line in the series' color, then its name.
pub(super) fn swatch<'a>(color: Color, name: &'a str) -> Element<'a, Message> {
    key(color, name, (12.0, 2.0, 0.0))
}

/// A legend's dot: what a chart draws as points.
pub(super) fn dot<'a>(color: Color, name: &'a str) -> Element<'a, Message> {
    key(color, name, (6.0, 6.0, 3.0))
}

fn key<'a>(color: Color, name: &'a str, (w, h, round): (f32, f32, f32)) -> Element<'a, Message> {
    row![
        container(Space::new().width(w).height(h)).style(move |_: &Theme| container::Style {
            background: Some(color.into()),
            border: iced::border::rounded(round),
            ..Default::default()
        }),
        text(name).size(style::text::XS).style(muted),
    ]
    .spacing(6)
    .align_y(Center)
    .into()
}
