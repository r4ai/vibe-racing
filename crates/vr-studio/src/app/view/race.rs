//! The race tab: the result, the gaps and the events.

use super::*;
use iced::widget::column;

/// The car compared with, on the gaps chart.
const RIVAL: Color = crate::palette::FINE;

impl App {
    pub(super) fn race_view(&self) -> Element<'_, Message> {
        let Some(r) = &self.record else {
            return Space::new().into();
        };
        let head = |t: &'static str, w: f32| {
            text(t)
                .size(scale::NOTE)
                .style(muted)
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let head_owned = |t: String, w: f32| {
            text(t)
                .size(scale::NOTE)
                .style(muted)
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let cell = |t: String, w: f32| {
            text(t)
                .size(scale::BODY)
                .font(font::mono())
                .width(w)
                .align_x(iced::alignment::Horizontal::Right)
        };
        let rival = self.rival_pace();
        let mut laps = column![
            row![
                head("周", 44.0),
                head("タイム", 84.0),
                rival
                    .as_ref()
                    .map(|v| head_owned(format!("#{}", v.number), 84.0)),
                rival.as_ref().map(|_| head("差", 64.0)),
                head("順位", 48.0),
                head("前の車", 64.0),
                head("後ろの車", 64.0),
                head("消費 L", 56.0),
                text("出来事").size(scale::NOTE).style(muted)
            ]
            .spacing(8)
        ]
        .spacing(4);
        let counts = vr_lab::sheet::counts(r);
        for (k, l) in self.race_log().into_iter().enumerate() {
            let mut marks = Vec::new();
            // The yellow once: the flag shown says which it was.
            let shown = l.events.iter().any(|e| e.starts_with("黄旗"));
            // The pit once too: ピットイン or ピットアウト says it.
            let pitted = l.events.iter().any(|e| e.starts_with("ピット"));
            for (on, m) in [
                (l.pit && !pitted, "ピット"),
                (l.caution && !shown, "黄旗"),
                (l.invalid, "無効"),
            ] {
                if on {
                    marks.push(m.to_string());
                }
            }
            marks.extend(l.events.iter().cloned());
            // Grey where the lap is no pace, by the rule of every screen.
            let compromised = !counts.get(k).copied().unwrap_or(false);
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
                rival.as_ref().map(|v| {
                    let theirs = v.laps.iter().find(|x| x.lap == l.lap);
                    cell(
                        theirs.and_then(|x| x.theirs_s).map_or("--".into(), fmt_lap),
                        84.0,
                    )
                }),
                rival.as_ref().map(|v| {
                    let theirs = v.laps.iter().find(|x| x.lap == l.lap);
                    let d = theirs.and_then(|x| Some((x.mine_s? - x.theirs_s?, x.counted)));
                    let c = cell(
                        d.map_or(String::new(), |(d, _)| vr_lab::targets::signed(d)),
                        64.0,
                    );
                    // Faster green, slower red, on the laps both count.
                    match d {
                        Some((d, true)) => c.color(crate::palette::gain(d)),
                        _ => c.style(muted),
                    }
                }),
                cell(l.position.map_or("--".into(), |p| format!("P{p}")), 48.0),
                gap_cell(l.ahead_s, l.ahead.as_deref()),
                gap_cell(l.behind_s, l.behind.as_deref()),
                cell(
                    l.fuel_used_l.map_or("--".into(), |f| format!("{f:.2}")),
                    56.0
                ),
                // A line breaks between the events, never inside one.
                iced::widget::Row::with_children(marks.into_iter().map(|m| {
                    // A place taken under yellow can cost a penalty.
                    let warned = m.contains("黄旗中");
                    let incident = m.starts_with("インシデント");
                    let t = text(m)
                        .size(scale::BODY)
                        .wrapping(iced::widget::text::Wrapping::None)
                        .color_maybe(warned.then_some(crate::palette::LOSS));
                    if warned {
                        tooltip(t, "黄旗中に順位が上がった。ペナルティの対象になりうる").into()
                    } else if incident {
                        tooltip(t, "その周に増えたインシデントのポイント（接触・コースアウトなどでゲームが数える）").into()
                    } else {
                        t.into()
                    }
                }))
                .spacing(12)
                .width(Fill)
                .wrap(),
            ]
            .spacing(8)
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
                text("車").size(scale::NOTE).style(muted).width(Fill),
                head("周", 40.0),
                head("差", 72.0),
                // The game's record of every car: lap 1 counts there, so it
                // can be under the header's best, which leaves lap 1 out.
                tooltip(
                    head("公式ベスト", 80.0),
                    "ゲームの記録。1 周目も含むので、上のベスト（有効周だけ）と違うことがあります",
                ),
            ]
            .spacing(8)
        ]
        .spacing(4);
        let leader_laps = r.standings.iter().filter_map(|s| s.laps_completed).max();
        for s in &r.standings {
            let who = format!("#{} {}", s.car.number, s.car.driver);
            let picked = self.rival.as_deref() == Some(s.car.number.as_str());
            let line = row![
                cell(s.car.position.map_or("--".into(), |p| p.to_string()), 40.0),
                text(who)
                    .size(scale::BODY)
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
                    vr_lab::race::gap_text(
                        s.laps_completed,
                        leader_laps,
                        vr_lab::race::finish_gap(r, s),
                    ),
                    72.0
                ),
                cell(s.best_lap_s.map_or("--".into(), fmt_lap), 80.0),
            ]
            .spacing(8)
            .align_y(Center);
            let line = container(line).padding([2, 6]).style(move |theme: &Theme| {
                let p = shadcn_iced::tokens(theme).palette;
                // The player filled; the car compared with outlined.
                container::Style {
                    background: s.is_player.then(|| p.accent.into()),
                    border: iced::border::rounded(4)
                        .width(if picked { 1.0 } else { 0.0 })
                        .color(p.foreground),
                    ..Default::default()
                }
            });
            // Another car pressed: its laps beside the player's.
            let others = r.others.iter().any(|c| c.car.number == s.car.number);
            table = table.push(if s.is_player || !others {
                Element::from(line)
            } else {
                iced::widget::mouse_area(line)
                    .interaction(iced::mouse::Interaction::Pointer)
                    .on_press(Message::Rival((!picked).then(|| s.car.number.clone())))
                    .into()
            });
        }
        // The gaps over the race under the laps: closing on the car ahead
        // (amber) and holding off the car behind (blue).
        let log = self.race_log();
        let [ahead, behind] = vr_lab::race::gaps(&log);
        // As on the run sheet: the laps as tall as they are, the chart
        // the rest; a long race scrolls its laps.
        let many = log.len() > 14;
        let rival_name = rival
            .as_ref()
            .map(|v| format!("#{} との差（+ は後ろ）", v.number));
        let points = ahead.iter().chain(&behind).map(Vec::len).sum::<usize>();
        let gaps = (points > 2).then(|| {
            // A line a run, broken where the car ahead or behind changes:
            // up to RUNS each, the ones past it joined to the last.
            const RUNS: usize = 12;
            const COLORS: [Color; 2] = [crate::palette::MARK, crate::palette::LAPS[2]];
            const EACH: [Color; 2 * RUNS + 1] = {
                let mut c = [COLORS[0]; 2 * RUNS + 1];
                let mut i = RUNS;
                while i < 2 * RUNS {
                    c[i] = COLORS[1];
                    i += 1;
                }
                c[2 * RUNS] = RIVAL;
                c
            };
            let fit = |mut runs: Vec<Vec<(f64, f64)>>| {
                while runs.len() > RUNS {
                    let last = runs.pop().unwrap_or_default();
                    if let Some(r) = runs.last_mut() {
                        r.extend(last);
                    }
                }
                runs.resize(RUNS, Vec::new());
                runs
            };
            // Who each run was to, over its first point.
            let names =
                |runs: &[Vec<(f64, f64)>], who: fn(&vr_lab::race::LapLog) -> &Option<String>| {
                    let mut n: Vec<String> = runs
                        .iter()
                        .take(RUNS)
                        .map(|r| {
                            r.first()
                                .and_then(|(lap, _)| log.iter().find(|l| f64::from(l.lap) == *lap))
                                .and_then(|l| who(l).clone())
                                .unwrap_or_default()
                        })
                        .collect();
                    n.resize(RUNS, String::new());
                    n
                };
            let mut starts = names(&ahead, |l| &l.ahead);
            starts.extend(names(&behind, |l| &l.behind));
            let mut series = fit(ahead);
            series.extend(fit(behind));
            // The car compared with: behind it (+) or ahead (−) at each line.
            series.push(rival.as_ref().map_or_else(Vec::new, |v| {
                v.laps.iter().map(|l| (f64::from(l.lap), l.gap_s)).collect()
            }));
            column![
                row![
                    scale::title("差の推移"),
                    swatch(COLORS[0], "前の車"),
                    swatch(COLORS[1], "後ろの車"),
                    rival_name.clone().map(|n| swatch(RIVAL, n)),
                ]
                .spacing(16)
                .align_y(Center),
                canvas::Canvas::new(Scatter {
                    series,
                    colors: &EACH,
                    x: ("周".into(), ""),
                    y: ("差".into(), "s"),
                    same_scale: false,
                    joined: 2 * RUNS + 1,
                    from_zero: true,
                    band: None,
                    span: None,
                    dashed: 0..0,
                    ends: &[],
                    starts,
                    marks: Vec::new(),
                    // The player's stops, after the lap in: why a gap jumped.
                    rules: log
                        .iter()
                        .enumerate()
                        .filter(|(k, _)| vr_lab::race::in_lap(*k, |j| log[j].pit))
                        .map(|(_, l)| (f64::from(l.lap) + 0.5, "ピット".to_string()))
                        .collect(),
                    cache: &self.gaps_cache,
                })
                .width(Fill)
                .height(if many {
                    iced::Length::Fixed(240.0)
                } else {
                    Fill
                }),
            ]
            .spacing(8)
            .padding(16)
        });
        // The laps beside the finish, both as tall as the laps; the gaps
        // across the whole width under them.
        let top = row![
            scroll_area(
                column![
                    row![
                        scale::title("周ごと"),
                        read_as(
                            "灰色は有効周に入らない周（1 周目・ピット・旗・インシデント）",
                            "1 周目・ピット・旗・インシデント・無効の周。ベストにもペースにも数えません。周をクリックするとグラフで基準と比べます。右の最終順位で車を押すと、その車のタイムと差（+ は自分が遅い）を並べます",
                        ),
                    ]
                    .spacing(12)
                    .align_y(Center),
                    rival.as_ref().map(|v| {
                        let pace = v.pace_s.map_or("--".into(), |p| {
                            format!("{} s/周", vr_lab::targets::signed(p))
                        });
                        let best = v.best_s.map_or("--".into(), |b| {
                            format!("{} s", vr_lab::targets::signed(b))
                        });
                        row![
                            text(format!("#{} {}", v.number, v.driver))
                                .size(scale::BODY)
                                .font(font::semibold()),
                            tooltip(
                                text("ペース差").size(scale::NOTE).style(muted),
                                "自分 − 相手、両方の有効周の平均。+ は自分が遅い",
                            ),
                            text(pace).size(scale::BODY).font(font::mono()),
                            tooltip(
                                text("ベスト差").size(scale::NOTE).style(muted),
                                "自分 − 相手、有効周のベスト同士。+ は自分が遅い",
                            ),
                            text(best).size(scale::BODY).font(font::mono()),
                            text(format!("比較 {} 周", v.counted))
                                .size(scale::NOTE)
                                .style(muted),
                            button("比較をやめる")
                                .variant(Variant::Ghost)
                                .size(button::Size::Sm)
                                .on_press(Message::Rival(None)),
                        ]
                        .spacing(8)
                        .align_y(Center)
                    }),
                    laps
                ]
                .spacing(8)
                .padding(16)
            )
            .width(Fill),
            vertical_separator(),
            scroll_area(
                column![
                    row![
                        scale::title("最終順位"),
                        read_as("車を押して比べる", "押した車の周ごとのタイムと差を左の表に並べます。もう一度押すと外します"),
                    ]
                    .spacing(12)
                    .align_y(Center),
                    table
                ]
                    .spacing(8)
                    .padding(16)
            )
            .width(520),
        ]
        .height(if many || gaps.is_none() {
            Fill
        } else {
            iced::Length::Shrink
        });
        let mut page = column![top];
        if let Some(g) = gaps {
            page = page.push(separator()).push(g);
        }
        page.into()
    }
}

/// A gap to the car next on the road, who it was on hover.
fn gap_cell<'a>(gap_s: Option<f64>, car: Option<&str>) -> Element<'a, Message> {
    let t = text(gap_s.map_or("--".into(), |g| format!("{g:.3}")))
        .size(scale::BODY)
        .font(font::mono())
        .width(64)
        .align_x(iced::alignment::Horizontal::Right);
    match car {
        Some(c) => tooltip(t, c.to_string()).into(),
        None => t.into(),
    }
}
