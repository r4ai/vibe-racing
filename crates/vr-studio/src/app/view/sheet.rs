//! The run sheet: every lap on one line, the lap times and the pace under it.

use super::*;
use iced::widget::column;

impl App {
    pub(super) fn sheet_view(&self) -> Element<'_, Message> {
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
        let purple = crate::palette::BEST;
        let head = |t: &'static str, w: f32| {
            text(t)
                .size(scale::NOTE)
                .style(muted)
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        // Each counted lap at its stint's last lap's fuel, beside its time:
        // the times the pace is read from.
        let corrected: Vec<(i32, f64)> = vr_lab::pace::corrected(&s.rows)
            .into_iter()
            .flatten()
            .collect();
        let fuel = !corrected.is_empty();
        // The words of the longest tags, a 12 px character each.
        let tag_w = s
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let n: usize = tags(r, vr_lab::race::out_lap(i, |j| s.rows[j].pit))
                    .iter()
                    .map(|t| t.chars().count() + 1)
                    .sum();
                n as f32 * 12.0
            })
            .fold(0.0, f32::max);
        // What the driver said, on the lap it was said: a column only when
        // anything was.
        let noted = !self.notes.is_empty();
        let mut header = row![head("周", 44.0), head("タイム", 84.0), head("差", 64.0)]
            .push((tag_w > 0.0).then(|| {
                text("除外")
                    .size(scale::NOTE)
                    .style(muted)
                    .width(tag_w)
            }))
            .push(noted.then(|| head("コメント", NOTE_W)))
            .push(fuel.then(|| {
                // Put back to the fuel of each stint's last lap counted.
                tooltip(
                    head("燃料補正", 84.0),
                    "有効周だけ、スティントの最後の有効周の燃料の重さにそろえたタイム（その周は補正なしと同じ）。燃料が減って速くなる分を除き、タイヤのたれだけを見るため",
                )
            }))
            .spacing(8);
        // A column a corner: the lap read where it is won, without the
        // figures of the whole lap, which the sectors keep.
        let by_corner = self.corner_columns && !s.corner_names.is_empty();
        // Where the wheels slid, when their speeds are recorded.
        // A column a kind that slid at all: no column of zeros.
        let slid: Vec<usize> = (0..3)
            .filter(|&k| {
                s.rows
                    .iter()
                    .any(|r| r.slides_m.is_some_and(|m| m[k] > 0.0))
            })
            .collect();
        let slides = !slid.is_empty();
        // Each corner as the time behind its best, the most any counted lap
        // loses anywhere the reddest.
        let gaps = by_corner && self.corner_gaps;
        // Each corner alone, entry to exit, or from the exit before.
        let alone = by_corner && self.corner_alone && !s.bend_spans.is_empty();
        let pick = |r: &'_ vr_lab::sheet::SheetRow| -> Vec<Option<f64>> {
            if alone {
                r.bends.clone()
            } else {
                r.corners.clone()
            }
        };
        let best_parts = if alone {
            &s.best_bends
        } else {
            &s.best_corners
        };
        let most_gap = s
            .rows
            .iter()
            .filter(|r| r.clean)
            .flat_map(|r| {
                pick(r)
                    .into_iter()
                    .zip(best_parts)
                    .filter_map(|(v, b)| Some(v? - b.as_ref()?))
                    .collect::<Vec<_>>()
            })
            .fold(0.0, f64::max);
        let part = |name: String, w: f32| {
            text(name)
                .size(scale::NOTE)
                .style(muted)
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        if by_corner {
            // Each column is a stretch from the exit before: said on
            // hover, as a corner's name alone reads as the turn only.
            for (k, n) in s.corner_names.iter().enumerate() {
                let before = if k == 0 {
                    format!(
                        "{} 出口（コントロールライン経由）",
                        s.corner_names.last().unwrap_or(n)
                    )
                } else {
                    format!("{} 出口", s.corner_names[k - 1])
                };
                let what = if alone {
                    format!("{n} の進入から出口まで。直線とブレーキングの手前は含まない")
                } else {
                    format!("{before} → {n} 出口。手前のブレーキングを含む")
                };
                header = header.push(tooltip(
                    part(n.clone(), CORNER_W),
                    format!("{what}。セルのクリックでこの周と最速の周をグラフで重ねる"),
                ));
            }
            if gaps {
                header = header.push(tooltip(
                    part("計".into(), CORNER_W),
                    if alone {
                        "コーナーごとの差の合計（直線を含まない）"
                    } else {
                        "コーナーごとの差の合計: この周のタイム − 各コーナーの最速をつないだタイム"
                    },
                ));
            }
        } else {
            for k in 0..s.best_sectors.len() {
                header = header.push(part(format!("S{}", k + 1), 64.0));
            }
        }
        header = header.push((!by_corner).then(|| {
            row![
                head("最高 km/h", 60.0),
                head("最低 km/h", 60.0),
                head("全開", 56.0),
                head("ブレーキ", 56.0),
                head("惰行", 56.0),
                head("消費 L", 56.0),
                tooltip(
                    head("前輪　　後輪 °C", 140.0),
                    "前輪・後輪とも左、右の順。トレッド中央の温度、コーナーを走っている間の平均。外側・内側はセットアップのタイヤで"
                )
            ]
            .push(slides.then(|| {
                tooltip(
                    slid.iter().fold(row![].spacing(8), |r, &k| {
                        r.push(head(["前ロック m", "後ロック m", "空転 m"][k], SLIDE_W))
                    }),
                    "ブレーキで前輪・後輪がロックした距離と、アクセルで後輪が空転した距離。グラフの地図の「滑り」と同じ数え方",
                )
            }))
            .spacing(8)
        })); // The columns added, each with its own way out.
        for (k, v) in self.column_values.iter().enumerate() {
            let k = self
                .columns
                .iter()
                .position(|c| *c == v.column)
                .unwrap_or(k);
            header = header.push(tooltip(
                // Where and the channel, over what is read of it and in what.
                iced::widget::mouse_area(
                    column![
                        text(
                            [
                                v.column.corner.as_deref().unwrap_or(""),
                                &vr_lab::channels::info(&v.column.channel).label
                            ]
                            .iter()
                            .filter(|p| !p.is_empty())
                            .copied()
                            .collect::<Vec<_>>()
                            .join(" ")
                        )
                        .size(scale::NOTE)
                        .style(muted),
                        text(
                            [v.column.stat.label(), v.unit]
                                .iter()
                                .filter(|p| !p.is_empty())
                                .copied()
                                .collect::<Vec<_>>()
                                .join(" ")
                        )
                        .size(scale::NOTE)
                        .style(muted),
                    ]
                    .width(ADDED_W)
                    .align_x(iced::alignment::Horizontal::Right),
                )
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::RemoveColumn(k)),
                "クリックで列を外す",
            ));
        }
        let mut rows = column![header].spacing(2);
        // A lap the pace does not count is greyed, its figures still read.
        let num = |v: Option<f64>, places: usize, w: f32, color: Option<Color>, dim: bool| {
            let t = text(v.map_or("--".into(), |v| format!("{v:.places$}")))
                .size(scale::BODY)
                .font(font::mono())
                .width(w)
                .align_x(iced::alignment::Horizontal::Right);
            match color {
                Some(c) => t.color(c),
                None if dim => t.style(muted),
                None => t,
            }
        };
        let pct = |v: Option<f64>, w: f32, dim: bool| {
            let t = text(v.map_or("--".into(), |v| format!("{:.1}%", v * 100.0)))
                .size(scale::BODY)
                .font(font::mono())
                .width(w)
                .align_x(iced::alignment::Horizontal::Right);
            if dim { t.style(muted) } else { t }
        };
        // A run with stops: each stint opens with its figures, as fuel and
        // tyres start again after a stop.
        let stints = vr_lab::pace::stint_figures(&s.rows);
        let split = stints.len() > 1;
        for (i, r) in s.rows.iter().enumerate() {
            // Out of the pits: the lap left out of the pace, and why.
            let out = vr_lab::race::out_lap(i, |j| s.rows[j].pit);
            let said = tags(r, out);
            if let Some((k, st)) = stints
                .iter()
                .enumerate()
                .find(|(_, st)| split && st.first_lap == r.lap)
            {
                rows = rows.push(stint_head(
                    k,
                    st,
                    k.checked_sub(1).and_then(|j| s.stops.get(j)),
                ));
            }
            let best = r.clean && r.time_s.is_some() && r.time_s == s.best_s;
            let dim = !r.clean;
            let mut line = row![
                text(format!("L{}", r.lap))
                    .size(scale::BODY)
                    .font(font::mono())
                    .style(if dim { muted } else { text::default })
                    .width(44)
                    .align_x(iced::alignment::Horizontal::Right),
                text(r.time_s.map_or("--".into(), fmt_lap))
                    .size(scale::BODY)
                    .font(if best { font::semibold() } else { font::mono() })
                    .style(move |t: &Theme| {
                        if best {
                            text::Style {
                                color: Some(purple),
                            }
                        } else if dim {
                            muted(t)
                        } else {
                            text::default(t)
                        }
                    })
                    .width(84)
                    .align_x(iced::alignment::Horizontal::Right),
                // A lap left out shows its gap too, fainter: a quicker one
                // is not mistaken for the best.
                text(if r.clean {
                    r.gap_s.map_or(String::new(), |g| {
                        if g.abs() < 0.0005 {
                            "最速".into()
                        } else {
                            signed(g)
                        }
                    })
                } else {
                    r.time_s
                        .zip(s.best_s)
                        .map_or(String::new(), |(t, b)| signed(t - b))
                })
                .size(scale::BODY)
                .font(font::mono())
                .color(if r.clean {
                    crate::palette::EVEN
                } else {
                    paint_fade(crate::palette::EVEN, 0.5)
                })
                .width(64)
                .align_x(iced::alignment::Horizontal::Right),
            ]
            // Why the lap is left out, beside its time: seen however many
            // columns the table runs to.
            .push((tag_w > 0.0).then(|| {
                text(said.join("・"))
                    .size(scale::NOTE)
                    .color(if r.invalid {
                        crate::palette::LOSS
                    } else {
                        crate::palette::EVEN
                    })
                    .width(tag_w)
                    .wrapping(iced::widget::text::Wrapping::None)
            }))
            .push(noted.then(|| -> Element<'_, Message> {
                // The first note's tag, all of them on hover.
                let said = self.lap_notes(r.lap);
                let first = self
                    .notes
                    .iter()
                    .find(|n| n.lap == r.lap)
                    .map(|n| n.tag.label());
                let more = said.len().saturating_sub(1);
                let cell = text(match first {
                    Some(t) if more > 0 => format!("{t} +{more}"),
                    Some(t) => t.to_string(),
                    None => String::new(),
                })
                .size(scale::NOTE)
                .color(crate::palette::COLD)
                .width(NOTE_W)
                .wrapping(iced::widget::text::Wrapping::None);
                if said.is_empty() {
                    cell.into()
                } else {
                    tooltip(cell, said.join("\n")).into()
                }
            }))
            .push(fuel.then(|| {
                text(
                    corrected
                        .iter()
                        .find(|(l, _)| *l == r.lap)
                        .map_or(String::new(), |(_, t)| fmt_lap(*t)),
                )
                .size(scale::BODY)
                .font(font::mono())
                .style(muted)
                .width(84)
                .align_x(iced::alignment::Horizontal::Right)
            }))
            .spacing(8)
            .align_y(Center);
            let mine = pick(r);
            let (parts, bests, w) = if by_corner {
                (&mine, best_parts, CORNER_W)
            } else {
                (&r.sectors, &s.best_sectors, 64.0)
            };
            let gap = |k: usize, v: Option<f64>| Some(v? - bests.get(k).copied().flatten()?);
            for (k, v) in parts.iter().enumerate() {
                let fastest = r.clean && v.is_some() && *v == bests.get(k).copied().flatten();
                let cell = match gap(k, *v).filter(|_| gaps) {
                    // Behind the best: the redder, the more of the most any
                    // corner loses.
                    Some(g) => text(if fastest { "最速".into() } else { signed(g) })
                        .size(scale::BODY)
                        .font(font::mono())
                        .width(w)
                        .align_x(iced::alignment::Horizontal::Right)
                        .color(if fastest {
                            purple
                        } else if dim {
                            paint_fade(crate::palette::EVEN, 0.6)
                        } else {
                            gap_color(g, most_gap)
                        }),
                    None => num(*v, 3, w, fastest.then_some(purple), dim),
                };
                // A corner opens in the graphs: this lap over the one
                // fastest there.
                match by_corner
                    .then(|| self.corner_stretch(s, r.lap, k, alone))
                    .flatten()
                {
                    Some(m) => {
                        line = line.push(
                            iced::widget::mouse_area(cell)
                                .interaction(iced::mouse::Interaction::Pointer)
                                .on_press(m),
                        )
                    }
                    None => line = line.push(cell),
                }
            }
            if gaps {
                let total: Option<f64> = (0..parts.len()).map(|k| gap(k, parts[k])).sum();
                line = line.push(
                    text(total.map_or("--".into(), signed))
                        .size(scale::BODY)
                        .font(font::mono())
                        .style(muted)
                        .width(CORNER_W)
                        .align_x(iced::alignment::Horizontal::Right),
                );
            }
            if !by_corner {
                line = line
                    .push(num(r.top_kmh, 0, 60.0, None, dim))
                    .push(num(r.min_kmh, 0, 60.0, None, dim))
                    .push(pct(r.full_throttle, 56.0, dim))
                    .push(pct(r.braking, 56.0, dim))
                    .push(pct(r.coasting, 56.0, dim))
                    .push(num(r.fuel_l, 2, 56.0, None, dim))
                    .push(tyres(r.tyres_c))
                    .push(slides.then(|| {
                        let cells = slid.iter().fold(row![].spacing(8), |line, &k| {
                            line.push(num(r.slides_m.map(|m| m[k]), 0, SLIDE_W, None, dim))
                        });
                        // Where it slid most, on hover; a press shows it.
                        let most = r
                            .slid_most
                            .and_then(|(k, m)| Some((s.corner_names.get(k)?, m)));
                        match (most, self.slide_stretch(s, r.lap)) {
                            (Some((n, m)), Some(go)) => tooltip(
                                iced::widget::mouse_area(cells)
                                    .interaction(iced::mouse::Interaction::Pointer)
                                    .on_press(go),
                                format!("一番滑ったのは {n}（{m:.0} m）。押すとグラフで見る"),
                            )
                            .into(),
                            _ => Element::from(cells),
                        }
                    }));
            }
            for v in &self.column_values {
                let figure = v
                    .laps
                    .iter()
                    .find(|(l, _)| *l == r.lap)
                    .and_then(|(_, f)| *f);
                line = line.push(num(figure, places(v.unit), ADDED_W, None, dim));
            }
            let on = picked.contains(&r.lap);
            rows = rows.push(
                iced::widget::mouse_area(container(line).padding([1, 6]).style(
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
        let pace = vr_lab::pace::pace(&s.rows);
        if by_corner {
            // Under the laps, a line of each corner's best and one of how
            // far its times stray: where the time is, and where it is not
            // the same twice.
            let lead = |t: &'static str| {
                row![
                    text(t)
                        .size(scale::NOTE)
                        .style(muted)
                        .width(44 + 8 + 84 + 8 + 64)
                ]
                .push(fuel.then(|| Space::new().width(84)))
                .spacing(8)
                .align_y(Center)
            };
            let best = best_parts.iter().fold(lead("最速"), |l, v| {
                l.push(num(*v, 3, CORNER_W, Some(purple), false))
            });
            rows = rows.push(container(best).padding([1, 6]));
            // What the clean laps leave behind each corner, the most in
            // white: ranked by time, not by how long the corner is.
            let losses = if alone {
                vr_lab::sheet::bend_losses(s)
            } else {
                vr_lab::sheet::corner_losses(s)
            };
            let most = losses.iter().flatten().copied().max_by(f64::total_cmp);
            let line = losses.iter().fold(lead("平均との差"), |l, v| {
                let top = v.is_some() && *v == most;
                l.push(num(*v, 3, CORNER_W, None, !top))
            });
            rows = rows.push(container(line).padding([1, 6]));
            // The spread says little over a few laps: shown from
            // SPREAD_LAPS counted laps on.
            let spread = pace
                .as_ref()
                .filter(|p| !alone && p.laps.len() >= SPREAD_LAPS)
                .map_or(&[][..], |p| &p.corner_spread_s[..]);
            let worst = spread.iter().flatten().copied().max_by(f64::total_cmp);
            if !spread.is_empty() {
                let line = spread.iter().fold(lead("ばらつき"), |l, v| {
                    let most = v.is_some() && *v == worst;
                    l.push(num(*v, 3, CORNER_W, None, !most))
                });
                rows = rows.push(container(line).padding([1, 6]));
            }
        }
        let sectors: Vec<String> = s
            .best_sectors
            .iter()
            .map(|v| v.map_or("--".into(), |v| format!("{v:.3}")))
            .collect();
        // The session's bests in one line; how they are read, one hover
        // away.
        let how = format!(
            "クリーンな周から。{}。ペダルは {:.0}% から踏んだ、全開は {:.0}% から。紫は最速。行をクリックで比較に追加",
            if s.game_sectors {
                "セクターはゲームの区切り"
            } else {
                "セクターは周の長さの 3 等分"
            },
            vr_lab::stats::PEDAL_ON_PCT,
            vr_lab::stats::FULL_THROTTLE_PCT,
        );
        let joined = (!alone)
            .then(|| s.best_corners.iter().copied().sum::<Option<f64>>())
            .flatten();
        let parts = (!s.corner_names.is_empty()).then(|| {
            toggle_group(&[by_corner], Message::CornerColumns)
                .size(shadcn_iced::toggle::Size::Sm)
                .label(false, "セクター")
                .label(true, "コーナー")
        });
        let shown = by_corner.then(|| {
            row![
                (!s.bend_spans.is_empty()).then(|| {
                    toggle_group(&[alone], Message::CornerAlone)
                        .size(shadcn_iced::toggle::Size::Sm)
                        .label(false, "出口から出口")
                        .label(true, "コーナーだけ")
                }),
                toggle_group(&[gaps], Message::CornerGaps)
                    .size(shadcn_iced::toggle::Size::Sm)
                    .label(false, "タイム")
                    .label(true, "最速との差"),
            ]
            .spacing(8)
        });
        let how = if by_corner {
            format!(
                "有効周から。コーナーは前のコーナーの出口からそのコーナーの出口まで（手前のブレーキングを含む）。紫は最速。平均との差は有効周の平均 − 最速で、一番大きいコーナーを白で。ばらつき（周ごとの傾きを除いた標準偏差）は {SPREAD_LAPS} 周から。下の「つなぐと」は各コーナーの最速の和。上の帯の理論はコーナーと手前の直線を分けた細かい区切りでつなぐので、それより速い"
            )
        } else {
            how
        };
        let summary = if by_corner {
            joined.map_or(String::new(), |j| match s.best_s {
                Some(b) => format!(
                    "各コーナーの最速をつなぐと {}（ベスト比 {}）",
                    fmt_lap(j),
                    signed(j - b)
                ),
                None => format!("各コーナーの最速をつなぐと {}", fmt_lap(j)),
            })
        } else {
            match s
                .ideal_s
                .filter(|i| s.best_s.is_some_and(|b| *i < b - 1e-6))
            {
                Some(i) => format!(
                    "ベストセクター {}（つなぐと {}）",
                    sectors.join(" / "),
                    fmt_lap(i)
                ),
                None => format!("ベストセクター {}", sectors.join(" / ")),
            }
        };
        // The best and the ideal are in the header already; the sectors
        // joined only where they beat the best.
        let picker = match &self.column_draft {
            None => Element::from(
                button("列を追加")
                    .variant(Variant::Ghost)
                    .size(button::Size::Sm)
                    .on_press(Message::ColumnDraft(Some(ColumnDraft::default()))),
            ),
            Some(d) => column_picker(d, &s.corner_names),
        };
        let foot = row![]
            .push(parts)
            .push(shown)
            .push(text(summary).size(scale::NOTE).style(muted))
            .push(tooltip(lucide::INFO.sized(14).style(muted), how))
            .push(Space::new().width(Fill))
            .push(picker)
            .spacing(8)
            .align_y(Center);
        // The table as tall as its laps, the lap times below it taking the
        // rest; a long run scrolls its table and keeps the chart in view.
        let many = s.rows.len() > 14;
        let table =
            // Both ways: beside the AI the columns run past the edge.
            shadcn_iced::scroll_area::both_scroll_area(rows.padding(12))
                .width(Fill)
                .height(if many { Fill } else { iced::Length::Shrink });
        let mut page = column![table, container(foot).padding([0, 18])].spacing(2);
        // Below the table: the lap times beside the pace in figures, as a
        // timing screen sets them, so neither takes a whole width.
        // Any figure of the sheet over the laps, the times first: the
        // tyres or the fuel build over a stint as the times do.
        // The columns added draw too, after the sheet's own.
        let added: Vec<(usize, &vr_lab::report::Values)> = self
            .column_values
            .iter()
            .filter_map(|v| Some((self.columns.iter().position(|c| *c == v.column)?, v)))
            .collect();
        let plots = added.iter().fold(
            Plot::ALL.into_iter().fold(
                toggle_group(&[self.plot], Message::Plot).size(shadcn_iced::toggle::Size::Sm),
                |g, p| g.label(p, p.label()),
            ),
            |g, (k, v)| g.label(Plot::Column(*k), v.label.clone()),
        );
        let drawn = match self.plot {
            Plot::Time => {
                lap_times_chart(s, &self.trend_cache, 220.0).map(|t| (lap_times_legend(s), t))
            }
            Plot::Column(k) => added.iter().find(|(j, _)| *j == k).and_then(|(_, v)| {
                let of = |r: &vr_lab::sheet::SheetRow, _| {
                    v.laps
                        .iter()
                        .find(|(l, _)| *l == r.lap)
                        .and_then(|(_, f)| *f)
                };
                let figure = Figure {
                    label: v.label.clone(),
                    unit: v.unit,
                    of: &of,
                    by_wheel: false,
                    band: None,
                };
                figure_chart(s, figure, &self.trend_cache)
                    .map(|t| (figure_legend(self.plot, &v.label), t))
            }),
            p => {
                let of = |r: &vr_lab::sheet::SheetRow, w| p.of(r, w);
                let figure = Figure {
                    label: p.label().into(),
                    unit: p.unit(),
                    of: &of,
                    by_wheel: p.by_wheel(),
                    band: p.window(),
                };
                figure_chart(s, figure, &self.trend_cache).map(|t| (figure_legend(p, p.label()), t))
            }
        };
        if let Some((legend, t)) = drawn {
            let chart = column![
                row![plots, Space::new().width(16), legend]
                    .align_y(Center)
                    .wrap()
                    .vertical_spacing(4),
                t.height(if many {
                    iced::Length::Fixed(220.0)
                } else {
                    Fill
                })
            ]
            .spacing(4)
            .width(Fill);
            let mut below = row![chart].spacing(16);
            if let Some(p) = &pace {
                below = below.push(container(pace_panel(p)).width(340));
            }
            page = page
                .push(separator())
                .push(container(below).padding([6, 12]));
        } else if let Some(p) = &pace {
            page = page.push(container(pace_panel(p)).padding([6, 12]));
        }
        page.into()
    }
}

