//! The brakes and corner tabs: each stop and exit, the balance, the lines.

use super::*;
use iced::widget::column;

/// The width of the figures beside a corner's traces.
const SIDE: f32 = 420.0;

impl App {
    /// The stops of the reference, the most lost by the first lap
    /// compared first; a press shows one.
    pub(super) fn brake_stops(&self) -> Element<'_, Message> {
        let Some(v) = &self.view else {
            return Space::new().into();
        };
        // The stops, the most lost by the first lap compared first.
        let loss = |z: &vr_lab::brake::Zone| corner_loss(&v.rows, &z.corner);
        let mut order: Vec<usize> = (0..v.brakes.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (loss(&v.brakes[a].0), loss(&v.brakes[b].0));
            b.unwrap_or(0.0).total_cmp(&a.unwrap_or(0.0))
        });
        let mut list = column![
            row![
                text("コーナー").size(scale::NOTE).style(muted).width(Fill),
                // One lap has nothing to lose against: its slowest speed.
                text(
                    v.names
                        .get(1)
                        .map_or("最低 km/h".into(), |n| format!("{n}（+ 遅い）"))
                )
                .size(scale::NOTE)
                .style(muted),
            ]
            .padding([0, 8])
        ]
        .spacing(2);
        for i in order {
            let z = &v.brakes[i].0;
            let picked = Some(i) == self.stop();
            let line = row![
                text(z.corner.clone()).size(scale::BODY).width(Fill),
                text(match (loss(z), v.names.len()) {
                    (Some(l), _) => signed(l),
                    (None, 1) => v
                        .rows
                        .iter()
                        .find(|r| r.segment.name == z.corner)
                        .and_then(|r| r.laps.first()?.min_kmh)
                        .map_or("--".into(), |k| format!("{k:.0}")),
                    _ => "--".into(),
                })
                .size(scale::BODY)
                .font(font::mono())
                .color_maybe(loss(z).map(palette::gain)),
            ]
            .spacing(8)
            .align_y(Center);
            list = list.push(
                iced::widget::mouse_area(container(line).padding([3, 8]).width(Fill).style(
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
    pub(super) fn brakes_view<'a>(&'a self) -> Element<'a, Message> {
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
                .size(scale::TITLE)
                .font(font::semibold()),
            text(corner_head(z, &v.rows, &v.names))
                .size(scale::NOTE)
                .style(muted),
            Space::new().width(Fill),
            lap_legend(&v.names, &v.colors),
        ]
        .spacing(12)
        .align_y(Center);
        let shape = stop_graph(
            plot,
            (&v.names, &v.colors),
            self.brake_cursor,
            &self.brake_cache,
            Box::new(Message::BrakeGraph),
            420.0,
            (BRAKE_STRIPS, self.corner_along),
        );

        let parts = stop_losses(z, &v.names);
        let cell = |t: String, color: Option<Color>| {
            text(t)
                .size(scale::BODY)
                .font(font::mono())
                .color_maybe(color)
                .width(Fill)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let label = |t: &str| text(t.to_string()).size(scale::BODY).width(130);

        // The pedal of each lap, the reference first.
        let shapes: Vec<Option<&vr_lab::brake::Shape>> =
            z.laps.iter().map(|l| l.shape.as_ref()).collect();
        // A row's name, with what it means where the name alone is short.
        let explained =
            |name: &str, tip: Option<&'static str>, f: &dyn Fn(&vr_lab::brake::Shape) -> String| {
                let head: Element<'a, Message> = match tip {
                    Some(t) => tooltip(label(name), t).into(),
                    None => label(name).into(),
                };
                shapes.iter().fold(row![head], |r, s| {
                    r.push(cell(s.map_or("--".into(), f), None))
                })
            };
        let metric =
            |name: &str, f: &dyn Fn(&vr_lab::brake::Shape) -> String| explained(name, None, f);
        let opt = |v: Option<f64>, f: &dyn Fn(f64) -> String| v.map_or("--".into(), f);
        let r0 = shapes.first().copied().flatten();
        let pedal = column![]
            .push((v.names.len() > 1).then(|| {
                v.names.iter().fold(row![Space::new().width(130)], |r, n| {
                    r.push(
                        text(n.clone())
                            .size(scale::NOTE)
                            .style(muted)
                            .width(Fill)
                            .align_x(iced::alignment::Horizontal::Right),
                    )
                })
            }))
            .push(explained("踏み始め", Some("基準と 1 m 以上違う周は基準との差"), &|s| match r0 {
                Some(r) if (s.onset_m - r.onset_m).abs() >= 1.0 => {
                    let d = s.onset_m - r.onset_m;
                    format!("{:.0} m {}", d.abs(), if d < 0.0 { "早い" } else { "遅い" })
                }
                _ => format!("{:.0} m", s.onset_m),
            }))
            .push(metric("進入速度 km/h", &|s| {
                opt(s.entry_kmh, &|k| format!("{k:.0}"))
            }))
            .push(metric("ピーク", &|s| format!("{:.0} %", s.peak_pct)))
            .push(metric("ピークまで", &|s| {
                format!("{:.2} s", s.to_peak_s)
            }))
            .push(metric("保持", &|s| format!("{:.2} s", s.hold_s)))
            .push(metric("抜き", &|s| format!("{:.2} s", s.release_s)))
            .push(explained("旋回中のブレーキ", Some("頂点に向けて曲がりながら踏んでいた距離（トレイルブレーキ）"), &|s| format!("{:.0} m", s.trail_m)))
            .push(metric("踏み直し", &|s| format!("{} 回", s.reapplies)))
            .push(metric("保持中の減速", &|s| {
                opt(s.hold_decel_g, &|g| format!("{g:.2} G"))
            }))
            // Rows of nothing are left out: no lap at the limit, or locked.
            .push(
                shapes
                    .iter()
                    .flatten()
                    .any(|s| s.front_slip_m.unwrap_or(0.0) + s.rear_slip_m.unwrap_or(0.0) >= 0.5)
                    .then(|| {
                        explained("限界 前/後", Some("ブレーキ中にフロント／リアの車輪が限界のスリップ（ABS が効く域）だった距離"), &|s| match (s.front_slip_m, s.rear_slip_m) {
                            (None, None) => "--".into(),
                            (f, r) => format!("{:.0}/{:.0} m", f.unwrap_or(0.0), r.unwrap_or(0.0)),
                        })
                    }),
            )
            .push(
                shapes
                    .iter()
                    .flatten()
                    .any(|s| s.front_lock_m.unwrap_or(0.0) + s.rear_lock_m.unwrap_or(0.0) >= 0.5)
                    .then(|| {
                        explained("ロック 前/後", Some("フロント／リアの車輪がロックした距離"), &|s| match (s.front_lock_m, s.rear_lock_m) {
                            (None, None) => "--".into(),
                            (f, r) => format!("{:.0}/{:.0} m", f.unwrap_or(0.0), r.unwrap_or(0.0)),
                        })
                    }),
            )
            .push(explained("回頭（ヨー/舵角）", Some("ピークから頂点までの、舵角 1° あたりのヨーレート（°/s）。低いほど同じ舵で曲がらない（アンダー）"), &|s| {
                opt(s.turn, &|t| format!("{t:.2}"))
            }))
            .spacing(2);

        // The corner's lap-to-lap spread, for what the advice is worth.
        let noise_s = self
            .spreads
            .iter()
            .find(|s| s.corner == z.corner)
            .and_then(|s| s.time_s)
            .map(|t| t.sd);
        let advice = stop_advice(z, &v.names, &v.colors, noise_s);

        let card = |title: &'static str, body: Element<'a, Message>| {
            container(column![scale::head(title), body].spacing(8))
                .padding(12)
                .width(Fill)
                .style(|theme: &Theme| {
                    let t = shadcn_iced::tokens(theme).palette;
                    container::Style {
                        background: Some(t.card.into()),
                        border: iced::border::rounded(6).color(t.border).width(1),
                        ..Default::default()
                    }
                })
        };
        // Losses need a lap to lose against.
        let compared = v.names.len() > 1;
        let section = |t: &'static str| scale::title(t);
        // The exit after this stop, its parts cut by the throttle.
        let exit = exit_of(z, &v.exits).map(|(e, plot)| {
            column![
                section("立ち上がり"),
                row![
                    container(stop_graph(
                        plot,
                        (&v.names, &v.colors),
                        None,
                        &self.exit_cache,
                        Box::new(|_| Message::BrakeGraph(Interaction::Reset)),
                        260.0,
                        (EXIT_STRIPS, self.corner_along),
                    ))
                    .width(Fill),
                    column![]
                        .push(compared.then(|| card("どこで失ったか", exit_losses(e, &v.names))))
                        .push(card("アクセルの踏み方", exit_pedal(e, &v.names)))
                        .spacing(8)
                        .width(SIDE),
                ]
                .spacing(12),
            ]
            // Only where a lap has something to change.
            .push(
                (1..v.names.len())
                    .any(|i| vr_lab::exit::advice(e, i).is_some())
                    .then(|| card("次の走行で", exit_advice(e, &v.names, &v.colors, noise_s))),
            )
            .spacing(8)
        });
        // What the driver said here, this run and the last.
        let said = self.corner_notes(&z.corner);
        let said = (!said.is_empty()).then(|| {
            said.into_iter()
                .fold(column![].spacing(2), |c, (at, tag, words)| {
                    // Where, the tag in its colour, then the words, as in the
                    // graph's list.
                    c.push(
                        row![
                            text(at).size(scale::NOTE).style(muted),
                            text(tag).size(scale::NOTE).color(crate::palette::COLD),
                            text(words).size(scale::BODY),
                        ]
                        .spacing(8)
                        .align_y(Center),
                    )
                })
        });
        let head = column![head].push(said).spacing(4);
        let detail = column![
            head,
            row![
                section("ブレーキ"),
                Space::new().width(Fill),
                // Each lap from its own brake point shows the pedal's shape;
                // over the track, where on the track it happens.
                toggle_group(&[self.corner_along], Message::CornerAlong)
                    .size(shadcn_iced::toggle::Size::Sm)
                    .label(false, "踏み始めから")
                    .label(true, "コース上の位置"),
            ]
            .align_y(Center),
            // The traces with their figures beside them, as a worksheet
            // keeps a channel report by its graph.
            row![
                container(shape).width(Fill),
                column![]
                    .push(compared.then(|| card("どこで失ったか", parts)))
                    .push(card("ブレーキの踏み方", pedal.into()))
                    .push(
                        self.spreads
                            .iter()
                            .find(|s| s.corner == z.corner)
                            .and_then(spread_body)
                            .map(|b| card("全周のばらつき", b)),
                    )
                    .spacing(8)
                    .width(SIDE),
            ]
            .spacing(12),
        ]
        .push(
            (1..v.names.len())
                .any(|i| vr_lab::brake::advice(z, i).is_some())
                .then(|| card("次の走行で", advice)),
        )
        .push(exit)
        // How the car turns beside how it brakes: both are about the
        // setup, the figures over every corner.
        .push(
            row![]
                .push(
                    v.balance
                        .as_ref()
                        .map(|b| {
                            // This corner's lean above the car's over every corner: one
                            // panel, as both read in °/G.
                            let here = b.corners.get(self.stop().unwrap_or(0));
                            card(
                                "曲がり方",
                                column![]
                                    .push(here.map(|c| {
                                        column![
                                            corner_turning(c, &b.corners, &v.names, &v.colors),
                                            separator()
                                        ]
                                        .spacing(8)
                                    }))
                                    .push(balance_body(Some(b), false))
                                    .spacing(8)
                                    .into(),
                            )
                        })
                        .map(|c| c.width(iced::Length::FillPortion(3))),
                )
                .push(
                    card("前後バランスとブレーキバランス", self.bias_card(v, true))
                        .width(iced::Length::FillPortion(2)),
                )
                .spacing(8),
        )
        .push(super::line_of(z, &v.lines).map(|c| {
            // The line from above beside its figures; how far each lap ran
            // off the reference's line under them, where there is a lap to
            // compare.
            row![
                card("ライン", line_map(c, &v.colors, 260.0)).width(iced::Length::FillPortion(2)),
                column![card("切り始めと頂点", line_table(c, &v.names, &v.colors))]
                    .push(compared.then(|| {
                        card("基準のラインからの距離", line_offsets(c, &v.colors, 150.0))
                    }))
                    .spacing(8)
                    .width(iced::Length::FillPortion(3)),
            ]
            .spacing(8)
        }))
        .spacing(8)
        .padding(12);
        scroll_area(detail).height(Fill).into()
    }

    /// Which end of the car reaches its limit first under braking, over
    /// every stop of every lap shown, and what half a point of brake bias
    /// off it would do.
    pub(super) fn bias_card<'a>(&'a self, v: &'a View, narrow: bool) -> Element<'a, Message> {
        let zones: Vec<vr_lab::brake::Zone> = v.brakes.iter().map(|(z, _)| z.clone()).collect();
        let bias = vr_lab::brake::setup_bias(&self.setup_rows());
        bias_body(vr_lab::brake::try_bias(&zones, bias), bias, narrow)
    }
}

