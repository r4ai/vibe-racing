//! The setup tab: the setup and its changes, the tyres, the ride heights and dampers.

use super::*;
use iced::widget::column;
use vr_lab::targets::Verdict;

impl App {
    pub(super) fn setup_view(&self) -> Element<'_, Message> {
        let Some(r) = &self.record else {
            return Space::new().into();
        };
        // The tyres of the laps shown: what the setup is read against.
        let tyres = || {
            self.view
                .as_ref()
                .map(|v| column![scale::title("タイヤ"), tyre_body(&v.tyres, false)].spacing(8))
        };
        let platform = |narrow: bool| {
            self.view.as_ref().map(|v| {
                column![
                    scale::title("車高とダンパー"),
                    platform_body(v.platform.as_ref(), &v.names, narrow)
                ]
                .spacing(8)
            })
        };
        let Some(setup) = &r.setup else {
            return scroll_area(
                column![text("このセッションにはセットアップが残っていません").style(muted)]
                    .push(self.runs_block())
                    .push(tyres())
                    .push(platform(false))
                    .push(self.view.as_ref().map(shifts))
                    .spacing(16)
                    .padding(16)
                    .max_width(720),
            )
            .height(Fill)
            .into();
        };
        let amber = crate::palette::MARK;
        let rows = self.setup_rows();
        let title = match setup.name.as_deref() {
            Some(n) => format!("セットアップ「{n}」"),
            None => "セットアップ".to_string(),
        };
        let vs_name = self.versus();
        let vs = vs_name.as_str();
        let mut items = column![scale::title(title)].spacing(2);
        if let Some(runs) = self.runs_block() {
            items = items.push(runs).push(Space::new().height(8));
        }
        if let Some(p) = &self.previous {
            let changed = rows.iter().filter(|r| r.before.is_some()).count();
            let best = |r: &SessionRecord| vr_lab::race::best_lap(r);
            // The table of the runs says the bests already: once is enough.
            let result = match (best(p), best(r)) {
                _ if !self.outing_lines().is_empty() => String::new(),
                (Some(a), Some(b)) if (b - a).abs() < 0.0005 => {
                    format!("ベスト {}（{vs}と同じ）", fmt_lap(b))
                }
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
                    text(format!(
                        "{vs}とのセットアップの違い {changed} 項目　{result}"
                    ))
                    .size(scale::BODY),
                    Space::new().width(Fill),
                    button(format!("{vs}を開く"))
                        .variant(Variant::Outline)
                        .size(button::Size::Sm)
                        .on_press(Message::Open(p.id.clone())),
                ]
                .spacing(8)
                .align_y(Center),
            );
            // What the changes did where: each corner's best against the
            // last run's, a column a corner as the run sheet has them.
            let change = match (&self.sheet, &self.previous_sheet) {
                (Some(now), Some(before)) if now.session == r.id => {
                    vr_lab::sheet::corner_change(now, before)
                }
                _ => Vec::new(),
            };
            // How far each corner's times stray this run: a change inside
            // it is not read as one.
            let spread = self.corner_spread();
            if !change.is_empty() {
                items = items
                    .push(corner_change(&change, &spread, vs))
                    .push(Space::new().height(6));
            }
        }
        // Every item follows, not only the changes: say so.
        if self.previous.is_some() {
            items = items.push(
                text(format!("全項目（{vs}と違う項目は色付き）"))
                    .size(scale::NOTE)
                    .style(muted),
            );
        }
        // The group in its own column, named on its first item only: one
        // line an item, no line for a heading.
        let mut group = None;
        for row_ in rows {
            let first = group.as_ref() != Some(&row_.group);
            if first {
                group = Some(row_.group.clone());
            }
            let heading = text(if first {
                row_.group
                    .split('/')
                    .map(vr_lab::race::label)
                    .collect::<Vec<_>>()
                    .join(" / ")
            } else {
                String::new()
            })
            .size(scale::NOTE)
            .style(muted)
            .width(150);
            let changed = row_.before.is_some();
            let mut line = row![
                heading,
                // In Japanese, one line; the game's own word on hover, as
                // the garage knows it.
                {
                    let (ja, en) = (
                        vr_lab::race::label(&row_.name),
                        vr_lab::race::words(&row_.name),
                    );
                    let same = ja == en;
                    let name = container(text(ja).size(scale::BODY)).width(190);
                    if same {
                        Element::from(name)
                    } else {
                        tooltip(name, en).into()
                    }
                },
                // Against a previous run the changes are what is read:
                // the rest steps back.
                {
                    let value = text(units(&row_.value))
                        .size(scale::BODY)
                        .font(font::mono())
                        .width(120);
                    if changed {
                        value.color(amber)
                    } else if self.previous.is_some() {
                        value.style(muted)
                    } else {
                        value
                    }
                },
            ]
            .spacing(8)
            .align_y(Center);
            if let Some(b) = row_.before {
                let moved = row_
                    .delta
                    .map_or(String::new(), |d| format!("（{}）", units(&d)));
                line = line.push(
                    text(format!("{vs} {}{moved}", units(&b)))
                        .size(scale::BODY)
                        .style(muted)
                        .wrapping(iced::widget::text::Wrapping::None),
                );
            }
            items = items.push(line);
        }
        // The gear ratios are set here: how they were used goes under them.
        if let Some(v) = &self.view {
            items = items.push(Space::new().height(12)).push(shifts(v));
        }
        // Three columns on a PC: what was set, the tyres it gave, the
        // platform and what was changed on the way.
        let mut side = column![]
            .push(platform(true))
            .push(Space::new().height(12))
            .push(scale::title("走行中の調整"))
            .spacing(4);
        if r.adjustments.is_empty() {
            side = side.push(text("なし").size(scale::BODY).style(muted));
        }
        for a in &r.adjustments {
            side = side.push(
                text(format!(
                    "{} {}",
                    a.lap.map_or("--".into(), |l| format!("L{l}")),
                    vr_lab::race::adjustment(&a.control, a.from, a.to)
                ))
                .size(scale::BODY),
            );
        }
        row![
            scroll_area(items.padding(16))
                .width(iced::Length::FillPortion(5))
                .height(Fill),
            vertical_separator(),
            scroll_area(column![].push(tyres()).padding(16))
                .width(iced::Length::FillPortion(3))
                .height(Fill),
            vertical_separator(),
            scroll_area(side.padding(16))
                .width(iced::Length::FillPortion(3))
                .height(Fill),
        ]
        .into()
    }
}

