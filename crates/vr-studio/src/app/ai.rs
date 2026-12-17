//! The AI beside the analysis: what it is told, asking it, its answers
//! and the boards they are drawn as.

use super::*;

impl App {
    /// What the coach is told about the screen.
    pub fn brief(&self, question: &str) -> String {
        let empty = String::new();
        let id = self.record.as_ref().map_or(&empty, |r| &r.id);
        let laps = self.view.as_ref().map_or_else(Vec::new, |v| {
            v.keys
                .iter()
                .zip(&v.names)
                .map(|(k, name)| {
                    let time = self.data.get(k).and_then(|d| d.time_s);
                    (format!("{}:{}", k.session, k.lap), name.clone(), time)
                })
                .collect()
        });
        let zoomed = self.on_stretch();
        let context = vr_lab::coach::Context {
            screen: Some(self.screen_name()),
            dashboard: self.coach.board.summary(),
            spreads: if self.sheet.as_ref().is_some_and(|s| s.session == *id) {
                &self.spreads
            } else {
                &[]
            },
            session: id,
            track: self.record.as_ref().and_then(|r| r.track.as_deref()),
            car: self.record.as_ref().and_then(|r| r.car.as_deref()),
            laps,
            rows: self.view.as_ref().map_or(&[], |v| &v.rows),
            sheet: self.sheet.as_ref().filter(|s| s.session == *id),
            window: (zoomed && self.view.is_some()).then_some(self.window),
            setup_changes: self
                .setup_rows()
                .into_iter()
                .filter_map(|r| {
                    let before = r.before?;
                    let moved = r.delta.map_or(String::new(), |d| format!("（{d}）"));
                    Some(format!("{} {before} → {}{moved}", r.name, r.value))
                })
                .collect(),
            corner_change: match (&self.sheet, &self.previous_sheet) {
                (Some(now), Some(before)) if now.session == *id => {
                    vr_lab::sheet::corner_change(now, before)
                }
                _ => Vec::new(),
            },
            runs: self
                .outing_lines()
                .iter()
                .map(|l| {
                    let p = l.places;
                    let v = |v: Option<f64>| v.map_or("--".into(), |v| format!("{v:.p$}"));
                    let unit = if l.unit.is_empty() {
                        String::new()
                    } else {
                        format!(" {}", l.unit)
                    };
                    // A time's change said, or that it is inside the spread.
                    let verdict = l
                        .verdict(0, 1)
                        .filter(|_| l.diff(0, 1).is_some_and(|d| d != 0.0))
                        .map_or(String::new(), |v| format!("（{}）", v.label()));
                    format!(
                        "{}{unit}: {} → {}{verdict}",
                        l.label,
                        v(l.values[0]),
                        v(l.values[1])
                    )
                })
                .collect(),
            gearing: self.view.as_ref().and_then(|v| v.gearing.as_ref()),
            notes: self
                .notes
                .iter()
                .map(|n| n.told_in(self.place_of(n.at_m).as_deref()))
                .collect(),
            previous_notes: self
                .previous_notes
                .iter()
                .map(|n| n.told_in(self.place_of(n.at_m).as_deref()))
                .collect(),
            follow_ups: self.follow_ups().iter().map(|f| f.told()).collect(),
            targets: self.targets.clone(),
            rival: self.rival_pace().map(|r| r.told()),
            adjustments: self.view.as_ref().map_or_else(Vec::new, |v| {
                v.adjustments
                    .iter()
                    .map(|(m, what)| {
                        // `L2 BB 56.5 → 56` with where: `L2 1234 m BB …`.
                        match what.split_once(' ') {
                            Some((lap, rest)) => format!("{lap} {m:.0} m {rest}"),
                            None => format!("{m:.0} m {what}"),
                        }
                    })
                    .collect()
            }),
        };
        vr_lab::coach::brief(&context, question)
    }

