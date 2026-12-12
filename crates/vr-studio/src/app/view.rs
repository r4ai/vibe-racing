//! How the studio looks: layout and styling only. What it shows is worked
//! out in the parent module and tested there; the look is reviewed with
//! `cargo run -p vr-studio --example screens`.

use super::*;
use crate::graph;
use crate::scatter::Scatter;
use iced::widget::column;
use shadcn_iced::input_group::{group_icon_button, input_group};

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

    /// The sessions kept, one line each, on a screen of their own.
    fn library_view(&self) -> Element<'_, Message> {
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
            text("vr studio")
                .size(style::text::BASE)
                .font(font::semibold()),
            text(format!(
                "{} セッション · {}",
                entries.len(),
                vr_server::lake::size_text(total)
            ))
            .size(style::text::XS)
            .style(muted),
            Space::new().width(Fill),
            toggle_group(&[self.order], Message::Order)
                .size(shadcn_iced::toggle::Size::Sm)
                .label(Order::Newest, "新しい順")
                .label(Order::Track, "コース・車ごと"),
            container(
                input("コース・車・タグ・日付で絞り込む", &self.filter).on_input(Message::Filter)
            )
            .width(320),
            icon_button(lucide::REFRESH_CW)
                .variant(Variant::Ghost)
                .size(button::Size::Icon)
                .on_press(Message::Refresh),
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
                            "走行を残すと、ここに並びます。ゲームなしで試すには vr serve --game demo --keep-sessions",
                        ),
                )
                .center(Fill)
            ]
            .into();
        }
        const W: [f32; 7] = [150.0, 200.0, 60.0, 44.0, 84.0, 84.0, 70.0];
        let cell = |t: String, w: f32| text(t).size(style::text::SM).width(w);
        let num = |t: String, w: f32| {
            text(t)
                .size(style::text::SM)
                .font(font::mono())
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let head = |t: &'static str, w: f32| text(t).size(style::text::XS).style(muted).width(w);
        let header = row![
            head("日時", W[0]),
            head("コース", 0.0).width(Fill),
            head("車", W[1]),
            head("種類", W[2]),
            head("周", W[3]).align_x(iced::alignment::Horizontal::Right),
            head("ベスト", W[4]).align_x(iced::alignment::Horizontal::Right),
            head("平均", W[5]).align_x(iced::alignment::Horizontal::Right),
            head("タグ", 260.0),
            head("容量", W[6]).align_x(iced::alignment::Horizontal::Right),
        ]
        .spacing(16)
        .padding([6, 20]);
        let open = self.record.as_ref().map(|r| r.id.as_str());
        let mut list = column![].spacing(0);
        let shown = self.shown_sessions();
        // The best lap of each track and car, in the color of a best.
        let bests = vr_lab::library::personal_bests(entries);
        let purple = Color::from_rgb8(0xc0, 0x84, 0xfc);
        for e in &shown {
            let this_track = e.track.as_deref().unwrap_or("--");
            let is_open = open == Some(e.id.as_str());
            let when = vr_engine::fmt_utc(e.started_ms);
            let mut tags = row![].spacing(4).align_y(Center);
            for t in &e.tags {
                let b = badge(t.as_str()).variant(badge::Variant::Secondary);
                tags = tags.push(if is_open {
                    b.on_press(Message::RemoveTag(t.clone()))
                } else {
                    b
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
                    .size(style::text::SM)
                    .font(font::medium())
                    .width(Fill),
                cell(e.car.clone().unwrap_or_else(|| "--".into()), W[1]).style(muted),
                cell(vr_lab::library::kind_label(e.kind).into(), W[2]).style(muted),
                num(e.laps.to_string(), W[3]),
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
        page.push(header)
            .push(separator())
            .push(scroll_area(list).height(Fill))
            .into()
    }

    /// One session's analysis: a single bar on top, the rest for the work.
    fn session<'a>(&'a self, r: &'a SessionRecord) -> Element<'a, Message> {
        let best = r.best_lap_s();
        let modes = toggle_group(&[self.mode], Message::Mode).size(shadcn_iced::toggle::Size::Sm);
        let modes = Mode::ALL
            .into_iter()
            .fold(modes, |g, m| g.label(m, m.label()));
        let fact = |k: &'static str, v: String| {
            row![
                text(k).size(style::text::XS).style(muted),
                text(v).size(style::text::SM).font(font::semibold()),
            ]
            .spacing(5)
            .align_y(iced::Alignment::End)
        };
        let ideal = self
            .sheet
            .as_ref()
            .and_then(|s| s.ideal_by_corner_s)
            .map_or("--".into(), fmt_lap);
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
                    .size(style::text::SM)
                    .font(font::semibold())
                    .wrapping(iced::widget::text::Wrapping::None),
                text(format!(
                    "{} · {}",
                    r.car.as_deref().unwrap_or("--"),
                    vr_engine::fmt_utc(r.started_ms)
                        .get(..16)
                        .unwrap_or_default()
                ))
                .size(style::text::XS)
                .style(muted)
                .wrapping(iced::widget::text::Wrapping::None),
            ],
            container(modes).padding(iced::Padding::new(0.0).left(12)),
            Space::new().width(Fill),
            fact("ベスト", best.map_or("--".into(), fmt_lap)),
            fact("理論", ideal),
            fact("周", r.laps_completed.to_string()),
        ]
        .spacing(14)
        .align_y(Center);
        let full = self.ai == Ai::Full;
        if self.mode.beside() && !full {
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
        if self.mode.beside() && !full && self.panels.0 {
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
        let middle = if full {
            self.coach_view()
        } else {
            self.middle()
        };
        body = body.push(container(middle).width(Fill).height(Fill));
        // One column on the right: the AI when it is open, the map else.
        if self.ai == Ai::Side {
            body = body
                .push(vertical_separator())
                .push(container(self.dock()).width(DOCK_WIDTH).height(Fill));
        } else if self.mode.beside() && self.mode != Mode::Brakes && !full && self.panels.1 {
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
        let pinned = self.pinned().is_some() && self.pinned() == self.picked.first();
        let mut list = column![
            row![
                text("周").size(style::text::SM).font(font::medium()),
                text(format!("{} / {} を比較", self.picked.len(), MAX_LAPS))
                    .size(style::text::XS)
                    .style(muted),
                Space::new().width(Fill),
                // Keeps the reference for the next session of the track.
                icon_button(lucide::ANCHOR)
                    .variant(if pinned {
                        Variant::Secondary
                    } else {
                        Variant::Ghost
                    })
                    .size(button::Size::IconSm)
                    .on_press_maybe((!self.picked.is_empty()).then_some(Message::Pin(!pinned))),
            ]
            .spacing(6)
            .align_y(Center)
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
            // Pit and invalid laps say so in place of the gap to the best.
            let note = if l.pit {
                "PIT".to_string()
            } else if l.invalid {
                "無効".to_string()
            } else {
                delta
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
                    .width(30),
                text(l.time_s.map_or("--".into(), fmt_lap))
                    .size(style::text::SM)
                    .font(font::mono())
                    .width(64),
                text(note)
                    .size(style::text::XS)
                    .style(muted)
                    .width(Fill)
                    .wrapping(iced::widget::text::Wrapping::None),
            ]
            .spacing(6)
            .align_y(Center);
            if let Some(i) = at {
                line = line.push(if i == 0 {
                    Element::from(badge("基準"))
                } else {
                    // The lap compared becomes the one the others are against.
                    icon_button(lucide::ARROW_UP_TO_LINE)
                        .variant(Variant::Ghost)
                        .size(button::Size::IconXs)
                        .on_press(Message::Reference(key.clone()))
                        .into()
                });
            }
            if self.loading.contains(&key) {
                line = line.push(spinner());
            }
            list = list.push(container(line).padding([3, 4]));
        }
        scroll_area(list.padding(8)).into()
    }

    fn middle(&self) -> Element<'_, Message> {
        match self.mode {
            Mode::Graphs => self.graphs(),
            Mode::Sheet => self.sheet_view(),
            Mode::Scatter => self.scatter_view(),
            Mode::Brakes => self.brakes_view(),
            Mode::Race => self.race_view(),
            Mode::Setup => self.setup_view(),
        }
    }

    /// The stops of the reference, the most lost by the first lap
    /// compared first; a press shows one.
    fn brake_stops(&self) -> Element<'_, Message> {
        let Some(v) = &self.view else {
            return Space::new().into();
        };
        // The stops, the most lost by the first lap compared first.
        let loss = |z: &vr_lab::brake::Zone| corner_loss(v, z);
        let mut order: Vec<usize> = (0..v.brakes.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (loss(&v.brakes[a].0), loss(&v.brakes[b].0));
            b.unwrap_or(0.0).total_cmp(&a.unwrap_or(0.0))
        });
        let mut list = column![
            row![
                text("コーナー")
                    .size(style::text::XS)
                    .style(muted)
                    .width(Fill),
                text(
                    v.names
                        .get(1)
                        .map_or(String::new(), |n| format!("{n}（+ 遅い）"))
                )
                .size(style::text::XS)
                .style(muted),
            ]
            .padding([0, 8])
        ]
        .spacing(2);
        for i in order {
            let z = &v.brakes[i].0;
            let picked = Some(i) == self.stop();
            let line = row![
                text(z.corner.clone()).size(style::text::SM).width(Fill),
                text(loss(z).map_or("--".into(), |d| format!("{d:+.3}")))
                    .size(style::text::SM)
                    .font(font::mono())
                    .color_maybe(loss(z).map(gain_color)),
            ]
            .spacing(8)
            .align_y(Center);
            list = list.push(
                iced::widget::mouse_area(container(line).padding([5, 8]).width(Fill).style(
                    move |theme: &Theme| {
                        let t = shadcn_iced::tokens(theme).palette;
                        container::Style {
                            background: picked.then(|| t.accent.into()),
                            border: iced::border::rounded(6),
                            ..Default::default()
                        }
                    },
                ))
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::BrakeZone(i)),
            );
        }
        scroll_area(list.padding(8)).height(Fill).into()
    }

    /// How each lap brakes for each corner: the stops by time lost on the
    /// left; the one picked as pedal shapes over each other, where the
    /// time went and why; the balance of the car under it all.
    fn brakes_view<'a>(&'a self) -> Element<'a, Message> {
        let Some(v) = &self.view else {
            return container(text("左の周の表から周を選んでください").style(muted))
                .center(Fill)
                .into();
        };
        if v.brakes.is_empty() {
            return container(text("ブレーキを踏んだ所がありません").style(muted))
                .center(Fill)
                .into();
        }
        let (z, plot) = &v.brakes[self.stop().unwrap_or(0)];
        let head = row![
            text(z.corner.clone())
                .size(style::text::LG)
                .font(font::semibold()),
            text(format!(
                "{:.0}–{:.0} m · 最低 {}",
                z.from_m,
                z.to_m,
                z.min_kmh.map_or("--".into(), |k| format!("{k:.0} km/h"))
            ))
            .size(style::text::XS)
            .style(muted),
            Space::new().width(Fill),
            lap_legend(&v.names),
        ]
        .spacing(12)
        .align_y(Center);
        let shape = stop_graph(
            plot,
            &v.names,
            self.brake_cursor,
            &self.brake_cache,
            Box::new(Message::BrakeGraph),
            300.0,
            BRAKE_STRIPS,
        );

        let parts = stop_losses(z, &v.names);
        let cell = |t: String, color: Option<Color>| {
            text(t)
                .size(style::text::SM)
                .font(font::mono())
                .color_maybe(color)
                .width(Fill)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let label = |t: &str| text(t.to_string()).size(style::text::SM).width(130);

        // The pedal of each lap, the reference first.
        let shapes: Vec<Option<&vr_lab::brake::Shape>> =
            z.laps.iter().map(|l| l.shape.as_ref()).collect();
        let metric = |name: &str, f: &dyn Fn(&vr_lab::brake::Shape) -> String| {
            shapes.iter().fold(row![label(name)], |r, s| {
                r.push(cell(s.map_or("--".into(), f), None))
            })
        };
        let opt = |v: Option<f64>, f: &dyn Fn(f64) -> String| v.map_or("--".into(), f);
        let r0 = shapes.first().copied().flatten();
        let pedal = column![
            v.names.iter().fold(
                row![text("踏み方").size(style::text::XS).style(muted).width(130)],
                |r, n| r.push(
                    text(n.clone())
                        .size(style::text::XS)
                        .style(muted)
                        .width(Fill)
                        .align_x(iced::alignment::Horizontal::Right)
                )
            ),
            metric("踏み始め", &|s| match r0 {
                Some(r) if (s.onset_m - r.onset_m).abs() >= 1.0 => {
                    let d = s.onset_m - r.onset_m;
                    format!("{:.0} m {}", d.abs(), if d < 0.0 { "早い" } else { "遅い" })
                }
                _ => format!("{:.0} m", s.onset_m),
            }),
            metric("進入速度 km/h", &|s| opt(s.entry_kmh, &|k| format!(
                "{k:.0}"
            ))),
            metric("最低速度 km/h", &|s| opt(s.min_kmh, &|k| format!(
                "{k:.0}"
            ))),
            metric("ピーク", &|s| format!("{:.0} %", s.peak_pct)),
            metric("ピークまで", &|s| format!("{:.2} s", s.to_peak_s)),
            metric("保持", &|s| format!("{:.2} s", s.hold_s)),
            metric("抜き", &|s| format!("{:.2} s", s.release_s)),
            metric("旋回中", &|s| format!("{:.0} m", s.trail_m)),
            metric("踏み直し", &|s| format!("{}", s.reapplies)),
            metric("保持中の減速", &|s| opt(
                s.hold_decel_g,
                &|g| format!("{g:.2} G")
            )),
            metric("限界 前/後", &|s| match (s.front_slip_m, s.rear_slip_m) {
                (None, None) => "--".into(),
                (f, r) => format!("{:.0}/{:.0} m", f.unwrap_or(0.0), r.unwrap_or(0.0)),
            }),
            metric("ロック 前/後", &|s| match (s.front_lock_m, s.rear_lock_m) {
                (None, None) => "--".into(),
                (f, r) => format!("{:.0}/{:.0} m", f.unwrap_or(0.0), r.unwrap_or(0.0)),
            }),
            metric("ヨー/舵角 °/s/°", &|s| opt(s.turn, &|t| format!(
                "{t:.2}"
            ))),
        ]
        .spacing(4);

        let advice = stop_advice(z, &v.names);

        let card = |title: &'static str, body: Element<'a, Message>| {
            container(column![text(title).font(font::semibold()), body].spacing(10))
                .padding(14)
                .width(Fill)
                .style(|theme: &Theme| {
                    let t = shadcn_iced::tokens(theme).palette;
                    container::Style {
                        background: Some(t.card.into()),
                        border: iced::border::rounded(10).color(t.border).width(1),
                        ..Default::default()
                    }
                })
        };
        let section = |t: &'static str| text(t).size(style::text::LG).font(font::semibold());
        // The exit after this stop, its parts cut by the throttle.
        let exit = exit_of(v, z).map(|(e, plot)| {
            column![
                section("立ち上がり"),
                stop_graph(
                    plot,
                    &v.names,
                    None,
                    &self.exit_cache,
                    Box::new(|_| Message::BrakeGraph(Interaction::Reset)),
                    260.0,
                    EXIT_STRIPS,
                ),
                row![
                    card("どこで失ったか", exit_losses(e, &v.names))
                        .width(iced::Length::FillPortion(2)),
                    card("踏み方", exit_pedal(e, &v.names)).width(iced::Length::FillPortion(3))
                ]
                .spacing(12),
            ]
            .push((v.names.len() > 1).then(|| card("次の走行で", exit_advice(e, &v.names))))
            .spacing(12)
        });
        let detail = column![
            head,
            section("ブレーキ"),
            shape,
            // The pedal has a column more (the reference): more room.
            row![
                card("どこで失ったか", parts).width(iced::Length::FillPortion(2)),
                card("踏み方", pedal.into()).width(iced::Length::FillPortion(3))
            ]
            .spacing(12),
        ]
        .push((v.names.len() > 1).then(|| card("次の走行で", advice)))
        .push(exit)
        .push(v.balance.as_ref().map(|b| {
            let here = b.corners.get(self.stop().unwrap_or(0));
            column![
                section("曲がり方"),
                row![
                    card(
                        "このコーナーのアンダー",
                        here.map_or_else(
                            || Space::new().into(),
                            |c| corner_turning(c, &b.corners, &v.names)
                        )
                    )
                    .width(iced::Length::FillPortion(2)),
                    card("車のバランス", balance_body(Some(b), false))
                        .width(iced::Length::FillPortion(3)),
                ]
                .spacing(12),
            ]
            .spacing(12)
        }))
        .push(super::line_of(z, &v.lines).map(|c| {
            column![
                section("ライン"),
                row![
                    card("上から見たライン", line_map(c, 260.0))
                        .width(iced::Length::FillPortion(2)),
                    card("切り始めと頂点", line_table(c, &v.names))
                        .width(iced::Length::FillPortion(3)),
                ]
                .spacing(12),
                card("基準のラインからの距離", line_offsets(c, 150.0)),
            ]
            .spacing(12)
        }))
        .push(card("前後バランスとブレーキバランス", self.bias_card(v)))
        .spacing(12)
        .padding(12);
        scroll_area(detail).height(Fill).into()
    }

    /// Which end of the car reaches its limit first under braking, over
    /// every stop of every lap shown, and what half a point of brake bias
    /// off it would do.
    fn bias_card<'a>(&'a self, v: &'a View) -> Element<'a, Message> {
        let zones: Vec<vr_lab::brake::Zone> = v.brakes.iter().map(|(z, _)| z.clone()).collect();
        let bias = vr_lab::brake::setup_bias(&self.setup_rows());
        bias_body(vr_lab::brake::try_bias(&zones, bias), false)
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
        // The gaps over the race under the laps: closing on the car ahead
        // (amber) and holding off the car behind (blue).
        let log = self.race_log();
        let [ahead, behind] = vr_lab::race::gaps(&log);
        let gaps = (ahead.len() + behind.len() > 2).then(|| {
            const COLORS: [Color; 2] = [
                Color::from_rgb8(0xfb, 0xbf, 0x24),
                Color::from_rgb8(0x38, 0xbd, 0xf8),
            ];
            column![
                row![
                    text("差の推移").font(font::semibold()),
                    text("前の車").size(style::text::XS).color(COLORS[0]),
                    text("後ろの車").size(style::text::XS).color(COLORS[1]),
                ]
                .spacing(12)
                .align_y(iced::Alignment::End),
                canvas::Canvas::new(Scatter {
                    series: vec![ahead, behind],
                    colors: &COLORS,
                    x: ("周".into(), ""),
                    y: ("差".into(), "s"),
                    same_scale: false,
                    joined: 2,
                    cache: &self.gaps_cache,
                })
                .width(Fill)
                .height(240),
            ]
            .spacing(8)
            .padding(16)
        });
        let mut left = column![scroll_area(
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
        .height(Fill)]
        .width(Fill);
        if let Some(g) = gaps {
            left = left.push(separator()).push(g);
        }
        row![
            left,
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
        // The tyres of the laps shown: what the setup is read against.
        let tyres = |narrow: bool| {
            self.view.as_ref().map(|v| {
                column![
                    text("タイヤ").font(font::semibold()),
                    tyre_body(&v.tyres, narrow)
                ]
                .spacing(8)
            })
        };
        let platform = |narrow: bool| {
            self.view.as_ref().map(|v| {
                column![
                    text("車高とダンパー").font(font::semibold()),
                    platform_body(v.platform.as_ref(), narrow)
                ]
                .spacing(8)
            })
        };
        let Some(setup) = &r.setup else {
            return scroll_area(
                column![text("このセッションにはセットアップが残っていません").style(muted)]
                    .push(tyres(false))
                    .push(platform(false))
                    .spacing(16)
                    .padding(16)
                    .max_width(720),
            )
            .height(Fill)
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
        let mut side = column![]
            .push(tyres(true))
            .push(Space::new().height(12))
            .push(platform(true))
            .push(Space::new().height(12))
            .push(text("走行中の調整").font(font::semibold()))
            .spacing(4);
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

    /// The AI dashboard: one question bar over a board of panels the
    /// agent builds. The conversation is there only when asked for.
    fn coach_view(&self) -> Element<'_, Message> {
        let c = self.coach();
        // What the AI is doing, while it does it; which agent it is
        // matters to no one between runs.
        let status = match (&c.tool, c.busy) {
            (Some(_), _) => "データを確かめています…".into(),
            (None, true) => "パネルを組み立てています…".into(),
            (None, false) => String::new(),
        };
        let ask = row![
            container(self.ai_input(self.ask_hint())).width(Fill),
            button("サイドに戻す")
                .icon(lucide::MINIMIZE_2)
                .variant(Variant::Ghost)
                .size(button::Size::Sm)
                .on_press(Message::Ai(Ai::Side)),
            icon_button(lucide::X)
                .variant(Variant::Ghost)
                .size(button::Size::IconSm)
                .on_press(Message::Ai(Ai::Closed)),
        ]
        .spacing(10)
        .align_y(Center);
        let latest = c
            .log
            .iter()
            .rev()
            .find(|(w, said)| *w != Who::User && !said.is_empty())
            .map(|(_, said)| said.clone())
            .unwrap_or_default();
        let tools = row![
            // While busy the panel to come says so, where it will be.
            text(if c.busy && !c.board.surfaces.is_empty() {
                String::new()
            } else {
                status.clone()
            })
            .size(style::text::XS)
            .style(muted),
            text(latest)
                .size(style::text::XS)
                .width(Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
            button("元に戻す")
                .icon(lucide::UNDO_2)
                .variant(Variant::Ghost)
                .size(button::Size::Sm)
                .on_press_maybe((!c.busy && !c.before.is_empty()).then_some(Message::UndoBoard)),
            button(if c.show_brief {
                "要約を隠す"
            } else {
                "送る要約"
            })
            .variant(Variant::Ghost)
            .size(button::Size::Sm)
            .on_press(Message::ShowBrief(!c.show_brief)),
            button(if c.show_log {
                "やりとりを隠す"
            } else {
                "やりとり"
            })
            .variant(Variant::Ghost)
            .size(button::Size::Sm)
            .on_press(Message::ShowLog(!c.show_log)),
        ]
        .spacing(12)
        .align_y(Center);
        let mut page = column![
            container(column![ask, tools].spacing(6)).padding([10, 16]),
            separator()
        ];
        if c.show_brief && self.record.is_some() {
            page = page.push(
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
                .max_height(220)
                .style(|theme: &Theme| container::Style {
                    background: Some(shadcn_iced::tokens(theme).palette.muted.into()),
                    ..Default::default()
                }),
            );
        }
        let board: Element<'_, Message> = if c.board.surfaces.is_empty() {
            self.board_empty()
        } else {
            // Two columns, each panel under the one before it in its
            // column; a single panel has the whole width.
            let mut cols = [column![].spacing(12), column![].spacing(12)];
            let two = c.board.surfaces.len() > 1;
            if c.busy {
                let first = std::mem::replace(&mut cols[0], column![]);
                cols[0] = first.spacing(12).push(
                    container(
                        // Where the panel will come, what is going on; the
                        // command it runs is one hover away.
                        tooltip(
                            row![
                                spinner(),
                                text(status.clone()).size(style::text::XS).style(muted)
                            ]
                            .spacing(8)
                            .align_y(Center),
                            c.tool.as_deref().unwrap_or("パネルを組み立てています"),
                        ),
                    )
                    .padding(14)
                    .width(Fill)
                    .style(|theme: &Theme| {
                        let t = shadcn_iced::tokens(theme).palette;
                        container::Style {
                            border: iced::border::rounded(10).color(t.border).width(1),
                            ..Default::default()
                        }
                    }),
                );
            }
            for (i, surface) in c.board.surfaces.iter().enumerate() {
                let k = if two { i % 2 } else { 0 };
                let col = std::mem::replace(&mut cols[k], column![]);
                cols[k] = col.push(self.surface_card(surface)).spacing(12);
            }
            let [left, right] = cols;
            let grid = if two {
                row![left.width(Fill), right.width(Fill)].spacing(12)
            } else {
                row![left.width(Fill)]
            };
            scroll_area(container(grid).padding(16)).height(Fill).into()
        };
        let mut body = row![container(board).width(Fill).height(Fill)];
        if c.show_log {
            body = body
                .push(vertical_separator())
                .push(container(self.coach_log()).width(360).height(Fill));
        }
        page.push(body).into()
    }

    /// The board before the first answer: what it does, and questions to
    /// start from.
    fn board_empty(&self) -> Element<'_, Message> {
        let list = self
            .suggestions()
            .into_iter()
            .fold(column![].spacing(8).max_width(560), |l, q| {
                l.push(suggestion(q))
            });
        container(list).center(Fill).into()
    }

    /// The box questions are typed in, with send (or stop while the AI
    /// answers) at its end.
    /// Panels too narrow for a row of numbers side by side: beside the
    /// analysis, or on the board with the log open beside it.
    fn narrow(&self) -> bool {
        self.ai == Ai::Side || (self.ai == Ai::Full && self.coach().show_log)
    }

    /// The input's hint: empty, Enter asks about the stretch zoomed on.
    fn ask_hint(&self) -> &'static str {
        if self.selection_question().is_some() {
            "この区間について聞く…"
        } else {
            "この画面について聞く…"
        }
    }

    fn ai_input<'a>(&'a self, hint: &'a str) -> Element<'a, Message> {
        let c = self.coach();
        let end = if c.busy {
            group_icon_button(lucide::SQUARE).on_press(Message::StopCoach)
        } else {
            group_icon_button(lucide::ARROW_UP).on_press(Message::Ask)
        };
        input_group(
            input(hint, &c.input)
                .id(AI_INPUT)
                .on_input(Message::CoachInput)
                .on_submit(Message::Ask),
        )
        .trailing_button(end)
        .into()
    }

    /// The AI beside the analysis: what it is told, the answers as a
    /// conversation, newest at the bottom by the box to ask in.
    fn dock(&self) -> Element<'_, Message> {
        let c = self.coach();
        // Each says what it does on hover; undo stays away from close.
        let ghost = |icon: Icon, tip: &'static str, on: Option<Message>| {
            tooltip(
                icon_button(icon)
                    .variant(Variant::Ghost)
                    .size(button::Size::IconSm)
                    .on_press_maybe(on),
                tip,
            )
        };
        let head = row![
            lucide::SPARKLES.sized(16),
            text("AI").font(font::semibold()),
            ghost(
                lucide::UNDO_2,
                "パネルを前の状態に戻す",
                (!c.busy && !c.before.is_empty()).then_some(Message::UndoBoard)
            ),
            Space::new().width(Fill),
            ghost(
                if c.show_brief {
                    lucide::EYE_OFF
                } else {
                    lucide::EYE
                },
                "AI に送る内容を見る",
                Some(Message::ShowBrief(!c.show_brief))
            ),
            ghost(
                lucide::MAXIMIZE_2,
                "答えを全画面で並べる",
                Some(Message::Ai(Ai::Full))
            ),
            ghost(
                lucide::X,
                "閉じる（答えは残る）",
                Some(Message::Ai(Ai::Closed))
            ),
        ]
        .spacing(4)
        .align_y(Center);
        // What goes with a question, always in view: no guessing what the
        // AI is looking at.
        let told = self
            .ai_context()
            .split(" · ")
            .fold(row![].spacing(4), |r, part| {
                r.push(badge(part.to_string()).variant(shadcn_iced::badge::Variant::Secondary))
            })
            .wrap();
        let mut top = column![head, told].spacing(8);
        // The one thing to try next run stays in view, however far the
        // answers scroll.
        if let Some(todo) = super::board::next_run(&c.board) {
            top = top.push(next_run(&todo));
        }
        let mut page = column![container(top).padding([8, 12]), separator()];
        if c.show_brief && self.record.is_some() {
            page = page.push(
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
                .padding([8, 12])
                .max_height(200)
                .style(|theme: &Theme| container::Style {
                    background: Some(shadcn_iced::tokens(theme).palette.muted.into()),
                    ..Default::default()
                }),
            );
        }
        let thread: Element<'_, Message> = if c.board.surfaces.is_empty() && c.log.is_empty() {
            self.dock_empty()
        } else {
            // Earlier answers fold to a line each; the last question's
            // answer follows it in full, its words before its panels, as
            // in a conversation.
            let last = |s: &&vr_lab::board::Surface| {
                s.question.as_deref() == Some(c.question.as_str()) && !c.question.is_empty()
            };
            let mut items: Vec<Element<'_, Message>> = Vec::new();
            for s in c.board.surfaces.iter().filter(|s| !last(s)) {
                if c.unfolded.contains(&s.id) {
                    items.push(self.surface_card(s));
                } else {
                    items.push(folded(s));
                }
            }
            if !c.question.is_empty() {
                items.push(
                    column![asked(&c.question)]
                        // Only when the view has moved since: the header
                        // already says what is on screen now.
                        .push(
                            c.asked_with
                                .get(&c.question)
                                .filter(|w| **w != self.ai_context())
                                .map(|w| {
                                    container(text(w.clone()).size(style::text::XS).style(muted))
                                        .width(Fill)
                                        .align_x(iced::Alignment::End)
                                }),
                        )
                        .spacing(4)
                        .into(),
                );
            }
            // Only what was said since the last question: an older answer
            // under the new question would read as its answer.
            let latest = c
                .log
                .iter()
                .rev()
                .take_while(|(w, _)| *w != Who::User)
                .find(|(_, said)| !said.is_empty());
            if let Some((who, said)) = latest {
                let words = text(said.clone())
                    .size(style::text::SM)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
                items.push(if *who == Who::Note {
                    words.style(muted).into()
                } else {
                    words.into()
                });
            }
            for s in c.board.surfaces.iter().filter(last) {
                items.push(self.surface_card(s));
            }
            if c.busy {
                // Plain words; the command it runs is one hover away.
                let busy = row![
                    spinner(),
                    text(match c.tool {
                        Some(_) => "データを確かめています…",
                        None => "パネルを組み立てています…",
                    })
                    .size(style::text::XS)
                    .style(muted)
                ]
                .spacing(8)
                .align_y(Center);
                items.push(match &c.tool {
                    Some(t) => tooltip(busy, t.as_str()).into(),
                    None => busy.into(),
                });
            }
            // From the top: earlier answers are a line each, so the last
            // question and its conclusion are what shows first.
            scroll_area(
                iced::widget::Column::with_children(items)
                    .spacing(16)
                    .padding(12),
            )
            .height(Fill)
            .into()
        };
        page.push(container(thread).height(Fill))
            .push(separator())
            .push(
                // Empty, Enter asks about the stretch: the hint says so.
                container(self.ai_input(self.ask_hint())).padding(12),
            )
            .into()
    }

    /// The AI beside the analysis before the first question: what it does,
    /// and questions to start from, the selection's first.
    fn dock_empty(&self) -> Element<'_, Message> {
        // Few, so they are read: the stretch first, then what the tab is for.
        let list = self
            .suggestions()
            .into_iter()
            .fold(column![].spacing(8), |l, q| l.push(suggestion(q)));
        scroll_area(container(list).padding(12)).height(Fill).into()
    }

    /// The conversation behind the board.
    fn coach_log(&self) -> Element<'_, Message> {
        let mut log = column![].spacing(10);
        for (who, said) in &self.coach().log {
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
        scroll_area(log.padding(12)).height(Fill).into()
    }

    /// One answer on the board: its title, the question, and its parts.
    fn surface_card<'a>(&'a self, s: &'a vr_lab::board::Surface) -> Element<'a, Message> {
        let asked = s.question.as_ref();
        let mut head = column![].spacing(2).width(Fill);
        if let Some(t) = &s.title {
            head = head.push(text(t.clone()).font(font::semibold()));
        }
        // Which laps and stretch it is about: an answer may be on another
        // corner than the one on screen now.
        if let Some(scope) = self.card_scope(s) {
            let mut r = row![].spacing(4);
            for part in scope.split(" · ") {
                r = r.push(badge(part.to_string()).variant(shadcn_iced::badge::Variant::Outline));
            }
            head = head.push(r.wrap());
        }
        // Beside the analysis the question is the bubble above.
        if let Some(q) = asked.filter(|_| self.ai == Ai::Full) {
            head = head.push(text(q.clone()).size(style::text::XS).style(muted));
        }
        let first = self
            .coach()
            .board
            .surfaces
            .first()
            .is_some_and(|f| f.id == s.id);
        // Beside the analysis the answers run in the order asked: only
        // the whole board has a top to raise a panel to.
        let raise = (self.ai == Ai::Full).then(|| {
            icon_button(lucide::ARROW_UP_TO_LINE)
                .variant(Variant::Ghost)
                .size(button::Size::IconSm)
                .on_press_maybe((!first).then(|| Message::RaisePanel(s.id.clone())))
        });
        let open = super::board::focus_of(s).map(|_| {
            tooltip(
                icon_button(lucide::CHART_LINE)
                    .variant(Variant::Ghost)
                    .size(button::Size::IconSm)
                    .on_press(Message::OpenInGraphs(s.id.clone())),
                "グラフで開く（この周と区間）",
            )
        });
        let fold = (self.ai == Ai::Side && self.coach().unfolded.contains(&s.id)).then(|| {
            icon_button(lucide::CHEVRON_DOWN)
                .variant(Variant::Ghost)
                .size(button::Size::IconSm)
                .on_press(Message::Unfold(s.id.clone()))
        });
        let top = row![
            fold,
            head,
            open,
            raise,
            icon_button(lucide::X)
                .variant(Variant::Ghost)
                .size(button::Size::IconSm)
                .on_press(Message::ClosePanel(s.id.clone())),
        ]
        .align_y(iced::Alignment::Start);
        let body: Element<'a, Message> = if s.components.contains_key("root") {
            self.part(s, "root", 0)
        } else {
            text("組み立て中…")
                .size(style::text::SM)
                .style(muted)
                .into()
        };
        container(column![top, body].spacing(10))
            .padding(14)
            .width(Fill)
            .style(|theme: &Theme| {
                let t = shadcn_iced::tokens(theme).palette;
                container::Style {
                    background: Some(t.card.into()),
                    border: iced::border::rounded(10).color(t.border).width(1),
                    ..Default::default()
                }
            })
            .into()
    }

    /// A component of a surface and the ones inside it.
    fn part<'a>(
        &'a self,
        s: &'a vr_lab::board::Surface,
        id: &str,
        depth: usize,
    ) -> Element<'a, Message> {
        use vr_lab::board::Node;
        let Some(node) = s.components.get(id).filter(|_| depth < 16) else {
            return Space::new().into();
        };
        let pid = (s.id.clone(), id.to_string());
        let lap_panel =
            |draw: &dyn Fn(&'a LapPanel) -> Element<'a, Message>| -> Element<'a, Message> {
                match (
                    self.coach().panels.get(&pid),
                    self.coach().problems.get(&pid),
                ) {
                    (Some(p), _) => draw(p),
                    (None, Some(e)) => text(format!("描けません: {e}"))
                        .size(style::text::XS)
                        .style(muted)
                        .into(),
                    (None, None) => {
                        container(text("周を読み込み中…").size(style::text::XS).style(muted))
                            .height(120)
                            .center_y(120)
                            .into()
                    }
                }
            };
        match node {
            // A guess reads apart from what the data says: muted, under
            // the mark of a number with no source.
            Node::Text { text: t, variant }
                if variant.as_deref() != Some("h2")
                    && super::board::split_guess(&s.text(t)).1.is_some() =>
            {
                let (fact, guess) = super::board::split_guess(&s.text(t));
                column![]
                    .push((!fact.is_empty()).then(|| text(fact).size(style::text::SM)))
                    .push(guess.map(|g| {
                        tooltip(
                            row![
                                lucide::CIRCLE_HELP.sized(12).style(muted),
                                text(g)
                                    .size(style::text::SM)
                                    .style(muted)
                                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                            ]
                            .spacing(6),
                            "AI の推測。データでは確かめていません",
                        )
                    }))
                    .spacing(4)
                    .into()
            }
            Node::Text { text: t, variant } => {
                let words = text(s.text(t));
                match variant.as_deref() {
                    Some("h2") => words.size(style::text::LG).font(font::semibold()).into(),
                    Some("caption") => words.size(style::text::XS).style(muted).into(),
                    _ => words.size(style::text::SM).into(),
                }
            }
            // Beside the analysis, or beside the log, a row of numbers or
            // charts has no room:
            // its parts go one under the other. Buttons stay side by side
            // and wrap.
            Node::Row { children }
                if self.narrow()
                    && children
                        .iter()
                        .any(|c| !matches!(s.components.get(c), Some(Node::Button { .. }))) =>
            {
                children
                    .iter()
                    .fold(column![].spacing(10), |col, c| {
                        col.push(self.part(s, c, depth + 1))
                    })
                    .into()
            }
            Node::Row { children } if self.narrow() => children
                .iter()
                .fold(row![].spacing(8), |r, c| r.push(self.part(s, c, depth + 1)))
                .wrap()
                .into(),
            Node::Row { children } => children
                .iter()
                .fold(row![].spacing(12), |r, c| {
                    r.push(container(self.part(s, c, depth + 1)).width(Fill))
                })
                .into(),
            Node::Column { children } => children
                .iter()
                .fold(column![].spacing(10), |col, c| {
                    col.push(self.part(s, c, depth + 1))
                })
                .into(),
            Node::Card { child } => container(self.part(s, child, depth + 1))
                .padding(10)
                .width(Fill)
                .style(|theme: &Theme| container::Style {
                    background: Some(shadcn_iced::tokens(theme).palette.muted.into()),
                    border: iced::border::rounded(8),
                    ..Default::default()
                })
                .into(),
            Node::Divider {} => separator().into(),
            Node::Button { child, .. } => {
                let label = match s.components.get(child) {
                    Some(Node::Text { text: t, .. }) => s.text(t),
                    _ => child.clone(),
                };
                button(label)
                    .variant(Variant::Outline)
                    .size(button::Size::Sm)
                    .on_press_maybe(
                        (!self.coach().busy)
                            .then(|| Message::BoardAction(s.id.clone(), id.to_string())),
                    )
                    .into()
            }
            Node::Callout { text: t, tone } => {
                let said = s.text(t);
                // Beside the analysis the newest one is pinned at the top.
                let pinned = super::board::next_run(&self.coach().board);
                if self.ai == Ai::Side && pinned.as_deref() == Some(said.as_str()) {
                    return Space::new().into();
                }
                if tone.as_deref() == Some("warning") {
                    alert(said).icon(lucide::TRIANGLE_ALERT).into()
                } else {
                    next_run(&said)
                }
            }
            Node::Stat {
                label,
                value,
                delta,
                tone,
                source,
            } => {
                // A number typed into the answer with nowhere to check it
                // is shown quieter than one with its source.
                let value = text(s.text(value))
                    .size(style::text::XL)
                    .font(font::semibold());
                let mut col = column![
                    text(s.text(label)).size(style::text::XS).style(muted),
                    if source.is_some() {
                        value
                    } else {
                        value.style(muted)
                    }
                ]
                .spacing(2);
                if let Some(d) = delta {
                    let color = match tone.as_deref() {
                        Some("good") => Some(gain_color(-1.0)),
                        Some("bad") => Some(gain_color(1.0)),
                        _ => None,
                    };
                    col = col.push(text(s.text(d)).size(style::text::SM).color_maybe(color));
                }
                col = col.push(match source {
                    Some(src) => provenance(src),
                    None => unsourced(),
                });
                col.into()
            }
            Node::Table {
                columns,
                rows,
                source,
            } => {
                let head = columns.iter().fold(row![].spacing(10), |r, c| {
                    r.push(
                        text(c.clone())
                            .size(style::text::XS)
                            .style(muted)
                            .width(Fill),
                    )
                });
                let mut t = column![head].spacing(4);
                for cells in s.cells(rows) {
                    t = t.push(cells.into_iter().fold(row![].spacing(10), |r, c| {
                        r.push(text(c).size(style::text::SM).font(font::mono()).width(Fill))
                    }));
                }
                if let Some(src) = source {
                    t = t.push(provenance(src));
                }
                t.into()
            }
            Node::LapGraph { channels, .. } => lap_panel(&|p: &'a LapPanel| {
                let strips = lap_strips(&p.overlay, &p.delta, channels);
                let n = strips.len().max(1) as f32;
                let pid = pid.clone();
                let graph = Graph {
                    grid: &p.overlay.grid,
                    colors: &LAP_COLORS[..p.keys.len().min(LAP_COLORS.len())],
                    names: &p.names,
                    strips,
                    window: p.window,
                    cursor: p.cursor,
                    marks: &[],
                    events: &[],
                    cache: &p.cache,
                    on: Box::new(move |i| Message::BoardGraph(pid.clone(), i)),
                    time: None,
                };
                column![
                    lap_legend(&p.names),
                    canvas::Canvas::new(graph)
                        .width(Fill)
                        .height(60.0 + 110.0 * n),
                ]
                .spacing(4)
                .into()
            }),
            Node::Scatter { x, y, .. } => lap_panel(&|p: &'a LapPanel| {
                let (ix, iy) = (vr_lab::channels::info(x), vr_lab::channels::info(y));
                let same = matches!((x.as_str(), y.as_str()), ("lat_g", "long_g"));
                column![
                    lap_legend(&p.names),
                    canvas::Canvas::new(Scatter {
                        series: p.points(x, y),
                        colors: &LAP_COLORS[..p.keys.len().min(LAP_COLORS.len())],
                        x: (ix.label, ix.unit),
                        y: (iy.label, iy.unit),
                        same_scale: same,
                        joined: 0,
                        cache: &p.cache,
                    })
                    .width(Fill)
                    .height(if self.ai == Ai::Side { 240 } else { 320 }),
                ]
                .spacing(4)
                .into()
            }),
            Node::TrackMap { .. } => lap_panel(&|p: &'a LapPanel| {
                let pid = pid.clone();
                canvas::Canvas::new(Map {
                    line: &p.line,
                    window: p.window,
                    cursor: p.cursor,
                    color: LAP_COLORS[1],
                    labels: &[],
                    stretches: &[],
                    cache: &p.cache,
                    on_pick: Box::new(move |m| {
                        Message::BoardGraph(pid.clone(), Interaction::Hover(Some(m)))
                    }),
                })
                .width(Fill)
                // Beside the analysis the main map is a click away: a
                // small one is enough to say where.
                .height(if self.ai == Ai::Side { 180 } else { 260 })
                .into()
            }),
            Node::CornerTable { .. } => lap_panel(&|p: &'a LapPanel| {
                let mut head = row![
                    text("コーナー")
                        .size(style::text::XS)
                        .style(muted)
                        .width(90)
                ]
                .spacing(10);
                for n in p.names.iter().skip(1) {
                    head = head.push(
                        text(format!("{n}（+ 遅い）"))
                            .size(style::text::XS)
                            .style(muted)
                            .width(Fill),
                    );
                }
                let mut rows: Vec<&vr_lab::compare::SegmentRow> = p.rows.iter().collect();
                let loss = |r: &vr_lab::compare::SegmentRow| {
                    r.laps.iter().skip(1).map(|l| l.delta_s).fold(0.0, f64::max)
                };
                rows.sort_by(|a, b| loss(b).total_cmp(&loss(a)));
                let mut t = column![head].spacing(3);
                for r in rows.into_iter().take(8) {
                    let mut line =
                        row![text(r.segment.name.clone()).size(style::text::SM).width(90)]
                            .spacing(10);
                    for l in r.laps.iter().skip(1) {
                        line = line.push(
                            text(format!("{:+.3}", l.delta_s))
                                .size(style::text::SM)
                                .font(font::mono())
                                .color(gain_color(l.delta_s))
                                .width(Fill),
                        );
                    }
                    // A corner pressed opens in the graphs.
                    let at = (r.segment.from_m, r.segment.to_m);
                    t = t.push(
                        iced::widget::mouse_area(line)
                            .interaction(iced::mouse::Interaction::Pointer)
                            .on_press(Message::ShowStretch(p.keys.clone(), at)),
                    );
                }
                column![t, verified("損の大きい 8 区間".into())]
                    .spacing(6)
                    .into()
            }),
            Node::BrakeStop { corner, .. } => lap_panel(&|p: &'a LapPanel| {
                let Some(i) = super::pick_stop(&p.brakes, &p.exits, corner.as_deref()) else {
                    return text("ブレーキを踏んだ所がありません")
                        .size(style::text::XS)
                        .style(muted)
                        .into();
                };
                let (z, plot) = &p.brakes[i];
                // Asked for a corner it cannot find: says so, shows the worst.
                let missing = corner.as_deref().filter(|c| *c != z.corner).map(|c| {
                    text(format!(
                        "{c} のブレーキは見つかりません。損の大きい所を出しています"
                    ))
                    .size(style::text::XS)
                    .style(muted)
                });
                let head = row![
                    text(z.corner.clone()).font(font::semibold()),
                    text(format!(
                        "{:.0}–{:.0} m · 最低 {}",
                        z.from_m,
                        z.to_m,
                        z.min_kmh.map_or("--".into(), |k| format!("{k:.0} km/h"))
                    ))
                    .size(style::text::XS)
                    .style(muted),
                    Space::new().width(Fill),
                    tooltip(
                        icon_button(lucide::CHART_LINE)
                            .variant(Variant::Ghost)
                            .size(button::Size::IconSm)
                            .on_press(Message::ShowStop(p.keys.clone(), Some(z.corner.clone()))),
                        "コーナーのタブで開く",
                    ),
                ]
                .spacing(10)
                .align_y(Center);
                column![
                    head,
                    lap_legend(&p.names),
                    // The plot is of the stop alone: the pointer does not
                    // move the board's, which is on distance.
                    stop_graph(
                        plot,
                        &p.names,
                        None,
                        &p.cache,
                        Box::new(|_| Message::BrakeGraph(Interaction::Reset)),
                        if self.ai == Ai::Side { 180.0 } else { 240.0 },
                        BRAKE_STRIPS,
                    ),
                    stop_losses(z, &p.names),
                    stop_advice(z, &p.names),
                    verified("画面で計算".into()),
                ]
                .push(missing)
                .spacing(8)
                .into()
            }),
            Node::CornerExit { corner, .. } => lap_panel(&|p: &'a LapPanel| {
                let at = corner
                    .as_deref()
                    .and_then(|c| p.exits.iter().position(|(e, _)| e.corner == c));
                let worst = || {
                    let loss = |i: usize| p.exits[i].0.laps.get(1).map_or(0.0, |l| l.total_s);
                    (0..p.exits.len()).max_by(|&a, &b| loss(a).total_cmp(&loss(b)).then(b.cmp(&a)))
                };
                let Some(i) = at.or_else(worst) else {
                    return text("立ち上がりが見つかりません")
                        .size(style::text::XS)
                        .style(muted)
                        .into();
                };
                let (e, plot) = &p.exits[i];
                let missing = corner.as_deref().filter(|c| *c != e.corner).map(|c| {
                    text(format!(
                        "{c} の立ち上がりは見つかりません。損の大きい所を出しています"
                    ))
                    .size(style::text::XS)
                    .style(muted)
                });
                let head = row![
                    text(format!("{} 立ち上がり", e.corner)).font(font::semibold()),
                    text(format!("{:.0}–{:.0} m", e.from_m, e.to_m))
                        .size(style::text::XS)
                        .style(muted),
                    Space::new().width(Fill),
                    tooltip(
                        icon_button(lucide::CHART_LINE)
                            .variant(Variant::Ghost)
                            .size(button::Size::IconSm)
                            .on_press(Message::ShowStop(p.keys.clone(), Some(e.corner.clone()))),
                        "コーナーのタブで開く",
                    ),
                ]
                .spacing(10)
                .align_y(Center);
                column![
                    head,
                    lap_legend(&p.names),
                    stop_graph(
                        plot,
                        &p.names,
                        None,
                        &p.cache,
                        Box::new(|_| Message::BrakeGraph(Interaction::Reset)),
                        if self.ai == Ai::Side { 180.0 } else { 240.0 },
                        EXIT_STRIPS,
                    ),
                    exit_losses(e, &p.names),
                    exit_advice(e, &p.names),
                    verified("画面で計算".into()),
                ]
                .push(missing)
                .spacing(8)
                .into()
            }),
            Node::CornerLine { corner, .. } => lap_panel(&|p: &'a LapPanel| {
                let Some(i) = super::pick_stop(&p.brakes, &p.exits, corner.as_deref()) else {
                    return text("コーナーが見つかりません")
                        .size(style::text::XS)
                        .style(muted)
                        .into();
                };
                let z = &p.brakes[i].0;
                let Some(c) = super::line_of(z, &p.lines) else {
                    return text("ヨーレートと速度がそろわず、ラインはわかりません")
                        .size(style::text::XS)
                        .style(muted)
                        .into();
                };
                let missing = corner.as_deref().filter(|c| *c != z.corner).map(|c| {
                    text(format!(
                        "{c} は見つかりません。損の大きいコーナーを出しています"
                    ))
                    .size(style::text::XS)
                    .style(muted)
                });
                let head = row![
                    text(format!("{} ライン", c.corner)).font(font::semibold()),
                    text(format!("{:.0}–{:.0} m", c.from_m, c.to_m))
                        .size(style::text::XS)
                        .style(muted),
                    Space::new().width(Fill),
                    tooltip(
                        icon_button(lucide::CHART_LINE)
                            .variant(Variant::Ghost)
                            .size(button::Size::IconSm)
                            .on_press(Message::ShowStop(p.keys.clone(), Some(z.corner.clone()))),
                        "コーナーのタブで開く",
                    ),
                ]
                .spacing(10)
                .align_y(Center);
                let side = self.ai == Ai::Side;
                let pictures: Element<'a, Message> = if side {
                    column![line_map(c, 180.0), line_offsets(c, 110.0)]
                        .spacing(8)
                        .into()
                } else {
                    row![
                        container(line_map(c, 220.0)).width(iced::Length::FillPortion(2)),
                        container(line_offsets(c, 220.0)).width(iced::Length::FillPortion(3)),
                    ]
                    .spacing(12)
                    .into()
                };
                column![
                    head,
                    lap_legend(&p.names),
                    pictures,
                    line_table(c, &p.names),
                    verified("画面で計算".into()),
                ]
                .push(missing)
                .spacing(8)
                .into()
            }),
            Node::Platform { .. } => lap_panel(&|p: &'a LapPanel| {
                column![
                    platform_body(p.platform.as_ref(), self.ai == Ai::Side),
                    verified("画面で計算".into()),
                ]
                .spacing(8)
                .into()
            }),
            Node::TyreWindow { .. } => lap_panel(&|p: &'a LapPanel| {
                column![
                    tyre_body(&p.tyres, self.ai == Ai::Side),
                    verified("画面で計算".into()),
                ]
                .spacing(8)
                .into()
            }),
            Node::Understeer { .. } => lap_panel(&|p: &'a LapPanel| {
                column![
                    balance_body(p.balance.as_ref(), self.ai == Ai::Side),
                    verified("画面で計算".into()),
                ]
                .spacing(8)
                .into()
            }),
            Node::BrakeBalance { .. } => lap_panel(&|p: &'a LapPanel| {
                let zones: Vec<vr_lab::brake::Zone> =
                    p.brakes.iter().map(|(z, _)| z.clone()).collect();
                let bias = vr_lab::brake::setup_bias(&self.setup_rows());
                column![
                    bias_body(vr_lab::brake::try_bias(&zones, bias), self.ai == Ai::Side),
                    verified("画面で計算".into()),
                ]
                .spacing(8)
                .into()
            }),
            Node::Measure {
                label,
                window: (a, b),
                ..
            } => lap_panel(&|p: &'a LapPanel| {
                let mut col =
                    column![text(s.text(label)).size(style::text::XS).style(muted)].spacing(3);
                for (i, m) in super::board::measured(node, p).into_iter().enumerate() {
                    let swatch = LAP_COLORS[i.min(LAP_COLORS.len() - 1)];
                    let mut line = row![
                        text(m.name).size(style::text::SM).color(swatch).width(30),
                        text(m.value)
                            .size(style::text::BASE)
                            .font(font::mono())
                            .wrapping(iced::widget::text::Wrapping::None),
                    ]
                    .spacing(8)
                    .align_y(Center);
                    if let Some((d, gain)) = m.against {
                        line = line.push(
                            text(d)
                                .size(style::text::XS)
                                .font(font::mono())
                                .color_maybe(gain.map(gain_color))
                                .wrapping(iced::widget::text::Wrapping::None),
                        );
                    }
                    col = col.push(line);
                }
                // The stretch only when it is not the card's own, which
                // its badge already says.
                let w = (a.min(*b), a.max(*b));
                let own = super::board::focus_of(s).is_some_and(|(_, f)| f == w);
                col.push(verified(if own {
                    "画面で計算".into()
                } else {
                    format!("{:.0}–{:.0} m", w.0, w.1)
                }))
                .into()
            }),
            Node::Histogram { channel, .. } => lap_panel(&|p: &'a LapPanel| {
                let Some((labels, shares)) = super::board::bands(node, p) else {
                    return text(format!("{channel} がありません"))
                        .size(style::text::XS)
                        .style(muted)
                        .into();
                };
                let info = vr_lab::channels::info(channel);
                // Laps alike: one set of bars, and that they are alike.
                let same = super::board::alike(&shares);
                let shares = if same { shares[..1].to_vec() } else { shares };
                let mut t = column![
                    lap_legend(&p.names),
                    text(format!("{}（{}）ごとの時間の割合", info.label, info.unit))
                        .size(style::text::XS)
                        .style(muted),
                ]
                .spacing(3);
                for (k, label) in labels.into_iter().enumerate() {
                    let mut bars = column![].spacing(1).width(Fill);
                    for (i, lap) in shares.iter().enumerate() {
                        let share = lap.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                        let color = LAP_COLORS[i.min(LAP_COLORS.len() - 1)];
                        let filled = (share * 1000.0).round() as u16;
                        bars = bars.push(
                            row![
                                container(Space::new())
                                    .width(iced::Length::FillPortion(filled.max(1)))
                                    .height(7)
                                    .style(move |_: &Theme| container::Style {
                                        background: Some(
                                            if filled == 0 {
                                                Color::TRANSPARENT
                                            } else {
                                                color
                                            }
                                            .into(),
                                        ),
                                        border: iced::border::rounded(2),
                                        ..Default::default()
                                    }),
                                Space::new()
                                    .width(iced::Length::FillPortion(1000 - filled.min(999))),
                                text(format!("{:.0}%", share * 100.0))
                                    .size(style::text::XS)
                                    .font(font::mono())
                                    .width(40)
                                    .align_x(iced::alignment::Horizontal::Right),
                            ]
                            .spacing(6)
                            .align_y(Center),
                        );
                    }
                    t = t.push(
                        row![
                            text(label)
                                .size(style::text::XS)
                                .font(font::mono())
                                .width(80),
                            bars
                        ]
                        .spacing(8)
                        .align_y(Center),
                    );
                }
                t.push(same.then(|| {
                    text(format!("{} 周とも差は 1 % 未満", p.names.len()))
                        .size(style::text::XS)
                        .style(muted)
                }))
                .push(verified("画面で計算".into()))
                .into()
            }),
            Node::SetupDiff { .. } => {
                let rows = super::board::setup_shown(node, self.setup_rows());
                if rows.is_empty() {
                    return text(if self.previous.is_none() {
                        "比べる前回の走行（同じ車・コース）がありません"
                    } else {
                        "前回からセットアップは変わっていません"
                    })
                    .size(style::text::SM)
                    .style(muted)
                    .into();
                }
                let mut t = column![].spacing(3);
                for r in rows {
                    let mut line = row![
                        text(format!(
                            "{} / {}",
                            r.group
                                .split('/')
                                .map(vr_lab::race::label)
                                .collect::<Vec<_>>()
                                .join(" / "),
                            vr_lab::race::label(&r.name)
                        ))
                        .size(style::text::SM)
                        .width(Fill),
                    ]
                    .spacing(10)
                    .align_y(Center);
                    if let Some(b) = r.before {
                        line = line.push(
                            text(b)
                                .size(style::text::SM)
                                .font(font::mono())
                                .style(muted),
                        );
                        line = line.push(text("→").size(style::text::SM).style(muted));
                    }
                    line = line.push(text(r.value).size(style::text::SM).font(font::mono()));
                    if let Some(d) = r.delta {
                        line = line.push(
                            text(d)
                                .size(style::text::XS)
                                .font(font::mono())
                                .color(Color::from_rgb8(0xfb, 0xbf, 0x24))
                                .width(70)
                                .align_x(iced::alignment::Horizontal::Right),
                        );
                    }
                    t = t.push(line);
                }
                t.push(verified("前回の記録と比較".into())).into()
            }
            Node::LapTimes {} => match (&self.sheet, self.coach().trends.get(&pid)) {
                (Some(sheet), Some(cache)) => lap_times_chart(sheet, cache, 240.0)
                    .map_or_else(|| Space::new().into(), Element::from),
                _ => text("ランシートを作成中…")
                    .size(style::text::XS)
                    .style(muted)
                    .into(),
            },
        }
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
        // The run's lap times under the table: the pace of the clean laps
        // joined, the others (first lap, pits, flags) as grey points.
        let trend = lap_times_chart(s, &self.trend_cache, 220.0);
        let mut page = column![scroll_area(rows.padding(12)).height(Fill)];
        if let Some(t) = trend {
            page = page.push(separator()).push(container(t).padding([8, 12]));
        }
        if let Some(p) = vr_lab::pace::pace(&s.rows) {
            page = page.push(container(pace_line(&p)).padding([0, 12]));
        }
        page.push(container(foot).padding([8, 12])).into()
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
                container(text("左の周の表から周を選んでください").style(muted)).center(Fill)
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
            joined: 0,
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
            s.width(170)
        };
        let mut chips: Vec<Element<'_, Message>> = Vec::new();
        for key in &self.channels {
            let math = self.math.iter().any(|m| m.name == *key);
            let label = if math {
                format!("ƒ {key}")
            } else {
                vr_lab::channels::info(key).label
            };
            chips.push(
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
                    })
                    .into(),
            );
        }
        let formula = container(
            input("ƒ 数式 名前 = 式", &self.math_input)
                .on_input(Message::MathInput)
                .on_submit(Message::AddMath),
        )
        .width(160);
        let presets = Preset::ALL.into_iter().fold(
            select(self.preset, Message::Preset).placeholder("自分の組み合わせ"),
            |s, p| s.option(p, p.label()),
        );
        // Always one line: the set on the left, how to draw more on the
        // right, and what is drawn (a click takes it off) scrolling between.
        let mut drawn = row![].spacing(6).align_y(Center).padding([6, 0]);
        for chip in chips {
            drawn = drawn.push(chip);
        }
        let drawn = iced::widget::scrollable(drawn)
            .direction(iced::widget::scrollable::Direction::Horizontal(
                iced::widget::scrollable::Scrollbar::new()
                    .width(3)
                    .scroller_width(3),
            ))
            .width(Fill);
        let bar = container(
            row![
                container(presets).width(150),
                drawn,
                // Distance, or the reference lap's time: a slow corner
                // as wide as the time it takes.
                button(if self.time_axis {
                    "時間軸"
                } else {
                    "距離軸"
                })
                .variant(Variant::Outline)
                .size(button::Size::Sm)
                .on_press(Message::TimeAxis(!self.time_axis)),
            ]
            .push(self.selection_question().map(|q| {
                // The stretch zoomed on is the selection: ask about it.
                button("この区間を聞く")
                    .icon(lucide::SPARKLES)
                    .variant(Variant::Secondary)
                    .size(button::Size::Sm)
                    .on_press(Message::AskAbout(q))
            }))
            .push(formula)
            .push(picker)
            .spacing(8)
            .align_y(Center),
        )
        .padding([6, 10]);

        let Some(v) = &self.view else {
            let note = if self.loading.is_empty() {
                "左の周の表から周を選んでください"
            } else {
                "周を読み込み中…"
            };
            return column![bar, container(text(note).style(muted)).center(Fill)].into();
        };
        let strips = lap_strips(&v.overlay, &v.delta, &self.channels);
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
            time: self
                .time_axis
                .then(|| v.overlay.laps.first().map(|l| l.time.as_slice()))
                .flatten(),
        };
        column![
            bar,
            container(canvas::Canvas::new(graph).width(Fill).height(Fill)).padding([4, 8]),
        ]
        .into()
    }

    /// The panels about the laps compared: the stretches and their totals
    /// (under the lap list), and the map with the zoomed window (right).
    fn side(&self) -> (Element<'_, Message>, Element<'_, Message>) {
        let Some(v) = &self.view else {
            return (Space::new().into(), Space::new().into());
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
            let hot = worst.iter().any(|(w, _)| *w == i);
            // Why, only where the most is lost: one line a stretch else.
            let mut cell = column![line].spacing(1);
            if hot && let (Some(base), Some(first)) = (r.laps.first(), r.laps.get(1)) {
                let note = how(first, base);
                if !note.is_empty() {
                    cell = cell.push(text(note).size(style::text::XS).style(muted));
                }
            }
            table = table.push(container(cell).padding([2, 6]).width(Fill).style(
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
        let mut summary = column![total, separator(), table].spacing(6).padding(8);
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
        // The whole lap, or the stretch zoomed on.
        let window: Element<'_, Message> = scroll_area(container(self.window_panel(v)).padding(12))
            .height(Fill)
            .into();
        let col = col.push(separator()).push(window);
        (scroll_area(summary).height(Fill).into(), col.into())
    }
}

impl App {
    /// The zoomed stretch, lap by lap: the time through it first, then
    /// each channel's mean (by time), lowest and highest.
    fn window_panel<'a>(&'a self, v: &'a View) -> Element<'a, Message> {
        let colors = LAP_COLORS;
        // A column a lap, the reference first: the laps side by side.
        let cell = |t: String, k: usize| {
            text(t)
                .size(style::text::XS)
                .font(font::mono())
                .width(56)
                .align_x(iced::alignment::Horizontal::Right)
                .wrapping(iced::widget::text::Wrapping::None)
                .color(colors[k % colors.len()])
        };
        let laps = v.names.len();
        let heading = |t: String| text(t).size(style::text::XS).style(muted);
        let mut names = row![].spacing(0);
        for (k, n) in v.names.iter().enumerate() {
            names = names.push(cell(n.clone(), k));
        }
        let scope = if self.zoomed() {
            format!("表示範囲 {:.0}–{:.0} m", self.window.0, self.window.1)
        } else {
            "1 周全体".to_string()
        };
        let mut panel = column![row![heading(scope).width(Fill), names]].spacing(2);
        let times = self.window_times();
        let base = times.first().copied().flatten();
        let mut through = row![heading("通過タイム".into()).width(Fill)];
        for (k, t) in times.iter().enumerate() {
            through = through.push(cell(
                match (k, t, base) {
                    (0, Some(t), _) => format!("{t:.3}"),
                    (_, Some(t), Some(b)) => signed(t - b),
                    _ => "--".into(),
                },
                k,
            ));
        }
        panel = panel.push(through).push(separator());
        for (key, stats) in self.window_stats() {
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
            let mut mean = row![heading(label).width(Fill)];
            let mut range = row![heading("最小/最大".into()).width(Fill)];
            for (k, st) in stats.iter().enumerate().take(laps) {
                let (m, r) = match st {
                    Some(s) if step => (format!("{:.0}–{:.0}", s.min, s.max), String::new()),
                    Some(s) => (
                        graph::short(s.mean),
                        format!("{}/{}", short0(s.min), short0(s.max)),
                    ),
                    None => ("--".into(), String::new()),
                };
                mean = mean.push(cell(m, k));
                range = range.push(
                    text(r)
                        .size(10)
                        .font(font::mono())
                        .width(56)
                        .align_x(iced::alignment::Horizontal::Right)
                        .wrapping(iced::widget::text::Wrapping::None)
                        .style(muted),
                );
            }
            panel = panel.push(mean);
            if !step {
                panel = panel.push(range);
            }
        }
        panel.into()
    }
}

/// A number in as few characters as tell it: `273`, `89`, `-0.1`.
/// An earlier answer beside the analysis, folded to its title.
fn folded(s: &vr_lab::board::Surface) -> Element<'_, Message> {
    let title = s.title.clone().unwrap_or_else(|| s.id.clone());
    shadcn_iced::item::item(title)
        .icon(lucide::CHEVRON_RIGHT)
        .variant(shadcn_iced::item::Variant::Outline)
        .size(shadcn_iced::item::Size::Sm)
        .on_press(Message::Unfold(s.id.clone()))
        .into()
}

/// What to try next run: a label, then the sentence as written (the
/// alert's own balancing splits Japanese mid-word).
fn next_run<'a>(said: &str) -> Element<'a, Message> {
    alert("次の走行")
        .icon(lucide::FLAG)
        .description_element(
            text(super::board::todo_text(said))
                .size(style::text::SM)
                .width(Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        )
        .into()
}

/// A question to start from: pressed, it is asked.
fn suggestion<'a>(q: String) -> Element<'a, Message> {
    shadcn_iced::item::item(q.clone())
        .variant(shadcn_iced::item::Variant::Outline)
        .size(shadcn_iced::item::Size::Sm)
        .on_press(Message::AskAbout(q))
        .into()
}

/// A question asked, on the right as in a conversation.
fn asked(q: &str) -> Element<'_, Message> {
    column![
        container(
            text(q)
                .size(style::text::SM)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph)
        )
        .padding([8, 12])
        .max_width(300)
        .style(|theme: &Theme| container::Style {
            background: Some(shadcn_iced::tokens(theme).palette.secondary.into()),
            border: iced::border::rounded(12),
            ..Default::default()
        })
    ]
    .width(Fill)
    .align_x(iced::Alignment::End)
    .into()
}

