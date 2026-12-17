//! The AI: the dock beside the analysis, the full-width board, and the panels an answer is made of.

use super::*;
use iced::widget::{column, pane_grid};
use vr_lab::board::Ready;

impl App {
    /// The dashboard: the run at a glance in panels the user drags and
    /// sizes, and the AI adds to and moves.
    pub(super) fn dashboard(&self) -> Element<'_, Message> {
        let c = self.coach();
        let menu = Ready::ALL.iter().fold(shadcn_iced::menu::menu(), |m, r| {
            m.item(shadcn_iced::menu::item(r.title()).on_select(Message::AddPanel(*r)))
        });
        let add = shadcn_iced::dropdown_menu::dropdown_menu(
            button("パネルを追加")
                .icon(lucide::PLUS)
                .variant(Variant::Outline)
                .size(button::Size::Sm),
            menu,
        );
        let bar = row![
            add,
            tooltip(
                icon_button(lucide::UNDO_2)
                    .variant(Variant::Ghost)
                    .size(button::Size::IconSm)
                    .on_press_maybe(
                        (!c.busy && !c.before.is_empty()).then_some(Message::UndoBoard)
                    ),
                "元に戻す",
            ),
            Space::new().width(Fill),
            super::board::next_run(&c.board, &c.question).map(|t| {
                let todo = super::board::todo_text(&t);
                row![
                    lucide::FLAG.sized(14),
                    text(format!("次の走行: {todo}")).size(scale::BODY),
                    self.keep_target(todo),
                ]
                .spacing(8)
                .align_y(Center)
            }),
            Space::new().width(Fill),
            tooltip(
                lucide::INFO.sized(14).style(muted),
                "見出しをドラッグで移動、境目をドラッグで大きさを変更",
            ),
        ]
        .spacing(8)
        .align_y(Center);
        let grid: Element<'_, Message> = match &self.dash {
            None => self.board_empty(),
            Some(state) => pane_grid::PaneGrid::new(state, |_, id, _| {
                let Some(s) = c.board.surface(id) else {
                    return pane_grid::Content::new(Space::new());
                };
                self.pane(s)
            })
            .spacing(4)
            .min_size(80)
            .on_drag(Message::DashDrag)
            .on_resize(8, Message::DashResize)
            .into(),
        };
        column![
            container(bar).padding([2, 6]),
            self.targets_strip().map(|t| container(t).padding([0, 10])),
            container(grid)
                .padding(iced::Padding::new(4.0).top(0))
                .height(Fill),
        ]
        .into()
    }

    /// A press keeps the thing to try with the run: read against the
    /// next run of the car on the track.
    fn keep_target<'a>(&self, todo: String) -> Element<'a, Message> {
        if self.targets.contains(&todo) {
            return tooltip(
                lucide::BOOKMARK_CHECK.sized(14).style(muted),
                "課題に残しました。次の走行で結果を出します",
            )
            .into();
        }
        tooltip(
            icon_button(lucide::BOOKMARK_PLUS)
                .variant(Variant::Ghost)
                .size(button::Size::IconSm)
                .on_press_maybe(self.record.is_some().then_some(Message::KeepTarget(todo))),
            "課題に残す（次の走行で結果を出します）",
        )
        .into()
    }

    /// What was set to try last run and how it went, and what is set for
    /// the next: a line each, none when nothing was set.
    fn targets_strip<'a>(&self) -> Option<Element<'a, Message>> {
        let follow = self.follow_ups();
        if follow.is_empty() && self.targets.is_empty() {
            return None;
        }
        let label = |t: &str| text(t.to_string()).size(scale::NOTE).style(muted).width(72);
        // A line a kind, the items side by side: two lines at most.
        let mut lines = column![].spacing(2);
        // A press on a target: the graphs on its corner, on the lap
        // fastest there.
        let names = self.sheet.as_ref().map_or(&[][..], |s| &s.corner_names[..]);
        let to_corner = |k: Option<usize>| -> Option<Message> {
            let s = self.sheet.as_ref()?;
            let k = k?;
            let lap = s
                .rows
                .iter()
                .filter(|r| r.clean)
                .filter_map(|r| Some((r.lap, r.corners.get(k).copied().flatten()?)))
                .min_by(|a, b| a.1.total_cmp(&b.1))?
                .0;
            self.corner_stretch(s, lap, k, false)
        };
        let target = |t: &str| -> Element<'a, Message> {
            let shown = text(t.to_string()).size(scale::BODY);
            match to_corner(vr_lab::targets::corner_in(t, names)) {
                Some(m) => tooltip(
                    iced::widget::mouse_area(shown)
                        .interaction(iced::mouse::Interaction::Pointer)
                        .on_press(m),
                    "押すとそのコーナーをグラフで",
                )
                .into(),
                None => shown.into(),
            }
        };
        let mut before = row![].spacing(24).align_y(Center);
        for f in &follow {
            let mut r = row![target(&f.target)].spacing(8).align_y(Center);
            r = match (&f.corner, f.before_s.zip(f.now_s), f.verdict) {
                // Within the spread the change says nothing: no figure.
                (Some(c), _, Some(vr_lab::targets::Verdict::Same)) => r.push(
                    text(format!("{c} {}", vr_lab::targets::Verdict::Same.label()))
                        .size(scale::BODY)
                        .style(muted),
                ),
                (Some(c), Some((b, n)), Some(v)) => {
                    let d = n - b;
                    r.push(
                        text(format!(
                            "{c} {} s {}",
                            vr_lab::targets::signed(d),
                            v.label()
                        ))
                        .size(scale::BODY)
                        .color(crate::palette::gain(d)),
                    )
                }
                (Some(c), ..) => r.push(
                    text(format!("{c} の時間なし"))
                        .size(scale::BODY)
                        .style(muted),
                ),
                _ => r.push(
                    text("コーナーの名前がないので測れません")
                        .size(scale::BODY)
                        .style(muted),
                ),
            };
            // What the driver did there, then and now.
            if let Some(m) = &f.moved {
                r = r.push(text(m.clone()).size(scale::NOTE).style(muted));
            }
            before = before.push(r);
        }
        if !follow.is_empty() {
            lines =
                lines.push(row![label("前回の課題"), before.wrap().vertical_spacing(2)].spacing(8));
        }
        let mut next = row![].spacing(24).align_y(Center);
        for (k, t) in self.targets.iter().enumerate() {
            next = next.push(
                row![
                    target(t),
                    tooltip(
                        icon_button(lucide::X)
                            .variant(Variant::Ghost)
                            .size(button::Size::IconSm)
                            .on_press(Message::DropTarget(k)),
                        "課題から外す",
                    ),
                ]
                .spacing(2)
                .align_y(Center),
            );
        }
        if !self.targets.is_empty() {
            lines = lines.push(
                row![label("残した課題"), next.wrap().vertical_spacing(2)]
                    .spacing(8)
                    .align_y(Center),
            );
        }
        Some(lines.into())
    }

    /// One panel of the dashboard: its title to drag it by, the buttons
    /// to open or close it, and its body scrolling inside.
    fn pane<'a>(
        &'a self,
        s: &'a vr_lab::board::Surface,
    ) -> pane_grid::Content<'a, Message, Theme, iced::Renderer> {
        let title = s.title.clone().unwrap_or_else(|| s.id.clone());
        let head = row![
            lucide::GRIP_VERTICAL.sized(12).style(muted),
            scale::head(title),
        ]
        .spacing(4)
        .align_y(Center);
        // Which laps and stretch an answer is about, under its title.
        let scope = self.card_scope(s);
        let open = super::board::focus_of(s).map(|_| {
            tooltip(
                icon_button(lucide::CHART_LINE)
                    .variant(Variant::Ghost)
                    .size(button::Size::IconSm)
                    .on_press(Message::OpenInGraphs(s.id.clone())),
                "グラフで開く",
            )
        });
        let controls = row![
            open,
            tooltip(
                icon_button(lucide::X)
                    .variant(Variant::Ghost)
                    .size(button::Size::IconSm)
                    .on_press(Message::ClosePanel(s.id.clone())),
                "外す",
            )
        ]
        .align_y(Center);
        let body = iced::widget::responsive(move |size| {
            let inner: Element<'a, Message> = if s.components.contains_key("root") {
                self.part(s, "root", 0, size)
            } else {
                text("組み立て中…").size(scale::BODY).style(muted).into()
            };
            let inner = column![]
                .push(
                    scope
                        .clone()
                        .map(|t| text(t).size(scale::NOTE).style(muted)),
                )
                .push(inner)
                .spacing(8);
            scroll_area(container(inner).padding(iced::Padding::new(8.0).top(2)))
                .height(Fill)
                .into()
        });
        pane_grid::Content::new(body)
            .title_bar(
                pane_grid::TitleBar::new(head)
                    .controls(pane_grid::Controls::new(controls))
                    .padding([0, 4]),
            )
            .style(|theme: &Theme| {
                let t = shadcn_iced::tokens(theme).palette;
                container::Style {
                    background: Some(t.card.into()),
                    border: iced::border::rounded(4).color(t.border).width(1),
                    ..Default::default()
                }
            })
    }

    /// The board before the first answer: what it does, and questions to
    /// start from.
    pub(super) fn board_empty(&self) -> Element<'_, Message> {
        let list = self
            .suggestions()
            .into_iter()
            .fold(column![].spacing(8).max_width(560), |l, q| {
                l.push(suggestion(q))
            });
        container(list).center(Fill).into()
    }

    /// The input's hint: empty, Enter asks about the stretch zoomed on.
    pub(super) fn ask_hint(&self) -> &'static str {
        if self.selection_question().is_some() {
            "この区間について聞く…"
        } else {
            "この画面について聞く…"
        }
    }

    pub(super) fn ai_input<'a>(&'a self, hint: &'a str) -> Element<'a, Message> {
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
    pub(super) fn dock(&self) -> Element<'_, Message> {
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
            scale::title("AI"),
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
                lucide::LAYOUT_DASHBOARD,
                "ダッシュボードで見る",
                (self.mode != Mode::Board).then_some(Message::Mode(Mode::Board))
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
        // On the dashboard its bar already says it.
        if let Some(todo) =
            super::board::next_run(&c.board, &c.question).filter(|_| self.mode != Mode::Board)
        {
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
                    .size(scale::NOTE)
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
        // Panels put there by hand are no answer: before the first question,
        // questions to start from.
        let answered = c.board.surfaces.iter().any(|s| s.question.is_some());
        let thread: Element<'_, Message> = if !answered && c.log.is_empty() {
            self.dock_empty()
        } else {
            // Earlier answers fold to a line each; the last question's
            // answer follows it in full, its words before its panels, as
            // in a conversation.
            let last = |s: &&vr_lab::board::Surface| {
                s.question.as_deref() == Some(c.question.as_str()) && !c.question.is_empty()
            };
            let mut items: Vec<Element<'_, Message>> = Vec::new();
            // Only answers: the panels put on the dashboard by hand were
            // asked by nobody.
            for s in c
                .board
                .surfaces
                .iter()
                .filter(|s| s.question.is_some() && !last(s))
            {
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
                                    container(text(w.clone()).size(scale::NOTE).style(muted))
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
                    .size(scale::BODY)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
                items.push(if *who == Who::Note {
                    words.style(muted).into()
                } else {
                    words.into()
                });
            }
            // On the dashboard the answer's panels are beside the chat: a
            // line each here, not the same panel twice.
            for s in c.board.surfaces.iter().filter(last) {
                if self.mode == Mode::Board && !c.unfolded.contains(&s.id) {
                    items.push(folded(s));
                } else {
                    items.push(self.surface_card(s));
                }
            }
            if c.busy {
                // Plain words; the command it runs is one hover away.
                let busy = row![
                    spinner(),
                    text(match c.tool {
                        Some(_) => "データを確かめています…",
                        None => "パネルを組み立てています…",
                    })
                    .size(scale::NOTE)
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
    pub(super) fn dock_empty(&self) -> Element<'_, Message> {
        // Few, so they are read: the stretch first, then what the tab is for.
        let list = self
            .suggestions()
            .into_iter()
            .fold(column![].spacing(8), |l, q| l.push(suggestion(q)));
        scroll_area(container(list).padding(12)).height(Fill).into()
    }

    /// One answer on the board: its title, the question, and its parts.
    pub(super) fn surface_card<'a>(
        &'a self,
        s: &'a vr_lab::board::Surface,
    ) -> Element<'a, Message> {
        let mut head = column![].spacing(2).width(Fill);
        if let Some(t) = &s.title {
            head = head.push(scale::title(t.clone()));
        }
        // Which laps and stretch it is about: an answer may be on another
        // corner than the one on screen now.
        // A line under the title, not a row of chips.
        if let Some(scope) = self.card_scope(s) {
            head = head.push(text(scope).size(scale::NOTE).style(muted));
        }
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
        // Every chart, table and number a panel draws is worked out by the
        // studio from the laps: said once, here, not under each part. An
        // answer's own number with no source has its own mark.
        let checked = tooltip(
            container(lucide::BADGE_CHECK.sized(14).style(muted)).padding([6, 6]),
            "グラフ・表・数は画面がデータから計算した値。AI が書いた出典のない数には ? が付きます",
        );
        let top = row![
            fold,
            head,
            checked,
            open,
            icon_button(lucide::X)
                .variant(Variant::Ghost)
                .size(button::Size::IconSm)
                .on_press(Message::ClosePanel(s.id.clone())),
        ]
        .align_y(iced::Alignment::Start);
        let body: Element<'a, Message> = if s.components.contains_key("root") {
            self.part(s, "root", 0, iced::Size::new(0.0, 0.0))
        } else {
            text("組み立て中…").size(scale::BODY).style(muted).into()
        };
        container(column![top, body].spacing(8))
            .padding(12)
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
    pub(super) fn part<'a>(
        &'a self,
        s: &'a vr_lab::board::Surface,
        id: &str,
        depth: usize,
        room: iced::Size,
    ) -> Element<'a, Message> {
        use vr_lab::board::Node;
        let narrow = room.width < 560.0;
        // A chart that is the whole panel takes the panel's height; one
        // among others keeps its own.
        let tall = move |own: f32, around: f32| {
            if depth == 0 && room.height > 0.0 {
                (room.height - around).max(own)
            } else {
                own
            }
        };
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
                        .size(scale::NOTE)
                        .style(muted)
                        .into(),
                    (None, None) => {
                        container(text("周を読み込み中…").size(scale::NOTE).style(muted))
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
                    .push((!fact.is_empty()).then(|| text(fact).size(scale::BODY)))
                    .push(guess.map(|g| {
                        tooltip(
                            row![
                                lucide::CIRCLE_HELP.sized(12).style(muted),
                                text(g)
                                    .size(scale::BODY)
                                    .style(muted)
                                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
                            ]
                            .spacing(8),
                            "AI の推測。データでは確かめていません",
                        )
                    }))
                    .spacing(4)
                    .into()
            }
            Node::Text { text: t, variant } => {
                let words = text(s.text(t));
                match variant.as_deref() {
                    Some("h2") => words.size(scale::TITLE).font(font::semibold()).into(),
                    Some("caption") => words.size(scale::NOTE).style(muted).into(),
                    _ => words.size(scale::BODY).into(),
                }
            }
            // Beside the analysis, or beside the log, a row of numbers or
            // charts has no room:
            // its parts go one under the other. Buttons stay side by side
            // and wrap.
            Node::Row { children }
                if narrow
                    && children
                        .iter()
                        .any(|c| !matches!(s.components.get(c), Some(Node::Button { .. }))) =>
            {
                children
                    .iter()
                    .fold(column![].spacing(8), |col, c| {
                        col.push(self.part(s, c, depth + 1, room))
                    })
                    .into()
            }
            Node::Row { children } if narrow => children
                .iter()
                .fold(row![].spacing(8), |r, c| {
                    r.push(self.part(s, c, depth + 1, room))
                })
                .wrap()
                .into(),
            Node::Row { children } => children
                .iter()
                .fold(row![].spacing(12), |r, c| {
                    r.push(container(self.part(s, c, depth + 1, room)).width(Fill))
                })
                .into(),
            Node::Column { children } => children
                .iter()
                .fold(column![].spacing(8), |col, c| {
                    col.push(self.part(s, c, depth + 1, room))
                })
                .into(),
            Node::Card { child } => container(self.part(s, child, depth + 1, room))
                .padding(12)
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
                // One thing to try is pinned at the top, the newest one or
                // the last question's: it is not said again here.
                let pinned = super::board::next_run(&self.coach().board, &self.coach().question);
                if pinned.as_deref() == Some(said.as_str()) {
                    return Space::new().into();
                }
                // Inside the answer's own card: a line with its mark, not a
                // second box. An older thing to try is only a quiet line.
                let warning = tone.as_deref() == Some("warning");
                let (icon, body) = if warning {
                    (lucide::TRIANGLE_ALERT.sized(16), said)
                } else {
                    (
                        lucide::FLAG.sized(16).style(muted),
                        super::board::todo_text(&said),
                    )
                };
                let body = text(body)
                    .size(scale::BODY)
                    .width(Fill)
                    .wrapping(iced::widget::text::Wrapping::WordOrGlyph);
                row![
                    icon,
                    if warning {
                        body.font(font::semibold())
                    } else {
                        body.style(muted)
                    },
                ]
                .spacing(8)
                .into()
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
                    .size(scale::FIGURE)
                    .font(font::semibold());
                let mut col = column![
                    text(s.text(label)).size(scale::NOTE).style(muted),
                    if source.is_some() {
                        value
                    } else {
                        value.style(muted)
                    }
                ]
                .spacing(2);
                if let Some(d) = delta {
                    let color = match tone.as_deref() {
                        Some("good") => Some(palette::gain(-1.0)),
                        Some("bad") => Some(palette::gain(1.0)),
                        _ => None,
                    };
                    col = col.push(text(s.text(d)).size(scale::BODY).color_maybe(color));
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
                let head = columns.iter().fold(row![].spacing(8), |r, c| {
                    r.push(text(c.clone()).size(scale::NOTE).style(muted).width(Fill))
                });
                let mut t = column![head].spacing(4);
                for cells in s.cells(rows) {
                    t = t.push(cells.into_iter().fold(row![].spacing(8), |r, c| {
                        r.push(text(c).size(scale::BODY).font(font::mono()).width(Fill))
                    }));
                }
                if let Some(src) = source {
                    t = t.push(provenance(src));
                }
                t.into()
            }
            Node::LapGraph { channels, .. } => lap_panel(&|p: &'a LapPanel| {
                // The answer's strips stay: none is taken off here.
                let strips: Vec<_> = lap_strips(&p.overlay, &p.delta, channels)
                    .into_iter()
                    .map(|s| Strip { channel: None, ..s })
                    .collect();
                let n = strips.len().max(1) as f32;
                let pid = pid.clone();
                let graph = Graph {
                    grid: &p.overlay.grid,
                    colors: &p.colors,
                    names: &p.names,
                    strips,
                    window: p.window,
                    cursor: p.cursor,
                    marks: &[],
                    events: &[],
                    focus: None,
                    notes: Vec::new(),
                    cache: &p.cache,
                    on: Box::new(move |i| Message::BoardGraph(pid.clone(), i)),
                    time: None,
                };
                column![
                    lap_legend(&p.names, &p.colors),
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
                    lap_legend(&p.names, &p.colors),
                    canvas::Canvas::new(Scatter {
                        series: p.points(x, y),
                        colors: &p.colors,
                        x: (ix.label, ix.unit),
                        y: (iy.label, iy.unit),
                        same_scale: same,
                        joined: 0,
                        from_zero: false,
                        band: None,
                        span: None,
                        dashed: 0..0,
                        ends: &[],
                        starts: Vec::new(),
                        marks: Vec::new(),
                        rules: Vec::new(),
                        cache: &p.cache,
                    })
                    .width(Fill)
                    .height(tall(if narrow { 240.0 } else { 320.0 }, 60.0)),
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
                    color: palette::LAPS[1],
                    labels: &[],
                    stretches: std::borrow::Cow::Borrowed(&[]),
                    stretch_width: 3.0,
                    notes: Default::default(),
                    cache: &p.cache,
                    on_pick: Box::new(move |m| {
                        Message::BoardGraph(pid.clone(), Interaction::Hover(Some(m)))
                    }),
                })
                .width(Fill)
                // Beside the analysis the main map is a click away: a
                // small one is enough to say where.
                .height(tall(if narrow { 180.0 } else { 260.0 }, 40.0))
                .into()
            }),
            Node::CornerTable { .. } => lap_panel(&|p: &'a LapPanel| {
                let mut head =
                    row![text("コーナー").size(scale::NOTE).style(muted).width(90)].spacing(8);
                for n in p.names.iter().skip(1) {
                    head = head.push(
                        text(format!("{n}（+ 遅い）"))
                            .size(scale::NOTE)
                            .style(muted)
                            .width(Fill),
                    );
                }
                let mut rows: Vec<&vr_lab::compare::SegmentRow> = p.rows.iter().collect();
                let loss = |r: &vr_lab::compare::SegmentRow| {
                    r.laps.iter().skip(1).map(|l| l.delta_s).fold(0.0, f64::max)
                };
                rows.sort_by(|a, b| loss(b).total_cmp(&loss(a)));
                let mut t = column![head].spacing(4);
                for r in rows.into_iter().take(8) {
                    let mut line =
                        row![text(r.segment.name.clone()).size(scale::BODY).width(90)].spacing(8);
                    for l in r.laps.iter().skip(1) {
                        line = line.push(
                            text(signed(l.delta_s))
                                .size(scale::BODY)
                                .font(font::mono())
                                .color(palette::gain(l.delta_s))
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
                column![t, verified("ロスの大きい 8 区間".into())]
                    .spacing(8)
                    .into()
            }),
            Node::BrakeStop { corner, .. } => lap_panel(&|p: &'a LapPanel| {
                let Some(i) = super::pick_stop(&p.brakes, &p.rows, corner.as_deref()) else {
                    return text("ブレーキを踏んだ所がありません")
                        .size(scale::NOTE)
                        .style(muted)
                        .into();
                };
                let (z, plot) = &p.brakes[i];
                // Asked for a corner it cannot find: says so, shows the worst.
                let missing = corner.as_deref().filter(|c| *c != z.corner).map(|c| {
                    text(format!(
                        "{c} のブレーキは見つかりません。ロスの大きい所を出しています"
                    ))
                    .size(scale::NOTE)
                    .style(muted)
                });
                let head = row![
                    scale::head(z.corner.clone()),
                    text(corner_head(z, &p.rows, &p.names))
                        .size(scale::NOTE)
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
                .spacing(8)
                .align_y(Center);
                column![
                    head,
                    lap_legend(&p.names, &p.colors),
                    // The plot is of the stop alone: the pointer does not
                    // move the board's, which is on distance.
                    stop_graph(
                        plot,
                        (&p.names, &p.colors),
                        None,
                        &p.cache,
                        Box::new(|_| Message::BrakeGraph(Interaction::Reset)),
                        if narrow { 180.0 } else { 240.0 },
                        (BRAKE_STRIPS, false),
                    ),
                    stop_losses(z, &p.names),
                    stop_advice(z, &p.names, &p.colors, None),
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
                        .size(scale::NOTE)
                        .style(muted)
                        .into();
                };
                let (e, plot) = &p.exits[i];
                let missing = corner.as_deref().filter(|c| *c != e.corner).map(|c| {
                    text(format!(
                        "{c} の立ち上がりは見つかりません。ロスの大きい所を出しています"
                    ))
                    .size(scale::NOTE)
                    .style(muted)
                });
                let head = row![
                    scale::head(format!("{} 立ち上がり", e.corner)),
                    text(format!("{:.0}〜{:.0} m", e.from_m, e.to_m))
                        .size(scale::NOTE)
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
                .spacing(8)
                .align_y(Center);
                column![
                    head,
                    lap_legend(&p.names, &p.colors),
                    stop_graph(
                        plot,
                        (&p.names, &p.colors),
                        None,
                        &p.cache,
                        Box::new(|_| Message::BrakeGraph(Interaction::Reset)),
                        if narrow { 180.0 } else { 240.0 },
                        (EXIT_STRIPS, false),
                    ),
                    exit_losses(e, &p.names),
                    exit_advice(e, &p.names, &p.colors, None),
                ]
                .push(missing)
                .spacing(8)
                .into()
            }),
            Node::CornerLine { corner, .. } => lap_panel(&|p: &'a LapPanel| {
                let Some(i) = super::pick_stop(&p.brakes, &p.rows, corner.as_deref()) else {
                    return text("コーナーが見つかりません")
                        .size(scale::NOTE)
                        .style(muted)
                        .into();
                };
                let z = &p.brakes[i].0;
                let Some(c) = super::line_of(z, &p.lines) else {
                    return text("ヨーレートと速度がそろわず、ラインはわかりません")
                        .size(scale::NOTE)
                        .style(muted)
                        .into();
                };
                let missing = corner.as_deref().filter(|c| *c != z.corner).map(|c| {
                    text(format!(
                        "{c} は見つかりません。ロスの大きいコーナーを出しています"
                    ))
                    .size(scale::NOTE)
                    .style(muted)
                });
                let head = row![
                    scale::head(format!("{} ライン", c.corner)),
                    text(format!("{:.0}〜{:.0} m", c.from_m, c.to_m))
                        .size(scale::NOTE)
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
                .spacing(8)
                .align_y(Center);
                let side = narrow;
                let pictures: Element<'a, Message> = if side {
                    column![
                        line_map(c, &p.colors, 180.0),
                        line_offsets(c, &p.colors, 110.0)
                    ]
                    .spacing(8)
                    .into()
                } else {
                    row![
                        container(line_map(c, &p.colors, 220.0))
                            .width(iced::Length::FillPortion(2)),
                        container(line_offsets(c, &p.colors, 220.0))
                            .width(iced::Length::FillPortion(3)),
                    ]
                    .spacing(12)
                    .into()
                };
                column![
                    head,
                    lap_legend(&p.names, &p.colors),
                    pictures,
                    line_table(c, &p.names, &p.colors),
                ]
                .push(missing)
                .spacing(8)
                .into()
            }),
            Node::Platform { .. } => lap_panel(&|p: &'a LapPanel| {
                column![platform_body(p.platform.as_ref(), &p.names, narrow),]
                    .spacing(8)
                    .into()
            }),
            Node::Shifts { .. } => {
                lap_panel(&|p: &'a LapPanel| shifts_body(p.gearing.as_ref(), &p.names, false))
            }
            Node::TyreWindow { .. } => {
                lap_panel(&|p: &'a LapPanel| tyre_body(&p.tyres, room.width >= 760.0))
            }
            Node::Understeer { .. } => lap_panel(&|p: &'a LapPanel| {
                column![balance_body(p.balance.as_ref(), narrow),]
                    .spacing(8)
                    .into()
            }),
            Node::BrakeBalance { .. } => lap_panel(&|p: &'a LapPanel| {
                let zones: Vec<vr_lab::brake::Zone> =
                    p.brakes.iter().map(|(z, _)| z.clone()).collect();
                let bias = vr_lab::brake::setup_bias(&self.setup_rows());
                column![bias_body(
                    vr_lab::brake::try_bias(&zones, bias),
                    bias,
                    narrow
                ),]
                .spacing(8)
                .into()
            }),
            Node::Measure {
                label,
                window: (a, b),
                ..
            } => lap_panel(&|p: &'a LapPanel| {
                let mut col =
                    column![text(s.text(label)).size(scale::NOTE).style(muted)].spacing(4);
                for (i, m) in super::board::measured(node, p).into_iter().enumerate() {
                    let swatch = palette::lap(&p.colors, i);
                    let mut line = row![
                        text(m.name).size(scale::BODY).color(swatch).width(30),
                        text(m.value)
                            .size(scale::TITLE)
                            .font(font::mono())
                            .wrapping(iced::widget::text::Wrapping::None),
                    ]
                    .spacing(8)
                    .align_y(Center);
                    if let Some((d, gain)) = m.against {
                        line = line.push(
                            text(d)
                                .size(scale::NOTE)
                                .font(font::mono())
                                .color_maybe(gain.map(palette::gain))
                                .wrapping(iced::widget::text::Wrapping::None),
                        );
                    }
                    col = col.push(line);
                }
                // The stretch only when it is not the card's own, which
                // its badge already says.
                let w = (a.min(*b), a.max(*b));
                let own = super::board::focus_of(s).is_some_and(|(_, f)| f == w);
                col.push((!own).then(|| verified(format!("{:.0}〜{:.0} m", w.0, w.1))))
                    .into()
            }),
            Node::Histogram { channel, .. } => lap_panel(&|p: &'a LapPanel| {
                let Some((labels, shares)) = super::board::bands(node, p) else {
                    return text(format!("{channel} がありません"))
                        .size(scale::NOTE)
                        .style(muted)
                        .into();
                };
                let info = vr_lab::channels::info(channel);
                // Laps alike: one set of bars, and that they are alike.
                let same = super::board::alike(&shares);
                let shares = if same { shares[..1].to_vec() } else { shares };
                let mut t = column![
                    lap_legend(&p.names, &p.colors),
                    text(format!(
                        "{}（{}）ごとの時間の割合{}",
                        info.label,
                        info.unit,
                        if super::board::pedal(channel) {
                            "（踏んでいる間）"
                        } else {
                            ""
                        }
                    ))
                    .size(scale::NOTE)
                    .style(muted),
                ]
                .spacing(4);
                for (k, label) in labels.into_iter().enumerate() {
                    let mut bars = column![].spacing(2).width(Fill);
                    for (i, lap) in shares.iter().enumerate() {
                        let share = lap.get(k).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                        let color = palette::lap(&p.colors, i);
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
                                    .size(scale::NOTE)
                                    .font(font::mono())
                                    .width(40)
                                    .align_x(iced::alignment::Horizontal::Right),
                            ]
                            .spacing(8)
                            .align_y(Center),
                        );
                    }
                    t = t.push(
                        row![
                            text(label).size(scale::NOTE).font(font::mono()).width(80),
                            bars
                        ]
                        .spacing(8)
                        .align_y(Center),
                    );
                }
                t.push(same.then(|| {
                    text(format!("{} 周とも差は 1 % 未満", p.names.len()))
                        .size(scale::NOTE)
                        .style(muted)
                }))
                .into()
            }),
            Node::SetupDiff { .. } => {
                let rows = super::board::setup_shown(node, self.setup_rows());
                if rows.is_empty() {
                    return text(if self.previous.is_none() {
                        "比べる前回の走行がありません"
                    } else {
                        "前回からセットアップは変わっていません"
                    })
                    .size(scale::BODY)
                    .style(muted)
                    .into();
                }
                let mut t = column![].spacing(4);
                for r in rows {
                    let mut line = row![
                        // `リア ウイング角`: where on the car, then what,
                        // the where left out when the what says it.
                        text({
                            let what = vr_lab::setup::label(&r.name);
                            let at = r
                                .group
                                .rsplit('/')
                                .next()
                                .map(vr_lab::setup::label)
                                .unwrap_or_default();
                            if what.contains(&*at) {
                                what.to_string()
                            } else {
                                format!("{at} {what}")
                            }
                        })
                        .size(scale::BODY)
                        .width(Fill),
                    ]
                    .spacing(8)
                    .align_y(Center);
                    if let Some(b) = r.before {
                        line = line.push(
                            text(units(&b))
                                .size(scale::BODY)
                                .font(font::mono())
                                .style(muted),
                        );
                        line = line.push(text("→").size(scale::BODY).style(muted));
                    }
                    line = line.push(text(units(&r.value)).size(scale::BODY).font(font::mono()));
                    if let Some(d) = r.delta {
                        line = line.push(
                            text(units(&d))
                                .size(scale::NOTE)
                                .font(font::mono())
                                .color(crate::palette::MARK)
                                .width(70)
                                .align_x(iced::alignment::Horizontal::Right),
                        );
                    }
                    t = t.push(line);
                }
                t.push(verified("前回の記録と比較".into())).into()
            }
            Node::LossMap { .. } => {
                let by_loss = self.by_loss;
                let map_h = tall(if narrow { 180.0 } else { 440.0 }, 70.0);
                lap_panel(&move |p: &'a LapPanel| loss_map(p, room.width, by_loss, map_h))
            }
            Node::LapTimes {} => match (&self.sheet, self.coach().trends.get(&pid)) {
                (Some(sheet), Some(cache)) => {
                    match lap_times_chart(sheet, cache, tall(200.0, 70.0)) {
                        Some(c) => column![lap_times_legend(sheet), c].spacing(8).into(),
                        None => Space::new().into(),
                    }
                }
                _ => text("ランシートを作成中…")
                    .size(scale::NOTE)
                    .style(muted)
                    .into(),
            },
        }
    }
}

