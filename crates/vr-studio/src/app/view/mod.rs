//! How the studio looks: layout and styling only. What it shows is worked
//! out in the parent module and tested there; the look is reviewed with
//! `cargo run -p vr-studio --example screens`.

use super::*;
use crate::graph;
use crate::scatter::Scatter;
use shadcn_iced::input_group::{group_icon_button, input_group};

mod ai;
mod controls;
mod corner;
mod graphs;
mod library;
mod race;
mod session;
mod setup;
mod sheet;

use self::{ai::*, corner::*, graphs::*, setup::*, sheet::*};

impl App {
    pub(super) fn find_dialog<'a>(&'a self, page: Element<'a, Message>) -> Element<'a, Message> {
        use shadcn_iced::command::{command, item};

        let mut panel = dialog(page, self.find.open)
            .title("探す")
            .width(560.0)
            .padding(12.0)
            .on_close(Message::Find(None));
        if !self.find.hits.is_empty() {
            let q = &self.find.query;
            let items = self.find.hits.iter().enumerate().map(|(i, hit)| {
                // Studio already matched individual words in any order.
                // Keep those hits through Command's substring filter.
                item(&hit.label)
                    .keywords([q])
                    .shortcut(hit.kind)
                    .on_select(Message::FindGo(i))
            });
            panel = panel.content(
                command(q, |s| Message::Find(Some(s)))
                    .placeholder("タブ・周・区間・チャンネル・パネル、または AI への質問")
                    .items(items)
                    .bordered(false),
            );
        }
        panel.into()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let page = tab_order(self.page()).into();
        match self.drop {
            None => page,
            Some(d) => iced::widget::stack![page, drop_view(d)].into(),
        }
    }

    fn page(&self) -> Element<'_, Message> {
        match (&self.library, &self.record, self.screen) {
            (_, _, Screen::Controls) => self.controls_view(),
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

/// Over everything while a file is held over the window or read: what
/// letting go does.
fn drop_view<'a>(d: super::Dropping) -> Element<'a, Message> {
    let line: Element<'a, Message> = match d {
        super::Dropping::Over => row![
            lucide::FILE_DOWN.sized(20),
            text("離すと取り込みます（MoTeC の .ld・iRacing の .ibt）").size(scale::TITLE),
        ]
        .spacing(8)
        .align_y(Center)
        .into(),
        super::Dropping::Taking => row![spinner(), text("取り込んでいます…").size(scale::TITLE)]
            .spacing(8)
            .align_y(Center)
            .into(),
    };
    container(line)
        .center(Fill)
        .style(|_: &Theme| container::Style {
            background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.6).into()),
            ..Default::default()
        })
        .into()
}

/// A number in as few characters as tell it: `273`, `89`, `-0.1`.
fn short0(v: f64) -> String {
    let s = if v.abs() >= 10.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
    };
    // A value that rounds to nothing has no sign.
    match s.strip_prefix('-') {
        Some(rest) if rest.chars().all(|c| c == '0' || c == '.') => rest.to_string(),
        _ => s,
    }
}

/// The order of a list of stretches, by loss or along the track: an icon
/// beside the words, so it reads as a control and not a heading.
fn sort_button<'a>(by_loss: bool) -> Element<'a, Message> {
    button::Button::new(
        row![
            if by_loss {
                lucide::ARROW_DOWN_WIDE_NARROW
            } else {
                lucide::ARROW_DOWN_NARROW_WIDE
            }
            .sized(14),
            text(if by_loss { "ロス順" } else { "コース順" })
                .size(scale::NOTE)
                .wrapping(iced::widget::text::Wrapping::None),
        ]
        .spacing(4)
        .align_y(Center),
    )
    .variant(Variant::Ghost)
    .size(button::Size::Sm)
    .on_press(Message::ByLoss(!by_loss))
    .into()
}

/// A table's column name: small, quiet, set right over its figures.
fn head_cell<'a>(t: impl text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(t)
        .size(scale::NOTE)
        .style(muted)
        .width(Fill)
        .align_x(iced::alignment::Horizontal::Right)
}

/// A figure in a table: in the body size, digits lined up, set right.
fn num_cell<'a>(t: impl text::IntoFragment<'a>) -> iced::widget::Text<'a> {
    text(t)
        .size(scale::BODY)
        .font(font::mono())
        .width(Fill)
        .align_x(iced::alignment::Horizontal::Right)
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
            text(short.into()).size(scale::NOTE).style(muted),
        ]
        .spacing(4)
        .align_y(Center),
        long.into(),
    )
    .into()
}

/// A legend's entry: a short line in the series' color, then its name.
pub(super) fn swatch<'a>(color: Color, name: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    key(color, name, (12.0, 2.0, 0.0))
}

/// A legend's entry for a dashed line: two short dashes, then its name.
pub(super) fn dashed_swatch<'a>(color: Color, name: &'a str) -> Element<'a, Message> {
    let dash = move || {
        container(Space::new().width(5).height(2)).style(move |_: &Theme| container::Style {
            background: Some(color.into()),
            ..Default::default()
        })
    };
    row![
        row![dash(), dash()].spacing(2),
        text(name).size(scale::NOTE).style(muted)
    ]
    .spacing(8)
    .align_y(Center)
    .into()
}

/// A legend's dot: what a chart draws as points.
pub(super) fn dot<'a>(color: Color, name: &'a str) -> Element<'a, Message> {
    key(color, name, (6.0, 6.0, 3.0))
}

fn key<'a>(
    color: Color,
    name: impl text::IntoFragment<'a>,
    (w, h, round): (f32, f32, f32),
) -> Element<'a, Message> {
    row![
        container(Space::new().width(w).height(h)).style(move |_: &Theme| container::Style {
            background: Some(color.into()),
            border: iced::border::rounded(round),
            ..Default::default()
        }),
        text(name).size(scale::NOTE).style(muted),
    ]
    .spacing(8)
    .align_y(Center)
    .into()
}