/// How wide the AI is beside the analysis.
const DOCK_WIDTH: f32 = 400.0;

fn short0(v: f64) -> String {
    if v.abs() >= 10.0 {
        format!("{v:.0}")
    } else {
        format!("{v:.1}")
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

/// The strips of laps on one distance: the time behind the first (when
/// there are two laps or more), then each channel that has values.
fn lap_strips<'a>(
    overlay: &'a vr_lab::compare::Overlay,
    delta: &'a [Vec<f64>],
    channels: &[String],
) -> Vec<Strip<'a>> {
    let mut strips = Vec::new();
    if overlay.laps.len() > 1 {
        strips.push(Strip {
            label: "タイム差".into(),
            unit: "s（+ 遅い）",
            series: delta[1..].iter().map(Vec::as_slice).collect::<Vec<_>>(),
            range: None,
            stepped: false,
            zero: true,
            first_color: 1,
            against_first: false,
            share: None,
            weight: 1.5,
            onset: None,
        });
    }
    for key in channels {
        let info = vr_lab::channels::info(key);
        let series: Vec<&[f64]> = overlay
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
            weight: match key.as_str() {
                "speed_kmh" => 1.6,
                "gear" => 0.6,
                _ => 1.0,
            },
            // Where the brake goes on and the throttle full: the points the
            // stretch table tells in metres.
            onset: match key.as_str() {
                "brake_pct" => Some(vr_lab::stats::PEDAL_ON_PCT),
                "throttle_pct" => Some(vr_lab::stats::FULL_THROTTLE_PCT),
                _ => None,
            },
        });
    }
    strips
}