/// Where the time goes over the run: a stretch a row, the costliest first,
/// a lap a column; the redder, the more lost against the quickest lap
/// through it. The mean on the left says what fixing it is worth a lap.
/// The stretches the loss map lists by loss before the rest fold into a line.
const LOSS_ROWS: usize = 8;

fn loss_map(p: &LapPanel, width: f32, by_loss: bool, map_h: f32) -> Element<'_, Message> {
    let narrow = width < 560.0;
    // A column a lap where they all fit; else the slowest lap of each
    // stretch in one.
    let table_w = if narrow { width } else { width * 0.6 };
    let matrix = (table_w - 220.0) / 50.0 >= p.names.len() as f32;
    let mut rows = vr_lab::compare::losses(&p.rows);
    // In the order of the track, as the graphs' stretch list can be.
    if !by_loss {
        rows.sort_by(|a, b| a.segment.from_m.total_cmp(&b.segment.from_m));
    }
    let worst = rows
        .iter()
        .flat_map(|r| r.laps.iter().copied())
        .fold(0.0, f64::max)
        .max(0.05);
    let total: f64 = rows.iter().map(|r| r.mean_s).sum();
    // The quickest and the slowest lap through a stretch, in the graphs.
    let open = |r: &vr_lab::compare::Loss| {
        Message::ShowStretch(
            pair(&r.laps)
                .into_iter()
                .filter_map(|i| p.keys.get(i).cloned())
                .collect(),
            (r.segment.from_m, r.segment.to_m),
        )
    };
    // Why the slowest lap lost there against the quickest, as the stretch
    // list of the graphs says it: on hover of the name.
    let why = |r: &vr_lab::compare::Loss| {
        let [quick, slow] = pair(&r.laps)[..] else {
            return None;
        };
        let x = p.rows.iter().find(|x| x.segment.name == r.segment.name)?;
        Some(format!(
            "{} {:+.3} s: {}",
            p.names.get(slow)?,
            r.laps[slow],
            vr_lab::coach::how(x.laps.get(slow)?, x.laps.get(quick)?)
        ))
    };
    let cell = |v: f64| {
        let t = (v / worst).clamp(0.0, 1.0) as f32;
        container(
            text(if v >= 0.0005 {
                format!("{v:.3}")
            } else {
                "—".into()
            })
            .size(scale::NOTE)
            .font(font::mono()),
        )
        .center_x(48)
        .padding([2, 0])
        .style(move |_: &Theme| container::Style {
            background: (t > 0.0).then(|| {
                Color {
                    a: 0.08 + 0.72 * t,
                    ..palette::LOSS
                }
                .into()
            }),
            border: iced::border::rounded(2),
            ..Default::default()
        })
    };
    let names = if narrow { 64 } else { 96 };
    let mean_w = 80;
    // Two laps make no spread worth reading: the column waits for a third.
    let spread = p.names.len() >= 3;
    let mut head = row![
        container(sort_button(by_loss)).width(names),
        text("平均ロス s")
            .size(scale::NOTE)
            .style(muted)
            .width(mean_w),
    ]
    .spacing(8)
    .align_y(Center)
    .push(spread.then(|| {
        tooltip(
            text("ばらつき")
                .size(scale::NOTE)
                .style(muted)
                .width(48)
                .align_x(iced::alignment::Horizontal::Right),
            "その区間のタイムのばらつき（標準偏差 σ）。平均ロスがこれより小さい区間は灰色: 誤差の内",
        )
    }));
    if matrix {
        for n in &p.names {
            head =
                head.push(container(text(n.clone()).size(scale::NOTE).style(muted)).center_x(48));
        }
    } else {
        head = head.push(tooltip(
            text("一番遅い周").size(scale::NOTE).style(muted),
            format!(
                "{} 周のうち、各区間で一番時間を失った周と、その区間の最速の周との差",
                p.names.len()
            ),
        ));
    }
    let biggest = rows.iter().map(|r| r.mean_s).fold(0.0, f64::max).max(0.001);
    let mut grid = column![head].spacing(2);
    // By loss, the stretches past the first few cost little each: one line
    // for them, every stretch in the order of the track.
    let shown = if by_loss { LOSS_ROWS } else { rows.len() };
    for r in rows.iter().take(shown) {
        let share = (r.mean_s / biggest) as f32;
        let bar = row![
            container(Space::new().width(Fill).height(6))
                .width(iced::Length::FillPortion(
                    (share * 100.0).round().max(1.0) as u16
                ))
                .style(|_: &Theme| container::Style {
                    background: Some(palette::LOSS.into()),
                    border: iced::border::rounded(2),
                    ..Default::default()
                }),
            Space::new().width(iced::Length::FillPortion(
                ((1.0 - share) * 100.0).round() as u16 + 1
            )),
        ]
        .width(36)
        .align_y(Center);
        let mut line = row![
            tooltip(
                iced::widget::mouse_area(
                    text(r.segment.name.clone())
                        .size(scale::NOTE)
                        .wrapping(iced::widget::text::Wrapping::None)
                        .width(names),
                )
                .interaction(iced::mouse::Interaction::Pointer)
                .on_press(open(r)),
                match why(r) {
                    Some(w) if r.mean_s >= 0.0005 => format!("{w}\nクリックで最速の周と比べる"),
                    _ => "クリックで最速の周と一番遅い周を比べる".to_string(),
                },
            ),
            row![
                bar,
                text(format!("{:.3}", r.mean_s))
                    .size(scale::NOTE)
                    .font(font::mono())
                    .style(if spread && r.mean_s < r.spread_s {
                        muted
                    } else {
                        text::default
                    }),
            ]
            .spacing(8)
            .align_y(Center)
            .width(mean_w),
        ]
        .push(spread.then(|| {
            text(format!("{:.3}", r.spread_s))
                .size(scale::NOTE)
                .font(font::mono())
                .style(muted)
                .width(48)
                .align_x(iced::alignment::Horizontal::Right)
        }))
        .spacing(8)
        .align_y(Center);
        if matrix {
            for v in &r.laps {
                line = line.push(cell(*v));
            }
        } else if let Some((slow, v)) = r
            .laps
            .iter()
            .copied()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(&b.1))
        {
            line = line.push(
                row![
                    text(p.names.get(slow).cloned().unwrap_or_default())
                        .size(scale::NOTE)
                        .font(font::mono())
                        .style(muted)
                        .width(26),
                    cell(v),
                ]
                .spacing(4)
                .align_y(Center),
            );
        }
        grid = grid.push(line);
    }
    if let Some(rest) = rows.get(shown..).filter(|r| !r.is_empty()) {
        let sum: f64 = rest.iter().map(|r| r.mean_s).sum();
        grid = grid.push(tooltip(
            iced::widget::mouse_area(
                text(format!("残り {} 区間 計 {sum:.3} s", rest.len()))
                    .size(scale::NOTE)
                    .style(muted),
            )
            .interaction(iced::mouse::Interaction::Pointer)
            .on_press(Message::ByLoss(false)),
            "クリックでコース順に全部",
        ));
    }
    let headline = row![
        text(format!("理論まで（平均の周） {total:+.3} s"))
            .size(scale::BODY)
            .font(font::semibold()),
        tooltip(
            lucide::INFO.sized(12).style(muted),
            format!(
                "有効周 {} 周。各区間で一番速かった周との差。— がその区間の最速。平均の大きい順",
                p.names.len()
            ),
        ),
    ]
    .spacing(8)
    .align_y(Center);
    // Where on the track: the stretches in the red of their cost; a click
    // opens the one under it.
    let map = canvas::Canvas::new(Map {
        line: &p.line,
        window: (0.0, p.length),
        cursor: p.cursor,
        color: palette::EVEN,
        labels: &p.labels,
        stretches: std::borrow::Cow::Borrowed(&p.heat),
        stretch_width: 3.0,
        notes: Default::default(),
        cache: &p.cache,
        on_pick: Box::new(move |m| {
            let at = rows
                .iter()
                .find(|r| m >= r.segment.from_m && m <= r.segment.to_m);
            match at {
                Some(r) => open(r),
                None => {
                    Message::BoardGraph((String::new(), String::new()), Interaction::Hover(Some(m)))
                }
            }
        }),
    })
    .width(Fill);
    // A long run's lap columns scroll sideways rather than run past the
    // panel's edge.
    let grid = shadcn_iced::scroll_area::horizontal_scroll_area(grid.padding(iced::Padding {
        bottom: 10.0,
        ..Default::default()
    }));
    if narrow {
        column![headline, map.height(180), grid.width(Fill)]
            .spacing(8)
            .into()
    } else {
        // Wide: the table on the left as tall as it is, where on the track
        // beside it.
        row![
            grid.width(if matrix {
                iced::Length::Shrink
            } else {
                iced::Length::FillPortion(3)
            }),
            column![headline, map.height(map_h)]
                .spacing(8)
                .width(iced::Length::FillPortion(2))
        ]
        .spacing(16)
        .into()
    }
}

