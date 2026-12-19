//! The session screen: the kept sessions, newest or by track, and what each holds.

use super::*;
use iced::widget::column;

impl App {
    /// The sessions kept, one line each, on a screen of their own.
    pub(super) fn library_view(&self) -> Element<'_, Message> {
        let entries = self.library.as_deref().unwrap_or_default();
        let total: u64 = entries.iter().map(|e| e.bytes).sum();
        let back = self.record.as_ref().map(|r| {
            tooltip(
                button("解析に戻る")
                    .variant(Variant::Outline)
                    .size(button::Size::Sm)
                    .on_press(Message::Screen(Screen::Analysis)),
                r.track.as_deref().unwrap_or("解析"),
            )
        });
        let mut bar = row![
            lucide::CHART_SPLINE.sized(18),
            scale::title("vr studio"),
            text(format!(
                "{} セッション · {}",
                entries.len(),
                vr_server::lake::size_text(total)
            ))
            .size(scale::NOTE)
            .style(muted),
            toggle_group(&[self.order], Message::Order)
                .size(shadcn_iced::toggle::Size::Sm)
                .label(Order::Newest, "新しい順")
                .label(Order::Track, "コース・車ごと"),
            container(
                input("絞り込む（コース・車・タグ・日付）", &self.filter).on_input(Message::Filter)
            )
            .width(Fill),
            tooltip(
                icon_button(lucide::REFRESH_CW)
                    .variant(Variant::Ghost)
                    .size(button::Size::Icon)
                    .on_press(Message::Refresh),
                "一覧を更新"
            ),
            button("ボタン割り当て")
                .icon(lucide::GAMEPAD_2)
                .variant(Variant::Outline)
                .size(button::Size::Sm)
                .on_press(Message::Screen(Screen::Controls)),
        ]
        .spacing(12)
        .align_y(Center);
        if let Some(b) = back {
            bar = bar.push(b);
        }
        let bar = container(bar).padding([10, 20]);

