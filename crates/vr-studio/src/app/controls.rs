//! The button assignments: one profile, edited here and written into every
//! game (the same profiles and files as `vr bind`, through `vr-bind`).
//! What a write would change is worked out on every edit, so the screen
//! always says it before anything is written.

use std::path::PathBuf;

pub use vr_bind::Game;
use vr_bind::{Action, Axis, GameResult, Profile, Skipped};

/// The line an input is typed on.
pub const INPUT: &str = "controls-input";

/// What can be assigned: a button action or an axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Action(Action),
    Axis(Axis),
}

impl What {
    pub fn id(self) -> &'static str {
        match self {
            What::Action(a) => a.id(),
            What::Axis(a) => a.id(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            What::Action(a) => a.label(),
            What::Axis(a) => a.label(),
        }
    }

    /// Whether `game` has it at all.
    pub fn in_game(self, game: Game) -> bool {
        match self {
            What::Action(a) => game.has(a),
            What::Axis(a) => game.has_axis(a),
        }
    }
}

/// How a game's line reads: fine, waiting for a write, or wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Quiet,
    Pending,
    Wrong,
}

/// A game's state in one short line, from what a write would do.
pub fn status(r: &GameResult) -> (String, Tone) {
    match (&r.file, &r.error) {
        (None, _) => (format!("手で設定 · {} 項目", r.steps.len()), Tone::Quiet),
        (Some(f), Some(_)) if !f.exists() => ("ファイルなし".into(), Tone::Wrong),
        (Some(_), Some(_)) => ("読めない".into(), Tone::Wrong),
        (Some(_), None) if r.changes.is_empty() => ("最新".into(), Tone::Quiet),
        (Some(_), None) => (format!("{} 件変わる", r.changes.len()), Tone::Pending),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// Opens another profile kept (or a new one by that name).
    Profile(String),
    /// Starts typing the input of one action or axis.
    Edit(What),
    Type(String),
    /// Keeps what was typed (an empty line unbinds).
    Commit,
    Cancel,
    Clear(What),
    /// Makes the profile from a game already set up.
    Import(Game),
    /// Writes the profile into every game whose file is there.
    Write,
    /// Shows the steps to do by hand in a game, or hides them.
    Steps(Option<Game>),
}

/// What a game makes of one action or axis, for its mark on the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// The game has no such control.
    Absent,
    /// Set by hand in the game's menu.
    ByHand,
    /// The game's file already says what the profile says.
    Same,
    /// The next write changes it.
    Changes,
}

/// The short name of a game on a mark's column and a button.
pub fn short(g: Game) -> &'static str {
    match g {
        Game::Ac => "AC",
        Game::Acc => "ACC",
        Game::Evo => "EVO",
        Game::Iracing => "iR",
        Game::F1 => "F1",
    }
}

/// How a change's subject reads: the action's or axis's name, else the
/// game's own name for it.
pub fn label_of(id: &str) -> String {
    Action::from_id(id)
        .map(Action::label)
        .or_else(|| Axis::from_id(id).map(Axis::label))
        .unwrap_or(id)
        .to_string()
}

/// The line being typed, and why it was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub what: What,
    pub text: String,
    pub error: Option<String>,
}

#[derive(Debug)]
pub struct Controls {
    store: PathBuf,
    documents: PathBuf,
    pub names: Vec<String>,
    pub profile: Profile,
    pub edit: Option<Edit>,
    /// What writing now would do, game by game.
    pub preview: Vec<GameResult>,
    /// What the last write did.
    pub written: Option<Vec<GameResult>>,
    /// The steps shown for a game set by hand.
    pub steps: Option<Game>,
    /// What went wrong last (a profile not read, an import refused...).
    pub error: Option<String>,
    /// What the last import left out.
    pub skipped: Vec<Skipped>,
}