/// The changes up a gear at a time: the revs and speed of the lap, the
/// reference's, and where the next gear pulls harder; then the limiter.
impl App {
    /// The run compared with, picked from the runs of the car on the
    /// track, and the two side by side: the pace, the tyres.
    fn runs_block(&self) -> Option<Element<'_, Message>> {
        if self.runs_like.is_empty() {
            return None;
        }
        let label = |r: &SessionRecord| {
            let best = vr_lab::race::best_lap(r).map_or("--".into(), fmt_lap);
            format!("{} · ベスト {best}", local_time(r.started_ms))
        };
        let picked = self.previous.as_ref().map(|p| p.id.clone());
        let picker = self.runs_like.iter().fold(
            select(picked, Message::CompareWith).placeholder("比べる走行を選ぶ"),
            |s, r| s.option(r.id.clone(), label(r)),
        );
        let head = row![
            text("比べる走行").size(scale::NOTE).style(muted),
            container(picker).width(300),
        ]
        .spacing(8)
        .align_y(Center);
        let lines = self.outing_lines();
        let vs_name = self.versus();
        let vs = vs_name.as_str();
        let table = (!lines.is_empty()).then(|| {
            let cell = |t: String, w: f32| {
                text(t)
                    .size(scale::BODY)
                    .font(font::mono())
                    .width(w)
                    .align_x(iced::alignment::Horizontal::Right)
            };
            let header = row![
                Space::new().width(150),
                text(vs.to_string())
                    .size(scale::NOTE)
                    .style(muted)
                    .width(88)
                    .align_x(iced::alignment::Horizontal::Right),
                text("今回")
                    .size(scale::NOTE)
                    .style(muted)
                    .width(88)
                    .align_x(iced::alignment::Horizontal::Right),
                text("差")
                    .size(scale::NOTE)
                    .style(muted)
                    .width(72)
                    .align_x(iced::alignment::Horizontal::Right),
            ]
            .spacing(8);
            lines.iter().fold(column![header].spacing(2), |c, l| {
                let p = l.places;
                // Lap times as the timing screens write them.
                let lap = l.unit == "s" && l.values.iter().flatten().any(|v| *v >= 60.0);
                let show = |v: Option<f64>| {
                    v.map_or("--".into(), |v| {
                        if lap { fmt_lap(v) } else { format!("{v:.p$}") }
                    })
                };
                let (a, b) = (l.values[0], l.values[1]);
                let diff = l.diff(0, 1);
                let d = cell(
                    diff.map_or(String::new(), |d| {
                        let t = format!("{d:+.p$}");
                        if t.trim_start_matches(['+', '-'])
                            .trim_matches(['0', '.'])
                            .is_empty()
                        {
                            format!("{:.p$}", 0.0)
                        } else {
                            t
                        }
                    }),
                    72.0,
                );
                // Times: faster green, slower red; other figures plain. A
                // change inside how far the laps stray is not read as one:
                // grey, and said so.
                let verdict = l.verdict(0, 1);
                let d = match (verdict, diff) {
                    (Some(Verdict::Faster | Verdict::Slower), Some(x)) => {
                        d.color(crate::palette::gain(x))
                    }
                    _ => d.style(muted),
                };
                let within = (verdict == Some(Verdict::Same) && diff.is_some_and(|x| x != 0.0))
                    .then(|| {
                        tooltip(
                            text("範囲内").size(scale::NOTE).style(muted),
                            "ばらつきの範囲内: 周ごとの差より小さく、変化とは言えない",
                        )
                    });
                let unit = if l.unit.is_empty() || lap {
                    String::new()
                } else {
                    format!(" {}", l.unit)
                };
                c.push(
                    row![
                        text(format!("{}{unit}", l.label))
                            .size(scale::NOTE)
                            .style(muted)
                            .width(150),
                        cell(show(a), 88.0),
                        cell(show(b), 88.0),
                        d,
                    ]
                    .push(within)
                    .spacing(8)
                    .align_y(Center),
                )
            })
        });
        Some(column![head].push(table).spacing(8).into())
    }
}

