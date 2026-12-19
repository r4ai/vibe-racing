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
pub(super) mod library;
mod race;
mod setup;
mod sheet;

use self::{ai::*, corner::*, graphs::*, setup::*, sheet::*};

impl App {
    /// The box to go anywhere by name, over the screen dimmed: what is
    /// typed, then where it can go, Enter for the first.
    fn find_view<'a>(&'a self, q: &'a str) -> Element<'a, Message> {
        let hits = self.hits(q);
        let mut list = iced::widget::column![].spacing(2);
        for (i, h) in hits.into_iter().enumerate() {
            list = list.push(
                iced::widget::button(
                    row![
                        text(h.label).size(scale::BODY).width(Fill),
                        text(h.kind).size(scale::NOTE).style(muted),
                    ]
                    .align_y(Center),
                )
                .padding([4, 8])
                .width(Fill)
                .style(move |theme: &Theme, status| {
                    let t = shadcn_iced::tokens(theme).palette;
                    let lit = i == 0
                        || matches!(
                            status,
                            iced::widget::button::Status::Hovered
                                | iced::widget::button::Status::Pressed
                        );
                    iced::widget::button::Style {
                        background: lit.then(|| t.accent.into()),
                        text_color: t.foreground,
                        border: iced::border::rounded(4),
                        ..Default::default()
                    }
                })
                .on_press(Message::FindGo(i)),
            );
        }
        let card = container(
            iced::widget::column![
                input("タブ・周・区間・チャンネル・パネル、または AI への質問", q)
                    .id(FIND_INPUT)
                    .on_input(|t| Message::Find(Some(t)))
                    .on_submit(Message::FindGo(0)),
                list,
            ]
            .spacing(8),
        )
        .padding(8)
        .width(560)
        .style(|theme: &Theme| {
            let t = shadcn_iced::tokens(theme).palette;
            container::Style {
                background: Some(t.popover.into()),
                border: iced::border::rounded(8).color(t.border).width(1),
                ..Default::default()
            }
        });
        iced::widget::mouse_area(
            container(iced::widget::mouse_area(card).on_press(Message::FindGo(usize::MAX)))
                .center_x(Fill)
                .padding(iced::Padding::new(0.0).top(80))
                .height(Fill)
                .style(|_: &Theme| container::Style {
                    background: Some(Color::from_rgba(0.0, 0.0, 0.0, 0.5).into()),
                    ..Default::default()
                }),
        )
        .on_press(Message::Find(None))
        .into()
    }

    pub fn view(&self) -> Element<'_, Message> {
        let page = self.page();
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

/// When a session began, in the computer's own time zone, to the minute:
/// `2026-12-11 23:40`.
pub(super) fn local_time(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms).single().map_or_else(
        || vr_engine::fmt_utc(ms),
        |t| t.format("%Y-%m-%d %H:%M").to_string(),
    )
}

/// When a run began, short: `12/11 23:40`.
pub(crate) fn short_time(ms: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms).single().map_or_else(
        || vr_engine::fmt_utc(ms),
        |t| t.format("%m/%d %H:%M").to_string(),
    )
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
