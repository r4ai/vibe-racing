//! The button-assignment screen: every action and axis on one table, what
//! each game has, and beside it what a write would do to each game.

use super::*;
use crate::app::controls::{self, Control, Controls, Mark, Msg, Tone, short};
use iced::widget::column;
use vr_bind::{Axis, GROUPS, Game};

/// The width of a game's mark on the table.
const MARK: f32 = 40.0;
/// Height of a row, so rows with and without a clear button line up.
const ROW: f32 = 36.0;
/// The width of the table's name column, and the least and most its input
/// column takes (it gives way on a narrow window).
const NAME: f32 = 160.0;
const VALUE: (f32, f32) = (160.0, 300.0);
/// The least and most the side column takes.
const SIDE: (f32, f32) = (340.0, 520.0);
/// The widest the screen's content grows; past it, it stays centred.
const WIDEST: f32 = 1600.0;
/// The width of a change's name in the side column.
const CHANGE: f32 = 150.0;
/// The table's padding and the scroll bar, beside its columns.
const TABLE_EDGES: f32 = 64.0;

/// The widths of the side column and the input column in a window `width`
/// wide.
fn widths(width: f32) -> (f32, f32, f32) {
    let content = width.min(WIDEST);
    let side = (content * 0.36).clamp(SIDE.0, SIDE.1);
    let value = (content - side - NAME - MARK * 5.0 - TABLE_EDGES).clamp(VALUE.0, VALUE.1);
    // Shrink to what the columns take, so a wide window shows no gap
    // between the table and the side panel.
    let used = (NAME + value + MARK * 5.0 + TABLE_EDGES + side).min(width);
    (used, side, value)
}

/// A game's mark for a row: there and as the profile says, changed by the
/// next write (amber), set by hand (hollow), or not in the game.
fn mark_view<'a>(m: Mark) -> Element<'a, Message> {
    let glyph = match m {
        Mark::Absent => "·",
        Mark::ByHand => "○",
        Mark::Same | Mark::Changes => "●",
    };
    container(text(glyph).size(scale::NOTE).style(move |theme: &Theme| {
        let t = shadcn_iced::tokens(theme).palette;
        text::Style {
            color: Some(match m {
                Mark::Absent => t.border,
                Mark::ByHand => t.muted_foreground,
                Mark::Same => t.foreground,
                Mark::Changes => palette::MARK,
            }),
        }
    }))
    .width(MARK)
    .center_x(MARK)
    .into()
}

fn msg(m: Msg) -> Message {
    Message::Controls(m)
}

fn tone_style(tone: Tone) -> impl Fn(&Theme) -> text::Style {
    move |theme: &Theme| {
        let t = shadcn_iced::tokens(theme).palette;
        text::Style {
            color: Some(match tone {
                Tone::Quiet => t.muted_foreground,
                Tone::Pending => palette::MARK,
                Tone::Wrong => t.destructive,
            }),
        }
    }
}