fn shifts<'a>(v: &View) -> Element<'a, Message> {
    column![
        scale::title("シフトアップ"),
        shifts_body(v.gearing.as_ref(), &v.names, true)
    ]
    .spacing(8)
    .into()
}

/// The table of the changes up, the limiter under it, how to read it last:
/// in the setup tab and on a dashboard panel.
pub(super) fn shifts_body<'a>(
    read: Option<&vr_lab::shift::Shifts>,
    names: &[String],
    // A gear pressed steps the graphs through the lap's changes up from it.
    stepped: bool,
) -> Element<'a, Message> {
    let Some(read) = read else {
        return text("ギアと回転数が記録されていません")
            .size(scale::BODY)
            .style(muted)
            .into();
    };
    let g = &read.gearing;
    let name = |i: usize| names.get(i).cloned().unwrap_or_default();
    let lap = name(usize::from(names.len() > 1));
    let reference = name(0);
    let compared = names.len() > 1;
    // No crossing read off the laps: no column of dashes for it.
    let crossing = g.shifts.iter().any(|s| s.best_rpm.is_some());
    let rpm = |r: f64| format!("{r:.0}");
    let cell = |s: String, w: f32| {
        container(text(s).size(scale::BODY).font(font::mono()))
            .width(w)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let head = |s: String, w: f32| {
        container(text(s).size(scale::NOTE).style(muted))
            .width(w)
            .align_x(iced::alignment::Horizontal::Right)
    };
    let mut table = column![
        row![
            container(text("ギア").size(scale::NOTE).style(muted)).width(48),
            head(format!("{lap} rpm"), 76.0),
            head("普段の幅".into(), 120.0),
            head("シフト後".into(), 72.0),
        ]
        .push(compared.then(|| head(format!("{reference} rpm"), 76.0)))
        .push(crossing.then(|| head("逆転点".into(), 64.0)))
        .spacing(8)
    ]
    .spacing(2);
    for s in &g.shifts {
        let usual = read.usual(s.gear);
        // Against where the next gear pulls harder when known, else
        // against how the gear is usually changed.
        let (off, against) = match vr_lab::shift::early_rpm(s) {
            Some(d) => (Some(-d), ""),
            None if s.best_rpm.is_some() => (None, ""),
            None => (
                usual.and_then(|u| vr_lab::shift::off_usual(s.rpm, u)),
                "普段より ",
            ),
        };
        let verdict = match off {
            Some(d) if d < 0.0 => format!("{against}{:.0} 早い", -d),
            Some(d) => format!("{against}{d:.0} 遅い"),
            None if s.best_rpm.is_some() => "ちょうど".to_string(),
            None => String::new(),
        };
        let verdict = text(verdict).size(scale::BODY);
        let spread = usual.map_or("--".into(), |u| {
            // Shifts all at one rpm: the one figure, not a range of it.
            if u.count > 1 && u.low_rpm.round() != u.high_rpm.round() {
                format!("{:.0}〜{:.0}", u.low_rpm, u.high_rpm)
            } else {
                rpm(u.median_rpm)
            }
        });
        table = table.push(
            row![
                {
                    let gear = text(format!("{}→{}", s.gear, s.gear + 1)).size(scale::BODY);
                    let gear: Element<'a, Message> = if stepped {
                        tooltip(
                            iced::widget::mouse_area(gear)
                                .interaction(iced::mouse::Interaction::Pointer)
                                .on_press(Message::NextChange(s.gear)),
                            "押すたびにグラフで次のシフトへ",
                        )
                        .into()
                    } else {
                        gear.into()
                    };
                    container(gear).width(48)
                },
                cell(rpm(s.rpm), 76.0),
                tooltip(
                    container(
                        text(spread)
                            .size(scale::NOTE)
                            .font(font::mono())
                            .style(muted)
                    )
                    .width(120)
                    .align_x(iced::alignment::Horizontal::Right),
                    usual.map_or(String::new(), |u| format!(
                        "{} 回のシフトの幅。中央値 {:.0} rpm",
                        u.count, u.median_rpm
                    )),
                ),
                cell(read.after(s.gear).map_or("--".into(), rpm), 72.0),
            ]
            .push(compared.then(|| cell(s.reference_rpm.map_or("--".into(), rpm), 76.0)))
            .push(crossing.then(|| cell(s.best_rpm.map_or("--".into(), rpm), 64.0)))
            .push(if off.is_some() {
                verdict.color(crate::palette::MARK)
            } else {
                verdict.style(muted)
            })
            .spacing(8)
            .align_y(Center),
        );
    }
    if g.shifts.is_empty() {
        table = table.push(
            text("全開でのシフトアップがありません")
                .size(scale::BODY)
                .style(muted),
        );
    }
    let against = |mine: String, theirs: String| {
        if compared {
            format!("{mine}（基準 {theirs}）")
        } else {
            mine
        }
    };
    let limiter = match g.limiter_rpm {
        Some(l) => format!(
            "リミッター 約 {l:.0} rpm・当たった時間 {}",
            against(
                format!("{:.1} s", g.limiter_s),
                format!("{:.1} s", g.reference_limiter_s)
            )
        ),
        None => "リミッター 当たらず".to_string(),
    };
    let peak = read
        .peak
        .map(|p| format!("最高 {:.0} rpm（{} 速・{:.0} m）", p.rpm, p.gear, p.at_m));
    let over = if g.over_revs + g.reference_over_revs == 0 {
        "シフトダウンの過回転 なし".to_string()
    } else {
        format!(
            "シフトダウンの過回転 {}",
            against(
                format!("{} 回", g.over_revs),
                format!("{} 回", g.reference_over_revs)
            )
        )
    };
    // A line a fact, so none breaks inside its brackets.
    let lines = column![text(limiter).size(scale::BODY)]
        .push(peak.map(|p| text(p).size(scale::BODY)))
        .push(text(over).size(scale::BODY))
        .spacing(2);
    let note = read_as(
        if crossing {
            format!("ギアごとの中央値。普段の幅と逆転点は {} 周から", read.laps)
        } else {
            format!(
                "ギアごとの中央値。普段の幅は {} 周から。逆転点はなし",
                read.laps
            )
        },
        format!(
            "rpm は全開でシフトアップした直前の回転数、シフト後は次のギアに入った直後の回転数（どちらもその周の中央値）。普段の幅はこのセッションの周（ピットを除く）と表示中の周の全シフトのうち、真ん中の半数が収まる幅。逆転点は同じ周の全開・直線の加速をギアと速度ごとに比べ、次のギアの方が強く加速し始める回転数で、シフトにかかる時間は含まない目安。加速の差が周ごとのばらつきより小さいと出ない。普段の幅の外で中央値から {:.0} rpm 以上離れたら早い・遅いと出す",
            vr_lab::shift::SAME_RPM
        ),
    );
    column![table, lines, note].spacing(8).into()
}