    /// Sends the question with the brief; starts the agent the first time.
    pub(super) fn ask(&mut self) -> Task<Message> {
        if self.coach.busy || self.record.is_none() {
            return Task::none();
        }
        let typed = std::mem::take(&mut self.coach.input);
        // Nothing typed asks about the stretch looked at, else the usual.
        let question = match typed.trim() {
            "" => self
                .selection_question()
                .unwrap_or_else(|| vr_lab::coach::DEFAULT_QUESTION.to_string()),
            t => t.to_string(),
        };
        self.put(question.clone(), self.brief(&question))
    }

    /// A button pressed on the board: what it asks, with its context.
    pub(super) fn board_action(&mut self, surface: &str, id: &str) -> Task<Message> {
        let Some(s) = self.coach.board.surface(surface) else {
            return Task::none();
        };
        let Some(vr_lab::board::Node::Button { action, .. }) = s.components.get(id) else {
            return Task::none();
        };
        let e = &action.event;
        let shown = e.user_message.clone().unwrap_or_else(|| e.name.clone());
        let context = serde_json::to_string(&s.context(e)).unwrap_or_default();
        let question = format!(
            "ダッシュボードの操作: surfaceId={surface} name={} context={context}",
            e.name
        );
        let text = self.brief(&question);
        self.put(shown, text)
    }

    /// Sends a prompt; starts the agent the first time.
    pub(super) fn put(&mut self, question: String, text: String) -> Task<Message> {
        if self.coach.busy || self.record.is_none() {
            return Task::none();
        }
        if self.coach.tx.is_none() && self.coach.connect.is_none() {
            self.coach.log.push((
                Who::Note,
                "AI コーチのエージェントが設定されていません".into(),
            ));
            return Task::none();
        }
        self.remember();
        self.coach
            .asked_with
            .insert(question.clone(), self.ai_context());
        self.coach.question = question.clone();
        self.coach.answer.clear();
        self.coach.applied = 0;
        self.coach.log.push((Who::User, question));
        self.coach.log.push((Who::Coach, String::new()));
        self.coach.turn += 1;
        self.coach.busy = true;
        if let Some(tx) = &self.coach.tx {
            self.send(tx.clone(), text);
            return Task::none();
        }
        self.coach.waiting = Some(text);
        match &self.coach.connect {
            Some(c) if !self.coach.started => {
                self.coach.started = true;
                Task::run(coach::stream(c.clone()), Message::Coach)
            }
            _ => Task::none(),
        }
    }

    pub(super) fn send(&mut self, tx: UnboundedSender<AgentCmd>, text: String) {
        let turn = self.coach.turn;
        if tx
            .send(AgentCmd::Prompt {
                turn,
                text,
                keep: true,
            })
            .is_err()
        {
            self.coach.tx = None;
            self.coach.started = false;
            self.coach.busy = false;
            self.coach
                .log
                .push((Who::Note, "エージェントとの接続が切れました".into()));
        }
    }

