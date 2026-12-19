//! The open session, its worksheets and optional side panels.
use super::*;
use iced::widget::column;

impl App {
    /// Keep the actions separate from variable-length session names.
    fn toolbar<'a>(&'a self, r: &'a SessionRecord) -> Element<'a, Message> {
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
        let summary = row![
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
            ].width(Fill).clip(true),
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
        let mut bar = row![modes, Space::new().width(Fill)]
            .spacing(6)
            .align_y(Center);
        if self.mode.beside() {
            let toggle = |on: bool, panel: Panel, show: Icon, hide: Icon, name: &str| {
                tooltip(
                    icon_button(if on { hide } else { show })
                        .variant(if on {
                            Variant::Secondary
                        } else {
                            Variant::Ghost
                        })
                        .size(button::Size::IconSm)
                        .on_press(Message::Panel(panel)),
                    format!("{name}を{}", if on { "閉じる" } else { "開く" }),
                )
            };
            bar = bar.push(toggle(
                self.panels.0,
                Panel::Laps,
                lucide::PANEL_LEFT_OPEN,
                lucide::PANEL_LEFT_CLOSE,
                "周の一覧",
            ));
            if self.ai == Ai::Closed && self.mode != Mode::Brakes {
                bar = bar.push(toggle(
                    self.panels.1,
                    Panel::Side,
                    lucide::PANEL_RIGHT_OPEN,
                    lucide::PANEL_RIGHT_CLOSE,
                    "マップ",
                ));
            }
        }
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
        container(column![summary, bar].spacing(4))
            .padding([4, 12])
            .into()
    }

    pub(super) fn session<'a>(&'a self, r: &'a SessionRecord) -> Element<'a, Message> {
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

        let mut page = column![self.toolbar(r), separator()];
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
        self.find_dialog(page.push(body).into())
    }
}