/// Each corner's best against the last run's: a name over its seconds,
/// green where faster, their sum first; to the hundredth, so the ten of a
/// lap fit a line beside the table and wrap in the narrow dock.
fn corner_change<'a>(
    change: &[(String, Option<f64>)],
    spread: &[Option<f64>],
    vs: &str,
) -> Element<'a, Message> {
    // Added up: the bests of every corner joined, against the same of the
    // other run. Not the best laps' difference, so said apart.
    let total = change
        .iter()
        .map(|(_, d)| *d)
        .sum::<Option<f64>>()
        .filter(|_| change.len() > 1);
    let first = row![].spacing(4).push(total.map(|t| {
        tooltip(
            column![
                text("計").size(scale::NOTE).style(muted),
                text(crate::num::signed_to(t, 2))
                    .size(scale::BODY)
                    .font(font::mono())
                    .color(crate::palette::gain(t)),
            ]
            .width(56)
            .align_x(iced::alignment::Horizontal::Right),
            "各コーナーの最速をつないだタイムの差。ベスト周どうしの差とは別",
        )
    }));
    let cells = change.iter().enumerate().fold(first, |r, (k, (n, d))| {
        // Inside the corner's own spread: grey, as no change at all.
        let within = d
            .zip(spread.get(k).copied().flatten())
            .is_some_and(|(d, s)| d.abs() < s);
        let delta = text(d.map_or("--".into(), |d| crate::num::signed_to(d, 2)))
            .size(scale::BODY)
            .font(font::mono());
        r.push(
            column![
                text(n.clone()).size(scale::NOTE).style(muted),
                match d {
                    Some(d) if !within => delta.color(crate::palette::gain(*d)),
                    Some(_) => delta.style(muted),
                    None => delta.style(muted),
                }
            ]
            .width(48)
            .align_x(iced::alignment::Horizontal::Right),
        )
    });
    column![
        text(if spread.is_empty() {
            format!("各コーナーの最速どうし、{vs}との差（− が速い）")
        } else {
            format!("各コーナーの最速どうし、{vs}との差（− が速い。ばらつきより小さい差は灰色）")
        })
        .size(scale::NOTE)
        .style(muted),
        cells.wrap().vertical_spacing(4)
    ]
    .spacing(2)
    .into()
}