/// The laps of a panel in their colors, the reference marked.
fn lap_legend(names: &[String]) -> Element<'_, Message> {
    names
        .iter()
        .enumerate()
        .fold(row![].spacing(12), |r, (i, n)| {
            r.push(
                text(if i == 0 {
                    format!("{n}（基準）")
                } else {
                    n.clone()
                })
                .size(style::text::XS)
                .font(font::mono())
                .color(LAP_COLORS[i % LAP_COLORS.len()]),
            )
        })
        .into()
}

/// The pace of the run in one line under the lap times, and what it asks
/// for: the fade with the fuel taken out, the spread, the loosest sector.
fn pace_line<'a>(p: &vr_lab::pace::Pace) -> Element<'a, Message> {
    let fade = p.fade_s.map_or_else(
        || format!("1 周 {:+.2} 秒（燃料の記録なし）", p.raw_slope_s),
        |f| {
            format!(
                "燃料を除いて 1 周 {f:+.2} 秒（そのままなら {:+.2}）",
                p.raw_slope_s
            )
        },
    );
    let loose = vr_lab::pace::loosest(p).map_or(String::new(), |(i, s)| {
        format!("、一番ばらつく S{} {s:.2} 秒", i + 1)
    });
    let head = row![
        text("ペース").size(style::text::SM),
        text(format!("{fade} · ばらつき {:.2} 秒{loose}", p.spread_s)).size(style::text::SM),
        Space::new().width(Fill),
        text(format!(
            "白 タイム　青 最終周の燃料に直したタイム（1 kg {:.3} 秒）",
            p.sec_per_kg
        ))
        .size(style::text::XS)
        .style(muted),
    ]
    .spacing(12)
    .align_y(Center);
    vr_lab::pace::notes(p)
        .into_iter()
        .fold(column![head].spacing(4), |c, n| {
            c.push(text(n).size(style::text::SM).style(muted))
        })
        .into()
}