    /// What the coach's session said.
    pub(super) fn coached(&mut self, e: coach::Event) -> Task<Message> {
        let mine = |turn: Turn, c: &Coach| turn == c.turn;
        match e {
            coach::Event::Ready(tx) => {
                self.coach.tx = Some(tx.clone());
                if let Some(text) = self.coach.waiting.take() {
                    self.send(tx, text);
                }
            }
            coach::Event::Agent(AgentEvent::Ready { name }) => self.coach.agent = Some(name),
            coach::Event::Agent(AgentEvent::Chunk { turn, text }) if mine(turn, &self.coach) => {
                self.coach.answer.push_str(&text);
                return self.read_answer();
            }
            coach::Event::Agent(AgentEvent::Tool {
                turn, title, state, ..
            }) if mine(turn, &self.coach) => {
                self.coach.tool = match state {
                    ToolState::Running => title.or(self.coach.tool.take()),
                    ToolState::Done | ToolState::Failed => None,
                };
            }
            coach::Event::Agent(AgentEvent::Permission {
                title,
                allowed: false,
                ..
            }) => self
                .coach
                .log
                .push((Who::Note, format!("許可しませんでした: {title}"))),
            coach::Event::Agent(AgentEvent::TurnEnd { turn, .. }) if mine(turn, &self.coach) => {
                // The last line may end without a newline.
                self.coach.answer.push('\n');
                let task = self.read_answer();
                // An answer that built nothing leaves nothing to undo.
                if self.coach.before.last() == Some(&self.coach.board) {
                    self.coach.before.pop();
                }
                self.keep_board();
                self.coach.busy = false;
                self.coach.tool = None;
                // An answer cut off before a word leaves nothing to show.
                if matches!(self.coach.log.last(), Some((Who::Coach, said)) if said.is_empty()) {
                    self.coach.log.pop();
                }
                return task;
            }
            coach::Event::Agent(AgentEvent::TurnFailed { turn, error })
                if mine(turn, &self.coach) =>
            {
                self.coach.busy = false;
                self.coach.tool = None;
                self.coach.log.push((Who::Note, error));
            }
            coach::Event::Agent(AgentEvent::Closed { error }) => {
                self.coach.tx = None;
                self.coach.started = false;
                self.coach.busy = false;
                self.coach.tool = None;
                self.coach.waiting = None;
                self.coach.log.push((
                    Who::Note,
                    match error {
                        Some(e) => format!("エージェントが終了しました: {e}"),
                        None => "エージェントが終了しました".into(),
                    },
                ));
            }
            coach::Event::Agent(_) => {}
        }
        Task::none()
    }

    /// Puts the new messages of the answer on the board, and its words in
    /// the conversation.
    pub(super) fn read_answer(&mut self) -> Task<Message> {
        let (messages, words) = vr_lab::board::split(&self.coach.answer);
        let fresh: Vec<_> = messages.into_iter().skip(self.coach.applied).collect();
        self.coach.applied += fresh.len();
        for m in fresh {
            let made = match &m {
                Ok(vr_lab::board::Envelope {
                    message: vr_lab::board::Msg::CreateSurface(c),
                    ..
                }) => Some(c.surface_id.clone()),
                _ => None,
            };
            match m.and_then(|e| self.coach.board.apply(e)) {
                Ok(()) => {
                    let asked = self.coach.question.clone();
                    if let Some(s) = made
                        .and_then(|id| self.coach.board.surfaces.iter_mut().find(|s| s.id == id))
                    {
                        s.question = Some(asked);
                    }
                }
                Err(e) => self
                    .coach
                    .log
                    .push((Who::Note, format!("パネルを作れません: {e}"))),
            }
        }
        match self
            .coach
            .log
            .iter_mut()
            .rev()
            .find(|(w, _)| *w != Who::Note)
        {
            Some((Who::Coach, said)) => *said = words,
            _ => self.coach.log.push((Who::Coach, words)),
        }
        self.refresh_panels()
    }

    /// Keeps the board of the open session for the next time it opens.
    /// Keeps the board as it is now for undo.
    pub(super) fn remember(&mut self) {
        self.coach.before.push(self.coach.board.clone());
        let over = self.coach.before.len().saturating_sub(UNDO_DEPTH);
        self.coach.before.drain(..over);
    }

    pub(super) fn keep_board(&mut self) {
        let Some(id) = self.record.as_ref().map(|r| r.id.clone()) else {
            return;
        };
        let path = vr_lab::board::path(self.store.dir(), &id);
        let kept = if self.coach.board.surfaces.is_empty() {
            match std::fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            std::fs::create_dir_all(path.parent().expect("boards/ has a parent"))
                .and_then(|()| std::fs::write(&path, self.coach.board.to_lines()))
        };
        if let Err(e) = kept {
            self.error = Some(format!("ダッシュボードを保存できません: {e}"));
        }
    }