/// Ride heights and rake by speed band, each wheel's dampers as a bar of
/// its time from fast rebound to fast bump with the floor, then the
/// changes.
pub(super) fn platform_body<'a>(
    p: Option<&vr_lab::platform::Platform>,
    names: &[String],
    narrow: bool,
) -> Element<'a, Message> {
    use vr_lab::lap::{SPEED_BANDS, WHEELS};
    let Some(p) = p else {
        return text("車高とダンパー速度が記録されていません")
            .size(scale::BODY)
            .style(muted)
            .into();
    };
    let first = if narrow { 50.0 } else { 80.0 };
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
    let mut table = column![row![
        text("mm").size(scale::NOTE).style(muted).width(first),
        head("前"),
        head("後"),
        head("レーキ")
    ]]
    .spacing(4);
    for (b, h) in SPEED_BANDS.iter().zip(&p.bands) {
        let Some(h) = h else { continue };
        table = table.push(row![
            text(b.0).size(scale::BODY).width(first),
            cell(format!("{:.1}", h.front_mm)),
            cell(format!("{:.1}", h.rear_mm)),
            cell(format!("{:.1}", h.rake_mm())),
        ]);
    }
    // The dampers: a histogram each, rebound left of zero, bump right, on
    // one scale for the four so they compare; the fast bins darker. Laid
    // out as the car: fronts above the rears.
    use vr_lab::platform::{BIN_MMS, BINS, FAST_MMS, HIST_MMS};
    let tallest = p
        .dampers
        .iter()
        .flatten()
        .flat_map(|d| d.histogram)
        .fold(0.0_f64, f64::max);
    let blue = crate::palette::COLD;
    let amber = crate::palette::MARK;
    const HIGH: f32 = 32.0;
    let wheel = |k: usize| -> Option<Element<'a, Message>> {
        let d = p.dampers[k]?;
        let mut bars = row![].spacing(2).height(HIGH).align_y(iced::Bottom);
        for (j, share) in d.histogram.iter().enumerate() {
            let mid = -HIST_MMS + BIN_MMS * (j as f64 + 0.5);
            let fast = mid.abs() >= FAST_MMS;
            let color = paint_fade(
                if j < BINS / 2 { blue } else { amber },
                if fast { 0.9 } else { 0.5 },
            );
            let h = if tallest > 0.0 {
                (share / tallest) as f32 * HIGH
            } else {
                0.0
            };
            bars = bars.push(
                container(Space::new())
                    .width(Fill)
                    .height(h.max(1.0))
                    .style(move |_: &Theme| container::Style {
                        background: Some(color.into()),
                        ..Default::default()
                    }),
            );
        }
        let floor = p.bottom_m[k]
            .filter(|m| *m > 0.0)
            .map(|m| format!("底づき {m:.0} m"));
        // The time in each zone, as i2 lists it beside the histogram: each
        // share under its own zone, the zones named once under the axis.
        let zones = zone_row(|z| {
            text(format!("{:.0}%", d.share[z] * 100.0))
                .size(scale::NOTE)
                .font(font::mono())
                .style(muted)
                .into()
        });
        Some(
            row![
                text(WHEELS[k].1).size(scale::NOTE).width(28),
                column![bars, zones]
                    .push(floor.map(|f| text(f).size(scale::NOTE).style(muted)))
                    .spacing(2)
                    .width(Fill),
            ]
            .spacing(4)
            .width(Fill)
            .into(),
        )
    };
    let axis = || {
        row![
            Space::new().width(32),
            text(format!("← 伸び {HIST_MMS:.0}"))
                .size(scale::NOTE)
                .style(muted)
                .width(Fill),
            text("0 mm/s").size(scale::NOTE).style(muted),
            text(format!("{HIST_MMS:.0} 縮み →"))
                .size(scale::NOTE)
                .style(muted)
                .width(Fill)
                .align_x(iced::alignment::Horizontal::Right),
        ]
    };
    let axis = || {
        column![
            row![
                Space::new().width(32),
                zone_row(|z| {
                    text(["伸び速", "伸び", "縮み", "縮み速"][z])
                        .size(scale::NOTE)
                        .style(muted)
                        .into()
                })
            ],
            axis()
        ]
        .spacing(2)
    };
    // Laid out as the car, fronts above the rears; one under the other
    // where too narrow for two.
    let dampers = if narrow {
        (0..4)
            .fold(column![].spacing(8), |c, k| c.push(wheel(k)))
            .push(axis())
    } else {
        column![
            row![].push(wheel(0)).push(wheel(1)).spacing(12),
            row![].push(wheel(2)).push(wheel(3)).spacing(12),
            row![axis(), axis()].spacing(12),
        ]
        .spacing(8)
    };
    let note = read_as(
        format!("{} · 車高は速度帯ごとの平均", names.join("・")),
        format!(
            "車高は速度帯ごとの時間平均。ダンパーは動いていた時間の割合を {:.0} mm/s ごとに、{:.0} mm/s 以上は両端にまとめて。濃い所が {:.0} mm/s 以上（路面と縁石）。床は車高 {:.0} mm 以下",
            BIN_MMS,
            HIST_MMS,
            FAST_MMS,
            vr_lab::platform::BOTTOM_MM
        ),
    );
    // No damper speed recorded: no empty scale for it.
    let dampers = p.dampers.iter().any(Option::is_some).then_some(dampers);
    let mut out = column![table].push(dampers).push(note).spacing(8);
    let changes = vr_lab::platform::changes(p);
    if changes.is_empty() {
        out = out.push(
            text("車高とダンパーに偏りはありません")
                .size(scale::BODY)
                .style(muted),
        );
    }
    for c in changes {
        out = out.push(
            row![
                badge(c.at).variant(badge::Variant::Outline),
                column![
                    text(c.change).size(scale::BODY).font(font::semibold()),
                    text(c.symptom)
                        .size(scale::NOTE)
                        .style(muted)
                        .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                ]
                .spacing(2)
            ]
            .spacing(8)
            .align_y(Center),
        );
    }
    out.into()
}