/// The quickest lap through a stretch and the one that lost most there,
/// as indices of the laps: what to lay one on the other.
fn pair(losses: &[f64]) -> Vec<usize> {
    let by = |better: fn(f64, f64) -> bool| {
        (0..losses.len()).reduce(|m, i| if better(losses[i], losses[m]) { i } else { m })
    };
    let (quick, slow) = (by(|a, b| a < b), by(|a, b| a > b));
    match (quick, slow) {
        (Some(q), Some(s)) if q != s => vec![q, s],
        (Some(q), _) => vec![q],
        _ => Vec::new(),
    }
}

/// An earlier answer beside the analysis, folded to its title.
pub(super) fn folded(s: &vr_lab::board::Surface) -> Element<'_, Message> {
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
pub(super) fn next_run<'a>(said: &str) -> Element<'a, Message> {
    alert("次の走行")
        .icon(lucide::FLAG)
        .description_element(
            text(super::board::todo_text(said))
                .size(scale::BODY)
                .width(Fill)
                .wrapping(iced::widget::text::Wrapping::WordOrGlyph),
        )
        .into()
}

/// A question to start from: pressed, it is asked.
pub(super) fn suggestion<'a>(q: String) -> Element<'a, Message> {
    shadcn_iced::item::item(q.clone())
        .variant(shadcn_iced::item::Variant::Outline)
        .size(shadcn_iced::item::Size::Sm)
        .on_press(Message::AskAbout(q))
        .into()
}

