//! How the studio looks: layout and styling only. What it shows is worked
//! out in the parent module and tested there; the look is reviewed with
//! `cargo run -p vr-studio --example screens`.

use super::*;
use crate::graph;
use crate::scatter::Scatter;
use iced::widget::column;

impl App {
    pub fn view(&self) -> Element<'_, Message> {
        let main: Element<'_, Message> = match (&self.library, &self.record) {
            (None, _) => container(text("読み込み中…").style(muted))
                .center(Fill)
                .into(),
            (Some(l), _) if l.is_empty() => container(
                empty("保存したセッションがありません")
                    .icon(lucide::FOLDER_OPEN)
                    .description(
                        "走行を残すと、ここに並びます。ゲームなしで試すには vr serve --game demo --keep-sessions",
                    ),
            )
            .center(Fill)
            .into(),
            (_, None) => container(text("セッションを選んでください").style(muted))
                .center(Fill)
                .into(),
            (_, Some(r)) => self.session(r),
        };
        sidebar::layout(self.sidebar(), main)
    }

    fn sidebar(&self) -> sidebar::Sidebar<'_, Message> {
        let f = self.filter.to_lowercase();
        let open = self.record.as_ref().map(|r| r.id.as_str());
        // One group per track, newest first; each session by its start.
        let mut groups: Vec<(String, sidebar::Group<'_, Message>)> = Vec::new();
        for e in self.library.iter().flatten().filter(|e| {
            f.is_empty()
                || [Some(&e.id), e.track.as_ref(), e.car.as_ref()]
                    .into_iter()
                    .flatten()
                    .chain(&e.tags)
                    .any(|s| s.to_lowercase().contains(&f))
        }) {
            let track = e.track.clone().unwrap_or_else(|| "--".into());
            let when = vr_engine::fmt_utc(e.started_ms);
            let it = item(when.get(5..16).unwrap_or(&when).to_string())
                .active(open == Some(e.id.as_str()))
                .badge(match e.best_lap_s {
                    Some(b) => fmt_lap(b),
                    None => format!("{}周", e.laps),
                })
                .on_press(Message::Open(e.id.clone()));
            match groups.iter_mut().find(|(t, _)| *t == track) {
                Some((_, g)) => {
                    let taken = std::mem::replace(g, unlabeled_group());
                    *g = taken.item(it);
                }
                None => groups.push((track.clone(), sidebar::group(track).item(it))),
            }
        }
        let header = column![
            row![
                lucide::CHART_SPLINE.sized(18),
                text("vr studio")
                    .size(style::text::BASE)
                    .font(font::semibold()),
                Space::new().width(Fill),
                icon_button(lucide::REFRESH_CW)
                    .variant(Variant::Ghost)
                    .size(button::Size::Icon)
                    .on_press(Message::Refresh),
            ]
            .spacing(8)
            .align_y(Center),
            input("コース・車・タグで絞り込む", &self.filter).on_input(Message::Filter),
        ]
        .spacing(10);
        let total: u64 = self.library.iter().flatten().map(|e| e.bytes).sum();
        let bar = sidebar::sidebar().width(260.0);
        let bar = groups.into_iter().fold(bar, |b, (_, g)| b.group(g));
        bar.header(header).footer(
            text(format!(
                "{} セッション · {}",
                self.library.as_ref().map_or(0, Vec::len),
                vr_server::lake::size_text(total)
            ))
            .size(style::text::XS)
            .style(muted),
        )
    }

    fn session<'a>(&'a self, r: &'a SessionRecord) -> Element<'a, Message> {
        let best = r.best_lap_s();
        let mut tags = row![].spacing(6).align_y(Center);
        for t in &r.tags {
            tags = tags.push(
                badge(t.as_str())
                    .variant(badge::Variant::Secondary)
                    .on_press(Message::RemoveTag(t.clone())),
            );
        }
        tags = tags.push(
            container(
                input("タグを追加", &self.tag_input)
                    .on_input(Message::TagInput)
                    .on_submit(Message::AddTag),
            )
            .width(140),
        );
        let facts = [
            ("ベスト", best.map_or("--".into(), fmt_lap)),
            (
                "理論ベスト",
                self.sheet
                    .as_ref()
                    .and_then(|s| s.ideal_by_corner_s)
                    .map_or("--".into(), fmt_lap),
            ),
            ("周", r.laps_completed.to_string()),
        ];
        let facts = facts.into_iter().fold(row![].spacing(20), |row, (k, v)| {
            row.push(
                column![
                    text(k).size(style::text::XS).style(muted),
                    text(v).size(style::text::LG).font(font::semibold()),
                ]
                .spacing(2),
            )
        });
        let header = row![
            column![
                text(r.track.as_deref().unwrap_or("--"))
                    .size(style::text::XL)
                    .font(font::semibold()),
                text(format!(
                    "{} · {} · {}",
                    r.car.as_deref().unwrap_or("--"),
                    vr_engine::fmt_utc(r.started_ms),
                    r.game
                ))
                .size(style::text::SM)
                .style(muted),
                tags,
            ]
            .spacing(6),
            Space::new().width(Fill),
            facts,
        ]
        .align_y(Center)
        .padding([16, 20]);

        // The sheet is the list of laps itself and needs the width; the map
        // and the corners are about the graphs.
        let body = if !self.mode.beside() {
            row![container(self.middle()).width(Fill).height(Fill)]
        } else {
            row![
                container(self.lap_list()).width(300).height(Fill),
                vertical_separator(),
                container(self.middle()).width(Fill).height(Fill),
                vertical_separator(),
                container(self.side()).width(330).height(Fill),
            ]
        }
        .height(Fill);

        let mut page = column![header, separator()];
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
        page.push(body).into()
    }

    fn lap_list(&self) -> Element<'_, Message> {
        let colors = LAP_COLORS;
        let best = self
            .laps
            .iter()
            .filter(|l| !l.pit && !l.invalid)
            .filter_map(|l| l.time_s)
            .min_by(f64::total_cmp);
        let session = self
            .record
            .as_ref()
            .map(|r| r.id.clone())
            .unwrap_or_default();
        let mut list = column![
            row![
                text("周").size(style::text::SM).font(font::medium()),
                Space::new().width(Fill),
                {
                    let pinned = self.pinned().is_some() && self.pinned() == self.picked.first();
                    button(if pinned {
                        "基準を固定中"
                    } else {
                        "基準を固定"
                    })
                    .variant(if pinned {
                        Variant::Secondary
                    } else {
                        Variant::Ghost
                    })
                    .size(button::Size::Sm)
                    .on_press_maybe((!self.picked.is_empty()).then_some(Message::Pin(!pinned)))
                },
                text(format!("{} / {} を比較", self.picked.len(), MAX_LAPS))
                    .size(style::text::XS)
                    .style(muted),
            ]
            .padding([0, 4])
        ]
        .spacing(2);
        if let Some(p) = self.pinned().filter(|p| p.session != session) {
            let time = self.data.get(p).and_then(|d| d.time_s);
            list = list.push(
                container(
                    row![
                        text(format!(
                            "固定した基準: {} L{} {}",
                            &p.session[..8.min(p.session.len())],
                            p.lap,
                            time.map_or("--".into(), fmt_lap)
                        ))
                        .size(style::text::XS)
                        .width(Fill),
                        button("解除")
                            .variant(Variant::Ghost)
                            .size(button::Size::Sm)
                            .on_press(Message::Pin(false)),
                    ]
                    .align_y(Center),
                )
                .padding([4, 6]),
            );
        }
        for l in &self.laps {
            let key = Key {
                session: session.clone(),
                lap: l.lap,
            };
            let at = self.picked.iter().position(|k| *k == key);
            let swatch: Element<'_, Message> = match at {
                Some(i) => container(Space::new().width(10).height(10))
                    .style(move |_: &Theme| container::Style {
                        background: Some(colors[i % colors.len()].into()),
                        border: iced::border::rounded(2),
                        ..Default::default()
                    })
                    .into(),
                None => Space::new().width(10).height(10).into(),
            };
            let delta = match (l.time_s, best) {
                (Some(t), Some(b)) if (t - b).abs() < 1e-6 => "最速".to_string(),
                (Some(t), Some(b)) => format!("{:+.3}", t - b),
                _ => String::new(),
            };
            let mut line = row![
                checkbox(at.is_some()).on_toggle({
                    let lap = l.lap;
                    move |_| Message::Toggle(lap)
                }),
                swatch,
                text(format!("L{}", l.lap))
                    .size(style::text::SM)
                    .font(font::medium())
                    .width(34),
                text(l.time_s.map_or("--".into(), fmt_lap))
                    .size(style::text::SM)
                    .font(font::mono())
                    .width(66),
                text(delta).size(style::text::XS).style(muted).width(52),
                Space::new().width(Fill),
            ]
            .spacing(8)
            .align_y(Center);
            if l.pit {
                line = line.push(badge("PIT").variant(badge::Variant::Outline));
            } else if l.invalid {
                line = line.push(badge("無効").variant(badge::Variant::Outline));
            }
            if let Some(i) = at {
                line = line.push(if i == 0 {
                    Element::from(badge("基準"))
                } else {
                    button("基準に")
                        .variant(Variant::Ghost)
                        .size(button::Size::Sm)
                        .on_press(Message::Reference(key.clone()))
                        .into()
                });
            }
            if self.loading.contains(&key) {
                line = line.push(spinner());
            }
            list = list.push(container(line).padding([4, 6]));
        }
        scroll_area(list.padding(10)).height(Fill).into()
    }

    fn middle(&self) -> Element<'_, Message> {
        let modes = toggle_group(&[self.mode], Message::Mode).size(shadcn_iced::toggle::Size::Sm);
        let modes = Mode::ALL
            .into_iter()
            .fold(modes, |g, m| g.label(m, m.label()));
        let content = match self.mode {
            Mode::Graphs => self.graphs(),
            Mode::Sheet => self.sheet_view(),
            Mode::Scatter => self.scatter_view(),
            Mode::Race => self.race_view(),
            Mode::Setup => self.setup_view(),
            Mode::Coach => self.coach_view(),
        };
        column![
            container(modes).padding(iced::Padding::new(0.0).top(10).left(12)),
            content
        ]
        .into()
    }

    fn race_view(&self) -> Element<'_, Message> {
        let Some(r) = &self.record else {
            return Space::new().into();
        };
        let head = |t: &'static str, w: f32| {
            text(t)
                .size(style::text::XS)
                .style(muted)
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let cell = |t: String, w: f32| {
            text(t)
                .size(style::text::SM)
                .font(font::mono())
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let mut laps = column![
            row![
                head("周", 44.0),
                head("タイム", 84.0),
                head("順位", 48.0),
                head("前の車", 64.0),
                head("後ろの車", 64.0),
                head("燃料", 56.0),
                text("出来事").size(style::text::XS).style(muted)
            ]
            .spacing(10)
        ]
        .spacing(4);
        for l in self.race_log() {
            let mut marks = Vec::new();
            for (on, m) in [(l.pit, "ピット"), (l.caution, "黄旗"), (l.invalid, "無効")] {
                if on {
                    marks.push(m.to_string());
                }
            }
            marks.extend(l.events.iter().cloned());
            let compromised = l.compromised();
            let line = row![
                cell(format!("L{}", l.lap), 44.0),
                cell(l.time_s.map_or("走行中".into(), fmt_lap), 84.0).style(
                    move |theme: &Theme| {
                        text::Style {
                            color: compromised
                                .then(|| shadcn_iced::tokens(theme).palette.muted_foreground),
                        }
                    }
                ),
                cell(l.position.map_or("--".into(), |p| format!("P{p}")), 48.0),
                cell(l.ahead_s.map_or("--".into(), |g| format!("{g:.3}")), 64.0),
                cell(l.behind_s.map_or("--".into(), |g| format!("{g:.3}")), 64.0),
                cell(
                    l.fuel_used_l.map_or("--".into(), |f| format!("{f:.2}")),
                    56.0
                ),
                text(marks.join(" · ")).size(style::text::SM),
            ]
            .spacing(10)
            .align_y(Center);
            let lap = l.lap;
            laps = laps.push(if l.time_s.is_some() {
                Element::from(
                    iced::widget::mouse_area(container(line).padding([2, 0]).width(Fill))
                        .interaction(iced::mouse::Interaction::Pointer)
                        .on_press(Message::Inspect(lap)),
                )
            } else {
                container(line).padding([2, 0]).into()
            });
        }
        let mut table = column![
            row![
                head("順位", 40.0),
                text("車").size(style::text::XS).style(muted).width(Fill),
                head("周", 40.0),
                head("差", 72.0),
                head("ベスト", 80.0),
            ]
            .spacing(10)
        ]
        .spacing(4);
        let leader_laps = r.standings.iter().filter_map(|s| s.laps_completed).max();
        for s in &r.standings {
            let who = format!("#{} {}", s.car.number, s.car.driver);
            let line = row![
                cell(s.car.position.map_or("--".into(), |p| p.to_string()), 40.0),
                text(who)
                    .size(style::text::SM)
                    .width(Fill)
                    .font(if s.is_player {
                        font::semibold()
                    } else {
                        font::sans()
                    }),
                cell(
                    s.laps_completed.map_or("--".into(), |n| n.to_string()),
                    40.0
                ),
                cell(
                    vr_lab::race::gap_text(s.laps_completed, leader_laps, s.gap_to_leader_s),
                    72.0
                ),
                cell(s.best_lap_s.map_or("--".into(), fmt_lap), 80.0),
            ]
            .spacing(10)
            .align_y(Center);
            table = table.push(container(line).padding([2, 6]).style(move |theme: &Theme| {
                container::Style {
                    background: s
                        .is_player
                        .then(|| shadcn_iced::tokens(theme).palette.accent.into()),
                    border: iced::border::rounded(4),
                    ..Default::default()
                }
            }));
        }
        row![
            scroll_area(
                column![
                    text("周ごと").font(font::semibold()),
                    text("周をクリックするとグラフで基準と比べます。灰色のタイムはピット・旗・インシデント・無効の周です。")
                        .size(style::text::XS)
                        .style(muted),
                    laps
                ]
                    .spacing(8)
                    .padding(16)
            )
            .width(Fill)
            .height(Fill),
            vertical_separator(),
            scroll_area(
                column![text("最終順位").font(font::semibold()), table]
                    .spacing(8)
                    .padding(16)
            )
            .width(520)
            .height(Fill),
        ]
        .into()
    }

    fn setup_view(&self) -> Element<'_, Message> {
        let Some(r) = &self.record else {
            return Space::new().into();
        };
        let Some(setup) = &r.setup else {
            return container(text("このセッションにはセットアップが残っていません").style(muted))
                .center(Fill)
                .into();
        };
        let amber = Color::from_rgb8(0xfb, 0xbf, 0x24);
        let rows = self.setup_rows();
        let title = format!("セットアップ {}", setup.name.as_deref().unwrap_or(""));
        let mut items = column![text(title).font(font::semibold())].spacing(4);
        if let Some(p) = &self.previous {
            let changed = rows.iter().filter(|r| r.before.is_some()).count();
            let best = |r: &SessionRecord| vr_lab::race::best_lap(r);
            let result = match (best(p), best(r)) {
                (Some(a), Some(b)) => format!(
                    "ベスト {} → {}（{}）",
                    fmt_lap(a),
                    fmt_lap(b),
                    signed(b - a)
                ),
                _ => String::new(),
            };
            items = items.push(
                row![
                    text(format!("前回との違い {changed} 項目　{result}")).size(style::text::SM),
                    Space::new().width(Fill),
                    button(format!("前回 {} を開く", vr_engine::fmt_utc(p.started_ms)))
                        .variant(Variant::Outline)
                        .size(button::Size::Sm)
                        .on_press(Message::Open(p.id.clone())),
                ]
                .spacing(10)
                .align_y(Center),
            );
        }
        let mut group = None;
        for row_ in rows {
            if group.as_ref() != Some(&row_.group) {
                items = items.push(
                    container(
                        text(
                            row_.group
                                .split('/')
                                .map(vr_lab::race::label)
                                .collect::<Vec<_>>()
                                .join(" / "),
                        )
                        .size(style::text::XS)
                        .style(muted),
                    )
                    .padding(iced::Padding::new(0.0).top(8)),
                );
                group = Some(row_.group.clone());
            }
            let changed = row_.before.is_some();
            let mut line = row![
                // In Japanese, with the game's own word below for those who
                // know the garage by it.
                column![
                    text(vr_lab::race::label(&row_.name)).size(style::text::SM),
                    text(vr_lab::race::words(&row_.name))
                        .size(style::text::XS)
                        .style(muted),
                ]
                .width(260),
                text(row_.value)
                    .size(style::text::SM)
                    .font(if changed {
                        font::semibold()
                    } else {
                        font::mono()
                    })
                    .color_maybe(changed.then_some(amber))
                    .width(160),
            ]
            .spacing(10);
            if let Some(b) = row_.before {
                let moved = row_.delta.map_or(String::new(), |d| format!("（{d}）"));
                line = line.push(
                    text(format!("前回 {b}{moved}"))
                        .size(style::text::SM)
                        .style(muted),
                );
            }
            items = items.push(line);
        }
        let mut side = column![text("走行中の調整").font(font::semibold())].spacing(4);
        if r.adjustments.is_empty() {
            side = side.push(text("なし").size(style::text::SM).style(muted));
        }
        for a in &r.adjustments {
            side = side.push(
                text(format!(
                    "{} {}: {} → {}",
                    a.lap.map_or("--".into(), |l| format!("L{l}")),
                    a.control,
                    graph::short(a.from),
                    graph::short(a.to)
                ))
                .size(style::text::SM),
            );
        }
        row![
            scroll_area(items.padding(16)).width(Fill).height(Fill),
            vertical_separator(),
            scroll_area(side.padding(16)).width(360).height(Fill),
        ]
        .into()
    }

    fn coach_view(&self) -> Element<'_, Message> {
        let c = self.coach();
        let mut log = column![].spacing(10);
        if c.log.is_empty() {
            log = log.push(
                text(
                    "比べている周の区間ごとの差、ランシート、拡大中の範囲をまとめて AI コーチに送ります。\
                     何も書かずに送ると、次の周で試すことを聞きます。\
                     エージェントは読み取りと vr コマンドだけ許可されています。",
                )
                .size(style::text::SM)
                .style(muted),
            );
        }
        for (who, said) in &c.log {
            let line = match who {
                Who::User => container(text(said.clone()).size(style::text::SM))
                    .padding([6, 10])
                    .style(|theme: &Theme| container::Style {
                        background: Some(shadcn_iced::tokens(theme).palette.accent.into()),
                        border: iced::border::rounded(6),
                        ..Default::default()
                    }),
                Who::Coach => container(
                    text(if said.is_empty() {
                        "…"
                    } else {
                        said.as_str()
                    })
                    .size(style::text::SM),
                )
                .padding([0, 10]),
                Who::Note => container(text(said.clone()).size(style::text::XS).style(muted))
                    .padding([0, 10]),
            };
            log = log.push(line.width(Fill));
        }
        let status = match (&c.tool, c.busy, &c.agent) {
            (Some(t), _, _) => format!("実行中: {t}"),
            (None, true, _) => "考えています…".into(),
            (None, false, Some(a)) => format!("エージェント: {a}"),
            (None, false, None) => String::new(),
        };
        let mut bar = row![
            container(
                input(vr_lab::coach::DEFAULT_QUESTION, &c.input)
                    .on_input(Message::CoachInput)
                    .on_submit(Message::Ask),
            )
            .width(Fill),
            button("聞く").on_press_maybe((!c.busy).then_some(Message::Ask)),
        ]
        .spacing(8)
        .align_y(Center);
        if c.busy {
            bar = bar.push(
                button("止める")
                    .variant(Variant::Outline)
                    .on_press(Message::StopCoach),
            );
        }
        let mut top = row![
            text("質問ごとに、いま画面にあるものの要約を添えて送ります。")
                .size(style::text::XS)
                .style(muted),
            Space::new().width(Fill),
            button(if c.show_brief {
                "要約を隠す"
            } else {
                "送る要約を見る"
            })
            .variant(Variant::Ghost)
            .size(button::Size::Sm)
            .on_press(Message::ShowBrief(!c.show_brief)),
        ]
        .align_y(Center);
        if self.record.is_none() {
            top = row![];
        }
        let mut body = column![container(top).padding([4, 16])];
        if c.show_brief && self.record.is_some() {
            body = body.push(
                container(scroll_area(
                    text(self.brief(if c.input.is_empty() {
                        vr_lab::coach::DEFAULT_QUESTION
                    } else {
                        &c.input
                    }))
                    .size(style::text::XS)
                    .font(font::mono())
                    .width(Fill),
                ))
                .padding([8, 16])
                .max_height(260)
                .style(|theme: &Theme| container::Style {
                    background: Some(shadcn_iced::tokens(theme).palette.muted.into()),
                    ..Default::default()
                }),
            );
        }
        column![
            body,
            scroll_area(log.padding(16)).height(Fill),
            container(text(status).size(style::text::XS).style(muted)).padding([0, 16]),
            container(bar).padding([8, 16]),
        ]
        .into()
    }

    fn sheet_view(&self) -> Element<'_, Message> {
        let Some(s) = &self.sheet else {
            return container(text("ランシートを作成中…").style(muted))
                .center(Fill)
                .into();
        };
        let picked: Vec<i32> = self
            .picked
            .iter()
            .filter(|k| self.record.as_ref().is_some_and(|r| r.id == k.session))
            .map(|k| k.lap)
            .collect();
        let purple = Color::from_rgb8(0xc0, 0x84, 0xfc);
        let head = |t: &'static str, w: f32| {
            text(t)
                .size(style::text::XS)
                .style(muted)
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let mut header = row![head("周", 44.0), head("タイム", 84.0), head("差", 64.0)].spacing(8);
        for k in 0..s.best_sectors.len() {
            header = header.push(
                text(format!("S{}", k + 1))
                    .size(style::text::XS)
                    .style(muted)
                    .width(64)
                    .align_x(iced::alignment::Horizontal::Right),
            );
        }
        header = header
            .push(head("最高", 52.0))
            .push(head("最低", 52.0))
            .push(head("全開", 56.0))
            .push(head("ブレーキ", 56.0))
            .push(head("惰行", 56.0))
            .push(head("燃料 L", 56.0))
            .push(head("タイヤ °C 前 / 後", 120.0));
        let mut rows = column![header].spacing(2);
        let num = |v: Option<f64>, places: usize, w: f32, color: Option<Color>| {
            let t = text(v.map_or("--".into(), |v| format!("{v:.places$}")))
                .size(style::text::SM)
                .font(font::mono())
                .width(w)
                .align_x(iced::alignment::Horizontal::Right);
            match color {
                Some(c) => t.color(c),
                None => t,
            }
        };
        let pct = |v: Option<f64>, w: f32| {
            text(v.map_or("--".into(), |v| format!("{:.1}%", v * 100.0)))
                .size(style::text::SM)
                .font(font::mono())
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        for r in &s.rows {
            let best = r.clean && r.time_s.is_some() && r.time_s == s.best_s;
            let mut line = row![
                text(format!("L{}", r.lap))
                    .size(style::text::SM)
                    .font(font::mono())
                    .width(44)
                    .align_x(iced::alignment::Horizontal::Right),
                text(r.time_s.map_or("--".into(), fmt_lap))
                    .size(style::text::SM)
                    .font(if best { font::semibold() } else { font::mono() })
                    .color_maybe(best.then_some(purple))
                    .width(84)
                    .align_x(iced::alignment::Horizontal::Right),
                text(r.gap_s.map_or("--".into(), |g| if g.abs() < 0.0005 {
                    "最速".into()
                } else {
                    format!("{g:+.3}")
                }))
                .size(style::text::SM)
                .font(font::mono())
                .style(muted)
                .width(64)
                .align_x(iced::alignment::Horizontal::Right),
            ]
            .spacing(8)
            .align_y(Center);
            for (k, v) in r.sectors.iter().enumerate() {
                let fastest =
                    r.clean && v.is_some() && *v == s.best_sectors.get(k).copied().flatten();
                line = line.push(num(*v, 3, 64.0, fastest.then_some(purple)));
            }
            line = line
                .push(num(r.top_kmh, 0, 52.0, None))
                .push(num(r.min_kmh, 0, 52.0, None))
                .push(pct(r.full_throttle, 56.0))
                .push(pct(r.braking, 56.0))
                .push(pct(r.coasting, 56.0))
                .push(num(r.fuel_l, 2, 56.0, None))
                .push(tyres(r.tyres_c));
            if r.first {
                line = line.push(badge("1周目").variant(badge::Variant::Outline));
            }
            if r.caution {
                line = line.push(badge("黄旗").variant(badge::Variant::Secondary));
            }
            if r.pit {
                line = line.push(badge("PIT").variant(badge::Variant::Secondary));
            }
            if r.invalid {
                line = line.push(badge("無効").variant(badge::Variant::Destructive));
            }
            let on = picked.contains(&r.lap);
            rows = rows.push(
                iced::widget::mouse_area(container(line).padding([3, 6]).width(Fill).style(
                    move |theme: &Theme| container::Style {
                        background: on.then(|| shadcn_iced::tokens(theme).palette.accent.into()),
                        border: iced::border::rounded(4),
                        ..Default::default()
                    },
                ))
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::Toggle(r.lap)),
            );
        }
        let sectors: Vec<String> = s
            .best_sectors
            .iter()
            .map(|v| v.map_or("--".into(), |v| format!("{v:.3}")))
            .collect();
        let foot = text(format!(
            "ベスト {} · ベストセクター {} · 理論ベスト: セクター {} / コーナー {}　（クリーンな周から。{}。ペダルは {:.0}% から踏んだ、全開は {:.0}% から。紫は最速。行をクリックで比較に追加）",
            s.best_s.map_or("--".into(), fmt_lap),
            sectors.join(" / "),
            s.ideal_s.map_or("--".into(), fmt_lap),
            s.ideal_by_corner_s.map_or("--".into(), fmt_lap),
            if s.game_sectors {
                "セクターはゲームの区切り"
            } else {
                "セクターは周の長さの 3 等分"
            },
            vr_lab::stats::PEDAL_ON_PCT,
            vr_lab::stats::FULL_THROTTLE_PCT,
        ))
        .size(style::text::XS)
        .style(muted);
        column![
            scroll_area(rows.padding(12)).height(Fill),
            container(foot).padding([8, 12])
        ]
        .into()
    }

    fn scatter_view(&self) -> Element<'_, Message> {
        let pairs = toggle_group(&[self.pair], Message::Pair).size(shadcn_iced::toggle::Size::Sm);
        let pairs = Pair::ALL
            .into_iter()
            .fold(pairs, |g, p| g.label(p, p.label()));
        let note = if self.zoomed() {
            format!(
                "{:.0}–{:.0} m（グラフの表示範囲）",
                self.window.0, self.window.1
            )
        } else {
            "1 周全体".into()
        };
        let bar = row![
            pairs,
            Space::new().width(Fill),
            text(note).size(style::text::XS).style(muted)
        ]
        .spacing(8)
        .align_y(Center)
        .padding([10, 12]);
        let Some(v) = &self.view else {
            return column![
                bar,
                container(text("左の一覧から周を選んでください").style(muted)).center(Fill)
            ]
            .into();
        };
        let (kx, ky) = self.pair.keys();
        let (ix, iy) = (vr_lab::channels::info(kx), vr_lab::channels::info(ky));
        let points = self.scatter_points(6000);
        if points.iter().all(Vec::is_empty) {
            return column![
                bar,
                container(text("このセッションにはこの組のチャンネルがありません").style(muted))
                    .center(Fill)
            ]
            .into();
        }
        let scatter = Scatter {
            series: points,
            colors: &LAP_COLORS[..v.keys.len().min(LAP_COLORS.len())],
            x: (ix.label, ix.unit),
            y: (iy.label, iy.unit),
            same_scale: self.pair.same_scale(),
            cache: &self.scatter_cache,
        };
        let mut legend = row![].spacing(12);
        for (i, name) in v.names.iter().enumerate() {
            legend = legend.push(
                text(name.clone())
                    .size(style::text::XS)
                    .color(LAP_COLORS[i % LAP_COLORS.len()]),
            );
        }
        column![
            bar,
            container(legend).padding([0, 12]),
            container(canvas::Canvas::new(scatter).width(Fill).height(Fill)).padding([4, 8]),
        ]
        .into()
    }

    fn graphs(&self) -> Element<'_, Message> {
        let picker = {
            let mut s = select(None::<String>, Message::AddChannel).placeholder("チャンネルを追加");
            for c in vr_lab::channels::all() {
                if !self.channels.contains(&c.key) {
                    s = s.option(c.key.clone(), format!("{} · {}", c.group.label(), c.label));
                }
            }
            s.width(220)
        };
        let mut chips = row![].spacing(6).align_y(Center);
        for key in &self.channels {
            let math = self.math.iter().any(|m| m.name == *key);
            let label = if math {
                format!("ƒ {key}")
            } else {
                vr_lab::channels::info(key).label
            };
            chips = chips.push(
                badge(label)
                    .variant(if math {
                        badge::Variant::Secondary
                    } else {
                        badge::Variant::Outline
                    })
                    .on_press(if math {
                        Message::RemoveMath(key.clone())
                    } else {
                        Message::RemoveChannel(key.clone())
                    }),
            );
        }
        let formula = container(
            input("ƒ 数式 名前 = 式", &self.math_input)
                .on_input(Message::MathInput)
                .on_submit(Message::AddMath),
        )
        .width(180);
        let presets = toggle_group(
            &self.preset.into_iter().collect::<Vec<_>>(),
            Message::Preset,
        )
        .size(shadcn_iced::toggle::Size::Sm);
        let presets = Preset::ALL
            .into_iter()
            .fold(presets, |g, p| g.label(p, p.label()));
        let bar = column![
            row![presets, Space::new().width(Fill), formula, picker]
                .spacing(8)
                .align_y(Center),
            chips.wrap(),
        ]
        .spacing(8)
        .padding([10, 12]);

        let Some(v) = &self.view else {
            let note = if self.loading.is_empty() {
                "左の一覧から周を選んでください"
            } else {
                "周を読み込み中…"
            };
            return column![bar, container(text(note).style(muted)).center(Fill)].into();
        };
        let mut strips = Vec::new();
        if v.keys.len() > 1 {
            strips.push(Strip {
                label: "タイム差".into(),
                unit: "s（+ 遅い）",
                series: v.delta[1..].iter().map(Vec::as_slice).collect::<Vec<_>>(),
                range: None,
                stepped: false,
                zero: true,
                first_color: 1,
                against_first: false,
                share: None,
            });
        }
        for key in &self.channels {
            let info = vr_lab::channels::info(key);
            let series: Vec<&[f64]> = v
                .overlay
                .laps
                .iter()
                .map(|l| l.channels.get(key).map_or(&[][..], Vec::as_slice))
                .collect();
            if series.iter().all(|s| s.is_empty()) {
                continue;
            }
            strips.push(Strip {
                label: info.label,
                unit: info.unit,
                series,
                range: matches!(key.as_str(), "throttle_pct" | "brake_pct" | "clutch_pct")
                    .then_some((-4.0, 104.0)),
                stepped: key == "gear",
                zero: matches!(key.as_str(), "steer_deg" | "lat_g" | "long_g" | "yaw_dps")
                    || key.ends_with("_shock_mps"),
                first_color: 0,
                against_first: true,
                share: share(key),
            });
        }
        let graph = Graph {
            grid: &v.overlay.grid,
            colors: &LAP_COLORS[..v.keys.len().min(LAP_COLORS.len())],
            names: &v.names,
            strips,
            window: self.window,
            cursor: self.cursor,
            marks: &v.marks,
            events: &v.adjustments,
            cache: &self.graph_cache,
            on: Box::new(Message::Graph),
        };
        column![
            bar,
            container(canvas::Canvas::new(graph).width(Fill).height(Fill)).padding([4, 8]),
        ]
        .into()
    }

    fn side(&self) -> Element<'_, Message> {
        let Some(v) = &self.view else {
            return Space::new().into();
        };
        let colors = LAP_COLORS;
        let map = Map {
            line: &v.line,
            window: self.window,
            cursor: self.cursor,
            color: colors[1],
            labels: &v.labels,
            stretches: &v.stretches,
            cache: &self.map_cache,
            on_pick: Box::new(Message::Pick),
        };
        let mut head = row![
            text("区間").size(style::text::XS).style(muted),
            button(if self.by_loss {
                "損の順"
            } else {
                "周の順"
            })
            .variant(Variant::Ghost)
            .size(button::Size::Sm)
            .on_press(Message::ByLoss(!self.by_loss)),
            Space::new().width(Fill)
        ]
        .spacing(6)
        .align_y(Center);
        for (k, name) in v.names.iter().enumerate().skip(1).take(3) {
            head = head.push(
                text(name.clone())
                    .size(style::text::XS)
                    .color(colors[k])
                    .width(62),
            );
        }
        let mut table = column![head].spacing(2);
        // The three stretches the first lap compared lost most in.
        let mut worst: Vec<(usize, f64)> = v
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| r.laps.get(1).map(|l| (i, l.delta_s)))
            .filter(|(_, d)| *d > 0.005)
            .collect();
        worst.sort_by(|a, b| b.1.total_cmp(&a.1));
        worst.truncate(3);
        for i in self.stretch_order() {
            let r = &v.rows[i];
            let mut line = row![
                iced::widget::mouse_area(
                    text(r.segment.name.clone())
                        .size(style::text::SM)
                        .width(Fill)
                )
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::Segment(i))
            ]
            .spacing(6)
            .align_y(Center);
            for l in r.laps.iter().skip(1).take(3) {
                line = line.push(
                    text(signed(l.delta_s))
                        .size(style::text::SM)
                        .font(font::mono())
                        .color(gain_color(l.delta_s))
                        .width(62),
                );
            }
            let mut cell = column![line].spacing(1);
            if let (Some(base), Some(first)) = (r.laps.first(), r.laps.get(1)) {
                let note = how(first, base);
                if !note.is_empty() {
                    cell = cell.push(text(note).size(style::text::XS).style(muted));
                }
            }
            let hot = worst.iter().any(|(w, _)| *w == i);
            table = table.push(container(cell).padding([3, 6]).width(Fill).style(
                move |_: &Theme| container::Style {
                    background: hot.then(|| Color::from_rgba8(0xf8, 0x71, 0x71, 0.12).into()),
                    border: iced::border::rounded(4),
                    ..Default::default()
                },
            ));
        }
        let total = v.delta.iter().skip(1).take(3).enumerate().fold(
            row![
                text("合計")
                    .size(style::text::SM)
                    .font(font::medium())
                    .width(Fill)
            ]
            .spacing(6),
            |row, (k, d)| {
                let end = d.last().copied().unwrap_or(f64::NAN);
                row.push(
                    text(signed(end))
                        .size(style::text::SM)
                        .font(font::mono())
                        .color(colors[k + 1])
                        .width(62),
                )
            },
        );
        let readout = self.cursor.map(|m| {
            let name = v
                .rows
                .iter()
                .find(|r| m >= r.segment.from_m && m < r.segment.to_m)
                .map_or(String::new(), |r| r.segment.name.clone());
            text(format!("{m:.0} m · {name}"))
                .size(style::text::XS)
                .style(muted)
        });
        let mut col = column![
            container(canvas::Canvas::new(map).width(Fill).height(Fill))
                .height(280)
                .padding(8),
        ];
        if let Some(r) = readout {
            col = col.push(container(r).padding([0, 12]));
        }
        let mut summary = column![table, separator(), total].spacing(6).padding(12);
        if self.zoomed() {
            summary = column![self.window_panel(v), separator(), summary].spacing(8);
        }
        if let Some(i) = &v.ideal {
            let mut count: Vec<(i32, usize)> = Vec::new();
            for (_, lap) in &i.from {
                match count.iter_mut().find(|(l, _)| l == lap) {
                    Some((_, n)) => *n += 1,
                    None => count.push((*lap, 1)),
                }
            }
            let parts: Vec<String> = count.iter().map(|(l, n)| format!("L{l} {n}区間")).collect();
            summary = summary.push(
                text(format!(
                    "選択周の理論ベスト {}（{}）",
                    fmt_lap(i.time_s),
                    parts.join("、")
                ))
                .size(style::text::XS)
                .style(muted),
            );
        }
        col.push(separator())
            .push(scroll_area(summary).height(Fill))
            .into()
    }
}