pub(super) fn paint_fade(c: Color, a: f32) -> Color {
    Color { a, ..c }
}

/// The tyres over the laps shown, laid out as on the car seen from
/// above: each tread outer to inner as it sits on the car, colored by the
/// window, with pressure and wear; then the changes they ask for.
/// `wide`: room for the advice beside the car rather than under it.
pub(super) fn tyre_body<'a>(laps: &[vr_lab::tyres::LapTyres], wide: bool) -> Element<'a, Message> {
    use std::cmp::Ordering;
    use vr_lab::lap::WHEELS;
    use vr_lab::tyres::WINDOW_C;
    let all = vr_lab::tyres::overall(laps);
    if all.iter().all(Option::is_none) {
        return text("タイヤの外・中・内の温度が記録されていません")
            .size(scale::BODY)
            .style(muted)
            .into();
    }
    // Wear the same on all four is a game that does not wear its tyres,
    // or does not say: nothing to read, so not shown.
    let wears: Vec<Option<f64>> = all.iter().map(|t| t.and_then(|t| t.worn_pct)).collect();
    let wear_read = wears.iter().any(|w| w != &wears[0]);
    let cold = crate::palette::COLD;
    let hot = crate::palette::HOT;
    let temp = |c: f64| {
        text(format!("{c:.0}"))
            .size(scale::BODY)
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
            return container(text(WHEELS[k].1).size(scale::BODY).style(muted))
                .padding(12)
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
        let pressure = t
            .pressure_kpa
            .map_or("空気圧 --".into(), |p| format!("温間 {p:.0} kPa"));
        let foot = match t.worn_pct.filter(|_| wear_read) {
            Some(w) => format!("{pressure} · 摩耗 {w:.2} %/周"),
            None => pressure,
        };
        container(
            column![
                text(WHEELS[k].1).size(scale::NOTE).style(muted),
                row(edges.map(|c| temp(c).into())).spacing(4),
                // Which edge is which, once a side: the rears read as the
                // fronts above them.
                (k < 2).then(|| {
                    row(labels.map(|l| {
                        text(l)
                            .size(scale::NOTE)
                            .style(muted)
                            .width(Fill)
                            .align_x(iced::alignment::Horizontal::Center)
                            .into()
                    }))
                }),
                text(foot).size(scale::NOTE).style(muted),
            ]
            .spacing(2),
        )
        // No frame: the panel is the frame, the wheels sit apart by space.
        .padding([2, 0])
        .width(Fill)
        .into()
    };
    let car = column![
        row![tile(0), tile(1)].spacing(24),
        row![tile(2), tile(3)].spacing(24)
    ]
    .spacing(8)
    // The edges of one tyre close enough to read as one.
    .max_width(440);
    // Which laps, by name: the board may show other laps than the tab.
    let mut names = laps
        .iter()
        .map(|l| format!("L{}", l.lap))
        .collect::<Vec<_>>();
    names.dedup();
    let few = names.len() < vr_lab::tyres::SURE_LAPS;
    let shown = names.len();
    let names = names.join("・");
    let note = read_as(
        format!("{names} · コーナーの平均 °C"),
        format!(
            "横 G {:.1} 以上で走った間の平均。窓 {:.0}〜{:.0}°C、温間 {:.0}〜{:.0} kPa はスリックの目安。青は下、赤は上",
            vr_lab::tyres::CORNER_G,
            WINDOW_C.0,
            WINDOW_C.1,
            vr_lab::tyres::TARGET_KPA.0,
            vr_lab::tyres::TARGET_KPA.1
        ),
    );
    let car = column![car, note].spacing(8);
    let mut out = column![].spacing(8);
    let changes = vr_lab::tyres::changes(&all);
    if changes.is_empty() {
        out = out.push(
            text("温度の分布に偏りはありません")
                .size(scale::BODY)
                .style(muted),
        );
    }
    // One or two laps may be a cool-down or a push: the changes are hints.
    if few && !changes.is_empty() {
        out = out.push(
            text(format!(
                "{shown} 周分だけのデータです。{} 周以上で比べると確かになります",
                vr_lab::tyres::SURE_LAPS
            ))
            .size(scale::NOTE)
            .style(muted),
        );
    }
    for c in changes {
        let said = column![
            text(c.change).size(scale::BODY).font(font::semibold()),
            text(c.symptom)
                .size(scale::NOTE)
                .style(muted)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        ]
        .spacing(2);
        out = out.push(
            row![badge(c.at).variant(badge::Variant::Outline), said]
                .spacing(8)
                .align_y(Center),
        );
    }
    if wide {
        row![car, out.width(Fill)].spacing(24).into()
    } else {
        column![car, out].spacing(8).into()
    }
}