/// Width of a corner's column: room for 10.234 and for T10.
const CORNER_W: f32 = 56.0;
/// Counted laps from which the spread of a corner is shown: fewer read as
/// noise (three laps leave one degree of freedom).
pub(crate) use vr_lab::pace::SPREAD_LAPS;
/// The color of a corner's time behind its best: from grey at none to
/// the loss red at `most`, the most any lap loses in any corner.
fn gap_color(gap: f64, most: f64) -> Color {
    let t = if most > 0.0 {
        (gap / most).clamp(0.0, 1.0)
    } else {
        0.0
    } as f32;
    let (a, b) = (crate::palette::EVEN, crate::palette::LOSS);
    Color::from_rgb(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
    )
}

/// Width of a column added: its name in two lines at most.
const ADDED_W: f32 = 104.0;

/// Decimals a channel's figure is written to: none for temperatures and
/// pedals, which move by whole units; a tenth for a speed, as a corner's
/// slowest moves by less than one km/h from lap to lap.
pub(super) fn places(unit: &str) -> usize {
    match unit {
        "°C" | "%" | "rpm" | "kPa" | "m" => 0,
        "g" => 2,
        "" => 2,
        _ => 1,
    }
}

/// The picker of a column to add: the channel, what is read of it, and
/// over which corner, on one line.
fn column_picker<'a>(d: &ColumnDraft, corners: &[String]) -> Element<'a, Message> {
    let mut channel = select(d.channel.clone(), {
        let d = d.clone();
        move |c: String| {
            Message::ColumnDraft(Some(ColumnDraft {
                channel: Some(c),
                ..d.clone()
            }))
        }
    })
    .placeholder("チャンネル");
    for c in vr_lab::channels::all() {
        channel = channel.option(c.key.clone(), format!("{} · {}", c.group.label(), c.label));
    }
    let stats = vr_lab::report::Stat::ALL.into_iter().fold(
        toggle_group(&[d.stat], {
            let d = d.clone();
            move |stat| Message::ColumnDraft(Some(ColumnDraft { stat, ..d.clone() }))
        })
        .size(shadcn_iced::toggle::Size::Sm),
        |g, k| g.label(k, k.label()),
    );
    // The whole lap first, then the corners of a named track.
    const LAP: &str = "周全体";
    let mut corner = select(Some(d.corner.clone().unwrap_or_else(|| LAP.to_string())), {
        let d = d.clone();
        move |c: String| {
            Message::ColumnDraft(Some(ColumnDraft {
                corner: (c != LAP).then_some(c),
                ..d.clone()
            }))
        }
    });
    for c in std::iter::once(LAP.to_string()).chain(corners.iter().cloned()) {
        corner = corner.option(c.clone(), c);
    }
    row![
        channel.width(200),
        stats,
        corner.width(110),
        button("追加")
            .size(button::Size::Sm)
            .on_press_maybe(d.channel.is_some().then_some(Message::AddColumn)),
        icon_button(lucide::X)
            .variant(Variant::Ghost)
            .size(button::Size::IconSm)
            .on_press(Message::ColumnDraft(None)),
    ]
    .spacing(8)
    .align_y(Center)
    .into()
}