/// A question asked, on the right as in a conversation.
pub(super) fn asked(q: &str) -> Element<'_, Message> {
    column![
        container(
            text(q)
                .size(scale::BODY)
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
pub(super) const DOCK_WIDTH: f32 = 400.0;

/// Where the numbers come from, under them.
pub(super) fn provenance(source: &str) -> Element<'_, Message> {
    tooltip(
        row![
            lucide::TERMINAL.sized(12).style(muted),
            text("出典").size(scale::NOTE).style(muted),
        ]
        .spacing(4)
        .align_y(Center),
        source,
    )
    .into()
}

/// A number the answer wrote with nowhere to check it.
pub(super) fn unsourced<'a>() -> Element<'a, Message> {
    tooltip(
        row![
            lucide::CIRCLE_HELP.sized(12).style(muted),
            text("未確認").size(scale::NOTE).style(muted),
        ]
        .spacing(4)
        .align_y(Center),
        "AI が書いた数。出典がありません",
    )
    .into()
}

/// A mark that the studio worked the numbers out itself from the laps,
/// not copied them from the answer.
/// What a panel's numbers were worked out over, where that is not the
/// panel's own laps and stretch: the window measured, the stretches kept.
pub(super) fn verified<'a>(what: String) -> Element<'a, Message> {
    tooltip(
        row![
            lucide::BADGE_CHECK.sized(12).style(muted),
            text(what).size(scale::NOTE).style(muted),
        ]
        .spacing(4)
        .align_y(Center),
        "画面がデータから計算した値",
    )
    .into()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_stretch_opens_on_its_quickest_and_its_slowest_lap() {
        assert_eq!(super::pair(&[0.1, 0.0, 0.3, 0.3]), [1, 2]);
        assert_eq!(super::pair(&[0.0, 0.0]), [0]);
        assert!(super::pair(&[]).is_empty());
    }
}