/// A setup value in the units the rest of the studio writes: the game's
/// `7 deg` as `7°`, a pressure in bar as kPa like the tyre cards.
pub(super) fn units(s: &str) -> String {
    let words: Vec<&str> = s.split(' ').collect();
    let mut out: Vec<String> = Vec::new();
    let mut k = 0;
    while k < words.len() {
        let w = words[k];
        match (words.get(k + 1), w.parse::<f64>()) {
            (Some(&"deg"), Ok(_)) => out.push(format!("{w}°")),
            (Some(&"bar"), Ok(v)) => {
                let places = w
                    .split_once('.')
                    .map_or(0, |(_, d)| d.len())
                    .saturating_sub(2);
                let sign = if w.starts_with('+') { "+" } else { "" };
                out.push(format!("{sign}{:.places$} kPa", v * 100.0));
            }
            _ => {
                out.push(w.to_string());
                k += 1;
                continue;
            }
        }
        k += 2;
    }
    out.join(" ")
}

/// The four damper zones (fast and slow rebound, slow and fast bump) side
/// by side as wide as their bins in the histogram above, each centred.
fn zone_row<'a>(cell: impl Fn(usize) -> Element<'a, Message>) -> Element<'a, Message> {
    use vr_lab::platform::{BIN_MMS, BINS, FAST_MMS, HIST_MMS};
    let fast = ((HIST_MMS - FAST_MMS) / BIN_MMS).round() as u16;
    let slow = (BINS / 2) as u16 - fast;
    (0..4)
        .fold(row![], |r, z| {
            r.push(
                container(cell(z)).center_x(iced::Length::FillPortion(if z == 0 || z == 3 {
                    fast
                } else {
                    slow
                })),
            )
        })
        .width(Fill)
        .into()
}

#[cfg(test)]
mod tests {
    use super::units;

    #[test]
    fn a_setup_value_is_written_in_the_studios_units() {
        assert_eq!(units("7 deg"), "7°");
        assert_eq!(units("-1.5 deg"), "-1.5°");
        assert_eq!(units("1.65 bar"), "165 kPa");
        assert_eq!(units("1.7 bar"), "170 kPa");
        assert_eq!(units("+0.05 bar"), "+5 kPa");
        assert_eq!(units("1.655 bar"), "165.5 kPa");
        assert_eq!(units("56.5%"), "56.5%");
        assert_eq!(units("soft bar"), "soft bar");
        assert_eq!(units("deg"), "deg");
        assert_eq!(units(""), "");
    }
}