/// A stint's figures in a line above its laps; after a stop, the stop's
/// first: the lane, the standing and the fuel put in.
fn stint_head<'a>(
    k: usize,
    st: &vr_lab::pace::Stint,
    stop: Option<&vr_lab::race::Stop>,
) -> Element<'a, Message> {
    let mut parts = vec![
        format!("L{}〜L{}", st.first_lap, st.last_lap),
        format!("有効 {} 周", st.counted),
    ];
    if let Some(b) = st.best_s {
        parts.push(format!("ベスト {}", fmt_lap(b)));
    }
    // A middle of one or two laps is the best again, or their mean.
    if let Some(m) = st.median_s.filter(|_| st.counted >= 3) {
        parts.push(format!("中央値 {}", fmt_lap(m)));
    }
    if let Some(f) = st.fade_s {
        parts.push(format!("タイヤのたれ {f:+.2} s/周"));
    }
    if let Some(l) = st.fuel_l {
        parts.push(format!("消費 {l:.1} L"));
    }
    if let Some(l) = st.fuel_per_lap_l {
        parts.push(format!("{l:.2} L/周"));
    }
    let head = container(
        row![
            text(format!("スティント {}", k + 1))
                .size(scale::NOTE)
                .font(font::semibold()),
            text(parts.join(" · "))
                .size(scale::NOTE)
                .font(font::mono())
                .style(muted),
        ]
        .spacing(8)
        .align_y(Center),
    );
    // The stop on a line of its own between the stints it splits.
    let said = stop.and_then(|s| stop_said(s, st.fuel_per_lap_l));
    let head = column![]
        .push(said.map(|t| {
            container(
                text(t)
                    .size(scale::NOTE)
                    .font(font::mono())
                    .color(crate::palette::COLD),
            )
            .padding(iced::Padding {
                top: 10.0,
                bottom: 0.0,
                left: 6.0,
                right: 6.0,
            })
        }))
        .push(head.padding(iced::Padding {
            top: if k == 0 || stop.is_some() { 2.0 } else { 10.0 },
            bottom: 2.0,
            left: 6.0,
            right: 6.0,
        }));
    head.into()
}

