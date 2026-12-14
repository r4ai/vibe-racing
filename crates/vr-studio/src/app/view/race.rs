//! The race tab: the result, the gaps and the events.

use super::*;
use iced::widget::column;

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
        let cell = |t: String, w: f32| {
            text(t)
                .size(scale::BODY)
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
                head("消費 L", 56.0),
                text("出来事").size(scale::NOTE).style(muted)
            ]
            .spacing(10)
        ]
        .spacing(4);
        let counts = vr_lab::sheet::counts(r);
        for (k, l) in self.race_log().into_iter().enumerate() {
            let mut marks = Vec::new();
            for (on, m) in [(l.pit, "ピット"), (l.caution, "黄旗"), (l.invalid, "無効")] {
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
                cell(l.position.map_or("--".into(), |p| format!("P{p}")), 48.0),
                cell(l.ahead_s.map_or("--".into(), |g| format!("{g:.3}")), 64.0),
                cell(l.behind_s.map_or("--".into(), |g| format!("{g:.3}")), 64.0),
                cell(
                    l.fuel_used_l.map_or("--".into(), |f| format!("{f:.2}")),
                    56.0
                ),
                text(marks.join(" · ")).size(scale::BODY),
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
                text("車").size(scale::NOTE).style(muted).width(Fill),
                head("周", 40.0),
                head("差", 72.0),
                // The game's record of every car: lap 1 counts there, so it
                // can be under the header's best, which leaves lap 1 out.
                tooltip(
                    head("公式ベスト", 80.0),
                    "ゲームの記録。1 周目も含むので、上のベスト（ペースに数える周だけ）と違うことがあります",
                ),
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
        // As on the run sheet: the laps as tall as they are, the chart
        // the rest; a long race scrolls its laps.
        let many = log.len() > 14;
        let points = ahead.iter().chain(&behind).map(Vec::len).sum::<usize>();
        let gaps = (points > 2).then(|| {
            // A line a run, broken where the car ahead or behind changes:
            // up to RUNS each, the ones past it joined to the last.
            const RUNS: usize = 12;
            const COLORS: [Color; 2] = [crate::palette::MARK, crate::palette::LAPS[2]];
            const EACH: [Color; 2 * RUNS] = {
                let mut c = [COLORS[0]; 2 * RUNS];
                let mut i = RUNS;
                while i < 2 * RUNS {
                    c[i] = COLORS[1];
                    i += 1;
                }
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
            let mut series = fit(ahead);
            series.extend(fit(behind));
            column![
                row![
                    scale::title("差の推移"),
                    swatch(COLORS[0], "前の車"),
                    swatch(COLORS[1], "後ろの車"),
                ]
                .spacing(16)
                .align_y(Center),
                canvas::Canvas::new(Scatter {
                    series,
                    colors: &EACH,
                    x: ("周".into(), ""),
                    y: ("差".into(), "s"),
                    same_scale: false,
                    joined: 2 * RUNS,
                    from_zero: true,
                    band: None,
                    span: None,
                    dashed: 0..0,
                    ends: &[],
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
                            "灰色はペースに数えない周",
                            "1 周目・ピット・旗・インシデント・無効の周。ベストにもペースにも数えません。周をクリックするとグラフで基準と比べます",
                        ),
                    ]
                    .spacing(12)
                    .align_y(Center),
                    laps
                ]
                .spacing(8)
                .padding(16)
            )
            .width(Fill),
            vertical_separator(),
            scroll_area(
                column![scale::title("最終順位"), table]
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