/// Which end reaches its limit first, the bias, and the step off it with
/// its estimate and assumptions.
pub(super) fn bias_body<'a>(
    t: Option<vr_lab::brake::BiasTrial>,
    setting: Option<f64>,
    narrow: bool,
) -> Element<'a, Message> {
    let Some(t) = t else {
        return text("ブレーキバランスがわかりません（ブレーキ圧もセットアップもない）")
            .size(scale::BODY)
            .style(muted)
            .into();
    };
    let pct = |x: f64| format!("{:.1} %", x * 100.0);
    // The number in view; what it is counted from, a hover on its name.
    let line = move |k: &str, val: String, note: String| -> Element<'a, Message> {
        let key = tooltip(
            row![
                text(k.to_string()).size(scale::BODY),
                lucide::INFO.sized(12).style(muted),
            ]
            .spacing(4)
            .align_y(Center),
            note,
        );
        row![
            container(key).width(if narrow { 130 } else { 150 }),
            text(val).size(scale::BODY).font(font::mono()),
        ]
        .spacing(8)
        .align_y(Center)
        .into()
    };
    let sure = match t.certainty {
        vr_lab::brake::Certainty::Medium => "確からしさ 中",
        vr_lab::brake::Certainty::Low => "確からしさ 低",
    };
    let mut assumptions = column![].spacing(2);
    for a in &t.assumptions {
        assumptions = assumptions.push(
            text(format!("・{a}"))
                .size(scale::NOTE)
                .style(muted)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        );
    }
    let (title, sub) = match t.suggest {
        Some(s) => (
            // As a change to the setting: the measured share is not what
            // the garage dials in.
            format!(
                "ブレーキバランスを {:.1} pt {}",
                (s - t.now).abs() * 100.0,
                if s > t.now { "前へ" } else { "後ろへ" }
            ),
            match t.gain_s {
                Some(g) => format!("見積もり 1 周 最大 {} s · {sure}", signed(-g)),
                None => format!("効果は見積もらない（見たブレーキが少ない）· {sure}"),
            },
        ),
        None => (
            "今のブレーキバランスのまま".to_string(),
            "前後どちらも先に限界に達していない".to_string(),
        ),
    };
    // Rows of nothing say nothing: the verdict already tells it.
    let limits = t.front_first + t.rear_first > 0;
    let locks = t.front_lock_m + t.rear_lock_m > 0.0;
    let figures = column![]
        .push(limits.then(|| {
            line(
                "先に限界 前 / 後",
                format!("{} / {} 回", t.front_first, t.rear_first),
                format!("{} 回のブレーキのうち、ABS が先に効いた側", t.stops),
            )
        }))
        .push(locks.then(|| {
            line(
                "ロック 前 / 後",
                format!("{:.0} / {:.0} m", t.front_lock_m, t.rear_lock_m),
                "ABS を超えて止まりかけた距離".to_string(),
            )
        }))
        .push(
        // Read off the pressures or, without them, the setting itself.
        if t.now_from == "セットアップ" {
            line(
                "BB（設定）",
                pct(t.now),
                "ブレーキ圧の記録がないので、セットアップの値".to_string(),
            )
        } else {
            // The dial beside what the pressures read: both, as the two
            // are not the same number.
            column![]
                .push(setting.map(|s| {
                    line(
                        "BB（設定）",
                        pct(s),
                        "セットアップのブレーキバランス".to_string(),
                    )
                }))
                .push(line(
                "BB（実測）",
                pct(t.now),
                format!(
                    "{}の前後比から。セットアップの設定値とは別（キャリパーとディスクの違いで開く）",
                    t.now_from
                ),
            ))
                .spacing(8)
                .into()
        },
    )
    .push(t.load.map(|l| {
        line(
            "前荷重",
            pct(l),
            "最も強く止まる所（ブレーキ中）での前の荷重。参考値で、圧の配分とは直接比べられない".to_string(),
        )
    }))
    .spacing(8);
    // The verdict without a box of its own: the panel is the box.
    let verdict = row![
        lucide::FLASK_CONICAL.sized(16),
        column![scale::head(title), text(sub).size(scale::BODY), assumptions,].spacing(4)
    ]
    .spacing(8);
    if narrow {
        column![figures, verdict].spacing(8).into()
    } else {
        row![figures.width(260), verdict.width(Fill)]
            .spacing(24)
            .into()
    }
}