/// The run's lap times: the pace of the clean laps joined, the others
/// (first lap, pits, flags) as grey points.
fn lap_times_chart<'a>(
    s: &Sheet,
    cache: &'a Cache,
    height: f32,
) -> Option<iced::widget::Canvas<Scatter<'a>, Message>> {
    let [clean, other] = vr_lab::sheet::trend(&s.rows);
    // The clean laps put back to the last one's fuel: the line the tyres
    // alone draw.
    let corrected: Vec<(f64, f64)> = vr_lab::pace::pace(&s.rows)
        .map(|p| {
            p.laps
                .iter()
                .filter_map(|l| l.corrected_s.map(|c| (f64::from(l.lap), c)))
                .collect()
        })
        .unwrap_or_default();
    (clean.len() > 1).then(|| {
        const COLORS: [Color; 3] = [
            Color::from_rgb8(0xfa, 0xfa, 0xfa),
            Color::from_rgb8(0x60, 0xa5, 0xfa),
            Color::from_rgb8(0xd4, 0xd4, 0xd8),
        ];
        canvas::Canvas::new(Scatter {
            series: vec![clean, corrected, other],
            colors: &COLORS,
            x: ("周".into(), ""),
            y: ("タイム".into(), crate::scatter::LAP),
            same_scale: false,
            joined: 2,
            cache,
        })
        .width(Fill)
        .height(height)
    })
}