impl Controls {
    /// The profiles in `store` (the first kept, else `default`), with the
    /// games' files under `documents`.
    pub fn open(store: PathBuf, documents: PathBuf) -> Self {
        let names = vr_bind::names(&store);
        let name = names.first().cloned().unwrap_or_else(|| "default".into());
        let mut c = Controls {
            store,
            documents,
            names,
            profile: Profile::default(),
            edit: None,
            preview: vec![],
            written: None,
            steps: None,
            error: None,
            skipped: vec![],
        };
        c.load(&name);
        c
    }

    fn load(&mut self, name: &str) {
        match vr_bind::load_or_new(&self.store, name) {
            Ok(p) => {
                self.profile = p;
                self.error = None;
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        self.edit = None;
        self.written = None;
        self.skipped.clear();
        self.work_out();
    }

    /// What writing would do now.
    fn work_out(&mut self) {
        self.preview = Game::ALL
            .into_iter()
            .map(|g| vr_bind::apply_one(g, &self.profile, None, &self.documents, true))
            .collect();
    }

    fn keep(&mut self) {
        match vr_bind::save(&self.store, &self.profile) {
            Ok(_) => {
                self.error = None;
                self.names = vr_bind::names(&self.store);
            }
            Err(e) => self.error = Some(format!("{e:#}")),
        }
        self.written = None;
        self.work_out();
    }

    /// The input of `what` in the profile, as typed.
    pub fn input(&self, what: What) -> Option<String> {
        match what {
            What::Action(a) => self.profile.buttons.get(&a).map(ToString::to_string),
            What::Axis(a) => self.profile.axes.get(&a).map(ToString::to_string),
        }
    }

    pub fn mark(&self, what: What, game: Game) -> Mark {
        if !what.in_game(game) {
            return Mark::Absent;
        }
        match self.preview.iter().find(|r| r.game == game) {
            Some(r) if r.file.is_none() => Mark::ByHand,
            Some(r) if r.changes.iter().any(|c| c.what == what.id()) => Mark::Changes,
            _ => Mark::Same,
        }
    }

    /// What is wrong with the input of `what` (it does two things, its
    /// device is not in the profile).
    pub fn problem(&self, what: What) -> Option<String> {
        self.profile
            .problems()
            .into_iter()
            .find(|q| q.what == what.id())
            .map(|q| q.why)
    }

    /// The games a write would change, in order.
    pub fn targets(&self) -> Vec<Game> {
        self.preview
            .iter()
            .filter(|r| !r.changes.is_empty())
            .map(|r| r.game)
            .collect()
    }

    /// The write button's words: how many entries go into which games.
    pub fn write_label(&self) -> String {
        let games = self.targets();
        if games.is_empty() {
            return "書き込む".into();
        }
        let names: Vec<&str> = games.into_iter().map(short).collect();
        format!("{} に {} 件書き込む", names.join("・"), self.pending())
    }

    /// How many entries a write would change, over the games written.
    pub fn pending(&self) -> usize {
        self.preview.iter().map(|r| r.changes.len()).sum()
    }

    pub fn update(&mut self, msg: Msg) {
        match msg {
            Msg::Profile(name) => self.load(&name),
            Msg::Edit(what) => {
                self.edit = Some(Edit {
                    what,
                    text: self.input(what).unwrap_or_default(),
                    error: None,
                });
            }
            Msg::Type(t) => {
                if let Some(e) = &mut self.edit {
                    e.text = t;
                    e.error = None;
                }
            }
            Msg::Cancel => self.edit = None,
            Msg::Commit => {
                let Some(edit) = self.edit.take() else {
                    return;
                };
                let text = edit.text.trim();
                let device = text.split_once(':').map(|(d, _)| d).filter(|d| *d != "key");
                if let Some(d) = device
                    && self.profile.device(d).is_none()
                {
                    let known: Vec<&str> =
                        self.profile.devices.iter().map(|d| d.id.as_str()).collect();
                    let why = if known.is_empty() {
                        format!("デバイス {d} が無い（先にゲームから取り込む）")
                    } else {
                        format!("デバイス {d} が無い（{}）", known.join("・"))
                    };
                    self.edit = Some(Edit {
                        error: Some(why),
                        ..edit
                    });
                    return;
                }
                let done = if text.is_empty() {
                    vr_bind::unset(&mut self.profile, edit.what.id()).map(|_| ())
                } else {
                    vr_bind::set(&mut self.profile, edit.what.id(), text)
                };
                match done {
                    Ok(()) => self.keep(),
                    Err(e) => {
                        self.edit = Some(Edit {
                            error: Some(format!("{e:#}")),
                            ..edit
                        });
                    }
                }
            }
            Msg::Clear(what) => {
                if vr_bind::unset(&mut self.profile, what.id()).unwrap_or(false) {
                    self.keep();
                }
            }
            Msg::Import(game) => {
                match vr_bind::import(game, None, &self.documents, &self.profile.name) {
                    Ok(r) => {
                        self.profile = r.profile;
                        self.skipped = r.skipped;
                        self.edit = None;
                        self.keep();
                    }
                    Err(e) => self.error = Some(format!("{e:#}")),
                }
            }
            Msg::Write => {
                let done: Vec<GameResult> = Game::ALL
                    .into_iter()
                    .filter_map(|g| {
                        g.file(&self.documents)?;
                        Some(vr_bind::apply_one(
                            g,
                            &self.profile,
                            None,
                            &self.documents,
                            false,
                        ))
                    })
                    .collect();
                self.work_out();
                self.written = Some(done);
            }
            Msg::Steps(game) => self.steps = game,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AC: &str = "[HEADER]\nINPUT_METHOD=WHEEL\n[CONTROLLERS]\nCON0=Wheel\nPGUID0=0D6016D0-0000-0000-0000-504944564944\n[GEARUP]\nJOY=0\nBUTTON=4\n[STEER]\nJOY=0\nAXLE=0\n";

    /// A profile store and Documents with Assetto Corsa set up.
    fn setup() -> (tempfile::TempDir, Controls) {
        let dir = tempfile::tempdir().unwrap();
        let docs = dir.path().join("docs");
        let file = Game::Ac.file(&docs).unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, AC).unwrap();
        let c = Controls::open(dir.path().join("bindings"), docs);
        (dir, c)
    }

    #[test]
    fn a_new_store_opens_an_empty_default_profile() {
        let (_dir, c) = setup();
        assert_eq!(c.profile.name, "default");
        assert!(c.names.is_empty());
        assert_eq!(c.pending(), 0);
        assert_eq!(c.preview.len(), 5);
        assert_eq!(c.preview[0].error, None);
        assert!(c.preview[1].error.is_some(), "no ACC file");
    }

    #[test]
    fn typing_an_input_keeps_it_and_says_what_a_write_changes() {
        let (dir, mut c) = setup();
        c.update(Msg::Import(Game::Ac));
        assert_eq!(c.names, vec!["default".to_string()]);
        assert_eq!(
            c.input(What::Action(Action::GearUp)).as_deref(),
            Some("wheel:5")
        );
        assert_eq!(c.pending(), 0);

        c.update(Msg::Edit(What::Action(Action::GearUp)));
        assert_eq!(c.edit.as_ref().unwrap().text, "wheel:5");
        c.update(Msg::Type("wheel:0".into()));
        c.update(Msg::Commit);
        let e = c.edit.clone().unwrap();
        assert!(e.error.is_some(), "button 0 is refused");
        assert_eq!(
            c.input(What::Action(Action::GearUp)).as_deref(),
            Some("wheel:5")
        );

        c.update(Msg::Type("whel:6".into()));
        c.update(Msg::Commit);
        assert_eq!(
            c.edit.as_ref().unwrap().error.as_deref(),
            Some("デバイス whel が無い（wheel）")
        );
        c.update(Msg::Type(" wheel:6 ".into()));
        assert_eq!(c.edit.as_ref().unwrap().error, None);
        c.update(Msg::Commit);
        assert_eq!(c.edit, None);
        assert_eq!(
            c.input(What::Action(Action::GearUp)).as_deref(),
            Some("wheel:6")
        );
        assert_eq!(c.pending(), 1);
        let kept = vr_bind::load(&dir.path().join("bindings"), "default")
            .unwrap()
            .unwrap();
        assert_eq!(kept, c.profile);

        c.update(Msg::Write);
        let w = c.written.clone().unwrap();
        assert_eq!(w.len(), 2, "the games whose file is written");
        assert!(w[0].written);
        assert!(w[1].error.is_some());
        assert_eq!(c.pending(), 0, "nothing left to write");
        let file = Game::Ac.file(&dir.path().join("docs")).unwrap();
        assert!(
            std::fs::read_to_string(file)
                .unwrap()
                .contains("BUTTON=5\n")
        );
    }

    #[test]
    fn an_empty_line_or_the_clear_button_unbinds() {
        let (_dir, mut c) = setup();
        c.update(Msg::Import(Game::Ac));
        let steer = What::Axis(Axis::Steer);
        assert_eq!(c.input(steer).as_deref(), Some("wheel:x"));
        c.update(Msg::Edit(steer));
        c.update(Msg::Type(String::new()));
        c.update(Msg::Commit);
        assert_eq!(c.input(steer), None);
        c.update(Msg::Clear(What::Action(Action::GearUp)));
        assert_eq!(c.input(What::Action(Action::GearUp)), None);
        assert!(c.profile.buttons.is_empty());
        c.update(Msg::Edit(steer));
        c.update(Msg::Cancel);
        assert_eq!(c.edit, None);
        c.update(Msg::Commit);
        assert_eq!(c.edit, None, "nothing typed, nothing kept");
    }

    #[test]
    fn a_refused_import_says_why() {
        let (_dir, mut c) = setup();
        c.update(Msg::Import(Game::Acc));
        assert!(c.error.is_some());
        c.update(Msg::Import(Game::Iracing));
        assert_eq!(
            c.error.as_deref(),
            Some("iRacing の割り当てはファイルから読めない")
        );
        assert!(c.names.is_empty(), "nothing kept");
    }

    #[test]
    fn profiles_switch_by_name() {
        let (_dir, mut c) = setup();
        c.update(Msg::Import(Game::Ac));
        c.update(Msg::Profile("gt3".into()));
        assert_eq!(c.profile.name, "gt3");
        assert!(c.profile.buttons.is_empty());
        c.update(Msg::Edit(What::Action(Action::TcUp)));
        c.update(Msg::Type("wheel:3".into()));
        c.update(Msg::Commit);
        assert_eq!(
            c.edit.as_ref().unwrap().error.as_deref(),
            Some("デバイス wheel が無い（先にゲームから取り込む）")
        );
        c.update(Msg::Type("key:F5".into()));
        c.update(Msg::Commit);
        assert_eq!(c.names, vec!["default".to_string(), "gt3".to_string()]);
        c.update(Msg::Profile("default".into()));
        assert_eq!(
            c.input(What::Action(Action::GearUp)).as_deref(),
            Some("wheel:5")
        );
        c.update(Msg::Profile("../x".into()));
        assert!(c.error.is_some());
    }

    #[test]
    fn steps_show_for_one_game() {
        let (_dir, mut c) = setup();
        c.update(Msg::Steps(Some(Game::Iracing)));
        assert_eq!(c.steps, Some(Game::Iracing));
        c.update(Msg::Steps(None));
        assert_eq!(c.steps, None);
    }

    #[test]
    fn each_game_reads_in_one_line() {
        let (dir, mut c) = setup();
        let line = |c: &Controls, g: Game| {
            status(&c.preview[Game::ALL.iter().position(|x| *x == g).unwrap()])
        };
        assert_eq!(line(&c, Game::Ac), ("最新".to_string(), Tone::Quiet));
        assert_eq!(
            line(&c, Game::Acc),
            ("ファイルなし".to_string(), Tone::Wrong)
        );
        assert_eq!(
            line(&c, Game::Iracing),
            ("手で設定 · 0 項目".to_string(), Tone::Quiet)
        );
        c.update(Msg::Import(Game::Ac));
        assert_eq!(
            line(&c, Game::Iracing),
            ("手で設定 · 2 項目".to_string(), Tone::Quiet)
        );
        c.update(Msg::Edit(What::Action(Action::GearUp)));
        c.update(Msg::Type("wheel:6".into()));
        c.update(Msg::Commit);
        assert_eq!(
            line(&c, Game::Ac),
            ("1 件変わる".to_string(), Tone::Pending)
        );
        assert_eq!(
            line(&c, Game::F1),
            ("手で設定 · 2 項目".to_string(), Tone::Quiet)
        );
        let file = Game::Ac.file(&dir.path().join("docs")).unwrap();
        std::fs::write(&file, [0xFF, 0xFE, 0x00]).unwrap();
        c.update(Msg::Profile("default".into()));
        assert_eq!(line(&c, Game::Ac), ("読めない".to_string(), Tone::Wrong));
    }

    #[test]
    fn marks_say_what_each_game_makes_of_a_row() {
        let (_dir, mut c) = setup();
        c.update(Msg::Import(Game::Ac));
        let up = What::Action(Action::GearUp);
        assert_eq!(c.mark(up, Game::Ac), Mark::Same);
        assert_eq!(c.mark(up, Game::Iracing), Mark::ByHand);
        assert_eq!(c.mark(What::Action(Action::Wipers), Game::Ac), Mark::Absent);
        assert_eq!(c.write_label(), "書き込む");
        c.update(Msg::Edit(up));
        c.update(Msg::Type("wheel:6".into()));
        c.update(Msg::Commit);
        assert_eq!(c.mark(up, Game::Ac), Mark::Changes);
        assert_eq!(c.mark(What::Axis(Axis::Steer), Game::Ac), Mark::Same);
        assert_eq!(c.targets(), vec![Game::Ac]);
        assert_eq!(c.write_label(), "AC に 1 件書き込む");
        assert_eq!(c.problem(up), None);
        c.update(Msg::Edit(What::Action(Action::Horn)));
        c.update(Msg::Type("wheel:6".into()));
        c.update(Msg::Commit);
        assert_eq!(
            c.problem(What::Action(Action::Horn)).as_deref(),
            Some("wheel:6 は シフトアップ にも割り当て済み")
        );
    }

    #[test]
    fn what_each_game_has() {
        assert!(What::Axis(Axis::Handbrake).in_game(Game::Acc));
        assert!(!What::Axis(Axis::Handbrake).in_game(Game::F1));
        assert!(What::Axis(Axis::Steer).in_game(Game::F1));
        assert!(What::Action(Action::GearUp).in_game(Game::Ac));
        assert!(!What::Action(Action::Wipers).in_game(Game::Ac));
        assert_eq!(What::Axis(Axis::Brake).id(), "brake");
        assert_eq!(What::Action(Action::GearUp).label(), "シフトアップ");
        assert_eq!(What::Axis(Axis::Brake).label(), "ブレーキ");
        assert_eq!(label_of("gear_up"), "シフトアップ");
        assert_eq!(label_of("brake"), "ブレーキ");
        assert_eq!(label_of("HORN"), "HORN");
        let shorts: Vec<&str> = Game::ALL.into_iter().map(short).collect();
        assert_eq!(shorts, vec!["AC", "ACC", "EVO", "iR", "F1"]);
    }
}
