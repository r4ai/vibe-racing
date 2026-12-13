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
                    signed(g)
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
            if r.incident {
                line = line.push(badge("インシデント").variant(badge::Variant::Secondary));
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
        let foot = row![
            text(format!(
                "ベスト {} · ベストセクター {} · 理論ベスト セクター {} / コーナー {}",
                s.best_s.map_or("--".into(), fmt_lap),
                sectors.join(" / "),
                s.ideal_s.map_or("--".into(), fmt_lap),
                s.ideal_by_corner_s.map_or("--".into(), fmt_lap),
            ))
            .size(style::text::XS)
            .style(muted),
            tooltip(lucide::INFO.sized(14).style(muted), how),
        ]
        .spacing(8)
        .align_y(Center);
        // The table as tall as its laps, the lap times below it taking the
        // rest; a long run scrolls its table and keeps the chart in view.
        let many = s.rows.len() > 14;
        let table =
            scroll_area(rows.padding(12)).height(if many { Fill } else { iced::Length::Shrink });
        let mut page = column![table, container(foot).padding([0, 24])].spacing(4);
        let pace = vr_lab::pace::pace(&s.rows);
        if let Some(t) = lap_times_chart(s, &self.trend_cache, 220.0) {
            let legend = lap_times_legend();
            page = page.push(separator()).push(
                column![
                    legend,
                    t.height(if many {
                        iced::Length::Fixed(220.0)
                    } else {
                        Fill
                    })
                ]
                .spacing(8)
                .padding([8, 12]),
            );
        }
        if let Some(p) = pace {
            page = page.push(container(pace_line(&p)).padding(iced::Padding::new(12.0).top(0.0)));
        }
        page.into()
    }
}

/// The four tyres as they sit on the car: fronts over rears, coloured cold,
/// working or hot.
pub(super) fn tyres<'a>(t: Option<[f64; 4]>) -> Element<'a, Message> {
    let Some(t) = t else {
        return text("--")
            .size(style::text::SM)
            .width(120)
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

/// The pace of the run in one line under the lap times, and what it asks
/// for: the fade with the fuel taken out, the spread, the loosest sector.
pub(super) fn pace_line<'a>(p: &vr_lab::pace::Pace) -> Element<'a, Message> {
    let fade = p.fade_s.map_or_else(
        || format!("1 周 {} 秒（燃料の記録なし）", signed_to(p.raw_slope_s, 2)),
        |f| {
            format!(
                "燃料を除いて 1 周 {} 秒（そのままなら {}）",
                signed_to(f, 2),
                signed_to(p.raw_slope_s, 2)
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
        text(format!("燃料 1 kg = {:.3} 秒", p.sec_per_kg))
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
/// What the lap-time chart draws, wherever it is.
pub(super) fn lap_times_legend<'a>() -> Element<'a, Message> {
    row![
        swatch(Color::from_rgb8(0xfa, 0xfa, 0xfa), "タイム"),
        swatch(crate::palette::DERIVED, "燃料補正"),
        dot(Color::from_rgb8(0xd4, 0xd4, 0xd8), "除外周"),
    ]
    .spacing(16)
    .into()
}

pub(super) fn lap_times_chart<'a>(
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
            crate::palette::DERIVED,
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