/// The width of the run sheet's comment column: a tag and a count.
const NOTE_W: f32 = 84.0;

/// What a stop took: `ピット L9 · レーン 41.2 s · 停車 25.1 s ·
/// 給油 +36.0 L（追加分で 14 周） · ピットロス 24.3 s`, the laps the fuel lasts at `per_lap_l` (the
/// stint after it); `None` when nothing is known of it but its lap.
pub(super) fn stop_said(s: &vr_lab::race::Stop, per_lap_l: Option<f64>) -> Option<String> {
    let mut parts = vec![format!("ピット L{}", s.in_lap)];
    if let Some(t) = s.lane_s {
        parts.push(format!("レーン {t:.1} s"));
    }
    if let Some(t) = s.still_s {
        parts.push(format!("停車 {t:.1} s"));
    }
    if let Some(f) = s.fuel_l {
        let laps = per_lap_l.filter(|l| *l > 0.0).map_or(String::new(), |l| {
            format!("（追加分で {:.0} 周）", (f / l).floor())
        });
        parts.push(format!("給油 +{f:.1} L{laps}"));
    }
    // Last, what it all came to against a lap at pace.
    if let Some(t) = s.lost_s {
        parts.push(format!("ピットロス {t:.1} s"));
    }
    (parts.len() > 1).then(|| parts.join(" · "))
}