/// The pedal and the deceleration of each lap through a stop, from each
/// lap's own brake point.
/// A corner over every counted lap: each figure's mean, its spread (σ)
/// and its value on the lap fastest through it. `None` when no figure has
/// two laps.
pub(super) fn spread_body<'a>(c: &vr_lab::report::CornerSpread) -> Option<Element<'a, Message>> {
    let rows = [
        ("ブレーキ踏み始め m", c.brake_on_m, 0),
        ("最低速度 km/h", c.min_kmh, 1),
        ("アクセル踏み始め m", c.pickup_m, 0),
        ("区間タイム s", c.time_s, 3),
    ];
    if rows.iter().all(|r| r.1.is_none()) {
        return None;
    }
    // Shares of the width: a range and the best lap's header are the widest.
    let cell = |t: String, share: u16| {
        text(t)
            .size(scale::BODY)
            .font(font::mono())
            .width(iced::Length::FillPortion(share))
            .align_x(iced::alignment::Horizontal::Right)
    };
    let head = |t: String, share: u16| {
        text(t)
            .size(scale::NOTE)
            .style(muted)
            .width(iced::Length::FillPortion(share))
            .align_x(iced::alignment::Horizontal::Right)
    };
    let best = c
        .best_lap
        .map_or("区間最速".into(), |l| format!("区間最速 L{l}"));
    let table = rows.into_iter().fold(
        column![
            row![
                Space::new().width(136),
                head("平均".into(), 3),
                head("σ".into(), 2),
                tooltip(head("幅".into(), 2), "全周の最大と最小の差"),
                head(best, 3)
            ]
            .spacing(6)
        ]
        .spacing(2),
        |t, (name, s, digits)| {
            let Some(s) = s else {
                return t;
            };
            t.push(
                row![
                    text(name).size(scale::BODY).width(136),
                    cell(format!("{:.digits$}", s.mean), 3),
                    cell(format!("{:.digits$}", s.sd), 2),
                    cell(format!("{:.digits$}", s.max - s.min), 2),
                    cell(s.best.map_or("--".into(), |b| format!("{b:.digits$}")), 3),
                ]
                .spacing(6),
            )
        },
    );
    Some(
        column![
            text(format!("有効 {} 周", c.laps))
                .size(scale::NOTE)
                .style(muted),
            table
        ]
        .spacing(4)
        .into(),
    )
}

