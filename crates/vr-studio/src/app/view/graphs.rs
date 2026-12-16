//! The graphs: the laps list, the strips of channels, the scatter and the window panel.

use super::*;
use iced::widget::column;

/// A session's day from its id (`20261215-…` → `12/15`).
fn day_of(id: &str) -> String {
    match (id.get(4..6), id.get(6..8)) {
        (Some(m), Some(d))
            if id
                .get(..8)
                .is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit())) =>
        {
            format!(
                "{}/{}",
                m.trim_start_matches('0'),
                d.trim_start_matches('0')
            )
        }
        _ => id.to_string(),
    }
}

/// The width of a small icon button (shadcn's `IconSm`).
const JOIN_W: f32 = 28.0;

impl App {
    pub(super) fn lap_list(&self) -> Element<'_, Message> {
        let colors = self.colors.of(&self.picked);
        let best = self.best_s();
        let session = self
            .record
            .as_ref()
            .map(|r| r.id.clone())
            .unwrap_or_default();
        let pinned = self.pinned().is_some() && self.pinned() == self.picked.first();
        let mut list = column![
            row![
                text("周").size(scale::BODY).font(font::medium()),
                text(format!(
                    "{} 周を比較（最大 {}）",
                    self.picked.len(),
                    MAX_LAPS
                ))
                .size(scale::NOTE)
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
            .spacing(8)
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
                            "固定した基準: {} {}",
                            self.lap_label(p),
                            time.map_or("--".into(), fmt_lap)
                        ))
                        .size(scale::NOTE)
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
        // The best of another run of the car on the track as the
        // reference: what changed since then, on the same graphs.
        if !self.runs_like.is_empty() {
            let shown = self
                .picked
                .first()
                .filter(|k| k.session != session)
                .map(|k| k.session.clone());
            let picker = self.runs_like.iter().fold(
                select(shown, Message::ReferenceFrom).placeholder("他の走行のベストを基準に"),
                |s, r| {
                    let best = vr_lab::race::best_lap(r).map_or("--".into(), fmt_lap);
                    s.option(
                        r.id.clone(),
                        format!("{} · ベスト {best}", local_time(r.started_ms)),
                    )
                },
            );
            list = list.push(container(picker).padding([2, 4]));
            // The lap of the other run, named, and how to let it go.
            if let Some(k) = self
                .picked
                .first()
                .filter(|k| k.session != session && self.pinned() != Some(k))
            {
                let time = self.data.get(k).and_then(|d| d.time_s);
                let swatch = colors.first().copied().unwrap_or(Color::WHITE);
                // Any counted lap of that run, not only its best.
                let laps = self
                    .runs_like
                    .iter()
                    .find(|o| o.id == k.session)
                    .map(vr_lab::race::counted_laps)
                    .unwrap_or_default();
                let name: Element<'_, Message> = if laps.len() > 1 {
                    let run = self.lap_label(k);
                    let run = run.trim_end_matches(&format!("L{}", k.lap)).to_string();
                    laps.iter()
                        .fold(select(Some(k.lap), Message::ReferenceLap), |s, (lap, t)| {
                            s.option(*lap, format!("{run}L{lap} {}", fmt_lap(*t)))
                        })
                        .into()
                } else {
                    text(format!(
                        "{} {}",
                        self.lap_label(k),
                        time.map_or("--".into(), fmt_lap)
                    ))
                    .size(scale::BODY)
                    .into()
                };
                list = list.push(
                    row![
                        container(Space::new().width(10).height(10)).style(move |_: &Theme| {
                            container::Style {
                                background: Some(swatch.into()),
                                border: iced::border::rounded(2),
                                ..Default::default()
                            }
                        }),
                        container(name).width(Fill),
                        text("基準").size(scale::NOTE).style(muted),
                        button("外す")
                            .variant(Variant::Ghost)
                            .size(button::Size::Sm)
                            .on_press(Message::Pin(false)),
                    ]
                    .spacing(8)
                    .align_y(Center)
                    .padding([0, 8]),
                );
            }
        }
        for (i, l) in self.laps.iter().enumerate() {
            let key = Key {
                session: session.clone(),
                lap: l.lap,
            };
            let at = self.picked.iter().position(|k| *k == key);
            let swatch: Element<'_, Message> = match at.map(|i| colors[i]) {
                Some(c) => container(Space::new().width(10).height(10))
                    .style(move |_: &Theme| container::Style {
                        background: Some(c.into()),
                        border: iced::border::rounded(2),
                        ..Default::default()
                    })
                    .into(),
                None => Space::new().width(10).height(10).into(),
            };
            let delta = match (l.time_s, best) {
                (Some(t), Some(b)) if (t - b).abs() < 1e-6 => "最速".to_string(),
                (Some(t), Some(b)) => signed(t - b),
                _ => String::new(),
            };
            // Pit and invalid laps say so in place of the gap to the best.
            // Grey as in the run sheet: not one the bests are of.
            let counted = l.clean;
            let note = if l.pit {
                "ピット".to_string()
            } else if l.invalid {
                "無効".to_string()
            } else if l.first {
                "1周目".to_string()
            } else if vr_lab::race::out_lap(i, |j| self.laps[j].pit) {
                "アウト".to_string()
            } else if !l.clean {
                // A flag or an incident: no gap to a best it is not held to.
                "除外".to_string()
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
                    .size(scale::BODY)
                    .font(font::medium())
                    .width(30),
                text(l.time_s.map_or("--".into(), fmt_lap))
                    .size(scale::BODY)
                    .font(font::mono())
                    .style(if counted { text::default } else { muted })
                    .width(64),
                text(note)
                    .size(scale::NOTE)
                    .style(muted)
                    .width(Fill)
                    .wrapping(iced::widget::text::Wrapping::None),
            ]
            .spacing(8)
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
        scroll_area(list.padding(8)).id(LAP_LIST).into()
    }

    pub(super) fn scatter_view(&self) -> Element<'_, Message> {
        let pairs = toggle_group(&[self.pair], Message::Pair).size(shadcn_iced::toggle::Size::Sm);
        let pairs = Pair::ALL
            .into_iter()
            .fold(pairs, |g, p| g.label(p, p.label()));
        let note = if self.zoomed() {
            format!(
                "{:.0}〜{:.0} m（グラフの表示範囲）",
                self.window.0, self.window.1
            )
        } else {
            "1 周全体".into()
        };
        let bar = row![
            pairs,
            Space::new().width(Fill),
            text(note).size(scale::NOTE).style(muted)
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
        // Revs against speed: a series a gear from 1st, in the gear's color.
        let gears = self.pair == Pair::Gearing;
        let points = if gears {
            let by = self.gear_points(6000);
            let top = by
                .iter()
                .map(|(g, _)| *g as usize)
                .max()
                .unwrap_or(0)
                .min(palette::GEARS.len());
            (1..=top)
                .map(|g| {
                    by.iter()
                        .find(|(k, _)| *k as usize == g)
                        .map_or_else(Vec::new, |(_, p)| p.clone())
                })
                .collect()
        } else {
            self.scatter_points(6000)
        };
        if points.iter().all(Vec::is_empty) {
            return column![
                bar,
                container(text("このセッションにはこの組のチャンネルがありません").style(muted))
                    .center(Fill)
            ]
            .into();
        }
        let shown: Vec<usize> = (0..points.len())
            .filter(|&k| !points[k].is_empty())
            .collect();
        let scatter = Scatter {
            series: points,
            colors: if gears { &palette::GEARS } else { &v.colors },
            x: (ix.label, ix.unit),
            y: (iy.label, iy.unit),
            same_scale: self.pair.same_scale(),
            joined: 0,
            from_zero: false,
            band: None,
            span: None,
            dashed: 0..0,
            ends: &[],
            starts: Vec::new(),
            marks: Vec::new(),
            rules: Vec::new(),
            cache: &self.scatter_cache,
        };
        let mut legend = row![].spacing(12);
        if gears {
            for k in shown {
                legend = legend.push(
                    text(format!("{} 速", k + 1))
                        .size(scale::NOTE)
                        .color(palette::GEARS[k]),
                );
            }
            legend = legend.push(text(v.names.join("・")).size(scale::NOTE).style(muted));
        } else {
            for (i, name) in v.names.iter().enumerate() {
                legend = legend.push(
                    text(name.clone())
                        .size(scale::NOTE)
                        .color(palette::lap(&v.colors, i)),
                );
            }
        }
        column![
            bar,
            container(legend).padding([0, 12]),
            container(canvas::Canvas::new(scatter).width(Fill).height(Fill)).padding([4, 8]),
        ]
        .into()
    }

    pub(super) fn graphs(&self) -> Element<'_, Message> {
        // With the AI beside, the bar has less room: the comment button is
        // its icon and the formula box narrower, so nothing is cut.
        let narrow = self.ai == Ai::Side;
        let picker = {
            let mut s = select(None::<String>, Message::AddChannel).placeholder("＋ チャンネル");
            for c in vr_lab::channels::all() {
                if !self.channels.contains(&c.key) {
                    s = s.option(c.key.clone(), format!("{} · {}", c.group.label(), c.label));
                }
            }
            s.width(if narrow { 130 } else { 150 })
        };
        let formula = container(
            input(
                if narrow {
                    "ƒ 数式"
                } else {
                    "ƒ 数式 名前 = 式"
                },
                &self.math_input,
            )
            .on_input(Message::MathInput)
            .on_submit(Message::AddMath),
        )
        .width(if narrow { 110 } else { 160 });
        let presets = Preset::ALL.into_iter().fold(
            select(self.preset, Message::Preset).placeholder("自分の組み合わせ"),
            |s, p| s.option(p, p.label()),
        );
        // One line: the set on the left, how to draw more on the right.
        // A strip is taken off by its name on the graph.
        // Strips taken off or added: the set picked last is a press away.
        let back = self.preset.is_none().then(|| {
            button(format!("{}に戻す", self.last_preset.label()))
                .icon(lucide::ROTATE_CCW)
                .variant(Variant::Ghost)
                .size(button::Size::Sm)
                .on_press(Message::Preset(self.last_preset))
        });
        let bar = container(
            row![container(presets).width(150)]
                .push(back)
                .push(Space::new().width(Fill))
                .push(
                    // Distance, or the reference lap's time: a slow corner
                    // as wide as the time it takes.
                    // Named by what a press does.
                    button(if self.time_axis {
                        "距離で見る"
                    } else {
                        "時間で見る"
                    })
                    .variant(Variant::Outline)
                    .size(button::Size::Sm)
                    .on_press(Message::TimeAxis(!self.time_axis)),
                )
                .push(self.selection_question().map(|q| {
                    // The stretch zoomed on is the selection: ask about it.
                    button("この区間を聞く")
                        .icon(lucide::SPARKLES)
                        .variant(Variant::Secondary)
                        .size(button::Size::Sm)
                        .on_press(Message::AskAbout(q))
                }))
                .push(
                    // What the driver said, kept at the cursor.
                    tooltip(
                        {
                            let on = self.note_draft.is_some();
                            let variant = if on {
                                Variant::Secondary
                            } else {
                                Variant::Outline
                            };
                            let press = Message::NoteOpen(!on);
                            let b: Element<'_, Message> = if narrow {
                                icon_button(lucide::MESSAGE_SQUARE_TEXT)
                                    .variant(variant)
                                    .size(button::Size::IconSm)
                                    .on_press(press)
                                    .into()
                            } else {
                                button("コメント")
                                    .icon(lucide::MESSAGE_SQUARE_TEXT)
                                    .variant(variant)
                                    .size(button::Size::Sm)
                                    .on_press(press)
                                    .into()
                            };
                            b
                        },
                        "ドライバーのコメントをカーソルの位置に残す",
                    ),
                )
                .push(formula)
                .push(picker)
                .spacing(8)
                .align_y(Center),
        )
        .padding([6, 10]);
        let bar: Element<'_, Message> = match (&self.note_draft, self.note_place()) {
            (Some(d), Some(place)) => column![bar, self.note_row(d, place)].into(),
            _ => bar.into(),
        };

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
            colors: &v.colors,
            names: &v.names,
            strips,
            window: self.window,
            cursor: self.cursor,
            marks: &v.marks,
            events: &v.adjustments,
            focus: self.focus_shown(),
            notes: self.note_marks(),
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
    /// Where a note written now goes: the lap, the metres and the
    /// stretch, as the row says it.
    fn note_place(&self) -> Option<String> {
        let (v, r) = (self.view.as_ref()?, self.record.as_ref()?);
        let lap = v.keys.iter().find(|k| k.session == r.id)?.lap;
        let at = self.cursor.unwrap_or((self.window.0 + self.window.1) / 2.0);
        // The corner and its part, as the note will be told.
        Some(match self.place_of(at) {
            Some(n) => format!("L{lap} {at:.0} m（{n}）"),
            None => format!("L{lap} {at:.0} m"),
        })
    }

    /// The note being written: what it is about, the words, where.
    /// Where the corners of a track no one wrote down come from, and the
    /// driver's own names for them: each named in a box, joined to the next
    /// (a chicane), or all read again off the best lap.
    fn corners_read_off(&self, length: f64) -> Element<'_, Message> {
        // The lap they were read off, by name: of this run, or the run's
        // day and the lap.
        let here = self.record.as_ref().map(|r| r.id.as_str());
        let from = match &self.corners_from {
            Some(f) if Some(f.session.as_str()) == here => format!("L{} から", f.lap),
            Some(f) => format!("{} の走行の L{} から", day_of(&f.session), f.lap),
            None => "最速周から".into(),
        };
        let said = text(format!(
            "{from}、ブレーキと旋回でコーナーを自動で分けています"
        ))
        .size(scale::NOTE)
        .style(muted);
        let (Some(draft), Some(bends)) = (&self.corner_draft, self.read_corners()) else {
            return row![
                said,
                button("コーナー名を編集")
                    .variant(Variant::Ghost)
                    .size(button::Size::Sm)
                    .on_press(Message::CornersOpen(true)),
            ]
            .spacing(8)
            .align_y(Center)
            .into();
        };
        let list =
            bends
                .iter()
                .zip(draft)
                .enumerate()
                .fold(column![].spacing(2), |c, (k, (b, name))| {
                    // Joined to the next: a chicane read as two.
                    // Running into the next without full throttle between:
                    // the join is offered, lit.
                    let runs_on = bends.get(k + 1).is_some_and(|n| b.to >= n.from);
                    let join: Element<'_, Message> = if k + 1 < bends.len() {
                        tooltip(
                            icon_button(lucide::FOLD_VERTICAL)
                                .variant(if runs_on {
                                    Variant::Secondary
                                } else {
                                    Variant::Ghost
                                })
                                .size(button::Size::IconSm)
                                .on_press(Message::CornerJoin(k)),
                            if runs_on {
                                "全開に戻らないまま次のコーナーに入っています。つなぐ？"
                            } else {
                                "次のコーナーとつなぐ（シケインなど）"
                            },
                        )
                        .into()
                    } else {
                        // The last joins nothing: its box as wide as the rest.
                        Space::new().width(JOIN_W).into()
                    };
                    // Not a corner: a lift on a straight read as one.
                    let drop = tooltip(
                        icon_button(lucide::X)
                            .variant(Variant::Ghost)
                            .size(button::Size::IconSm)
                            .on_press(Message::CornerDrop(k)),
                        "コーナーではない（直線にする）",
                    );
                    let line = row![
                        // The number the corner has in order round the lap,
                        // kept beside a name of the driver's own.
                        text(format!("T{}", k + 1))
                            .size(scale::NOTE)
                            .style(muted)
                            .width(24),
                        container(
                            input(b.name, name)
                                .on_input(move |t| Message::CornerName(k, t))
                                .on_submit(Message::CornersName),
                        )
                        .width(Fill),
                        // One width for every line: the boxes line up.
                        text(format!("{:.0}〜{:.0} m", b.from * length, b.to * length))
                            .size(scale::NOTE)
                            .style(muted)
                            .width(96)
                            .align_x(iced::alignment::Horizontal::Right),
                    ]
                    .push(join)
                    .push(drop)
                    .spacing(8)
                    .align_y(Center);
                    // Pointed at: shown on the graphs and the map.
                    c.push(
                        iced::widget::mouse_area(line)
                            .on_enter(Message::CornerHover(Some(k)))
                            .on_exit(Message::CornerHover(None)),
                    )
                });
        // Where the names go: every run of the track from now on.
        let track = self
            .record
            .as_ref()
            .and_then(|r| r.track.clone())
            .unwrap_or_default();
        let scope = text(format!(
            "{track}（{:.2} km）の全セッションと無線でこの名前を使います",
            length / 1000.0
        ))
        .size(scale::NOTE)
        .style(muted);
        // Read again: the names and joins go, so asked once more.
        let again = if self.corners_asked {
            button("名前とつなぎを消して作り直す")
                .variant(Variant::Destructive)
                .size(button::Size::Sm)
                .on_press(Message::CornersAgain(true))
        } else {
            button(match self.corners_lap() {
                Some(l) => format!("L{l} から作り直す"),
                None => "最速周から作り直す".into(),
            })
            .variant(Variant::Outline)
            .size(button::Size::Sm)
            .on_press(Message::CornersAgain(false))
        };
        column![
            said,
            list,
            scope,
            row![
                button("残す")
                    .size(button::Size::Sm)
                    .on_press(Message::CornersName),
                again,
                button("やめる")
                    .variant(Variant::Ghost)
                    .size(button::Size::Sm)
                    .on_press(Message::CornersOpen(false)),
            ]
            .spacing(8)
            .wrap(),
        ]
        .spacing(8)
        .into()
    }

    fn note_row<'a>(&'a self, d: &'a NoteDraft, place: String) -> Element<'a, Message> {
        let tags = vr_lab::notes::Tag::ALL
            .into_iter()
            .fold(row![].spacing(4), |r, t| {
                r.push(
                    button(t.label())
                        .variant(if t == d.tag {
                            Variant::Secondary
                        } else {
                            Variant::Ghost
                        })
                        .size(button::Size::Sm)
                        .on_press(Message::NoteTag(t)),
                )
            });
        container(
            row![
                text(place).size(scale::NOTE).style(muted),
                tags,
                container(
                    input("例: 入口でリアが落ち着かない", &d.text)
                        .on_input(Message::NoteText)
                        .on_submit(Message::NoteAdd),
                )
                .width(Fill),
                button("残す")
                    .size(button::Size::Sm)
                    .on_press(Message::NoteAdd),
                button("やめる")
                    .variant(Variant::Ghost)
                    .size(button::Size::Sm)
                    .on_press(Message::NoteOpen(false)),
            ]
            .spacing(8)
            .align_y(Center),
        )
        .padding([0, 10])
        .into()
    }

    /// What the driver said in this session, a line each: a press shows
    /// it on the graphs, × forgets it.
    fn notes_list(&self) -> Option<Element<'_, Message>> {
        if self.notes.is_empty() && self.previous_notes.is_empty() {
            return None;
        }
        let list = self
            .notes
            .iter()
            .enumerate()
            .fold(column![].spacing(2), |c, (k, n)| {
                // The corner and the part of it said about.
                let at = self
                    .place_of(n.at_m)
                    .unwrap_or_else(|| format!("{:.0} m", n.at_m));
                // Where and what about on a line, the words under it.
                let head = row![
                    text(format!("L{} {at}", n.lap))
                        .size(scale::NOTE)
                        .style(muted),
                    text(n.tag.label()).size(scale::NOTE).color(palette::COLD),
                ]
                .spacing(8);
                let line = column![head]
                    .push((!n.text.is_empty()).then(|| text(n.text.clone()).size(scale::NOTE)))
                    .spacing(2)
                    .width(Fill);
                c.push(
                    row![
                        tooltip(
                            iced::widget::mouse_area(line)
                                .interaction(iced::mouse::Interaction::Pointer)
                                .on_press(Message::ShowNote(k)),
                            "押すとグラフでこの場所を見る",
                        ),
                        button("")
                            .icon(lucide::X)
                            .variant(Variant::Ghost)
                            .size(button::Size::Sm)
                            .on_press(Message::NoteRemove(k)),
                    ]
                    .spacing(4)
                    .align_y(Center),
                )
            });
        // The run compared with: what the driver said then, to check
        // whether it is still there. Read only.
        let before = (!self.previous_notes.is_empty()).then(|| {
            self.previous_notes.iter().fold(
                column![
                    text(format!("{}のコメント", self.versus()))
                        .size(scale::NOTE)
                        .style(muted)
                ]
                .spacing(2),
                |c, n| {
                    let at = self
                        .place_of(n.at_m)
                        .unwrap_or_else(|| format!("{:.0} m", n.at_m));
                    let head = row![
                        text(format!("L{} {at}", n.lap))
                            .size(scale::NOTE)
                            .style(muted),
                        text(n.tag.label()).size(scale::NOTE).style(muted),
                    ]
                    .spacing(8);
                    c.push(
                        column![head]
                            .push(
                                (!n.text.is_empty())
                                    .then(|| text(n.text.clone()).size(scale::NOTE).style(muted)),
                            )
                            .spacing(2),
                    )
                },
            )
        });
        Some(
            column![text("ドライバーのコメント").size(scale::BODY), list]
                .push(before)
                .spacing(4)
                .into(),
        )
    }

    pub(super) fn side(&self) -> (Element<'_, Message>, Element<'_, Message>) {
        let Some(v) = &self.view else {
            return (Space::new().into(), Space::new().into());
        };
        let colors = &v.colors;
        // The reference lap's channel along the track, in pieces of 10 m,
        // as a pro tool colors its map; or the time lost by stretch.
        let painted: Vec<(f64, f64, Color)> = self
            .paint
            .channel()
            .and_then(|(key, range)| {
                let lap = v.overlay.laps.first()?;
                let values = lap.channels.get(key)?;
                Some(
                    crate::map::painted(&v.overlay.grid, values, 10.0, range)
                        .into_iter()
                        .map(|(a, b, t)| (a, b, palette::ramp(t)))
                        .collect(),
                )
            })
            .unwrap_or_default();
        // Where the driver said something on the laps shown.
        let note_at: Vec<f64> = self.note_marks().iter().map(|(m, _)| *m).collect();
        let map = Map {
            line: &v.line,
            window: self.window,
            cursor: self.cursor,
            color: palette::LAPS[1],
            labels: &v.labels,
            stretches: match (self.paint, self.corner_pointed()) {
                // The corner pointed at in the editor, over the rest.
                (_, Some(b)) => std::borrow::Cow::Owned(vec![(
                    b.from * v.length,
                    b.to * v.length,
                    palette::MARK,
                )]),
                (Paint::Loss, None) => std::borrow::Cow::Borrowed(&v.stretches),
                (Paint::Slip, None) => std::borrow::Cow::Owned(
                    self.slides(v)
                        .into_iter()
                        .flat_map(|(_, c, runs)| runs.into_iter().map(move |(a, b)| (a, b, c)))
                        .collect(),
                ),
                (_, None) => std::borrow::Cow::Owned(painted),
            },
            stretch_width: if self.paint == Paint::Slip { 8.0 } else { 3.0 },
            notes: note_at.into(),
            cache: &self.map_cache,
            on_pick: Box::new(Message::Pick),
        };
        // One lap: its own time and slowest speed in each stretch, in the
        // order of the track; with more, what each loses, worst first.
        let alone = v.names.len() < 2;
        let mut head = row![text("区間").size(scale::NOTE).style(muted)]
            .push((!alone).then(|| sort_button(self.by_loss)))
            .push(Space::new().width(Fill))
            .spacing(8)
            .align_y(Center);
        if alone {
            for t in ["タイム s", "最低 km/h"] {
                head = head.push(
                    text(t)
                        .size(scale::NOTE)
                        .style(muted)
                        .width(62)
                        .align_x(iced::alignment::Horizontal::Right),
                );
            }
        }
        for (k, name) in v.names.iter().enumerate().skip(1).take(3) {
            head = head.push(
                text(name.clone())
                    .size(scale::NOTE)
                    .color(palette::lap(colors, k))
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
        // With the slides painted, where each stretch slid on the
        // reference and the first lap compared: the legend's metres split
        // by stretch, a line a lap in its color.
        let slid: Vec<_> = if self.paint == Paint::Slip {
            v.overlay
                .laps
                .iter()
                .take(2)
                .map(|l| crate::map::slides(l, &v.overlay.grid))
                .collect()
        } else {
            Vec::new()
        };
        for i in self.stretch_order() {
            let r = &v.rows[i];
            let mut line = row![
                iced::widget::mouse_area(
                    text(r.segment.name.clone()).size(scale::BODY).width(Fill)
                )
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(Message::Segment(i))
            ]
            .spacing(8)
            .align_y(Center);
            if let (true, Some(l)) = (alone, r.laps.first()) {
                for t in [
                    format!("{:.3}", l.time_s),
                    l.min_kmh.map_or("--".into(), |k| format!("{k:.0}")),
                ] {
                    line = line.push(
                        text(t)
                            .size(scale::BODY)
                            .font(font::mono())
                            .width(62)
                            .align_x(iced::alignment::Horizontal::Right),
                    );
                }
            }
            for l in r.laps.iter().skip(1).take(3) {
                line = line.push(
                    text(signed(l.delta_s))
                        .size(scale::BODY)
                        .font(font::mono())
                        .color(palette::gain(l.delta_s))
                        .width(62),
                );
            }
            let hot = worst.iter().any(|(w, _)| *w == i);
            // Why, only where the most is lost: one line a stretch else.
            let mut cell = column![line].spacing(2);
            if hot && let (Some(base), Some(first)) = (r.laps.first(), r.laps.get(1)) {
                let note = how(first, base);
                if !note.is_empty() {
                    cell = cell.push(text(note).size(scale::NOTE).style(muted));
                }
            }
            for (k, kinds) in slid.iter().enumerate() {
                let said = crate::map::slid_in(kinds, r.segment.from_m, r.segment.to_m);
                if !said.is_empty() {
                    cell = cell.push(
                        text(format!("{} {said}", v.names[k]))
                            .size(scale::NOTE)
                            .color(palette::lap(colors, k)),
                    );
                }
            }
            table = table.push(container(cell).padding([2, 6]).width(Fill).style(
                move |_: &Theme| container::Style {
                    background: hot.then(|| {
                        Color {
                            a: 0.12,
                            ..crate::palette::LOSS
                        }
                        .into()
                    }),
                    border: iced::border::rounded(4),
                    ..Default::default()
                },
            ));
        }
        let total = v.delta.iter().skip(1).take(3).enumerate().fold(
            row![
                text("合計")
                    .size(scale::BODY)
                    .font(font::medium())
                    .width(Fill)
            ]
            .spacing(8),
            |row, (k, d)| {
                let end = d.last().copied().unwrap_or(f64::NAN);
                row.push(
                    text(signed(end))
                        .size(scale::BODY)
                        .font(font::mono())
                        .color(palette::lap(colors, k + 1))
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
                .size(scale::NOTE)
                .style(muted)
        });
        let paints = Paint::ALL.into_iter().fold(
            // Joined: six fit the side panel.
            toggle_group(&[self.paint], Message::Paint)
                .size(shadcn_iced::toggle::Size::Sm)
                .spacing(0.0),
            |g, p| g.label(p, p.label()),
        );
        let mut col = column![
            container(canvas::Canvas::new(map).width(Fill).height(Fill))
                .height(280)
                .padding(8),
            container(paints).padding([0, 8]),
        ]
        .push(self.paint_legend(v).map(|l| container(l).padding([4, 12])));
        if let Some(r) = readout {
            col = col.push(container(r).padding([0, 12]));
        }
        // The totals need a lap against the reference: alone, the list of
        // stretches starts the panel.
        // What the driver said first: the first thing a debrief checks.
        let mut summary = column![]
            .push(
                self.notes_list()
                    .map(|n| column![n, separator()].spacing(8)),
            )
            .push((v.names.len() > 1).then(|| column![total, separator()].spacing(8)))
            .push(table)
            .spacing(8)
            .padding(8);
        // The quickest stretches of the laps shown, put together: worth a
        // line only when more than one lap gives a stretch.
        if let Some(i) = &v.ideal {
            let mut count: Vec<(i32, usize)> = Vec::new();
            for (_, lap) in &i.from {
                match count.iter_mut().find(|(l, _)| l == lap) {
                    Some((_, n)) => *n += 1,
                    None => count.push((*lap, 1)),
                }
            }
            let parts: Vec<String> = count.iter().map(|(l, n)| format!("L{l} {n}区間")).collect();
            summary = summary.push((count.len() > 1).then(|| {
                text(format!(
                    "表示中の周の速い区間をつなぐと {}（{}）",
                    fmt_lap(i.time_s),
                    parts.join("、")
                ))
                .size(scale::NOTE)
                .style(muted)
            }));
        }
        // Corners no one wrote down for the track: say where they come from.
        let read_off = self
            .record
            .as_ref()
            .and_then(|r| r.track.as_deref())
            .is_some_and(|t| vr_engine::tracks::read_off(t, v.length));
        summary = summary.push(read_off.then(|| self.corners_read_off(v.length)));
        // The whole lap, or the stretch zoomed on.
        let window: Element<'_, Message> = scroll_area(container(self.window_panel(v)).padding(12))
            .height(Fill)
            .into();
        let col = col.push(separator()).push(window);
        // Naming the corners takes the place of the stretches they cut.
        if read_off && self.corner_draft.is_some() {
            let edit = container(self.corners_read_off(v.length)).padding(8);
            return (scroll_area(edit).height(Fill).into(), col.into());
        }
        (scroll_area(summary).height(Fill).into(), col.into())
    }

    /// What the colors of the map mean when it shows a channel: its low
    /// and high on the reference lap, the ramp between.
    /// The reference lap's slides, each kind in its own color: the kinds
    /// its wheel speeds tell.
    fn slides(&self, v: &View) -> Vec<(&'static str, Color, Vec<crate::map::Run>)> {
        let Some(lap) = v.overlay.laps.first() else {
            return Vec::new();
        };
        crate::map::slides(lap, &v.overlay.grid)
            .into_iter()
            .zip([palette::COLD, palette::BEST, palette::MARK])
            .filter_map(|((name, runs), c)| Some((name, c, runs?)))
            .collect()
    }

    fn paint_legend(&self, v: &View) -> Option<Element<'_, Message>> {
        if self.paint == Paint::Loss {
            // What the reds and greens are: the first lap compared against
            // the reference, stretch by stretch.
            let Some(lap) = v.names.get(1) else {
                return Some(
                    text("周を 2 つ選ぶと区間ごとの差を塗ります")
                        .size(scale::NOTE)
                        .style(muted)
                        .into(),
                );
            };
            let key = |c: Color, t: String| {
                row![
                    container(Space::new().width(14).height(8)).style(move |_: &Theme| {
                        container::Style {
                            background: Some(c.into()),
                            ..Default::default()
                        }
                    }),
                    text(t).size(scale::NOTE),
                ]
                .spacing(4)
                .align_y(Center)
            };
            return Some(
                row![
                    key(palette::LOSS, format!("{lap} が遅い")),
                    key(palette::GAIN, "速い".into()),
                    tooltip(
                        text(format!("{} 比・濃いほど差が大きい", v.names[0]))
                            .size(scale::NOTE)
                            .style(muted),
                        format!("区間ごとのタイム差。{LOSS_FULL_S} s 以上で最も濃い"),
                    ),
                ]
                .spacing(12)
                .align_y(Center)
                .wrap()
                .vertical_spacing(4)
                .into(),
            );
        }
        if self.paint == Paint::Slip {
            let kinds = self.slides(v);
            if kinds.is_empty() {
                return Some(
                    text("車輪速度の記録がありません")
                        .size(scale::NOTE)
                        .style(muted)
                        .into(),
                );
            }
            // Each kind's metres for each lap shown, in its color: the map
            // paints the reference's.
            let metres: Vec<[Option<f64>; 3]> = v
                .overlay
                .laps
                .iter()
                .take(3)
                .map(|l| {
                    crate::map::slides(l, &v.overlay.grid)
                        .map(|(_, r)| r.map(|r| r.iter().map(|(a, b)| b - a).sum::<f64>()))
                })
                .collect();
            let kind_of = |name: &str| {
                crate::map::SLIDES
                    .iter()
                    .position(|n| *n == name)
                    .unwrap_or(0)
            };
            // Kinds no lap shown slides in: one quiet line for them all.
            let (kinds, quiet): (Vec<_>, Vec<_>) = kinds.into_iter().partition(|(name, ..)| {
                let j = kind_of(name);
                metres.iter().any(|m| m[j].is_none_or(|m| m > 0.0))
            });
            let quiet = (!quiet.is_empty()).then(|| {
                let names: Vec<&str> = quiet.iter().map(|(n, ..)| *n).collect();
                text(format!("{} なし", names.join("・")))
                    .size(scale::NOTE)
                    .style(muted)
            });
            let items = kinds
                .into_iter()
                .fold(row![].spacing(12), |r, (name, c, runs)| {
                    let j = kind_of(name);
                    let figures = metres
                        .iter()
                        .enumerate()
                        .fold(row![].spacing(8), |f, (k, m)| {
                            // Each lap's figure after its name: no row of
                            // bare "なし なし".
                            let f = f.push(text(v.names[k].clone()).size(scale::NOTE).style(muted));
                            // Nothing slides: said so, not "-0 m".
                            // in the lap's color only when there is one.
                            let t = match m[j] {
                                Some(m) if m > 0.0 => {
                                    text(format!("{m:.0} m")).color(palette::lap(&v.colors, k))
                                }
                                Some(_) => text("なし").style(muted),
                                None => text("—").style(muted),
                            };
                            f.push(t.size(scale::NOTE))
                        });
                    // A press steps to the reference's next slide of
                    // this kind.
                    let kind = row![
                        container(Space::new().width(14).height(8)).style(move |_: &Theme| {
                            container::Style {
                                background: Some(c.into()),
                                ..Default::default()
                            }
                        }),
                        text(name).size(scale::NOTE),
                    ]
                    .spacing(4)
                    .align_y(Center);
                    let kind: Element<'_, Message> = if runs.is_empty() {
                        kind.into()
                    } else {
                        tooltip(
                            iced::widget::mouse_area(kind)
                                .interaction(iced::mouse::Interaction::Pointer)
                                .on_press(Message::NextSlide(j)),
                            "押すたびに次の場所へ（m は1周分）",
                        )
                        .into()
                    };
                    r.push(row![kind, figures].spacing(4).align_y(Center))
                });
            return Some(
                items
                    .push(quiet)
                    .push(
                        (v.names.len() == 1)
                            .then(|| text(v.names[0].clone()).size(scale::NOTE).style(muted)),
                    )
                    .align_y(Center)
                    .wrap()
                    .vertical_spacing(4)
                    .into(),
            );
        }
        let (key, range) = self.paint.channel()?;
        let values = v.overlay.laps.first()?.channels.get(key)?;
        let known = || values.iter().copied().filter(|x| x.is_finite());
        let (lo, hi) = range.unwrap_or_else(|| {
            (
                known().fold(f64::INFINITY, f64::min),
                known().fold(f64::NEG_INFINITY, f64::max),
            )
        });
        if hi.partial_cmp(&lo) != Some(std::cmp::Ordering::Greater) {
            return None;
        }
        let unit = vr_lab::channels::info(key).unit;
        let ramp = (0..5).fold(row![].spacing(0), |r, i| {
            let c = palette::ramp(i as f32 / 4.0);
            r.push(
                container(Space::new().width(14).height(8)).style(move |_: &Theme| {
                    container::Style {
                        background: Some(c.into()),
                        ..Default::default()
                    }
                }),
            )
        });
        let n = |x: f64| text(format!("{x:.0}")).size(scale::NOTE).font(font::mono());
        Some(
            row![
                n(lo),
                ramp,
                n(hi),
                text(format!("{unit}（{}）", v.names.first()?))
                    .size(scale::NOTE)
                    .style(muted),
            ]
            .spacing(8)
            .align_y(Center)
            .into(),
        )
    }

    /// A channel's name in the window figures, with its unit.
    fn stat_label(&self, key: &str) -> String {
        if self.math.iter().any(|m| m.name == key) {
            return key.to_string();
        }
        let i = vr_lab::channels::info(key);
        // A unit the name already says (横 G) is not said twice.
        if i.unit.is_empty() || i.label.ends_with(i.unit) {
            i.label
        } else {
            format!("{} ({})", i.label, i.unit)
        }
    }

    /// The zoomed stretch, lap by lap: the time through it first, then
    /// each channel's mean (by time), lowest and highest.
    pub(super) fn window_panel<'a>(&'a self, v: &'a View) -> Element<'a, Message> {
        let colors = &v.colors;
        // A column a lap, the reference first: the laps side by side.
        let cell = |t: String, k: usize| {
            text(t)
                .size(scale::NOTE)
                .font(font::mono())
                .width(72)
                .align_x(iced::alignment::Horizontal::Right)
                .wrapping(iced::widget::text::Wrapping::None)
                .color(palette::lap(colors, k))
        };
        let laps = v.names.len();
        let heading = |t: String| text(t).size(scale::NOTE).style(muted);
        let mut names = row![].spacing(0);
        for (k, n) in v.names.iter().enumerate() {
            names = names.push(cell(n.clone(), k));
        }
        let scope = if self.zoomed() {
            format!("表示範囲 {:.0}〜{:.0} m", self.window.0, self.window.1)
        } else {
            "1 周全体".to_string()
        };
        let mut panel = column![row![heading(scope).width(Fill), names]].spacing(2);
        let times = self.window_times();
        let base = times.first().copied().flatten();
        let mut through = row![heading("タイム".into()).width(Fill)];
        for (k, t) in times.iter().enumerate() {
            through = through.push(cell(
                match (k, t, base) {
                    (0, Some(t), _) => fmt_lap(*t),
                    (_, Some(t), Some(b)) => signed(t - b),
                    _ => "--".into(),
                },
                k,
            ));
        }
        let how = "時間で重みをつけた平均。左右に振れる値（ハンドル角・横 G・ヨー）は大きさの平均";
        panel = panel.push(through).push(separator());
        // One lap: its mean, lowest and highest side by side, a column each.
        if laps == 1 {
            let col = |t: &str| {
                text(t.to_string())
                    .size(scale::NOTE)
                    .style(muted)
                    .width(56)
                    .align_x(iced::alignment::Horizontal::Right)
            };
            panel = panel.push(row![
                container(read_as("", how)).width(Fill),
                col("平均"),
                col("最小"),
                col("最大")
            ]);
            for (key, stats) in self.window_stats() {
                let Some(Some(s)) = stats.first() else {
                    continue;
                };
                let step = key == "gear";
                let num = |t: String| {
                    text(t)
                        .size(scale::NOTE)
                        .font(font::mono())
                        .width(56)
                        .align_x(iced::alignment::Horizontal::Right)
                        .wrapping(iced::widget::text::Wrapping::None)
                };
                panel = panel.push(row![
                    heading(self.stat_label(&key)).width(Fill),
                    num(if step {
                        String::new()
                    } else {
                        graph::short(s.mean)
                    }),
                    // A gear is whole.
                    num(if step {
                        format!("{:.0}", s.min)
                    } else {
                        short0(s.min)
                    })
                    .style(muted),
                    num(if step {
                        format!("{:.0}", s.max)
                    } else {
                        short0(s.max)
                    })
                    .style(muted),
                ]);
            }
            return panel.into();
        }
        panel = panel.push(read_as("平均 / 最小〜最大", how));
        for (key, stats) in self.window_stats() {
            let label = self.stat_label(&key);
            // A gear is a step, not a level: its mean says nothing.
            let step = key == "gear";
            let mut mean = row![heading(label).width(Fill)];
            let mut range = row![Space::new().width(Fill)];
            for (k, st) in stats.iter().enumerate().take(laps) {
                let (m, r) = match st {
                    Some(s) if step => (format!("{:.0}〜{:.0}", s.min, s.max), String::new()),
                    Some(s) => (
                        graph::short(s.mean),
                        // Thousands in k: the range fits under its mean.
                        if s.max.abs().max(s.min.abs()) >= 1000.0 {
                            format!("{:.1}〜{:.1}k", s.min / 1000.0, s.max / 1000.0)
                        } else {
                            format!("{}〜{}", short0(s.min), short0(s.max))
                        },
                    ),
                    None => ("--".into(), String::new()),
                };
                mean = mean.push(cell(m, k));
                range = range.push(
                    text(r)
                        .size(scale::NOTE)
                        .font(font::mono())
                        .width(72)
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

/// The strips of laps on one distance: the time behind the first (when
/// there are two laps or more), then each channel that has values.
pub(super) fn lap_strips<'a>(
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
            channel: None,
        });
    }
    for (k, key) in channels.iter().enumerate() {
        let info = vr_lab::channels::info(key);
        let series: Vec<&[f64]> = overlay
            .laps
            .iter()
            .map(|l| l.channels.get(key).map_or(&[][..], Vec::as_slice))
            .collect();
        if series.iter().all(|s| s.is_empty()) {
            continue;
        }
        let label = info.label;
        strips.push(Strip {
            label,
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
            channel: Some(k),
        });
    }
    strips
}

/// The laps of a panel in their colors, the reference marked.
pub(super) fn lap_legend<'a>(names: &'a [String], colors: &[Color]) -> Element<'a, Message> {
    // One lap has nothing to be read against: say where the others are.
    let alone = (names.len() == 1).then(|| {
        text("左で周を追加すると差を表示")
            .size(scale::NOTE)
            .style(muted)
    });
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
                .size(scale::NOTE)
                .font(font::mono())
                .color(palette::lap(colors, i)),
            )
        })
        .push(alone)
        .into()
}