/// Where the numbers come from, under them.
fn provenance(source: &str) -> Element<'_, Message> {
    tooltip(
        row![
            lucide::TERMINAL.sized(12).style(muted),
            text("出典").size(style::text::XS).style(muted),
        ]
        .spacing(4)
        .align_y(Center),
        source,
    )
    .into()
}

/// A number the answer wrote with nowhere to check it.
fn unsourced<'a>() -> Element<'a, Message> {
    tooltip(
        row![
            lucide::CIRCLE_HELP.sized(12).style(muted),
            text("未確認").size(style::text::XS).style(muted),
        ]
        .spacing(4)
        .align_y(Center),
        "AI が書いた数。出典がありません",
    )
    .into()
}

/// A mark that the studio worked the numbers out itself from the laps,
/// not copied them from the answer.
fn verified<'a>(what: String) -> Element<'a, Message> {
    tooltip(
        row![
            lucide::BADGE_CHECK.sized(12).style(muted),
            text(what).size(style::text::XS).style(muted),
        ]
        .spacing(4)
        .align_y(Center),
        "画面がデータから計算した値",
    )
    .into()
}

/// Which end reaches its limit first, the bias, and the step off it with
/// its estimate and assumptions.
fn bias_body<'a>(t: Option<vr_lab::brake::BiasTrial>, narrow: bool) -> Element<'a, Message> {
    let Some(t) = t else {
        return text("ブレーキバランスがわかりません（ブレーキ圧もセットアップもない）")
            .size(style::text::SM)
            .style(muted)
            .into();
    };
    let pct = |x: f64| format!("{:.1} %", x * 100.0);
    // Narrow, the note goes under the number rather than squeezed beside.
    let line = move |k: &str, val: String, note: String| -> Element<'a, Message> {
        let key = text(k.to_string()).size(style::text::SM).width(150);
        let val = text(val).size(style::text::SM).font(font::mono());
        let note = text(note)
            .size(style::text::XS)
            .style(muted)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
        if narrow {
            column![row![key, val].spacing(10), note].spacing(2).into()
        } else {
            row![key, val.width(120), note]
                .spacing(10)
                .align_y(Center)
                .into()
        }
    };
    let sure = match t.certainty {
        vr_lab::brake::Certainty::Medium => "確からしさ 中",
        vr_lab::brake::Certainty::Low => "確からしさ 低",
    };
    let mut assumptions = column![].spacing(2);
    for a in &t.assumptions {
        assumptions = assumptions.push(
            text(format!("・{a}"))
                .size(style::text::XS)
                .style(muted)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        );
    }
    let (title, sub) = match t.suggest {
        Some(s) => (
            format!("ブレーキバランス {} → {}", pct(t.now), pct(s)),
            match t.gain_s {
                Some(g) => format!("見積もり 1 周 最大 {:+.3} s · {sure}", -g),
                None => format!("効果は見積もらない（見たブレーキが少ない）· {sure}"),
            },
        ),
        None => (
            format!("ブレーキバランス {} のまま", pct(t.now)),
            "前後どちらかが先に限界に達する様子がはっきりしない".to_string(),
        ),
    };
    column![
        line(
            "先に限界 前 / 後",
            format!("{} / {} 回", t.front_first, t.rear_first),
            format!("{} 回のブレーキのうち · ABS が効いた側", t.stops),
        ),
        line(
            "ロック 前 / 後",
            format!("{:.0} / {:.0} m", t.front_lock_m, t.rear_lock_m),
            "ABS を超えて止まりかけた距離".to_string(),
        ),
        line(
            "ブレーキバランス",
            pct(t.now),
            format!("{}から", t.now_from)
        ),
    ]
    .push(t.load.map(|l| {
        line(
            "前の荷重の割合",
            pct(l),
            "最も強く止まる所で · 参考（圧の配分とは比べられない）".to_string(),
        )
    }))
    .push(
        container(
            row![
                lucide::FLASK_CONICAL.sized(16),
                column![
                    text(title).font(font::semibold()),
                    text(sub).size(style::text::SM),
                    assumptions,
                ]
                .spacing(4)
            ]
            .spacing(10),
        )
        .padding(12)
        .width(Fill)
        .style(|theme: &Theme| {
            let t = shadcn_iced::tokens(theme).palette;
            container::Style {
                border: iced::border::rounded(8).color(t.border).width(1),
                ..Default::default()
            }
        }),
    )
    .spacing(6)
    .into()
}