        if entries.is_empty() {
            return column![
                bar,
                separator(),
                container(
                    empty("保存したセッションがありません")
                        .icon(lucide::FOLDER_OPEN)
                        .description(
                            "走行を残すと、ここに並びます。MoTeC の .ld と iRacing の .ibt はこの画面に落とすと取り込めます。ゲームなしで試すには vr serve --game demo --keep-sessions",
                        ),
                )
                .center(Fill)
            ]
            .into();
        }
        // Share the remaining space between track, car and tags.
        const DATE: f32 = 150.0;
        const KIND: f32 = 60.0;
        const LAPS: f32 = 36.0;
        const TIME: f32 = 84.0;
        const SIZE: f32 = 70.0;
        const TEMP: f32 = 92.0;
        const GAP: f32 = 8.0;
        let cell = |t: String, w: f32| text(t).size(scale::BODY).width(w);
        let num = |t: String, w: f32| {
            text(t)
                .size(scale::BODY)
                .font(font::mono())
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let head = |t: &'static str| text(t).size(scale::NOTE).style(muted);
        let header = row![
            head("日時").width(DATE),
            head("コース").width(Fill),
            head("車").width(Fill),
            head("種類").width(KIND),
            head("周")
                .width(LAPS)
                .align_x(iced::alignment::Horizontal::Right),
            tooltip(
                head("気温/路面 °C")
                    .width(TEMP)
                    .align_x(iced::alignment::Horizontal::Right),
                "走行の終わりの気温と路面温度（°C）",
            ),
            tooltip(
                head("ベスト")
                    .width(TIME)
                    .align_x(iced::alignment::Horizontal::Right),
                "有効周の最速（1 周目・ピット・旗・インシデント・無効の周を除く）",
            ),
            tooltip(
                head("平均")
                    .width(TIME)
                    .align_x(iced::alignment::Horizontal::Right),
                "有効周の平均",
            ),
            head("タグ").width(Fill),
            tooltip(
                head("容量")
                    .width(SIZE)
                    .align_x(iced::alignment::Horizontal::Right),
                "記録とテレメトリがディスクで占める大きさ",
            ),
        ]
        .spacing(GAP)
        .padding([6, 20]);
        let open = self.record.as_ref().map(|r| r.id.as_str());
        let mut list = column![].spacing(0);
        let shown = self.shown_sessions();
        // The best lap of each track and car, in the color of a best.
        let bests = vr_lab::library::personal_bests(entries);
        let purple = crate::palette::BEST;
        for e in &shown {
            let this_track = e.track.as_deref().unwrap_or("--");
            let is_open = open == Some(e.id.as_str());
            let when = local_time(e.started_ms);
            let mut tags = row![]
                .spacing(4)
                .align_y(Center)
                .push(read_from(&e.game).map(|f| badge(f).variant(badge::Variant::Outline)));
            for t in &e.tags {
                // Open, a tag says it comes off with a click; outlined, as
                // the open row's own color is the filled badge's.
                tags = tags.push(if is_open {
                    badge(format!("{t} ×"))
                        .variant(badge::Variant::Outline)
                        .on_press(Message::RemoveTag(t.clone()))
                } else {
                    badge(t.as_str()).variant(badge::Variant::Secondary)
                });
            }
            if is_open {
                tags = tags.push(
                    container(
                        input("＋タグ", &self.tag_input)
                            .on_input(Message::TagInput)
                            .on_submit(Message::AddTag),
                    )
                    .width(90),
                );
            }
            let line = row![
                button::Button::new(text(when).size(scale::BODY).font(font::mono()))
                    .width(DATE)
                    .padding_x(0.0)
                    .size(button::Size::Sm)
                    .variant(Variant::Ghost)
                    .on_press(Message::Open(e.id.clone())),
                text(this_track)
                    .size(scale::BODY)
                    .font(font::medium())
                    .width(Fill),
                text(e.car.as_deref().unwrap_or("--"))
                    .size(scale::BODY)
                    .width(Fill)
                    .style(muted),
                cell(vr_lab::library::kind_label(e.kind).into(), KIND).style(muted),
                num(e.laps.to_string(), LAPS),
                num(vr_lab::library::temps(e), TEMP).style(muted),
                num(e.best_lap_s.map_or("--".into(), fmt_lap), TIME)
                    .color_maybe(bests.contains(&e.id.as_str()).then_some(purple)),
                num(e.clean_lap_s.map_or("--".into(), fmt_lap), TIME).style(muted),
                container(tags.wrap().vertical_spacing(4)).width(Fill),
                num(vr_server::lake::size_text(e.bytes), SIZE).style(muted),
            ]
            .spacing(GAP)
            .align_y(Center);
            let row_ = container(line)
                .padding([8, 20])
                .width(Fill)
                .style(move |theme: &Theme| container::Style {
                    background: is_open.then(|| shadcn_iced::tokens(theme).palette.muted.into()),
                    ..Default::default()
                });
            list = list.push(
                iced::widget::mouse_area(row_)
                    .interaction(iced::mouse::Interaction::Pointer)
                    .on_press(Message::Open(e.id.clone())),
            );
            list = list.push(separator());
        }
        if shown.is_empty() {
            list = list.push(
                container(text("条件に合うセッションがありません").style(muted)).padding([16, 20]),
            );
        }
        let mut page = column![bar, separator()];
        if let Some(e) = &self.error {
            page = page.push(
                container(
                    alert("読めませんでした")
                        .icon(lucide::CIRCLE_ALERT)
                        .description(e.clone())
                        .variant(shadcn_iced::alert::Variant::Destructive),
                )
                .padding([8, 20]),
            );
        }
        page = page.push(self.notice_view());
        page.push(header)
            .push(separator())
            .push(scroll_area(list).height(Fill))
            .into()
    }

    /// What came in from the files dropped last, until put away.
    pub(super) fn notice_view(&self) -> Option<Element<'_, Message>> {
        let n = self.notice.as_ref()?;
        Some(
            container(
                row![
                    lucide::FILE_DOWN.sized(14).style(muted),
                    text(n.as_str()).size(scale::NOTE).width(Fill),
                    tooltip(
                        icon_button(lucide::X)
                            .variant(Variant::Ghost)
                            .size(button::Size::IconSm)
                            .on_press(Message::Notice(None)),
                        "通知を閉じる"
                    ),
                ]
                .spacing(8)
                .align_y(Center),
            )
            .padding([4, 20])
            .into(),
        )
    }
}