impl App {
    pub(super) fn controls_view(&self) -> Element<'_, Message> {
        let Some(c) = &self.controls else {
            return container(text("読み込み中…").style(muted))
                .center(Fill)
                .into();
        };
        iced::widget::responsive(move |size| {
            let (content, side, value) = widths(size.width);
            let alert_line = c.error.as_ref().map(|e| {
                container(
                    alert("できませんでした")
                        .icon(lucide::CIRCLE_ALERT)
                        .description(e.clone())
                        .variant(shadcn_iced::alert::Variant::Destructive),
                )
                .padding([8, 20])
            });
            let mut body = column![self.controls_bar(c), separator()];
            if let Some(a) = alert_line {
                body = body.push(a);
            }
            let body = body
                .push(
                    row![
                        scroll_area(container(controls_table(c, value)).padding([12, 20]))
                            .width(Fill),
                        container(scroll_area(container(controls_side(c)).padding([12, 16])))
                            .width(side)
                            .height(Fill)
                            .style(|theme: &Theme| {
                                let t = shadcn_iced::tokens(theme).palette;
                                container::Style {
                                    border: iced::Border {
                                        color: t.border,
                                        width: 1.0,
                                        radius: 0.0.into(),
                                    },
                                    ..Default::default()
                                }
                            }),
                    ]
                    .height(Fill),
                )
                .width(content);
            container(body).center_x(Fill).into()
        })
        .into()
    }

    fn controls_bar<'a>(&'a self, c: &'a Controls) -> Element<'a, Message> {
        let mut names = c.names.clone();
        if !names.contains(&c.profile.name) {
            names.push(c.profile.name.clone());
        }
        let profile = names.into_iter().fold(
            select(Some(c.profile.name.clone()), |n: String| {
                msg(Msg::Profile(n))
            }),
            |s, n| s.option(n.clone(), n),
        );
        let import = [Game::Acc, Game::Ac].into_iter().fold(
            select(None::<Game>, |g| msg(Msg::Import(g)))
                .placeholder("ゲームから取り込む（置き換え）"),
            |s, g| s.option(g, g.title()),
        );
        let n = c.pending();
        let write = button(c.write_label())
            .icon(lucide::DOWNLOAD)
            .variant(if n > 0 {
                Variant::Default
            } else {
                Variant::Outline
            })
            .size(button::Size::Sm)
            .on_press_maybe((n > 0).then(|| msg(Msg::Write)));
        container(
            row![
                button("セッション")
                    .icon(lucide::CHEVRON_LEFT)
                    .variant(Variant::Ghost)
                    .size(button::Size::Sm)
                    .on_press(Message::Screen(Screen::Library)),
                scale::title("ボタン割り当て"),
                container(profile).width(180),
                Space::new().width(Fill),
                container(import).width(260),
                write,
            ]
            .spacing(12)
            .align_y(Center),
        )
        .padding([10, 20])
        .into()
    }
}

/// The actions and axes, by group, with their inputs and the games that
/// have each.
fn controls_table(c: &Controls, value: f32) -> Element<'_, Message> {
    let marks = Game::ALL.into_iter().fold(row![], |r, g| {
        r.push(
            container(text(short(g)).size(scale::NOTE).style(muted))
                .width(MARK)
                .center_x(MARK),
        )
    });
    let devices = c.profile.devices.iter().fold(row![].spacing(16), |r, d| {
        r.push(
            row![
                text(d.id.clone()).size(scale::NOTE).font(font::mono()),
                text(format!("= {}", d.name)).size(scale::NOTE).style(muted),
            ]
            .spacing(4),
        )
    });
    let mut table = column![
        devices.wrap(),
        row![
            text("操作").size(scale::NOTE).style(muted).width(NAME),
            container(
                text("割り当て（例 wheel:6・key:F5）")
                    .size(scale::NOTE)
                    .style(muted)
            )
            .width(value),
            marks,
        ]
        .align_y(Center)
        .padding(iced::Padding::new(0.0).left(8).top(8)),
    ]
    .spacing(2);
    let groups = std::iter::once((
        "ハンドル・ペダル",
        Axis::ALL
            .iter()
            .map(|a| Control::Axis(*a))
            .collect::<Vec<_>>(),
    ))
    .chain(
        GROUPS
            .iter()
            .map(|(name, acts)| (*name, acts.iter().map(|a| Control::Action(*a)).collect())),
    );
    for (name, whats) in groups {
        let mut head = row![scale::head(name)].spacing(12).align_y(Center);
        if name == "ハンドル・ペダル" {
            head = head.push(
                text("軸の反転・範囲は各ゲームで")
                    .size(scale::NOTE)
                    .style(muted),
            );
        }
        table =
            table.push(container(head).padding(iced::Padding::new(0.0).top(10).bottom(2).left(8)));
        for w in whats {
            table = table.push(control_row(c, w, value));
        }
    }
    table.into()
}