/// The pedal and the deceleration of each lap through a stop, from each
/// lap's own brake point.
fn stop_graph<'a>(
    plot: &'a BrakePlot,
    names: &'a [String],
    cursor: Option<f64>,
    cache: &'a Cache,
    on: Box<dyn Fn(Interaction) -> Message + 'a>,
    height: f32,
    labels: [(&'static str, &'static str); 2],
) -> Element<'a, Message> {
    let strip = |label: &str, unit: &'static str, series: &'a Vec<Vec<f64>>, range| Strip {
        label: label.into(),
        unit,
        series: series.iter().map(Vec::as_slice).collect(),
        range,
        stepped: false,
        zero: false,
        first_color: 0,
        against_first: true,
        share: None,
        weight: 1.0,
        onset: None,
    };
    let graph = Graph {
        grid: &plot.grid,
        colors: &LAP_COLORS[..plot.brake.len().min(LAP_COLORS.len())],
        names,
        strips: vec![
            Strip {
                weight: 1.4,
                ..strip(labels[0].0, labels[0].1, &plot.brake, Some((-4.0, 104.0)))
            },
            strip(labels[1].0, labels[1].1, &plot.decel, None),
        ],
        window: (
            plot.grid.first().copied().unwrap_or(0.0),
            plot.grid.last().copied().unwrap_or(1.0),
        ),
        cursor,
        marks: &[],
        events: &[],
        cache,
        on,
        time: Some(&plot.grid),
    };
    canvas::Canvas::new(graph).width(Fill).height(height).into()
}