/// The four tyres as they sit on the car: fronts over rears, coloured cold,
/// working or hot.
pub(super) fn tyres<'a>(t: Option<[f64; 4]>) -> Element<'a, Message> {
    let Some(t) = t else {
        return text("--")
            .size(scale::BODY)
            .width(140)
            .align_x(iced::alignment::Horizontal::Right)
            .into();
    };
    let one = |c: f64| {
        let color = if c < 70.0 {
            crate::palette::COLD
        } else if c > 100.0 {
            crate::palette::HOT
        } else {
            crate::palette::FINE
        };
        text(format!("{c:.0}"))
            .size(scale::BODY)
            .font(font::mono())
            .color(color)
            .width(28)
            .align_x(iced::alignment::Horizontal::Right)
    };
    // One line, the fronts then the rears a gap apart, so a row stays one
    // line tall.
    container(
        row![
            one(t[0]),
            one(t[1]),
            Space::new().width(12),
            one(t[2]),
            one(t[3])
        ]
        .spacing(2)
        .align_y(Center),
    )
    .width(140)
    .align_x(iced::alignment::Horizontal::Right)
    .into()
}

/// The pace of the run as figures beside the lap times, and what it asks
/// for: the fade with the fuel taken out, the spread, the loosest sector.
pub(super) fn pace_panel<'a>(p: &vr_lab::pace::Pace) -> Element<'a, Message> {
    let fact = |k: String, v: String| {
        row![
            text(k).size(scale::NOTE).style(muted).width(Fill),
            text(v).size(scale::BODY).font(font::mono()),
        ]
        .align_y(Center)
    };
    // How many laps the line is drawn through: three read less than ten.
    // Which laps: the last stint's, when the run had more than one.
    let span = match (p.laps.first(), p.laps.last()) {
        (Some(a), Some(b)) => format!("L{}〜L{}", a.lap, b.lap),
        _ => String::new(),
    };
    let mut c = column![
        row![
            scale::head("ペース"),
            Space::new().width(Fill),
            text(span).size(scale::NOTE).style(muted)
        ]
        .align_y(Center),
        fact("有効周".into(), p.laps.len().to_string())
    ]
    .spacing(4);
    if let Some(f) = p.fade_s {
        c = c.push(fact(
            "タイヤのたれ".into(),
            format!("{} s/周", signed_to(f, 2)),
        ));
    }
    c = c.push(fact(
        if p.fade_s.is_some() {
            "見かけ（燃料込み）"
        } else {
            "1 周ごと（燃料の記録なし）"
        }
        .into(),
        format!("{} s/周", signed_to(p.raw_slope_s, 2)),
    ));
    c = c.push(fact("ばらつき".into(), format!("{:.2} s", p.spread_s)));
    if let Some((i, s)) = vr_lab::pace::loosest(p) {
        c = c.push(fact(
            format!("一番ばらつく S{}", i + 1),
            format!("{s:.2} s"),
        ));
    }
    // In litres, as the laps' use is: a litre weighs 0.75 kg.
    c = c.push(fact(
        "燃料 1 L あたり".into(),
        format!("{:.3} s", p.sec_per_kg * vr_lab::pace::FUEL_KG_PER_L),
    ));
    // The figures above say what was read: under them, what to look at,
    // or the read itself where it asks nothing.
    vr_lab::pace::reads(p)
        .into_iter()
        .fold(c, |c, (read, ask)| {
            c.push(
                text(ask.map_or(read, str::to_string))
                    .size(scale::NOTE)
                    .style(muted),
            )
        })
        .into()
}