    /// Makes the lap panels the board asks for, reading the laps they need.
    pub(super) fn refresh_panels(&mut self) -> Task<Message> {
        let Some(session) = self.record.as_ref().map(|r| r.id.clone()) else {
            return Task::none();
        };
        let want = board::wanted(&self.coach.board, &session, &self.laps);
        let times = board::lap_times(&self.coach.board);
        self.coach.trends.retain(|id, _| times.contains(id));
        for id in times {
            self.coach.trends.entry(id).or_default();
        }
        let mut tasks = Vec::new();
        let mut load = Vec::new();
        self.coach
            .panels
            .retain(|id, _| want.iter().any(|(w, _)| w == id));
        self.coach.problems.clear();
        for (id, keys) in want {
            let keys = match keys {
                Ok(k) => k,
                Err(e) => {
                    // An old drawing of a panel asked again would mislead.
                    self.coach.panels.remove(&id);
                    self.coach.problems.insert(id, e);
                    continue;
                }
            };
            let Some(node) = self
                .coach
                .board
                .surface(&id.0)
                .and_then(|s| s.components.get(&id.1))
            else {
                continue;
            };
            if self
                .coach
                .panels
                .get(&id)
                .is_some_and(|p| p.keys == keys && p.node == *node)
            {
                continue;
            }
            if let Some(k) = keys.iter().find(|k| self.coach.failed.contains(*k)) {
                self.coach.panels.remove(&id);
                self.coach
                    .problems
                    .insert(id, format!("L{} を読めません", k.lap));
                continue;
            }
            let missing: Vec<Key> = keys
                .iter()
                .filter(|k| !self.data.contains_key(*k))
                .cloned()
                .collect();
            if !missing.is_empty() {
                self.coach.panels.remove(&id);
                load.extend(missing);
                continue;
            }
            let track = self.record.as_ref().and_then(|r| r.track.clone());
            match board::panel(
                node,
                keys,
                &self.data,
                &self.math,
                &session,
                track.as_deref(),
                self.traces
                    .as_ref()
                    .filter(|(id, _)| *id == session)
                    .map(|(_, t)| t.as_slice()),
            ) {
                Ok(p) => {
                    self.coach.panels.insert(id, p);
                }
                Err(e) => {
                    self.coach.panels.remove(&id);
                    self.coach.problems.insert(id, e);
                }
            }
        }
        for k in load {
            tasks.push(self.load(k));
        }
        Task::batch(tasks)
    }

    pub fn coach(&self) -> &Coach {
        &self.coach
    }

    /// The laps and the stretch of an answer, in the graphs: what it
    /// says, where it can be checked and taken further.
    pub(super) fn open_in_graphs(&mut self, surface: &str) -> Task<Message> {
        let (Some(s), Some(r)) = (self.coach.board.surface(surface), &self.record) else {
            return Task::none();
        };
        let Some((names, (a, b))) = board::focus_of(s) else {
            return Task::none();
        };
        let keys: Vec<Key> = names
            .iter()
            .filter_map(|n| board::key_of(&vr_lab::board::lap_ref(n).ok()?, &r.id, &self.laps))
            .take(MAX_LAPS)
            .collect();
        self.show_in_graphs(keys, (a, b))
    }

    /// These laps in the graphs, zoomed on this window; the board steps
    /// aside for them.
    pub(super) fn show_in_graphs(&mut self, keys: Vec<Key>, (a, b): (f64, f64)) -> Task<Message> {
        if keys.is_empty() {
            return Task::none();
        }
        self.mode = Mode::Graphs;
        self.picked = keys.clone();
        let tasks: Vec<Task<Message>> = keys.into_iter().map(|k| self.load(k)).collect();
        self.rebuild();
        if self.view.is_some() {
            self.set_window(a, b);
            self.cursor = None;
        }
        Task::batch(tasks)
    }