pub(super) fn stop_graph<'a>(
    plot: &'a BrakePlot,
    (names, colors): (&'a [String], &'a [Color]),
    cursor: Option<f64>,
    cache: &'a Cache,
    on: Box<dyn Fn(Interaction) -> Message + 'a>,
    height: f32,
    (labels, along): ([(&'static str, &'static str); 2], bool),
) -> Element<'a, Message> {
    // Over the metres, where the laps line up by place: the pedal is no
    // longer from its own start.
    let (plot, labels, time) = match plot.along.as_deref().filter(|_| along) {
        Some(a) => (
            a,
            labels.map(|(l, u)| (l, u.split('（').next().unwrap_or(u))),
            None,
        ),
        None => (plot, labels, Some(plot.grid.as_slice())),
    };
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
        channel: None,
    };
    let graph = Graph {
        grid: &plot.grid,
        colors,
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
        focus: None,
        notes: Vec::new(),
        cache,
        on,
        time,
    };
    canvas::Canvas::new(graph).width(Fill).height(height).into()
}

/// The time each lap compared lost in each part of a stop, and in all.
pub(super) fn stop_losses<'a>(z: &vr_lab::brake::Zone, names: &[String]) -> Element<'a, Message> {
    let parts: Vec<&str> = z.phases.iter().map(|p| p.name).collect();
    let laps: Vec<(&[f64], f64)> = z
        .laps
        .iter()
        .map(|l| (l.losses.as_slice(), l.total_s))
        .collect();
    losses_table(
        &parts,
        &laps,
        names,
        (z.from_m, z.to_m),
        "ブレーキの区間: 踏み始めの少し手前から一番遅い所まで。見出しのコーナーの区間とは別",
    )
}