/// The run's lap times: the pace of the clean laps joined, the others
/// (first lap, pits, flags) as grey points.
/// What the lap-time chart draws, wherever it is.
/// The legend of the lap times, naming only what is drawn: no fuel line
/// without a pace to correct.
pub(super) fn lap_times_legend<'a>(s: &Sheet) -> Element<'a, Message> {
    row![swatch(Color::from_rgb8(0xfa, 0xfa, 0xfa), "タイム")]
        .push(
            vr_lab::pace::corrected(&s.rows)
                .iter()
                .any(|c| !c.is_empty())
                .then(|| swatch(crate::palette::DERIVED, "燃料補正")),
        )
        .push(dot(Color::from_rgb8(0xd4, 0xd4, 0xd8), "除外周"))
        .spacing(16)
        .into()
}

/// Why a lap is not like the others: the words beside its time.
fn tags(r: &vr_lab::sheet::SheetRow, out: bool) -> Vec<&'static str> {
    [
        (r.first, "1周目"),
        (out, "アウト"),
        (r.caution, "黄旗"),
        (r.incident, "インシデント"),
        (r.pit, "ピット"),
        (r.invalid, "無効"),
    ]
    .into_iter()
    .filter_map(|(on, t)| on.then_some(t))
    .collect()
}

/// What a figure's chart draws: the figure of the counted laps, the
/// others as points; the tyres a line a wheel, their other laps faint.
/// A column of the metres slid.
const SLIDE_W: f32 = 72.0;

