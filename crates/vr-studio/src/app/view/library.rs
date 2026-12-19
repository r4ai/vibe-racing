//! The session screen: the kept sessions, newest or by track, and what each holds.

use super::*;
use iced::widget::column;

impl App {
    /// The sessions kept, one line each, on a screen of their own.
    pub(super) fn library_view(&self) -> Element<'_, Message> {
        let entries = self.library.as_deref().unwrap_or_default();
        let total: u64 = entries.iter().map(|e| e.bytes).sum();
        let back = self.record.as_ref().map(|r| {
            button(format!("{} に戻る", r.track.as_deref().unwrap_or("解析")))
                .variant(Variant::Outline)
                .size(button::Size::Sm)
                .on_press(Message::Screen(Screen::Analysis))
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
            Space::new().width(Fill),
            toggle_group(&[self.order], Message::Order)
                .size(shadcn_iced::toggle::Size::Sm)
                .label(Order::Newest, "新しい順")
                .label(Order::Track, "コース・車ごと"),
            container(
                input("絞り込む（コース・車・タグ・日付）", &self.filter).on_input(Message::Filter)
            )
            .width(Fill)
            .max_width(320),
            icon_button(lucide::REFRESH_CW)
                .variant(Variant::Ghost)
                .size(button::Size::Icon)
                .on_press(Message::Refresh),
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
        const W: [f32; 8] = [150.0, 200.0, 60.0, 44.0, 84.0, 84.0, 70.0, 92.0];
        let cell = |t: String, w: f32| text(t).size(scale::BODY).width(w);
        let num = |t: String, w: f32| {
            text(t)
                .size(scale::BODY)
                .font(font::mono())
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let head = |t: &'static str, w: f32| text(t).size(scale::NOTE).style(muted).width(w);
        let header = row![
            head("日時", W[0]),
            head("コース", 0.0).width(Fill),
            head("車", W[1]),
            head("種類", W[2]),
            head("周", W[3]).align_x(iced::alignment::Horizontal::Right),
            tooltip(
                head("気温/路面 °C", W[7]).align_x(iced::alignment::Horizontal::Right),
                "走行の終わりの気温と路面温度（°C）",
            ),
            tooltip(
                head("ベスト", W[4]).align_x(iced::alignment::Horizontal::Right),
                "有効周の最速（1 周目・ピット・旗・インシデント・無効の周を除く）",
            ),
            tooltip(
                head("平均", W[5]).align_x(iced::alignment::Horizontal::Right),
                "有効周の平均",
            ),
            head("タグ", 260.0),
            tooltip(
                head("容量", W[6]).align_x(iced::alignment::Horizontal::Right),
                "記録とテレメトリがディスクで占める大きさ",
            ),
        ]
        .spacing(16)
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
                cell(when.get(..16).unwrap_or(&when).to_string(), W[0])
                    .font(font::mono())
                    .wrapping(iced::widget::text::Wrapping::None),
                text(this_track)
                    .size(scale::BODY)
                    .font(font::medium())
                    .width(Fill),
                cell(e.car.clone().unwrap_or_else(|| "--".into()), W[1]).style(muted),
                cell(vr_lab::library::kind_label(e.kind).into(), W[2]).style(muted),
                num(e.laps.to_string(), W[3]),
                num(vr_lab::library::temps(e), W[7]).style(muted),
                num(e.best_lap_s.map_or("--".into(), fmt_lap), W[4])
                    .color_maybe(bests.contains(&e.id.as_str()).then_some(purple)),
                num(e.clean_lap_s.map_or("--".into(), fmt_lap), W[5]).style(muted),
                container(tags.wrap()).width(260),
                num(vr_server::lake::size_text(e.bytes), W[6]).style(muted),
            ]
            .spacing(16)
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

    /// One session's analysis: a single bar on top, the rest for the work.
    pub(super) fn session<'a>(&'a self, r: &'a SessionRecord) -> Element<'a, Message> {
        let best = self.best_s().or(r.best_lap_s());
        let modes = toggle_group(&[self.mode], Message::Mode).size(shadcn_iced::toggle::Size::Sm);
        let modes = Mode::ALL
            .into_iter()
            .fold(modes, |g, m| g.label(m, m.label()));
        // Each number says on hover what it is counted from.
        let fact = |k: &'static str, v: String, tip: String| {
            tooltip(
                row![
                    text(k).size(scale::NOTE).style(muted),
                    text(v).size(scale::BODY).font(font::semibold()),
                ]
                .spacing(4)
                .align_y(iced::Alignment::End),
                tip,
            )
        };
        let ideal_s = self.sheet.as_ref().and_then(|s| s.ideal_by_corner_s);
        // The ideal with what is left to find beside it: one figure.
        let ideal = match (ideal_s, best) {
            (Some(i), Some(b)) => format!("{}（-{:.3}）", fmt_lap(i), (b - i).max(0.0)),
            (Some(i), None) => fmt_lap(i),
            _ => "--".into(),
        };
        let toggle = |on: bool, icon: Icon, panel: Panel| {
            icon_button(icon)
                .variant(if on {
                    Variant::Secondary
                } else {
                    Variant::Ghost
                })
                .size(button::Size::Icon)
                .on_press(Message::Panel(panel))
        };
        let mut bar = row![
            button("セッション")
                .icon(lucide::CHEVRON_LEFT)
                .variant(Variant::Ghost)
                .size(button::Size::Sm)
                .on_press(Message::Screen(Screen::Library)),
            column![
                text(r.track.as_deref().unwrap_or("--"))
                    .size(scale::BODY)
                    .font(font::semibold())
                    .wrapping(iced::widget::text::Wrapping::None),
                text(format!(
                    "{} · {}{}",
                    r.car.as_deref().unwrap_or("--"),
                    local_time(r.started_ms),
                    read_from(&r.game).map_or(String::new(), |f| format!(" · {f} から"))
                ))
                .size(scale::NOTE)
                .style(muted)
                .wrapping(iced::widget::text::Wrapping::None),
            ],
            container(modes).padding(iced::Padding::new(0.0).left(12)),
            Space::new().width(Fill),
            fact(
                "ベスト",
                best.map_or("--".into(), fmt_lap),
                // The game's own best can be a lap not counted here.
                match (r.best_lap_s(), best) {
                    (Some(all), Some(b)) if all < b - 0.0005 => format!(
                        "有効周の最速。1 周目・ピット・旗・インシデント・無効の周は除く。除いた周も入れると {}",
                        fmt_lap(all)
                    ),
                    _ => "有効周の最速。1 周目・ピット・旗・インシデント・無効の周は除く".into(),
                },
            ),
            fact(
                "理論",
                ideal,
                "有効周から、コーナーと手前の直線の区切りごとに最速をつないだ周。かっこはベストとの差".into(),
            ),
            fact("周", r.laps_completed.to_string(), "走った周".into()),
        ]
        .spacing(16)
        .align_y(Center);
        if self.mode.beside() {
            // Each says what a press does: close the panel shown, or open it.
            bar = bar
                .push(toggle(
                    self.panels.0,
                    if self.panels.0 {
                        lucide::PANEL_LEFT_CLOSE
                    } else {
                        lucide::PANEL_LEFT_OPEN
                    },
                    Panel::Laps,
                ))
                .push(
                    (self.ai == Ai::Closed && self.mode != Mode::Brakes).then(|| {
                        toggle(
                            self.panels.1,
                            if self.panels.1 {
                                lucide::PANEL_RIGHT_CLOSE
                            } else {
                                lucide::PANEL_RIGHT_OPEN
                            },
                            Panel::Side,
                        )
                    }),
                );
        }
        // The AI, from every tab: a press opens it beside the analysis or
        // puts it away; `/` opens it from the keyboard.
        // Anything by name, from every tab.
        bar = bar.push(tooltip(
            button("探す")
                .icon(lucide::SEARCH)
                .variant(Variant::Ghost)
                .size(button::Size::Sm)
                .on_press(Message::Find(Some(String::new()))),
            "タブ・周・区間・チャンネル・パネルへ（Ctrl+K）",
        ));
        bar = bar.push(tooltip(
            icon_button(lucide::IMAGE_DOWN)
                .variant(Variant::Ghost)
                .size(button::Size::IconSm)
                .on_press(Message::Snap),
            match &self.saved {
                Some(p) => format!("この画面を PNG で保存（Ctrl+S）\n前回: {}", p.display()),
                None => "この画面を PNG で保存（Ctrl+S）".to_string(),
            },
        ));
        // Every tab of the debrief as one PDF to print or send.
        bar = bar.push(self.record.is_some().then(|| {
            tooltip(
                icon_button(lucide::FILE_TEXT)
                    .variant(Variant::Ghost)
                    .size(button::Size::IconSm)
                    .on_press_maybe(self.report.is_none().then_some(Message::Report)),
                "ダッシュボード・ランシート・コーナー・レース・セットアップを 1 つの PDF に",
            )
        }));
        // The whole session for MoTeC i2.
        bar = bar.push(self.record.is_some().then(|| {
            tooltip(
                icon_button(lucide::FILE_CHART_LINE)
                    .variant(Variant::Ghost)
                    .size(button::Size::IconSm)
                    .on_press(Message::ExportLd),
                "走行全体を MoTeC 形式（.ld と周の区切りの .ldx）で保存。i2 で開けます",
            )
        }));
        // The laps shown, as numbers for another tool.
        bar = bar.push(self.view.is_some().then(|| {
            tooltip(
                icon_button(lucide::FILE_SPREADSHEET)
                    .variant(Variant::Ghost)
                    .size(button::Size::IconSm)
                    .on_press(Message::ExportCsv),
                "表示中の周を CSV で保存（1 m ごと、読み込んだチャンネルと基準との差）",
            )
        }));
        let open = self.ai != Ai::Closed;
        bar = bar.push(
            button("AI")
                .icon(lucide::SPARKLES)
                .variant(if open {
                    Variant::Secondary
                } else {
                    Variant::Outline
                })
                .size(button::Size::Sm)
                .on_press(Message::Ai(if open { Ai::Closed } else { Ai::Side })),
        );
        let bar = container(bar).padding([6, 12]);

        // The sheet is the list of laps itself and needs the width; the map
        // and the corners are about the graphs.
        let (stretches, map) = self.side();
        let mut body = row![].height(Fill);
        if self.mode.beside() && self.panels.0 {
            // The laps to pick from, and where on the lap they differ.
            body = body
                .push(
                    column![
                        container(self.lap_list()).max_height(320),
                        separator(),
                        // The stops in place of the stretches: the brake
                        // tab is about them.
                        if self.mode == Mode::Brakes {
                            self.brake_stops()
                        } else {
                            stretches
                        }
                    ]
                    .width(280)
                    .height(Fill),
                )
                .push(vertical_separator());
        }
        let middle = self.middle();
        body = body.push(container(middle).width(Fill).height(Fill));
        // One column on the right: the AI when it is open, the map else.
        if self.ai == Ai::Side {
            body = body
                .push(vertical_separator())
                .push(container(self.dock()).width(DOCK_WIDTH).height(Fill));
        } else if self.mode.beside() && self.mode != Mode::Brakes && self.panels.1 {
            body = body
                .push(vertical_separator())
                .push(container(map).width(320).height(Fill));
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
        let page: Element<'a, Message> = page.push(body).into();
        match &self.find {
            Some(q) => iced::widget::stack![page, self.find_view(q)].into(),
            None => page,
        }
    }
}

/// The logger a session was read from, where it is not a game's own feed.
pub(in crate::app) fn read_from(game: &str) -> Option<&'static str> {
    (game == "motec").then_some("MoTeC")
}

impl App {
    /// What came in from the files dropped last, until put away.
    fn notice_view(&self) -> Option<Element<'_, Message>> {
        let n = self.notice.as_ref()?;
        Some(
            container(
                row![
                    lucide::FILE_DOWN.sized(14).style(muted),
                    text(n.as_str()).size(scale::NOTE).width(Fill),
                    icon_button(lucide::X)
                        .variant(Variant::Ghost)
                        .size(button::Size::IconSm)
                        .on_press(Message::Notice(None)),
                ]
                .spacing(8)
                .align_y(Center),
            )
            .padding([4, 20])
            .into(),
        )
    }
}