/// The time each lap compared lost in each part of an exit, and in all.
pub(super) fn exit_losses<'a>(e: &vr_lab::exit::Exit, names: &[String]) -> Element<'a, Message> {
    let parts: Vec<&str> = e.phases.iter().map(|p| p.name).collect();
    let laps: Vec<(&[f64], f64)> = e
        .laps
        .iter()
        .map(|l| (l.losses.as_slice(), l.total_s))
        .collect();
    losses_table(
        &parts,
        &laps,
        names,
        (e.from_m, e.to_m),
        "立ち上がりの区間: 一番遅い所から次のブレーキの手前まで。見出しのコーナーの区間とは別",
    )
}

/// Parts down, laps compared across (the reference left out): the time
/// lost in each, and the total, headed by the stretch they add up over:
/// a stop or an exit is only part of a corner.
pub(super) fn losses_table<'a>(
    parts: &[&str],
    laps: &[(&[f64], f64)],
    names: &[String],
    (from, to): (f64, f64),
    what: &'static str,
) -> Element<'a, Message> {
    let cell = |t: String, color: Color| {
        text(t)
            .size(scale::BODY)
            .font(font::mono())
            .color(color)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let label = |t: &str| text(t.to_string()).size(scale::BODY).width(110);
    let mut table = column![names.iter().skip(1).fold(
        row![tooltip(
            text(format!("{from:.0}〜{to:.0} m"))
                .size(scale::NOTE)
                .style(muted)
                .width(110),
            what,
        )],
        |r, n| {
            r.push(
                text(n.clone())
                    .size(scale::NOTE)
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
            r.push(cell(signed(d), palette::gain(d)))
        }));
    }
    table
        .push(laps.iter().skip(1).fold(
            row![text("合計").size(scale::BODY).font(font::semibold()).width(110)],
            |r, (_, total)| r.push(cell(signed(*total), palette::gain(*total))),
        ))
        .into()
}