pub(super) fn figure_legend<'a>(plot: Plot, label: &'a str) -> Element<'a, Message> {
    if plot.by_wheel() {
        return vr_lab::lap::WHEELS
            .iter()
            .enumerate()
            .fold(row![].spacing(16), |r, (k, w)| {
                let c = crate::palette::WHEELS[k];
                r.push(if k < 2 {
                    swatch(c, w.1)
                } else {
                    dashed_swatch(c, w.1)
                })
            })
            // What a wheel's point is: read in the corners, as the tyres
            // tab reads them.
            .push(
                text(if plot == Plot::Tyres {
                    "トレッド中央、コーナーの平均"
                } else {
                    "コーナーの平均"
                })
                .size(scale::NOTE)
                .style(muted),
            )
            .push(plot.window().map(|(lo, hi)| {
                text(format!("帯: 目安 {lo:.0}〜{hi:.0} {}", plot.unit()))
                    .size(scale::NOTE)
                    .style(muted)
            }))
            .align_y(Center)
            .into();
    }
    row![
        swatch(Color::from_rgb8(0xfa, 0xfa, 0xfa), label),
        dot(Color::from_rgb8(0xd4, 0xd4, 0xd8), "除外周"),
    ]
    .spacing(16)
    .align_y(Center)
    .into()
}

/// A figure of the sheet over the laps: the counted laps joined stint by
/// stint, the others as points; the tyres, a line a wheel over the
/// counted laps.
/// A figure of the laps to chart: what it is, and how a lap gives it (a
/// wheel at a time where it has one a wheel).
pub(super) struct Figure<'f> {
    pub label: String,
    pub unit: &'static str,
    pub of: &'f dyn Fn(&vr_lab::sheet::SheetRow, usize) -> Option<f64>,
    pub by_wheel: bool,
    pub band: Option<(f64, f64)>,
}

pub(super) fn figure_chart<'a>(
    s: &Sheet,
    figure: Figure<'_>,
    cache: &'a Cache,
) -> Option<iced::widget::Canvas<Scatter<'a>, Message>> {
    const LIGHT: Color = Color::from_rgb8(0xfa, 0xfa, 0xfa);
    // A wheel's counted laps joined, then its other laps as faint points:
    // the warm-up of the first laps reads too.
    const fn faint(c: Color) -> Color {
        Color { a: 0.45, ..c }
    }
    use crate::palette::WHEELS;
    static TYRES: [Color; 8] = [
        WHEELS[0],
        WHEELS[1],
        WHEELS[2],
        WHEELS[3],
        faint(WHEELS[0]),
        faint(WHEELS[1]),
        faint(WHEELS[2]),
        faint(WHEELS[3]),
    ];
    static ONE: [Color; 9] = [LIGHT; 9];
    static WHEEL_NAMES: [&str; 4] = [
        vr_lab::lap::WHEELS[0].1,
        vr_lab::lap::WHEELS[1].1,
        vr_lab::lap::WHEELS[2].1,
        vr_lab::lap::WHEELS[3].1,
    ];
    type Line = Vec<(f64, f64)>;
    let of = figure.of;
    let (series, joined, colors): (Vec<Line>, usize, &'static [Color]) = if figure.by_wheel {
        let [clean, other]: [Vec<Line>; 2] = std::array::from_fn(|k| {
            (0..4)
                .map(|w| vr_lab::sheet::over_laps(&s.rows, |r| of(r, w))[k].clone())
                .collect()
        });
        (clean.into_iter().chain(other).collect(), 4, &TYRES)
    } else {
        let [clean, other] = vr_lab::sheet::over_laps(&s.rows, |r| of(r, 0));
        let mut series: Vec<Line> = vr_lab::pace::stints(&s.rows)
            .iter()
            .map(|st| {
                let (first, last) = (f64::from(st[0].lap), f64::from(st[st.len() - 1].lap));
                clean
                    .iter()
                    .copied()
                    .filter(|(l, _)| (first..=last).contains(l))
                    .collect::<Vec<_>>()
            })
            .filter(|p| !p.is_empty())
            .take(ONE.len() - 1)
            .collect();
        let joined = series.len();
        series.push(other);
        (series, joined, &ONE)
    };
    (series.iter().take(joined).flatten().count() > 1).then(|| {
        canvas::Canvas::new(Scatter {
            series,
            colors,
            x: ("周".into(), ""),
            y: (figure.label, figure.unit),
            same_scale: false,
            joined,
            from_zero: false,
            band: figure.band,
            span: crate::scatter::least_span(figure.unit),
            // The rear wheels' lines, when a line a wheel.
            dashed: if figure.by_wheel { 2..4 } else { 0..0 },
            // A wheel's name at its line's end.
            ends: if figure.by_wheel { &WHEEL_NAMES } else { &[] },
            starts: Vec::new(),
            marks: Vec::new(),
            rules: Vec::new(),
            cache,
        })
        .width(Fill)
    })
}

/// The laps left out, each held inside `lo`〜`hi` so a slow in-lap does
/// not flatten the run's trend, with what a lap held at the edge took
/// written beside it: `L10 1:54.7`.
fn held(laps: Vec<(f64, f64)>, lo: f64, hi: f64) -> (Vec<(f64, f64)>, Vec<crate::scatter::Mark>) {
    let mut marks = Vec::new();
    let laps = laps
        .into_iter()
        .map(|(l, t)| {
            let at = (l, t.clamp(lo, hi));
            if at.1 != t {
                marks.push((at, format!("L{l:.0} {}", fmt_lap(t))));
            }
            at
        })
        .collect();
    (laps, marks)
}

