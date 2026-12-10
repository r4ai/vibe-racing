//! How the studio looks: layout and styling only. What it shows is worked
//! out in the parent module and tested there; the look is reviewed with
//! `cargo run -p vr-studio --example screens`.

use super::*;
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
                self.view
                    .as_ref()
                    .and_then(|v| v.ideal.as_ref())
                    .map_or("--".into(), |i| fmt_lap(i.time_s)),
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

        let body = row![
            container(self.lap_list()).width(300).height(Fill),
            vertical_separator(),
            container(self.graphs()).width(Fill).height(Fill),
            vertical_separator(),
            container(self.side()).width(330).height(Fill),
        ]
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
                text(format!("{} / {} を比較", self.picked.len(), MAX_LAPS))
                    .size(style::text::XS)
                    .style(muted),
            ]
            .padding([0, 4])
        ]
        .spacing(2);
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
            let info = vr_lab::channels::info(key);
            chips = chips.push(
                badge(info.label)
                    .variant(badge::Variant::Outline)
                    .on_press(Message::RemoveChannel(key.clone())),
            );
        }
        let presets = toggle_group(
            &self.preset.into_iter().collect::<Vec<_>>(),
            Message::Preset,
        )
        .size(shadcn_iced::toggle::Size::Sm);
        let presets = Preset::ALL
            .into_iter()
            .fold(presets, |g, p| g.label(p, p.label()));
        let bar = column![
            row![presets, Space::new().width(Fill), picker]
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
        let mut head = row![text("区間").size(style::text::XS).style(muted).width(Fill)].spacing(6);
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
        for (i, r) in v.rows.iter().enumerate() {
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
                    "理論ベスト {}（{}）",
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

fn muted(theme: &Theme) -> text::Style {
    text::Style {
        color: Some(shadcn_iced::tokens(theme).palette.muted_foreground),
    }
}