/// What each lap compared would do first in a stop, as a target.
pub(super) fn stop_advice<'a>(
    z: &vr_lab::brake::Zone,
    names: &[String],
    colors: &[Color],
    noise_s: Option<f64>,
) -> Element<'a, Message> {
    advice_list(
        (0..names.len())
            .map(|i| vr_lab::brake::advice(z, i))
            .collect(),
        names,
        colors,
        noise_s,
    )
}

/// What each lap compared would do first out of a corner, as a target.
pub(super) fn exit_advice<'a>(
    e: &vr_lab::exit::Exit,
    names: &[String],
    colors: &[Color],
    noise_s: Option<f64>,
) -> Element<'a, Message> {
    advice_list(
        (0..names.len())
            .map(|i| vr_lab::exit::advice(e, i))
            .collect(),
        names,
        colors,
        noise_s,
    )
}

/// How the car turns over the laps: steering degrees per G left over
/// (understeer) by part of the corner and speed band, then what the lean
/// asks of the setup. Narrow, the reasons go under the change.
pub(super) fn balance_body<'a>(
    b: Option<&vr_lab::balance::Balance>,
    narrow: bool,
) -> Element<'a, Message> {
    use vr_lab::balance::PHASES;
    use vr_lab::lap::SPEED_BANDS as BANDS;
    let Some(b) = b else {
        return text("ハンドル角・ヨーレート・速度・横 G がそろわず、曲がり方はわかりません")
            .size(scale::BODY)
            .style(muted)
            .into();
    };
    let head = |t: &str| {
        text(t.to_string())
            .size(scale::NOTE)
            .style(muted)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let first = if narrow { 80.0 } else { 110.0 };
    let mut table = column![BANDS.iter().fold(
        row![text("アンダー度 °/G").size(scale::NOTE).style(muted).width(first)],
        |r, band| r.push(head(&if band.2.is_finite() {
            format!("{} 〜{:.0}", band.0, band.2)
        } else {
            format!("{} {:.0}〜", band.0, band.1)
        }))
    )]
    .spacing(4);
    for (p, cells) in b.all.cells.iter().enumerate() {
        table = table.push(cells.iter().fold(
            row![text(PHASES[p]).size(scale::BODY).width(first)],
            |r, c| {
                r.push(
                    text(c.map_or("--".into(), |c| format!("{:.1}", c.per_g)))
                        .size(scale::BODY)
                        .font(font::mono())
                        .width(Fill)
                        .align_x(iced::alignment::Horizontal::Right),
                )
            },
        ));
    }
    let note = read_as(
        "0 でニュートラル、マイナスはオーバー",
        "切った舵のうち、曲がらずに余った角度（ハンドル角、横 G 1 あたり）。表示中の全周から",
    );
    let mut out = column![table, note].spacing(8);
    if b.setup.is_empty() {
        out = out.push(
            text("速さと区間で偏りはありません。セットアップを変える理由は見当たりません")
                .size(scale::BODY)
                .style(muted),
        );
    }
    for s in &b.setup {
        let why = text(s.why.clone()).size(scale::NOTE).style(muted);
        let said = column![
            text(s.symptom).size(scale::BODY).font(font::semibold()),
            text(s.change)
                .size(scale::BODY)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        ]
        .spacing(2);
        out = out.push(if narrow {
            Element::from(column![said, why].spacing(2))
        } else {
            row![said.width(Fill), why].spacing(8).into()
        });
    }
    out.into()
}