pub(super) fn lap_times_chart<'a>(
    s: &Sheet,
    cache: &'a Cache,
    height: f32,
) -> Option<iced::widget::Canvas<Scatter<'a>, Message>> {
    let [clean, other] = vr_lab::sheet::trend(&s.rows);
    // The clean laps put back to their stint's last lap's fuel: the line
    // the tyres alone draw, a line a stint. A stop puts the fuel and the
    // tyres back, so no line is joined across it.
    let mut series: Vec<Vec<(f64, f64)>> = vr_lab::pace::corrected(&s.rows)
        .into_iter()
        .take(STINT_LINES)
        .map(|c| c.into_iter().map(|(l, t)| (f64::from(l), t)).collect())
        .collect();
    let fuelled = series.len();
    for st in vr_lab::pace::stints(&s.rows) {
        let (first, last) = (st[0].lap, st[st.len() - 1].lap);
        let part: Vec<(f64, f64)> = clean
            .iter()
            .copied()
            .filter(|(l, _)| (f64::from(first)..=f64::from(last)).contains(l))
            .collect();
        if !part.is_empty() {
            series.push(part);
        }
    }
    let joined = series.len();
    // The laps left out sit at the edge when far off (over half a second
    // past the counted ones), so a slow in-lap does not flatten the run's
    // trend; nearer, where they are.
    let (lo, hi) = series
        .iter()
        .flatten()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p.1), hi.max(p.1))
        });
    let pad = ((hi - lo) * 0.15).max(0.5);
    let (other, marks) = if lo <= hi {
        held(other, lo - pad, hi + pad)
    } else {
        (other, Vec::new())
    };
    series.push(other);
    (clean.len() > 1).then(|| {
        // The fuel-corrected lines, then the stints' times (the laps left
        // out after them take the last of these, a step dimmer).
        const LIGHT: Color = Color::from_rgb8(0xfa, 0xfa, 0xfa);
        const COLORS: [Color; 2 * STINT_LINES + 1] = {
            let mut c = [LIGHT; 2 * STINT_LINES + 1];
            let mut k = 0;
            while k < STINT_LINES {
                c[k] = crate::palette::DERIVED;
                k += 1;
            }
            c
        };
        canvas::Canvas::new(Scatter {
            series,
            colors: &COLORS[STINT_LINES - fuelled..],
            x: ("周".into(), ""),
            y: (String::new(), crate::scatter::LAP),
            same_scale: false,
            joined,
            from_zero: false,
            band: None,
            span: crate::scatter::least_span(crate::scatter::LAP),
            dashed: 0..0,
            ends: &[],
            starts: Vec::new(),
            marks,
            // A stop between the stints it split, after its lap in.
            rules: s
                .stops
                .iter()
                .map(|p| (f64::from(p.in_lap) + 0.5, "ピット".to_string()))
                .collect(),
            cache,
        })
        .width(Fill)
        .height(height)
    })
}

/// Stints the lap-time chart draws a fuel-corrected line for.
const STINT_LINES: usize = 8;

#[cfg(test)]
mod tests {
    use super::{gap_color, places};

    #[test]
    fn a_lap_held_at_the_edge_says_its_time() {
        let (laps, marks) = super::held(vec![(9.0, 93.5), (10.0, 114.7), (11.0, 80.0)], 85.0, 95.0);
        assert_eq!(laps, [(9.0, 93.5), (10.0, 95.0), (11.0, 85.0)]);
        assert_eq!(
            marks,
            [
                ((10.0, 95.0), "L10 1:54.700".to_string()),
                ((11.0, 85.0), "L11 1:20.000".to_string())
            ]
        );
        // On the edge itself: where it is, no words.
        assert!(super::held(vec![(1.0, 95.0)], 85.0, 95.0).1.is_empty());
    }

    #[test]
    fn a_stop_says_what_it_took() {
        let mut s = vr_lab::race::Stop {
            in_lap: 9,
            out_lap: Some(10),
            lane_s: None,
            still_s: None,
            fuel_l: None,
            lost_s: None,
        };
        assert_eq!(super::stop_said(&s, None), None);
        s.still_s = Some(25.04);
        assert_eq!(
            super::stop_said(&s, None).unwrap(),
            "ピット L9 · 停車 25.0 s"
        );
        s.lane_s = Some(41.25);
        s.fuel_l = Some(36.0);
        s.lost_s = Some(24.25);
        assert_eq!(
            super::stop_said(&s, None).unwrap(),
            "ピット L9 · レーン 41.2 s · 停車 25.0 s · 給油 +36.0 L · ピットロス 24.2 s"
        );
        // The laps the fuel lasts: whole laps, 36 / 2.5 = 14.4.
        assert!(
            super::stop_said(&s, Some(2.5))
                .unwrap()
                .contains("給油 +36.0 L（追加分で 14 周） · ")
        );
        assert!(
            super::stop_said(&s, Some(2.4))
                .unwrap()
                .contains("（追加分で 15 周）")
        );
        assert!(
            super::stop_said(&s, Some(0.0))
                .unwrap()
                .contains("+36.0 L · ピットロス")
        );
    }

    #[test]
    fn a_loss_reddens_with_its_share_of_the_most() {
        use crate::palette::{EVEN, LOSS};
        assert_eq!(gap_color(0.0, 0.2), EVEN);
        assert_eq!(gap_color(0.2, 0.2), LOSS);
        assert_eq!(gap_color(0.5, 0.2), LOSS);
        assert_eq!(gap_color(0.1, 0.0), EVEN);
        let half = gap_color(0.1, 0.2);
        assert!((half.r - (EVEN.r + LOSS.r) / 2.0).abs() < 1e-6, "{half:?}");
    }

    #[test]
    fn a_figure_is_written_to_what_its_unit_moves_by() {
        assert_eq!(
            ["km/h", "°C", "%", "rpm", "kPa", "m", "g", "", "deg", "mm"].map(places),
            [1, 0, 0, 0, 0, 0, 2, 2, 1, 1]
        );
    }
}