/// The time each lap compared lost in each part of a stop, and in all.
fn stop_losses<'a>(z: &vr_lab::brake::Zone, names: &[String]) -> Element<'a, Message> {
    let parts: Vec<&str> = z.phases.iter().map(|p| p.name).collect();
    let laps: Vec<(&[f64], f64)> = z
        .laps
        .iter()
        .map(|l| (l.losses.as_slice(), l.total_s))
        .collect();
    losses_table(&parts, &laps, names)
}

/// The time each lap compared lost in each part of an exit, and in all.
fn exit_losses<'a>(e: &vr_lab::exit::Exit, names: &[String]) -> Element<'a, Message> {
    let parts: Vec<&str> = e.phases.iter().map(|p| p.name).collect();
    let laps: Vec<(&[f64], f64)> = e
        .laps
        .iter()
        .map(|l| (l.losses.as_slice(), l.total_s))
        .collect();
    losses_table(&parts, &laps, names)
}

/// Parts down, laps compared across (the reference left out): the time
/// lost in each, and the total.
fn losses_table<'a>(
    parts: &[&str],
    laps: &[(&[f64], f64)],
    names: &[String],
) -> Element<'a, Message> {
    let cell = |t: String, color: Color| {
        text(t)
            .size(style::text::SM)
            .font(font::mono())
            .color(color)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let label = |t: &str| text(t.to_string()).size(style::text::SM).width(110);
    let mut table = column![names.iter().skip(1).fold(
        row![text("損（+ 遅い）").size(style::text::XS).style(muted).width(110)],
        |r, n| {
            r.push(
                text(n.clone())
                    .size(style::text::XS)
                    .style(muted)
                    .width(Fill)
                    .align_x(iced::alignment::Horizontal::Right),
            )
        }
    )]
    .spacing(4);
    for (k, p) in parts.iter().enumerate() {
        table = table.push(laps.iter().skip(1).fold(row![label(p)], |r, (losses, _)| {
            let d = losses.get(k).copied().unwrap_or(0.0);
            r.push(cell(format!("{d:+.3}"), gain_color(d)))
        }));
    }
    table
        .push(laps.iter().skip(1).fold(
            row![text("合計").size(style::text::SM).font(font::semibold()).width(110)],
            |r, (_, total)| r.push(cell(format!("{total:+.3}"), gain_color(*total))),
        ))
        .into()
}

/// What each lap compared would do first in a stop, as a target.
fn stop_advice<'a>(z: &vr_lab::brake::Zone, names: &[String]) -> Element<'a, Message> {
    advice_list(
        (0..names.len())
            .map(|i| vr_lab::brake::advice(z, i))
            .collect(),
        names,
    )
}

/// What each lap compared would do first out of a corner, as a target.
fn exit_advice<'a>(e: &vr_lab::exit::Exit, names: &[String]) -> Element<'a, Message> {
    advice_list(
        (0..names.len())
            .map(|i| vr_lab::exit::advice(e, i))
            .collect(),
        names,
    )
}

/// How the car turns over the laps: steering degrees per G left over
/// (understeer) by part of the corner and speed band, then what the lean
/// asks of the setup. Narrow, the reasons go under the change.
fn balance_body<'a>(b: Option<&vr_lab::balance::Balance>, narrow: bool) -> Element<'a, Message> {
    use vr_lab::balance::PHASES;
    use vr_lab::lap::SPEED_BANDS as BANDS;
    let Some(b) = b else {
        return text("ハンドル角・ヨーレート・速度・横 G がそろわず、曲がり方はわかりません")
            .size(style::text::SM)
            .style(muted)
            .into();
    };
    let head = |t: &str| {
        text(t.to_string())
            .size(style::text::XS)
            .style(muted)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let first = if narrow { 80.0 } else { 110.0 };
    let mut table = column![BANDS.iter().fold(
        row![text("°/G").size(style::text::XS).style(muted).width(first)],
        |r, band| r.push(head(&if band.2.is_finite() {
            format!("{} 〜{:.0}", band.0, band.2)
        } else {
            format!("{} {:.0}〜", band.0, band.1)
        }))
    )]
    .spacing(4);
    for (p, cells) in b.all.cells.iter().enumerate() {
        table = table.push(cells.iter().fold(
            row![text(PHASES[p]).size(style::text::SM).width(first)],
            |r, c| {
                r.push(
                    text(c.map_or("--".into(), |c| format!("{:.1}", c.per_g)))
                        .size(style::text::SM)
                        .font(font::mono())
                        .width(Fill)
                        .align_x(iced::alignment::Horizontal::Right),
                )
            },
        ));
    }
    let note =
        text("アンダーの量: 切った舵のうち曲がらずに余った角度（ハンドル、横 G 1 あたり、km/h ごと）。0 でニュートラル、マイナスはオーバー。表示中の全周")
            .size(style::text::XS)
            .style(muted)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
    let mut out = column![table, note].spacing(8);
    if b.setup.is_empty() {
        out = out.push(
            text("速さと区間で偏りはありません。セットアップを変える理由は見当たりません")
                .size(style::text::SM)
                .style(muted),
        );
    }
    for s in &b.setup {
        let why = text(s.why.clone()).size(style::text::XS).style(muted);
        let said = column![
            text(s.symptom).size(style::text::SM).font(font::semibold()),
            text(s.change)
                .size(style::text::SM)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        ]
        .spacing(2);
        out = out.push(if narrow {
            Element::from(column![said, why].spacing(2))
        } else {
            row![said.width(Fill), why].spacing(10).into()
        });
    }
    out.into()
}

/// Ride heights and rake by speed band, each wheel's dampers as a bar of
/// its time from fast rebound to fast bump with the floor, then the
/// changes.
fn platform_body<'a>(p: Option<&vr_lab::platform::Platform>, narrow: bool) -> Element<'a, Message> {
    use vr_lab::lap::{SPEED_BANDS, WHEELS};
    let Some(p) = p else {
        return text("車高とダンパー速度が記録されていません")
            .size(style::text::SM)
            .style(muted)
            .into();
    };
    let first = if narrow { 50.0 } else { 80.0 };
    let head = |t: &str| {
        text(t.to_string())
            .size(style::text::XS)
            .style(muted)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let cell = |t: String| {
        text(t)
            .size(style::text::SM)
            .font(font::mono())
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let mut table = column![row![
        text("mm").size(style::text::XS).style(muted).width(first),
        head("前"),
        head("後"),
        head("レーキ")
    ]]
    .spacing(4);
    for (b, h) in SPEED_BANDS.iter().zip(&p.bands) {
        let Some(h) = h else { continue };
        table = table.push(row![
            text(b.0).size(style::text::SM).width(first),
            cell(format!("{:.1}", h.front_mm)),
            cell(format!("{:.1}", h.rear_mm)),
            cell(format!("{:.1}", h.rake_mm())),
        ]);
    }
    // The dampers: a bar each, fast rebound to fast bump.
    let shades = [0.9_f32, 0.45, 0.45, 0.9];
    let blue = Color::from_rgb8(0x60, 0xa5, 0xfa);
    let amber = Color::from_rgb8(0xfb, 0xbf, 0x24);
    let mut dampers = column![row![
        Space::new().width(first),
        text("← 伸び")
            .size(style::text::XS)
            .style(muted)
            .width(Fill),
        text("縮み →")
            .size(style::text::XS)
            .style(muted)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right),
    ]]
    .spacing(4);
    for (k, (_, name)) in WHEELS.iter().enumerate() {
        let Some(d) = p.dampers[k] else { continue };
        let mut bar = row![].height(10);
        for (j, s) in d.share.iter().enumerate() {
            let parts = (s * 1000.0).round() as u16;
            if parts == 0 {
                continue;
            }
            let color = paint_fade(if j < 2 { blue } else { amber }, shades[j]);
            bar = bar.push(
                container(Space::new())
                    .width(iced::Length::FillPortion(parts))
                    .height(10)
                    .style(move |_: &Theme| container::Style {
                        background: Some(color.into()),
                        ..Default::default()
                    }),
            );
        }
        let floor = p.bottom_m[k]
            .filter(|m| *m > 0.0)
            .map(|m| format!("底づき {m:.0} m"));
        dampers = dampers.push(
            row![text(*name).size(style::text::SM).width(first), bar]
                .push(floor.map(|f| text(f).size(style::text::XS).style(muted)))
                .spacing(8)
                .align_y(Center),
        );
    }
    let note = text(format!(
        "車高は速度帯ごとの時間平均。ダンパーは動いていた時間の割合で、濃い所が {:.0} mm/s 以上（路面と縁石）。床は車高 {:.0} mm 以下",
        vr_lab::platform::FAST_MMS,
        vr_lab::platform::BOTTOM_MM
    ))
    .size(style::text::XS)
    .style(muted)
    .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
    let mut out = column![table, dampers, note].spacing(10);
    let changes = vr_lab::platform::changes(p);
    if changes.is_empty() {
        out = out.push(
            text("車高とダンパーに偏りはありません")
                .size(style::text::SM)
                .style(muted),
        );
    }
    for c in changes {
        out = out.push(
            row![
                badge(c.at).variant(badge::Variant::Outline),
                column![
                    text(c.change).size(style::text::SM).font(font::semibold()),
                    text(c.symptom)
                        .size(style::text::XS)
                        .style(muted)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                ]
                .spacing(2)
            ]
            .spacing(10)
            .align_y(Center),
        );
    }
    out.into()
}

fn paint_fade(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

/// The tyres over the laps shown, laid out as on the car seen from
/// above: each tread outer to inner as it sits on the car, colored by the
/// window, with pressure and wear; then the changes they ask for.
fn tyre_body<'a>(laps: &[vr_lab::tyres::LapTyres], narrow: bool) -> Element<'a, Message> {
    use std::cmp::Ordering;
    use vr_lab::lap::WHEELS;
    use vr_lab::tyres::WINDOW_C;
    let all = vr_lab::tyres::overall(laps);
    if all.iter().all(Option::is_none) {
        return text("タイヤの外・中・内の温度が記録されていません")
            .size(style::text::SM)
            .style(muted)
            .into();
    }
    let cold = Color::from_rgb8(0x60, 0xa5, 0xfa);
    let hot = Color::from_rgb8(0xf8, 0x71, 0x71);
    let temp = |c: f64| {
        text(format!("{c:.0}"))
            .size(if narrow {
                style::text::SM
            } else {
                style::text::LG
            })
            .font(font::mono())
            .style(move |theme: &Theme| iced::widget::text::Style {
                color: Some(match vr_lab::tyres::window(c) {
                    Ordering::Less => cold,
                    Ordering::Greater => hot,
                    Ordering::Equal => shadcn_iced::tokens(theme).palette.foreground,
                }),
            })
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Center)
    };
    let tile = |k: usize| -> Element<'a, Message> {
        let Some(t) = all[k] else {
            return container(text(WHEELS[k].1).size(style::text::SM).style(muted))
                .padding(10)
                .width(Fill)
                .into();
        };
        // Seen from above: the left wheels' outer edge on the left.
        let mut edges = [t.outer_c, t.middle_c, t.inner_c];
        if k % 2 == 1 {
            edges.reverse();
        }
        let labels = if k % 2 == 1 {
            ["内", "中", "外"]
        } else {
            ["外", "中", "内"]
        };
        let foot = format!(
            "{} · 摩耗 {}",
            t.pressure_kpa
                .map_or("空気圧 --".into(), |p| format!("{p:.0} kPa")),
            t.worn_pct.map_or("--".into(), |w| format!("{w:.2} %/周"))
        );
        container(
            column![
                text(WHEELS[k].1).size(style::text::XS).style(muted),
                row(edges.map(|c| temp(c).into())).spacing(4),
                row(labels.map(|l| text(l)
                    .size(style::text::XS)
                    .style(muted)
                    .width(Fill)
                    .align_x(iced::alignment::Horizontal::Center)
                    .into())),
                text(foot).size(style::text::XS).style(muted),
            ]
            .spacing(4),
        )
        .padding(10)
        .width(Fill)
        .style(|theme: &Theme| {
            let t = shadcn_iced::tokens(theme).palette;
            container::Style {
                border: iced::border::rounded(8).color(t.border).width(1),
                ..Default::default()
            }
        })
        .into()
    };
    let car = column![
        row![tile(0), tile(1)].spacing(8),
        row![tile(2), tile(3)].spacing(8)
    ]
    .spacing(8);
    let note = text(format!(
        "表示中の {} 周、コーナー（横 G {:.1} 以上）での平均 °C。窓 {:.0}〜{:.0}°C、熱間 {:.0}〜{:.0} kPa はスリックの目安（青は下、赤は上）",
        laps.len(),
        vr_lab::tyres::CORNER_G,
        WINDOW_C.0,
        WINDOW_C.1,
        vr_lab::tyres::TARGET_KPA.0,
        vr_lab::tyres::TARGET_KPA.1
    ))
    .size(style::text::XS)
    .style(muted)
    .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
    let mut out = column![car, note].spacing(8);
    let changes = vr_lab::tyres::changes(&all);
    if changes.is_empty() {
        out = out.push(
            text("温度の分布に偏りはありません")
                .size(style::text::SM)
                .style(muted),
        );
    }
    for c in changes {
        let said = column![
            text(c.change).size(style::text::SM).font(font::semibold()),
            text(c.symptom)
                .size(style::text::XS)
                .style(muted)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        ]
        .spacing(2);
        out = out.push(
            row![badge(c.at).variant(badge::Variant::Outline), said]
                .spacing(10)
                .align_y(Center),
        );
    }
    out.into()
}

/// The lines of a corner from above, `height` tall.
fn line_map<'a>(c: &'a vr_lab::line::CornerLine, height: f32) -> Element<'a, Message> {
    let legend = text("○ 切り始め　● 頂点　白が基準")
        .size(style::text::XS)
        .style(muted);
    let map = canvas::Canvas::new(crate::corner_line::Lines {
        drawn: &c.drawn,
        marks: (0..c.laps.len())
            .map(|i| vr_lab::line::marks(c, i))
            .collect(),
        colors: &LAP_COLORS,
    })
    .width(Fill)
    .height(height);
    column![map, legend].spacing(4).into()
}