/// The lines of a corner from above, `height` tall.
pub(super) fn line_map<'a>(
    c: &'a vr_lab::line::CornerLine,
    colors: &'a [Color],
    height: f32,
) -> Element<'a, Message> {
    let legend = text("○ 切り始め　● 頂点　白が基準")
        .size(scale::NOTE)
        .style(muted);
    let map = canvas::Canvas::new(crate::corner_line::Lines {
        drawn: &c.drawn,
        marks: (0..c.laps.len())
            .map(|i| vr_lab::line::marks(c, i))
            .collect(),
        colors,
    })
    .width(Fill)
    .height(height);
    column![map, legend].spacing(4).into()
}

/// Each lap's metres inside the reference's line along a corner.
pub(super) fn line_offsets<'a>(
    c: &'a vr_lab::line::CornerLine,
    colors: &'a [Color],
    height: f32,
) -> Element<'a, Message> {
    let r = c.laps.first();
    canvas::Canvas::new(crate::corner_line::Offsets {
        grid: &c.grid,
        inside: &c.inside,
        colors,
        marks: [r.and_then(|r| r.turn_in_m), r.and_then(|r| r.apex_m)],
    })
    .width(Fill)
    .height(height)
    .into()
}

/// Each lap's turn-in, apex, radius and metres inside the reference's
/// line, the reference in metres from the line and the others against it,
/// then what each lap compared does differently.
pub(super) fn line_table<'a>(
    c: &vr_lab::line::CornerLine,
    names: &[String],
    colors: &[Color],
) -> Element<'a, Message> {
    let head = |t: &str| {
        text(t.to_string())
            .size(scale::NOTE)
            .style(muted)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let cell = |t: String| {
        text(t)
            .size(scale::BODY)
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
                .size(scale::BODY)
                .color(palette::lap(colors, i))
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
        read_as(
            "ほかの周は基準との差",
            "基準の周は走行距離、ほかはその差。切り始めが -- の所は前のコーナーから続けて曲がっている。ラインは速度とヨーレートから求め、切り始め手前の直線で基準に重ねた。コース幅はわからない",
        ),
    ]
    .spacing(8);
    for (i, n) in names.iter().enumerate().skip(1) {
        if let Some(said) = vr_lab::line::advice(c, i) {
            out = out.push(
                row![
                    text(n.clone())
                        .size(scale::BODY)
                        .color(palette::lap(colors, i))
                        .width(40),
                    badge("ライン").variant(badge::Variant::Outline),
                    text(said)
                        .size(scale::BODY)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                ]
                .spacing(8)
                .align_y(Center),
            );
        }
    }
    out.into()
}

/// Each lap's steering left over in each part of one corner, the
/// reference first, then what each lap compared does differently.
pub(super) fn corner_turning<'a>(
    c: &vr_lab::balance::CornerBalance,
    all: &[vr_lab::balance::CornerBalance],
    names: &[String],
    colors: &[Color],
) -> Element<'a, Message> {
    let head = |t: &str| {
        text(t.to_string())
            .size(scale::NOTE)
            .style(muted)
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let mut table = column![vr_lab::balance::PHASES.iter().fold(
        row![
            // The reference is the first row, named there.
            text("アンダー度 °/G")
                .size(scale::NOTE)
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
                    .size(scale::BODY)
                    .color(palette::lap(colors, i))
                    .width(110)
            ],
            |r, d| {
                r.push(
                    text(d.map_or("--".into(), |d| format!("{d:.1}")))
                        .size(scale::BODY)
                        .font(font::mono())
                        .width(Fill)
                        .align_x(iced::alignment::Horizontal::Right),
                )
            },
        ));
    }
    // How far the car pointed off its path: the slide behind the steering.
    if c.slip.iter().flatten().any(Option::is_some) {
        table = table.push(
            row![
                text("車体スリップ角 最大 °")
                    .size(scale::NOTE)
                    .style(muted)
                    .width(Fill)
            ]
            .padding(iced::Padding::new(0.0).top(4)),
        );
        for (i, (n, l)) in names.iter().zip(&c.slip).enumerate() {
            table = table.push(l.iter().fold(
                row![
                    text(n.clone())
                        .size(scale::BODY)
                        .color(palette::lap(colors, i))
                        .width(110)
                ],
                |r, d| {
                    r.push(
                        text(d.map_or("--".into(), |d| format!("{d:.1}")))
                            .size(scale::BODY)
                            .font(font::mono())
                            .width(Fill)
                            .align_x(iced::alignment::Horizontal::Right),
                    )
                },
            ));
        }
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
                        .size(scale::BODY)
                        .color(palette::lap(colors, i))
                        .width(40),
                    badge(part).variant(badge::Variant::Outline),
                    text(said)
                        .size(scale::BODY)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                ]
                .spacing(8)
                .align_y(Center),
            );
        }
    }
    out.into()
}