impl App {
    /// The zoomed stretch, lap by lap: the time through it first, then
    /// each channel's mean (by time), lowest and highest.
    fn window_panel<'a>(&'a self, v: &'a View) -> Element<'a, Message> {
        let colors = LAP_COLORS;
        let cell = |t: String, w: f32| {
            text(t)
                .size(style::text::XS)
                .font(font::mono())
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
                .wrapping(iced::widget::text::Wrapping::None)
        };
        let name = |k: usize| {
            text(v.names.get(k).cloned().unwrap_or_default())
                .size(style::text::XS)
                .color(colors[k % colors.len()])
                .width(64)
                .wrapping(iced::widget::text::Wrapping::None)
        };
        let mut panel = column![
            text(format!(
                "表示範囲 {:.0}–{:.0} m",
                self.window.0, self.window.1
            ))
            .size(style::text::XS)
            .style(muted)
        ]
        .spacing(3);
        let times = self.window_times();
        let base = times.first().copied().flatten();
        let mut through = column![text("通過タイム").size(style::text::XS).style(muted)];
        for (k, t) in times.iter().enumerate() {
            let gap = match (k, t, base) {
                (0, _, _) => String::new(),
                (_, Some(t), Some(b)) => signed(t - b),
                _ => "--".into(),
            };
            through = through.push(
                row![
                    name(k),
                    cell(t.map_or("--".into(), |t| format!("{t:.3}")), 72.0),
                    cell(gap, 72.0)
                ]
                .spacing(4),
            );
        }
        panel = panel.push(through);
        panel = panel.push(
            row![
                Space::new().width(64),
                cell("平均".into(), 72.0).style(muted),
                cell("最小".into(), 72.0).style(muted),
                cell("最大".into(), 72.0).style(muted),
            ]
            .spacing(4),
        );
        for (key, laps) in self.window_stats() {
            let label = if self.math.iter().any(|m| m.name == key) {
                key.clone()
            } else {
                let i = vr_lab::channels::info(&key);
                if i.unit.is_empty() {
                    i.label
                } else {
                    format!("{} ({})", i.label, i.unit)
                }
            };
            // A gear is a step, not a level: its mean says nothing.
            let step = key == "gear";
            let mut block = column![text(label).size(style::text::XS).style(muted)];
            for (k, st) in laps.iter().enumerate() {
                let (mean, min, max) = match st {
                    Some(s) if step => (
                        String::new(),
                        format!("{:.0}", s.min),
                        format!("{:.0}", s.max),
                    ),
                    Some(s) => (
                        graph::short(s.mean),
                        graph::short(s.min),
                        graph::short(s.max),
                    ),
                    None => ("--".into(), "--".into(), "--".into()),
                };
                block = block.push(
                    row![
                        name(k),
                        cell(mean, 72.0).color(colors[k % colors.len()]),
                        cell(min, 72.0),
                        cell(max, 72.0)
                    ]
                    .spacing(4),
                );
            }
            panel = panel.push(block);
        }
        panel.padding([0, 12]).into()
    }
}

/// The four tyres as they sit on the car: fronts over rears, coloured cold,
/// working or hot.
fn tyres<'a>(t: Option<[f64; 4]>) -> Element<'a, Message> {
    let Some(t) = t else {
        return text("--")
            .size(style::text::SM)
            .width(120)
            .align_x(iced::alignment::Horizontal::Right)
            .into();
    };
    let one = |c: f64| {
        let color = if c < 70.0 {
            Color::from_rgb8(0x60, 0xa5, 0xfa)
        } else if c > 100.0 {
            Color::from_rgb8(0xf8, 0x71, 0x71)
        } else {
            Color::from_rgb8(0xe4, 0xe4, 0xe7)
        };
        text(format!("{c:.0}"))
            .size(style::text::XS)
            .font(font::mono())
            .color(color)
            .width(28)
            .align_x(iced::alignment::Horizontal::Right)
    };
    container(column![
        row![one(t[0]), one(t[1])].spacing(4),
        row![one(t[2]), one(t[3])].spacing(4),
    ])
    .width(120)
    .align_x(iced::alignment::Horizontal::Right)
    .into()
}

fn muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(shadcn_iced::tokens(theme).palette.muted_foreground),
    }
}