/// Each lap's metres inside the reference's line along a corner.
fn line_offsets<'a>(c: &'a vr_lab::line::CornerLine, height: f32) -> Element<'a, Message> {
    let r = c.laps.first();
    canvas::Canvas::new(crate::corner_line::Offsets {
        grid: &c.grid,
        inside: &c.inside,
        colors: &LAP_COLORS,
        marks: [r.and_then(|r| r.turn_in_m), r.and_then(|r| r.apex_m)],
    })
    .width(Fill)
    .height(height)
    .into()
}

/// Each lap's turn-in, apex, radius and metres inside the reference's
/// line, the reference in metres from the line and the others against it,
/// then what each lap compared does differently.
fn line_table<'a>(c: &vr_lab::line::CornerLine, names: &[String]) -> Element<'a, Message> {
    let head = |t: &str| {
        text(t.to_string())
            .size(style::text::XS)
            .style(muted)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let cell = |t: String| {
        text(t)
            .size(style::text::SM)
            .font(font::mono())
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let mut table = column![
        ["切り始め", "頂点", "最小半径", "頂点の位置"]
            .into_iter()
            .fold(row![Space::new().width(60)], |r, h| r.push(head(h)))
    ]
    .spacing(4);
    let Some(r) = c.laps.first() else {
        return table.into();
    };
    let at = |v: Option<f64>| v.map_or("--".to_string(), |v| format!("{v:.0} m"));
    // Along the track: earlier or later, in words, not a sign to decode.
    let by = |a: Option<f64>, b: Option<f64>| {
        a.zip(b).map_or("--".to_string(), |(a, b)| {
            let d = a - b;
            if d.abs() < 0.5 {
                "同じ".to_string()
            } else {
                format!("{:.0} m {}", d.abs(), if d < 0.0 { "早い" } else { "遅い" })
            }
        })
    };
    for (i, (n, l)) in names.iter().zip(&c.laps).enumerate() {
        let first = i == 0;
        table = table.push(row![
            text(n.clone())
                .size(style::text::SM)
                .color(LAP_COLORS[i % LAP_COLORS.len()])
                .width(60),
            cell(if first {
                at(l.turn_in_m)
            } else {
                by(l.turn_in_m, r.turn_in_m)
            }),
            cell(if first {
                at(l.apex_m)
            } else {
                by(l.apex_m, r.apex_m)
            }),
            cell(at(l.radius_m)),
            cell(if first {
                "基準".to_string()
            } else {
                l.inside_m[1].map_or("--".into(), |v| {
                    format!("{:.1} m {}", v.abs(), if v < 0.0 { "外" } else { "内" })
                })
            }),
        ]);
    }
    let mut out = column![
        table,
        text("基準の周は走行距離、ほかはその差。切り始めが -- の所は前のコーナーから続けて曲がっている。ラインは速度とヨーレートから求め、切り始め手前の直線で基準に重ねた形の比較。コース幅はわからない")
            .size(style::text::XS)
            .style(muted)
            .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
    ]
    .spacing(8);
    for (i, n) in names.iter().enumerate().skip(1) {
        if let Some(said) = vr_lab::line::advice(c, i) {
            out = out.push(
                row![
                    text(n.clone())
                        .size(style::text::SM)
                        .color(LAP_COLORS[i % LAP_COLORS.len()])
                        .width(40),
                    badge("ライン").variant(badge::Variant::Outline),
                    text(said)
                        .size(style::text::SM)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                ]
                .spacing(10)
                .align_y(Center),
            );
        }
    }
    out.into()
}

/// Each lap's steering left over in each part of one corner, the
/// reference first, then what each lap compared does differently.
fn corner_turning<'a>(
    c: &vr_lab::balance::CornerBalance,
    all: &[vr_lab::balance::CornerBalance],
    names: &[String],
) -> Element<'a, Message> {
    let head = |t: &str| {
        text(t.to_string())
            .size(style::text::XS)
            .style(muted)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let mut table = column![vr_lab::balance::PHASES.iter().fold(
        row![
            text(format!("°/G（基準 {}）", names.first().map_or("", String::as_str)))
                .size(style::text::XS)
                .style(muted)
                .width(110)
        ],
        |r, p| r.push(head(p))
    )]
    .spacing(4);
    for (i, (n, l)) in names.iter().zip(&c.laps).enumerate() {
        table = table.push(l.iter().fold(
            row![
                text(n.clone())
                    .size(style::text::SM)
                    .color(LAP_COLORS[i % LAP_COLORS.len()])
                    .width(110)
            ],
            |r, d| {
                r.push(
                    text(d.map_or("--".into(), |d| format!("{d:.1}")))
                        .size(style::text::SM)
                        .font(font::mono())
                        .width(Fill)
                        .align_x(iced::alignment::Horizontal::Right),
                )
            },
        ));
    }
    let mut out = column![table].spacing(8);
    for (i, n) in names.iter().enumerate().skip(1) {
        let shifts = vr_lab::balance::shifts(all, i);
        let said = shifts
            .iter()
            .map(|&(p, more)| ("全体", vr_lab::balance::shift_text(p, more)))
            .chain(vr_lab::balance::advice(c, i, &shifts));
        for (part, said) in said {
            out = out.push(
                row![
                    text(n.clone())
                        .size(style::text::SM)
                        .color(LAP_COLORS[i % LAP_COLORS.len()])
                        .width(40),
                    badge(part).variant(badge::Variant::Outline),
                    text(said)
                        .size(style::text::SM)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                ]
                .spacing(10)
                .align_y(Center),
            );
        }
    }
    out.into()
}

/// One line for each lap compared with something to do: the part, the
/// time lost there, and what to do.
fn advice_list<'a>(
    each: Vec<Option<vr_lab::brake::Advice>>,
    names: &[String],
) -> Element<'a, Message> {
    let mut advice = column![].spacing(6);
    for (i, (n, a)) in names.iter().zip(each).enumerate().skip(1) {
        if let Some(a) = a {
            advice = advice.push(
                row![
                    text(n.clone())
                        .size(style::text::SM)
                        .color(LAP_COLORS[i % LAP_COLORS.len()])
                        .width(40),
                    badge(a.phase).variant(badge::Variant::Outline),
                    text(format!("{:+.3} s", a.loss_s))
                        .size(style::text::SM)
                        .font(font::mono())
                        .color(gain_color(a.loss_s)),
                    text(a.said)
                        .size(style::text::SM)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                ]
                .spacing(10)
                .align_y(Center),
            );
        }
    }
    advice.into()
}

/// The strips of a stop's plot, and of an exit's.
const BRAKE_STRIPS: [(&str, &str); 2] = [("ブレーキ", "%（踏み始めから）"), ("減速", "G")];
const EXIT_STRIPS: [(&str, &str); 2] = [("アクセル", "%（踏み始めから）"), ("速度", "km/h")];

fn exit_of<'a>(
    v: &'a View,
    z: &vr_lab::brake::Zone,
) -> Option<&'a (vr_lab::exit::Exit, BrakePlot)> {
    super::exit_of(z, &v.exits)
}

fn corner_loss(v: &View, z: &vr_lab::brake::Zone) -> Option<f64> {
    super::corner_loss(z, &v.exits)
}

/// The throttle of each lap out of a corner, the reference first.
fn exit_pedal<'a>(e: &vr_lab::exit::Exit, names: &[String]) -> Element<'a, Message> {
    let r = e.laps.first().and_then(|l| l.shape.as_ref());
    let cell = |t: String| {
        text(t)
            .size(style::text::SM)
            .font(font::mono())
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let metric = |name: &str, f: &dyn Fn(&vr_lab::exit::Shape) -> String| {
        e.laps.iter().fold(
            row![text(name.to_string()).size(style::text::SM).width(130)],
            |row, l| row.push(cell(l.shape.as_ref().map_or("--".into(), f))),
        )
    };
    let opt = |v: Option<f64>, f: &dyn Fn(f64) -> String| v.map_or("--".into(), f);
    // Against the reference where it moved a metre or more, else where.
    let gap = |m: f64, of: f64| {
        let d = m - of;
        if d.abs() >= 1.0 {
            format!("{:.0} m {}", d.abs(), if d < 0.0 { "早い" } else { "遅い" })
        } else {
            format!("{m:.0} m")
        }
    };
    column![
        names.iter().fold(
            row![text("踏み方").size(style::text::XS).style(muted).width(130)],
            |r, n| r.push(
                text(n.clone())
                    .size(style::text::XS)
                    .style(muted)
                    .width(Fill)
                    .align_x(iced::alignment::Horizontal::Right)
            )
        ),
        metric("踏み始め", &|s| r
            .map_or(format!("{:.0} m", s.pickup_m), |r| gap(
                s.pickup_m, r.pickup_m
            ))),
        metric("全開", &|s| match (s.full_m, r.and_then(|r| r.full_m)) {
            (Some(m), Some(of)) => gap(m, of),
            (Some(m), None) => format!("{m:.0} m"),
            (None, _) => "なし".into(),
        }),
        metric("全開まで", &|s| opt(s.to_full_s, &|t| format!(
            "{t:.2} s"
        ))),
        metric("踏み直し", &|s| s.lifts.to_string()),
        metric("後輪の空転", &|s| opt(s.spin_m, &|m| format!(
            "{m:.0} m"
        ))),
        metric("最低速度 km/h", &|s| opt(s.min_kmh, &|k| format!(
            "{k:.0}"
        ))),
        metric("全開 50 m 先 km/h", &|s| opt(s.exit_kmh, &|k| format!(
            "{k:.0}"
        ))),
        metric("次のブレーキ km/h", &|s| opt(
            s.end_kmh,
            &|k| format!("{k:.0}")
        )),
    ]
    .spacing(4)
    .into()
}