/// One line for each lap compared with something to do: the part, the
/// time lost there, and what to do.
pub(super) fn advice_list<'a>(
    each: Vec<Option<vr_lab::brake::Advice>>,
    names: &[String],
    colors: &[Color],
    noise_s: Option<f64>,
) -> Element<'a, Message> {
    let mut advice = column![].spacing(8);
    for (i, (n, a)) in names.iter().zip(each).enumerate().skip(1) {
        if let Some(a) = a {
            // A loss no bigger than the corner's lap-to-lap spread: said,
            // greyed, with the spread beside it.
            let inside = noise_s.filter(|s| a.loss_s.abs() <= *s);
            advice = advice.push(
                row![
                    text(n.clone())
                        .size(scale::BODY)
                        .color(palette::lap(colors, i))
                        .width(40),
                    badge(a.phase).variant(badge::Variant::Outline),
                    text(format!("{} s", signed(a.loss_s)))
                        .size(scale::BODY)
                        .font(font::mono())
                        .color(if inside.is_some() {
                            palette::EVEN
                        } else {
                            palette::gain(a.loss_s)
                        }),
                    text(a.said)
                        .size(scale::BODY)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                ]
                .push(inside.map(|s| {
                    text(format!("ばらつき（σ {s:.3} s）の範囲内"))
                        .size(scale::NOTE)
                        .style(muted)
                }))
                .spacing(8)
                .align_y(Center),
            );
        }
    }
    advice.into()
}

/// The strips of a stop's plot, and of an exit's.
pub(super) const BRAKE_STRIPS: [(&str, &str); 2] =
    [("ブレーキ", "%（踏み始めから）"), ("減速", "G")];
pub(super) const EXIT_STRIPS: [(&str, &str); 2] =
    [("アクセル", "%（踏み始めから）"), ("速度", "km/h")];

/// The throttle of each lap out of a corner, the reference first.
pub(super) fn exit_pedal<'a>(e: &vr_lab::exit::Exit, names: &[String]) -> Element<'a, Message> {
    let r = e.laps.first().and_then(|l| l.shape.as_ref());
    let cell = |t: String| {
        text(t)
            .size(scale::BODY)
            .font(font::mono())
            .width(Fill)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let metric = |name: &str, f: &dyn Fn(&vr_lab::exit::Shape) -> String| {
        e.laps.iter().fold(
            row![text(name.to_string()).size(scale::BODY).width(130)],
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
    // The laps named over their columns, where there is more than one.
    let header = (names.len() > 1).then(|| {
        names.iter().fold(row![Space::new().width(130)], |r, n| {
            r.push(
                text(n.clone())
                    .size(scale::NOTE)
                    .style(muted)
                    .width(Fill)
                    .align_x(iced::alignment::Horizontal::Right),
            )
        })
    });
    let rows = column![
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
        metric("踏む前の探り", &|s| format!("{} 回", s.hunts)),
        metric("踏み直し", &|s| format!("{} 回", s.lifts)),
        metric("後輪の空転", &|s| opt(s.spin_m, &|m| format!(
            "{m:.0} m"
        ))),
        metric("全開 50 m 後 km/h", &|s| opt(s.exit_kmh, &|k| format!(
            "{k:.0}"
        ))),
        metric("次のブレーキ km/h", &|s| opt(
            s.end_kmh,
            &|k| format!("{k:.0}")
        )),
    ]
    .spacing(4);
    column![].push(header).push(rows).spacing(4).into()
}