fn control_row(c: &Controls, w: Control, value_width: f32) -> Element<'_, Message> {
    let editing = c.edit.as_ref().filter(|e| e.what == w);
    let cell: Element<'_, Message> = match editing {
        Some(e) => {
            let field = input("空欄で外す", &e.text)
                .id(controls::INPUT)
                .on_input(|t| msg(Msg::Type(t)))
                .on_submit(msg(Msg::Commit));
            let mut col = column![
                row![
                    container(field).width(Fill),
                    icon_button(lucide::CHECK)
                        .variant(Variant::Ghost)
                        .size(button::Size::Icon)
                        .on_press_maybe(e.error.is_none().then(|| msg(Msg::Commit))),
                    button("取消")
                        .variant(Variant::Ghost)
                        .size(button::Size::Sm)
                        .on_press(msg(Msg::Cancel)),
                ]
                .spacing(4)
                .align_y(Center)
            ]
            .spacing(2);
            if let Some(why) = &e.error {
                col = col.push(
                    text(why.clone())
                        .size(scale::NOTE)
                        .style(tone_style(Tone::Wrong)),
                );
            }
            col.into()
        }
        None => {
            let value = c.input(w);
            let shown = text(value.clone().unwrap_or_else(|| "＋ 割り当て".into()))
                .size(scale::BODY)
                .font(font::mono());
            let shown = if value.is_some() {
                shown
            } else {
                shown.size(scale::NOTE).font(font::sans()).style(muted)
            };
            let mut r = row![
                iced::widget::button(shown)
                    .padding([4, 8])
                    .width(Fill)
                    .style(|theme: &Theme, status| {
                        let t = shadcn_iced::tokens(theme).palette;
                        let lit = matches!(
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
                    .on_press(msg(Msg::Edit(w))),
            ]
            .height(ROW)
            .align_y(Center);
            if value.is_some() {
                r = r.push(tooltip(
                    icon_button(lucide::X)
                        .variant(Variant::Ghost)
                        .size(button::Size::Icon)
                        .on_press(msg(Msg::Clear(w))),
                    "割り当てを外す",
                ));
            }
            match c.problem(w) {
                Some(why) => column![
                    r,
                    text(why).size(scale::NOTE).style(|_: &Theme| text::Style {
                        color: Some(palette::MARK)
                    }),
                ]
                .into(),
                None => r.into(),
            }
        }
    };
    let marks = Game::ALL
        .into_iter()
        .fold(row![], |r, g| r.push(mark_view(c.mark(w, g))));
    row![
        text(w.label()).size(scale::BODY).width(NAME),
        container(cell).width(value_width),
        marks,
    ]
    .align_y(Center)
    .padding(iced::Padding::new(0.0).left(8))
    .into()
}

/// Each game's state, the steps of the one opened, the devices and what to
/// look at.
fn controls_side(c: &Controls) -> Element<'_, Message> {
    let mut side = column![scale::head("ゲーム")].spacing(8);
    for r in &c.preview {
        let (line, tone) = controls::status(r);
        let mut head = row![
            text(r.game.title()).size(scale::BODY).width(Fill),
            text(line).size(scale::NOTE).style(tone_style(tone)),
        ]
        .spacing(8)
        .align_y(Center);
        if r.file.is_none() {
            let open = c.steps == Some(r.game);
            head = head.push(
                button(if open { "閉じる" } else { "手順" })
                    .variant(Variant::Ghost)
                    .size(button::Size::Sm)
                    .on_press(msg(Msg::Steps((!open).then_some(r.game)))),
            );
        }
        side = side.push(head);
        if tone == Tone::Wrong && r.file.as_deref().is_some_and(|f| !f.exists()) {
            side = side.push(
                text("ゲームで操作設定を一度保存すると作られる")
                    .size(scale::NOTE)
                    .style(muted),
            );
        }
        if r.file.is_some() && !r.changes.is_empty() {
            let mut diff = column![].spacing(2);
            for ch in &r.changes {
                diff = diff.push(
                    row![
                        text(controls::label_of(&ch.what))
                            .size(scale::NOTE)
                            .width(CHANGE),
                        text(format!(
                            "{} → {}",
                            ch.from.as_deref().unwrap_or("なし"),
                            ch.to.as_deref().unwrap_or("なし")
                        ))
                        .size(scale::NOTE)
                        .font(font::mono()),
                    ]
                    .spacing(8),
                );
            }
            if let Some(f) = &r.file {
                diff = diff.push(
                    text(format!("{}（元のファイルは .bak で残す）", f.display()))
                        .size(scale::NOTE)
                        .style(muted),
                );
            }
            side = side.push(container(diff).padding(iced::Padding::new(0.0).left(12)));
        }
        if c.steps == Some(r.game) {
            let mut steps = column![].spacing(4);
            for s in &r.steps {
                steps = steps.push(column![
                    text(s.menu.clone()).size(scale::NOTE),
                    text(s.press.clone()).size(scale::NOTE).style(muted),
                ]);
            }
            for s in &r.skipped {
                steps = steps.push(
                    text(format!("{}: {}", s.what, s.why))
                        .size(scale::NOTE)
                        .style(muted),
                );
            }
            side = side.push(container(steps).padding(iced::Padding::new(0.0).left(12)));
        }
    }
    if let Some(done) = &c.written {
        side = side.push(separator());
        side = side.push(scale::head("書き込んだ結果"));
        for r in done {
            let line = match (&r.error, &r.backup) {
                (Some(e), _) => (format!("{}: {e}", r.game.title()), Tone::Wrong),
                (None, Some(b)) => (
                    format!(
                        "{}: {} 件。元のファイルは {}",
                        r.game.title(),
                        r.changes.len(),
                        b.file_name().and_then(|n| n.to_str()).unwrap_or_default()
                    ),
                    Tone::Pending,
                ),
                (None, None) => (format!("{}: 変更なし", r.game.title()), Tone::Quiet),
            };
            side = side.push(text(line.0).size(scale::NOTE).style(tone_style(line.1)));
        }
        side = side.push(
            text("ゲームを開いていたら再起動で反映")
                .size(scale::NOTE)
                .style(muted),
        );
    }
    if c.profile.devices.is_empty() {
        side = side.push(separator());
        side = side.push(
            text("ゲームから取り込むと、そのゲームが見たハンコン・ペダルが入ります")
                .size(scale::NOTE)
                .style(muted),
        );
    }
    let problems = c.profile.problems();
    let notes = problems
        .iter()
        .filter(|q| c.profile.device(&q.what).is_some())
        .map(|q| (format!("{}: {}", q.what, q.why), Tone::Wrong))
        .chain(c.skipped.iter().map(|s| {
            (
                format!("取り込まなかった {}: {}", s.what, s.why),
                Tone::Quiet,
            )
        }))
        .collect::<Vec<_>>();
    if !notes.is_empty() {
        side = side.push(separator());
        for (line, tone) in notes {
            side = side.push(text(line).size(scale::NOTE).style(tone_style(tone)));
        }
    }
    side.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_columns_give_way_on_a_narrow_window() {
        let round = |(a, b, c): (f32, f32, f32)| {
            let r = |x: f32| (x * 100.0).round() / 100.0;
            (r(a), r(b), r(c))
        };
        assert_eq!(round(widths(1024.0)), (1024.0, 368.64, 231.36));
        assert_eq!(round(widths(1440.0)), (1242.4, 518.4, 300.0));
        assert_eq!(round(widths(2560.0)), (1244.0, 520.0, 300.0));
        assert_eq!(round(widths(700.0)), (700.0, 340.0, 160.0));
    }
}