    /// Questions to start from, for what is on screen: the stretch zoomed
    /// on first, then what the tab is for.
    pub fn suggestions(&self) -> Vec<String> {
        let mut asks: Vec<String> = self.selection_question().into_iter().collect();
        let tab: &[&str] = match self.mode {
            Mode::Board => &[
                "このダッシュボードで一番のボトルネックは？",
                "タイヤとブレーキを左に、ペースを右に並べて",
            ],
            Mode::Graphs | Mode::Scatter => &[
                "一番タイムを失っているコーナーを、ベストと比べて見せて",
                "ブレーキングを最速の周と比べて、どこを直せばいい？",
            ],
            Mode::Brakes => &[
                "このコーナーのブレーキと立ち上がりで、どこを直せばいい？",
                "ブレーキバランスは前後どちらに動かすべき？根拠と効果も",
            ],
            Mode::Sheet => &[
                "周回ごとのペースの落ち方と、その原因になりそうなもの",
                "タイヤ温度の推移と、前後のバランス",
            ],
            Mode::Race => &[
                "順位や差が動いた周に、何があった？",
                "前の車との差を詰めるには、どの区間で何を変える？",
            ],
            Mode::Setup => &[
                "前回からのセットアップ変更は、タイムと挙動にどう効いた？",
                "次に試すセットアップ変更を、理由と一緒に 1 つ",
            ],
        };
        asks.extend(tab.iter().map(|q| q.to_string()));
        asks.push("一番タイムを失っているコーナーを、ベストと比べて見せて".into());
        let mut seen = HashSet::new();
        asks.retain(|q| seen.insert(q.clone()));
        asks.truncate(3);
        asks
    }

    /// What goes to the AI with a question, in a line: the laps compared
    /// and the stretch looked at.
    pub fn ai_context(&self) -> String {
        let names = self.view.as_ref().map_or(&[][..], |v| &v.names[..]);
        let screen = self.screen_name();
        if !self.mode.on_distance() {
            // A table of every lap: no stretch to speak of.
            let laps = context_line(names, None, None);
            let laps = laps.trim_end_matches(" · 1 周全体");
            return format!("{screen} · {laps}");
        }
        let Some(v) = self.view.as_ref().filter(|_| self.zoomed()) else {
            return format!("{screen} · {}", context_line(names, None, None));
        };
        let spans = v
            .rows
            .iter()
            .map(|r| (r.segment.name.as_str(), r.segment.from_m, r.segment.to_m));
        let name = stretch_named(spans, self.window);
        format!(
            "{screen} · {}",
            context_line(names, Some(self.window), name)
        )
    }

    /// What an answer is about: its laps and stretch, named as the
    /// header names the view, so the two can be told apart at a glance.
    pub fn card_scope(&self, s: &vr_lab::board::Surface) -> Option<String> {
        let (laps, w) = board::focus_of(s)?;
        // `best` as the lap it is, as the panel's legend names it.
        let laps: Vec<String> = laps
            .iter()
            .map(|n| {
                self.record
                    .as_ref()
                    .and_then(|r| {
                        let k = board::key_of(&vr_lab::board::lap_ref(n).ok()?, &r.id, &self.laps)?;
                        Some(board::lap_name(&k, &r.id))
                    })
                    .unwrap_or_else(|| n.clone())
            })
            .collect();
        let name = self.view.as_ref().and_then(|v| {
            let spans = v
                .rows
                .iter()
                .map(|r| (r.segment.name.as_str(), r.segment.from_m, r.segment.to_m));
            stretch_named(spans, w)
        });
        Some(context_line(&laps, Some(w), name))
    }

    /// The question about the stretch zoomed on, named when it is one of
    /// the track's; none on the whole lap.
    pub fn selection_question(&self) -> Option<String> {
        let v = self.view.as_ref()?;
        if !self.on_stretch() {
            return None;
        }
        let spans = v
            .rows
            .iter()
            .map(|r| (r.segment.name.as_str(), r.segment.from_m, r.segment.to_m));
        Some(about_window(stretch_named(spans, self.window), self.window))
    }
}
