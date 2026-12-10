//! Game adapter registry. Adding a game = adding a variant here plus a
//! `TelemetrySource` implementation crate.

use std::path::PathBuf;
use std::time::Duration;

use clap::{Args, ValueEnum};
use vr_core::{Capabilities, Extras, Frame, Poll, SourceError, SourceFactory, TelemetrySource};
use vr_engine::SourceKind;
use vr_replay::{ReplaySource, SynthConfig, SynthSource};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Game {
    /// iRacing via its shared-memory telemetry (Windows).
    Iracing,
    /// Automobilista 2 via its shared memory in "Project CARS 2" mode
    /// (Windows).
    Ams2,
    /// Assetto Corsa via its shared memory (Windows), with every car when
    /// CrewChief's in-game app runs.
    Ac,
    /// Assetto Corsa's UDP telemetry from the game's PC (`--host`), from any OS.
    AcUdp,
    /// F1 25's UDP telemetry, listened for on `--host` (port 20777), from
    /// any OS.
    #[value(name = "f1-25")]
    F125,
    /// Forza Motorsport / Forza Horizon "Data Out" telemetry, listened for
    /// on `--host` (port 5300 unless given), from any OS. The player's car
    /// only.
    Forza,
    /// Live for Speed: OutGauge and OutSim listened for, InSim connected
    /// to, on `--host` (InSim port 29999 unless given), from any OS.
    Lfs,
    /// BeamNG.drive's OutGauge (and OutSim) telemetry, listened for on
    /// `--host` (port 4444 unless given), from any OS. The player's car
    /// only; never guessed, since other tools use the same port.
    Beamng,
    /// DiRT Rally 2.0, DiRT Rally or DiRT 4 ("extradata 3" UDP), listened
    /// for on `--host` (port 20777 unless given), from any OS. The player's
    /// car only; never guessed, since F1 uses the same port.
    Dirt,
    /// Assetto Corsa Competizione via its shared memory, with the
    /// broadcasting protocol for the other cars (Windows).
    Acc,
    /// RaceRoom Racing Experience via its shared memory (Windows).
    R3e,
    /// Le Mans Ultimate via its shared memory, with its REST API for the pit
    /// menu (Windows).
    Lmu,
    /// rFactor 2 via the rF2SharedMemoryMapPlugin (Windows).
    Rf2,
    /// Replay an NDJSON file recorded with `vr record` / `vr serve --record`.
    Replay,
    /// A generated demo race (no game needed).
    Synthetic,
    /// The generated race with the player's car driven round a made-up
    /// circuit at 60 frames a second: speed, pedals, gears, steering and
    /// wheels as a real car's, each lap a little different. For trying the
    /// analysis (`vr serve --game demo --keep-sessions`).
    Demo,
}

impl Game {
    /// A game being driven, as opposed to a recording or a demo race.
    fn live(self) -> bool {
        !matches!(self, Game::Replay | Game::Synthetic | Game::Demo)
    }
}

#[derive(Debug, Clone, Args)]
pub struct SourceArgs {
    /// Telemetry source. Without it, query commands use a running `vr serve`
    /// and fall back to a one-shot read of the game in a session: iRacing,
    /// Automobilista 2, Assetto Corsa Competizione, Assetto Corsa, RaceRoom,
    /// Le Mans Ultimate, rFactor 2, F1 25, Forza or Live for Speed.
    #[arg(long, value_enum, global = true)]
    pub game: Option<Game>,
    /// The game's PC for `--game ac-udp` (port 9996 unless given); for
    /// `--game f1-25` and `--game forza`, the address to listen on (port
    /// 20777 and 5300 unless given; `0.0.0.0` for a console or another PC),
    /// and for `--game beamng` and `--game dirt` (port 4444 and 20777
    /// unless given);
    /// for `--game lfs`, the PC running Live for Speed (InSim port 29999
    /// unless given).
    #[arg(long, global = true, default_value = "127.0.0.1")]
    pub host: String,
    /// Recording to replay (implies `--game replay`).
    #[arg(long, global = true)]
    pub file: Option<PathBuf>,
    /// Playback speed for replay/synthetic (0 = as fast as possible).
    #[arg(long, global = true)]
    pub speed: Option<f64>,
    /// Stop replay/synthetic at this session time (seconds) for one-off queries.
    #[arg(long, global = true)]
    pub until: Option<f64>,
}

impl SourceArgs {
    /// These choices as `vr` arguments, for running `vr` again with them.
    pub fn to_args(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(g) = self
            .game
            .and_then(|g| clap::ValueEnum::to_possible_value(&g))
        {
            out.extend(["--game".to_string(), g.get_name().to_string()]);
        }
        if self.host != "127.0.0.1" {
            out.extend(["--host".to_string(), self.host.clone()]);
        }
        if let Some(f) = &self.file {
            out.extend(["--file".to_string(), f.to_string_lossy().into_owned()]);
        }
        if let Some(s) = self.speed {
            out.extend(["--speed".to_string(), s.to_string()]);
        }
        if let Some(u) = self.until {
            out.extend(["--until".to_string(), u.to_string()]);
        }
        out
    }

    pub fn explicit(&self) -> bool {
        self.game.is_some() || self.file.is_some()
    }

    pub fn game(&self) -> Game {
        match (self.game, &self.file) {
            (Some(g), _) => g,
            (None, Some(_)) => Game::Replay,
            (None, None) => Game::Iracing,
        }
    }

    /// Where the game leaves telemetry files behind, in the user's documents.
    pub fn recordings(&self, documents: Option<&std::path::Path>) -> Option<PathBuf> {
        match self.game() {
            Game::Iracing => Some(vr_iracing::telemetry_dir(documents?)),
            // The other games leave no telemetry files.
            _ => None,
        }
    }

    /// The game's recordings that `vr serve` reads in after driving: only
    /// when it keeps the sessions and is told to import.
    pub fn inbox(
        &self,
        keep: bool,
        import: bool,
        documents: Option<&std::path::Path>,
    ) -> Option<PathBuf> {
        self.recordings(documents).filter(|_| keep && import)
    }

    /// Whether `vr serve` keeps the sessions: those of real games, not the
    /// demo or a replay, unless told not to.
    /// Sessions are kept when asked (`--keep-sessions`, also for a demo)
    /// or by default for a game being driven.
    pub fn keeps(&self, asked: bool, no_sessions: bool) -> bool {
        asked || self.keeps_sessions(no_sessions)
    }

    pub fn keeps_sessions(&self, no_sessions: bool) -> bool {
        !no_sessions && self.live_game()
    }

    /// A game being driven, as opposed to a recording or a demo race.
    pub fn live_game(&self) -> bool {
        self.game().live()
    }

    pub fn source_kind(&self, live: bool) -> SourceKind {
        match self.game() {
            Game::Replay => SourceKind::Replay,
            Game::Synthetic | Game::Demo => SourceKind::Synthetic,
            _ if live => SourceKind::Live,
            _ => SourceKind::Oneshot,
        }
    }

    pub fn game_id(&self) -> &'static str {
        match self.game() {
            Game::Iracing => "iracing",
            Game::Ams2 => "ams2",
            Game::Ac | Game::AcUdp => vr_ac::GAME,
            Game::F125 => vr_f1::GAME,
            Game::Forza => vr_forza::GAME,
            Game::Lfs => vr_lfs::GAME,
            Game::Beamng => vr_lfs::GAME_BEAMNG,
            Game::Dirt => vr_dirt::GAME,
            Game::R3e => vr_r3e::GAME,
            Game::Acc => vr_acc::GAME,
            Game::Lmu => vr_rf2::GAME_LMU,
            Game::Rf2 => vr_rf2::GAME_RF2,
            Game::Replay => "replay",
            Game::Synthetic | Game::Demo => "synthetic",
        }
    }

    /// What takes commands for the game being read, if it takes any.
    pub fn controller(&self) -> Option<Box<dyn vr_core::Controller>> {
        match self.game() {
            Game::Iracing => Some(Box::new(vr_iracing::IracingController::new())),
            Game::Synthetic | Game::Demo => Some(Box::new(vr_replay::SynthController::default())),
            _ => None,
        }
    }

    /// `default_speed` is used when `--speed` is not given.
    pub fn factory(&self, default_speed: f64) -> anyhow::Result<SourceFactory> {
        let speed = self.speed.unwrap_or(default_speed);
        Ok(match self.game() {
            Game::Iracing if !self.explicit() => Box::new(open_any_live),
            Game::Iracing => Box::new(open_iracing),
            Game::Ams2 => Box::new(open_ams2),
            Game::Ac => Box::new(open_ac),
            Game::R3e => Box::new(open_r3e),
            Game::Acc => Box::new(open_acc),
            Game::Lmu => Box::new(open_lmu),
            Game::Rf2 => Box::new(open_rf2),
            Game::AcUdp => {
                let host = self.host.clone();
                Box::new(move || {
                    vr_ac::open_udp(&host).map(|s| Box::new(s) as Box<dyn TelemetrySource>)
                })
            }
            Game::F125 => {
                let addr = self.host.clone();
                Box::new(move || {
                    vr_f1::open_udp(&addr).map(|s| Box::new(s) as Box<dyn TelemetrySource>)
                })
            }
            Game::Forza => {
                let addr = self.host.clone();
                Box::new(move || {
                    vr_forza::open_udp(&addr).map(|s| Box::new(s) as Box<dyn TelemetrySource>)
                })
            }
            Game::Lfs => {
                let host = self.host.clone();
                Box::new(move || {
                    vr_lfs::open(&host).map(|s| Box::new(s) as Box<dyn TelemetrySource>)
                })
            }
            Game::Beamng => {
                let addr = self.host.clone();
                Box::new(move || {
                    vr_lfs::open_beamng(&addr).map(|s| Box::new(s) as Box<dyn TelemetrySource>)
                })
            }
            Game::Dirt => {
                let addr = self.host.clone();
                Box::new(move || {
                    vr_dirt::open_udp(&addr).map(|s| Box::new(s) as Box<dyn TelemetrySource>)
                })
            }
            Game::Replay => {
                let file = self.file.clone().ok_or_else(|| {
                    anyhow::anyhow!("--game replay needs --file <recording.ndjson>")
                })?;
                Box::new(move || {
                    ReplaySource::open(&file, speed)
                        .map(|s| Box::new(s) as Box<dyn TelemetrySource>)
                })
            }
            Game::Synthetic => {
                Box::new(move || -> Result<Box<dyn TelemetrySource>, SourceError> {
                    Ok(Box::new(SynthSource::new(SynthConfig::default(), speed)))
                })
            }
            Game::Demo => Box::new(move || -> Result<Box<dyn TelemetrySource>, SourceError> {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as i64);
                Ok(Box::new(SynthSource::new(demo_config(now), speed)))
            }),
        })
    }
}

/// The demo race, begun at `now_ms` on the wall clock: its sessions are
/// named for when it ran.
fn demo_config(now_ms: i64) -> SynthConfig {
    SynthConfig {
        epoch_ms: now_ms,
        ..SynthConfig::demo()
    }
}

/// A user writes the results of their sessions in their documents.
fn open_ac() -> Result<Box<dyn TelemetrySource>, SourceError> {
    let docs = dirs::document_dir();
    vr_ac::open_live(docs.as_deref()).map(|s| Box::new(s) as Box<dyn TelemetrySource>)
}

fn open_iracing() -> Result<Box<dyn TelemetrySource>, SourceError> {
    vr_iracing::open_live().map(|s| Box::new(s) as Box<dyn TelemetrySource>)
}

fn open_ams2() -> Result<Box<dyn TelemetrySource>, SourceError> {
    vr_ams2::open_live().map(|s| Box::new(s) as Box<dyn TelemetrySource>)
}

fn open_r3e() -> Result<Box<dyn TelemetrySource>, SourceError> {
    vr_r3e::open_live().map(|s| Box::new(s) as Box<dyn TelemetrySource>)
}

fn open_acc() -> Result<Box<dyn TelemetrySource>, SourceError> {
    vr_acc::open_live().map(|s| Box::new(s) as Box<dyn TelemetrySource>)
}

fn open_lmu() -> Result<Box<dyn TelemetrySource>, SourceError> {
    vr_rf2::open_lmu().map(|s| Box::new(s) as Box<dyn TelemetrySource>)
}

fn open_rf2() -> Result<Box<dyn TelemetrySource>, SourceError> {
    vr_rf2::open_rf2().map(|s| Box::new(s) as Box<dyn TelemetrySource>)
}

/// How long each game gets to show a sample when looking for the one in a
/// session.
const PROBE: Duration = Duration::from_millis(100);

/// The first game that is in a session (iRacing, Automobilista 2, Assetto
/// Corsa, RaceRoom, Le Mans Ultimate, rFactor 2, F1 25); else one that is
/// running; else why none could be opened.
fn open_any_live() -> Result<Box<dyn TelemetrySource>, SourceError> {
    first_live(
        &mut [
            &mut open_iracing,
            &mut open_ams2,
            // Before Assetto Corsa: both games write pages of the same names,
            // and only ACC's adapter tells them apart.
            &mut open_acc,
            &mut open_ac,
            &mut open_r3e,
            &mut open_lmu,
            &mut open_rf2,
            &mut open_f1_sending,
            &mut open_forza_sending,
            &mut open_lfs_sending,
        ],
        PROBE,
    )
}

/// F1 25 at its default address, but only when packets arrive: an open
/// port alone says nothing about the game.
fn open_f1_sending() -> Result<Box<dyn TelemetrySource>, SourceError> {
    sending(vr_f1::open_udp("127.0.0.1")?, PROBE)
}

/// Forza at the conventional port, likewise only when packets arrive.
fn open_forza_sending() -> Result<Box<dyn TelemetrySource>, SourceError> {
    sending(vr_forza::open_udp("127.0.0.1")?, PROBE)
}

/// Live for Speed on this computer, likewise only when it sends.
fn open_lfs_sending() -> Result<Box<dyn TelemetrySource>, SourceError> {
    sending(vr_lfs::open("127.0.0.1")?, PROBE)
}

pub(crate) fn sending(
    mut s: impl TelemetrySource + 'static,
    probe: Duration,
) -> Result<Box<dyn TelemetrySource>, SourceError> {
    match s.poll(probe)? {
        Poll::Frame(f) => Ok(Box::new(Primed {
            inner: Box::new(s),
            first: Some(f),
        })),
        Poll::Idle => Ok(Box::new(s)),
        Poll::Disconnected => Err(SourceError::NotRunning(format!(
            "{}: no telemetry arrived (turn on UDP Telemetry in the game's settings)",
            s.game()
        ))),
    }
}

type Opener<'a> = &'a mut dyn FnMut() -> Result<Box<dyn TelemetrySource>, SourceError>;

pub(crate) fn first_live(
    openers: &mut [Opener<'_>],
    probe: Duration,
) -> Result<Box<dyn TelemetrySource>, SourceError> {
    let mut waiting: Option<Box<dyn TelemetrySource>> = None;
    let mut idle: Option<Box<dyn TelemetrySource>> = None;
    let mut errors = Vec::new();
    for open in openers.iter_mut() {
        match open() {
            Err(e) => errors.push(e),
            Ok(mut s) => match s.poll(probe) {
                Ok(Poll::Frame(f)) => {
                    return Ok(Box::new(Primed {
                        inner: s,
                        first: Some(f),
                    }));
                }
                Ok(Poll::Idle) => {
                    idle.get_or_insert(s);
                }
                Ok(Poll::Disconnected) => {
                    waiting.get_or_insert(s);
                }
                Err(e) => errors.push(e),
            },
        }
    }
    if let Some(s) = idle.or(waiting) {
        return Ok(s);
    }
    let text = errors
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ");
    Err(
        if errors
            .iter()
            .all(|e| matches!(e, SourceError::Unsupported(_)))
        {
            SourceError::Unsupported(text)
        } else {
            SourceError::NotRunning(text)
        },
    )
}

/// A source with the sample it was chosen by still to give.
struct Primed {
    inner: Box<dyn TelemetrySource>,
    first: Option<Box<Frame>>,
}

impl TelemetrySource for Primed {
    fn game(&self) -> &str {
        self.inner.game()
    }

    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }

    fn poll(&mut self, timeout: Duration) -> Result<Poll, SourceError> {
        match self.first.take() {
            Some(f) => Ok(Poll::Frame(f)),
            None => self.inner.poll(timeout),
        }
    }

    fn extras(&mut self) -> Option<Extras> {
        self.inner.extras()
    }

    fn reconnectable(&self) -> bool {
        self.inner.reconnectable()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use std::path::Path;

    #[derive(Parser)]
    struct Cli {
        #[command(flatten)]
        src: SourceArgs,
    }

    fn parse(args: &[&str]) -> SourceArgs {
        Cli::parse_from(std::iter::once("vr").chain(args.iter().copied())).src
    }

    #[test]
    fn assetto_corsa_is_a_live_game() {
        let s = parse(&["--game", "ac"]);
        assert_eq!(s.game(), Game::Ac);
        assert_eq!(s.game_id(), "ac");
        assert_eq!(s.source_kind(true), SourceKind::Live);
        assert_eq!(s.source_kind(false), SourceKind::Oneshot);
        assert_eq!(s.recordings(Some(Path::new("docs"))), None);
        assert!(s.keeps_sessions(false));
        assert!(!s.keeps_sessions(true), "--no-sessions");
        let s = parse(&["--game", "ac-udp", "--host", "gamepc:9000"]);
        assert_eq!((s.game(), s.host.as_str()), (Game::AcUdp, "gamepc:9000"));
        assert_eq!(s.source_kind(true), SourceKind::Live);
        assert!(s.keeps_sessions(false));
        let s = parse(&[]);
        assert_eq!(
            s.recordings(Some(Path::new("docs"))),
            Some(Path::new("docs").join("iRacing").join("telemetry"))
        );
        assert_eq!(s.recordings(None), None, "no documents");
        let docs = Some(Path::new("docs"));
        assert!(s.inbox(true, true, docs).is_some());
        assert_eq!(s.inbox(false, true, docs), None, "sessions not kept");
        assert_eq!(s.inbox(true, false, docs), None, "--no-import");
        assert!(s.keeps_sessions(false));
        assert!(s.keeps(false, false) && s.keeps(true, true));
        assert!(!s.keeps(false, true));
        assert!(s.controller().is_some(), "iRacing takes commands");
        assert!(parse(&["--game", "ac"]).controller().is_none());
        assert!(parse(&["--game", "demo"]).controller().is_some());
        let demo = demo_config(5);
        assert_eq!(demo.epoch_ms, 5);
        for demo in [&["--game", "synthetic"][..], &["--file", "x.ndjson"]] {
            let s = parse(demo);
            assert!(!s.keeps_sessions(false), "{demo:?}");
            assert!(s.keeps(true, false) && !s.keeps(false, false), "{demo:?}");
            assert_eq!(s.recordings(Some(Path::new("docs"))), None);
        }
        assert_eq!(
            (s.game(), s.host.as_str(), s.explicit()),
            (Game::Iracing, "127.0.0.1", false)
        );
    }

    #[test]
    fn the_host_is_passed_on_only_when_not_the_default() {
        assert!(!parse(&[]).to_args().contains(&"--host".to_string()));
        let a = parse(&["--host", "gamepc:9000"]).to_args();
        assert!(
            a.windows(2).any(|w| w == ["--host", "gamepc:9000"]),
            "{a:?}"
        );
    }

    #[test]
    fn neither_game_running() {
        #[cfg(not(windows))]
        {
            let message = |args: &[&str]| match parse(args).factory(1.0).unwrap()() {
                Err(e) => e.to_string(),
                Ok(_) => panic!("a game here"),
            };
            // Without --game every game is looked for; with it, only one.
            let any = message(&[]);
            assert!(
                any.contains("iRacing")
                    && any.contains("Automobilista 2")
                    && any.contains("Assetto Corsa")
                    && any.contains("Assetto Corsa Competizione")
                    && any.contains("RaceRoom")
                    && any.contains("Le Mans Ultimate")
                    && any.contains("rFactor 2"),
                "{any}"
            );
            let one = message(&["--game", "ams2"]);
            assert!(
                one.contains("Automobilista 2") && !one.contains("iRacing"),
                "{one}"
            );
            let one = message(&["--game", "iracing"]);
            assert!(one.contains("iRacing") && !one.contains("Assetto"), "{one}");
            let one = message(&["--game", "ac"]);
            assert!(one.contains("Assetto") && !one.contains("iRacing"), "{one}");
            let one = message(&["--game", "r3e"]);
            assert_eq!(
                one,
                "not supported on this platform: RaceRoom telemetry is only available on Windows"
            );
            for (game, name) in [
                ("acc", "Assetto Corsa Competizione"),
                ("lmu", "Le Mans Ultimate"),
                ("rf2", "rFactor 2"),
            ] {
                assert_eq!(
                    message(&["--game", game]),
                    format!(
                        "not supported on this platform: {name} telemetry is only available on Windows"
                    )
                );
            }
        }
    }

    #[test]
    fn f1_25_is_a_live_game() {
        let s = parse(&["--game", "f1-25"]);
        assert_eq!(s.game(), Game::F125);
        assert_eq!(s.game_id(), "f1-25");
        assert_eq!(s.source_kind(true), SourceKind::Live);
        assert_eq!(s.source_kind(false), SourceKind::Oneshot);
        assert_eq!(s.recordings(Some(Path::new("docs"))), None, "no files");
        assert!(s.keeps_sessions(false));
        assert!(s.live_game());
        let s = parse(&["--game", "f1-25", "--host", "0.0.0.0:20778"]);
        assert_eq!(s.host, "0.0.0.0:20778");
        // Listening: any free port works without a game.
        let mut open = parse(&["--game", "f1-25", "--host", "127.0.0.1:0"])
            .factory(1.0)
            .unwrap();
        let src = open().unwrap();
        assert_eq!(src.game(), "f1-25");
    }

    #[test]
    fn forza_is_a_live_game() {
        let s = parse(&["--game", "forza"]);
        assert_eq!(s.game(), Game::Forza);
        assert_eq!(s.game_id(), "forza");
        assert_eq!(s.source_kind(true), SourceKind::Live);
        assert_eq!(s.recordings(Some(Path::new("docs"))), None, "no files");
        assert!(s.controller().is_none());
        assert!(s.live_game());
        // Listening: any free port works without a game.
        let mut open = parse(&["--game", "forza", "--host", "127.0.0.1:0"])
            .factory(1.0)
            .unwrap();
        assert_eq!(open().unwrap().game(), "forza");
    }

    #[test]
    fn beamng_is_a_live_game() {
        let s = parse(&["--game", "beamng"]);
        assert_eq!(s.game(), Game::Beamng);
        assert_eq!(s.game_id(), "beamng");
        assert_eq!(s.source_kind(true), SourceKind::Live);
        assert!(s.controller().is_none());
        assert!(s.live_game());
        let mut open = parse(&["--game", "beamng", "--host", "127.0.0.1:0"])
            .factory(1.0)
            .unwrap();
        assert_eq!(open().unwrap().game(), "beamng");
    }

    #[test]
    fn dirt_is_a_live_game() {
        let s = parse(&["--game", "dirt"]);
        assert_eq!(s.game(), Game::Dirt);
        assert_eq!(s.game_id(), "dirt");
        assert_eq!(s.source_kind(true), SourceKind::Live);
        assert!(s.controller().is_none());
        assert!(s.live_game());
        let mut open = parse(&["--game", "dirt", "--host", "127.0.0.1:0"])
            .factory(1.0)
            .unwrap();
        assert_eq!(open().unwrap().game(), "dirt");
    }

    #[test]
    fn lfs_is_a_live_game() {
        let s = parse(&["--game", "lfs"]);
        assert_eq!(s.game(), Game::Lfs);
        assert_eq!(s.game_id(), "lfs");
        assert_eq!(s.source_kind(true), SourceKind::Live);
        assert_eq!(s.recordings(Some(Path::new("docs"))), None, "no files");
        assert!(s.controller().is_none());
        assert!(s.live_game());
    }

    #[test]
    fn raceroom_is_a_live_game() {
        let s = parse(&["--game", "r3e"]);
        assert_eq!(s.game(), Game::R3e);
        assert_eq!(s.game_id(), "r3e");
        assert_eq!(s.source_kind(true), SourceKind::Live);
        assert_eq!(s.source_kind(false), SourceKind::Oneshot);
        assert_eq!(s.recordings(Some(Path::new("docs"))), None, "no files");
        assert!(s.controller().is_none());
        assert!(s.keeps_sessions(false));
        assert!(s.live_game());
        assert_eq!(s.to_args(), ["--game", "r3e"]);
    }

    #[test]
    fn le_mans_ultimate_and_rfactor_2_are_live_games() {
        for (arg, game, id) in [
            ("acc", Game::Acc, "acc"),
            ("lmu", Game::Lmu, "lmu"),
            ("rf2", Game::Rf2, "rf2"),
        ] {
            let s = parse(&["--game", arg]);
            assert_eq!(s.game(), game);
            assert_eq!(s.game_id(), id);
            assert_eq!(s.source_kind(true), SourceKind::Live);
            assert_eq!(s.source_kind(false), SourceKind::Oneshot);
            assert_eq!(s.recordings(Some(Path::new("docs"))), None);
            assert!(s.controller().is_none());
            assert!(s.live_game());
        }
        assert_eq!(
            parse(&["--game", "replay"]).source_kind(true),
            SourceKind::Replay
        );
        assert_eq!(
            parse(&["--game", "synthetic"]).source_kind(false),
            SourceKind::Synthetic
        );
    }

    #[test]
    fn automobilista_2_is_a_live_game() {
        let s = parse(&["--game", "ams2"]);
        assert_eq!(s.game(), Game::Ams2);
        assert_eq!(s.game_id(), "ams2");
        assert_eq!(s.source_kind(true), SourceKind::Live);
        assert_eq!(s.source_kind(false), SourceKind::Oneshot);
        assert_eq!(s.recordings(Some(Path::new("docs"))), None, "no files");
        assert!(s.keeps_sessions(false));
        assert!(!s.keeps_sessions(true));
        assert!(s.live_game());
        assert!(!parse(&["--game", "synthetic"]).live_game());
    }

    /// A game that answers the first poll with `first`.
    struct Fake {
        name: &'static str,
        first: Option<Result<Poll, SourceError>>,
    }

    impl TelemetrySource for Fake {
        fn game(&self) -> &str {
            self.name
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities {
                incidents: self.name == "a",
                ..Capabilities::default()
            }
        }
        fn poll(&mut self, _timeout: Duration) -> Result<Poll, SourceError> {
            self.first.take().unwrap_or(Ok(Poll::Idle))
        }
        fn extras(&mut self) -> Option<Extras> {
            Some(Extras {
                info: Some(self.name.into()),
                ..Extras::default()
            })
        }
        fn reconnectable(&self) -> bool {
            self.name != "finite"
        }
    }

    fn frame() -> Box<Frame> {
        let mut src = SynthSource::new(SynthConfig::default(), 0.0);
        match src.poll(Duration::ZERO).unwrap() {
            Poll::Frame(f) => f,
            other => panic!("{other:?}"),
        }
    }

    fn game(
        name: &'static str,
        first: Result<Poll, SourceError>,
    ) -> impl FnMut() -> Result<Box<dyn TelemetrySource>, SourceError> {
        let mut first = Some(first);
        move || {
            Ok(Box::new(Fake {
                name,
                first: first.take(),
            }))
        }
    }

    fn missing(e: SourceError) -> impl FnMut() -> Result<Box<dyn TelemetrySource>, SourceError> {
        let mut e = Some(e);
        move || Err(e.take().unwrap())
    }

    fn pick(openers: &mut [Opener<'_>]) -> Result<Box<dyn TelemetrySource>, SourceError> {
        first_live(openers, Duration::ZERO)
    }

    #[test]
    fn the_game_in_a_session_wins() {
        let (mut a, mut b) = (
            game("a", Ok(Poll::Disconnected)),
            game("b", Ok(Poll::Frame(frame()))),
        );
        let mut s = pick(&mut [&mut a, &mut b]).unwrap();
        assert_eq!(s.game(), "b");
        assert!(!s.capabilities().incidents);
        assert!(
            matches!(s.poll(Duration::ZERO).unwrap(), Poll::Frame(_)),
            "the probe's sample"
        );
        assert!(matches!(s.poll(Duration::ZERO).unwrap(), Poll::Idle));
        assert_eq!(s.extras().unwrap().info, Some("b".into()));
        assert!(s.reconnectable());

        let (mut a, mut b) = (
            game("a", Ok(Poll::Frame(frame()))),
            game("b", Ok(Poll::Frame(frame()))),
        );
        let s = pick(&mut [&mut a, &mut b]).unwrap();
        assert_eq!(s.game(), "a", "in order");
        assert!(s.capabilities().incidents);
        let mut f = game("finite", Ok(Poll::Frame(frame())));
        assert!(!pick(&mut [&mut f]).unwrap().reconnectable());
    }

    #[test]
    fn a_listening_game_counts_only_when_it_sends() {
        let e = sending(
            Fake {
                name: "f1-25",
                first: Some(Ok(Poll::Disconnected)),
            },
            Duration::ZERO,
        )
        .err()
        .unwrap();
        assert!(
            matches!(&e, SourceError::NotRunning(m) if m.starts_with("f1-25: no telemetry")),
            "{e}"
        );
        let mut s = sending(
            Fake {
                name: "f1-25",
                first: Some(Ok(Poll::Frame(frame()))),
            },
            Duration::ZERO,
        )
        .unwrap();
        assert!(matches!(s.poll(Duration::ZERO).unwrap(), Poll::Frame(_)));
        let mut s = sending(
            Fake {
                name: "f1-25",
                first: Some(Ok(Poll::Idle)),
            },
            Duration::ZERO,
        )
        .unwrap();
        assert_eq!(s.game(), "f1-25");
        assert!(matches!(s.poll(Duration::ZERO).unwrap(), Poll::Idle));
        let failing = Fake {
            name: "f1-25",
            first: Some(Err(SourceError::Format("bad".into()))),
        };
        assert!(sending(failing, Duration::ZERO).is_err());
    }

    #[test]
    fn running_beats_not_in_a_session() {
        let (mut a, mut b) = (game("a", Ok(Poll::Disconnected)), game("b", Ok(Poll::Idle)));
        assert_eq!(pick(&mut [&mut a, &mut b]).unwrap().game(), "b");
        let (mut a, mut b) = (
            game("a", Ok(Poll::Disconnected)),
            missing(SourceError::NotRunning("b".into())),
        );
        assert_eq!(pick(&mut [&mut a, &mut b]).unwrap().game(), "a");
        let (mut a, mut b) = (
            game("a", Ok(Poll::Disconnected)),
            game("b", Ok(Poll::Disconnected)),
        );
        assert_eq!(pick(&mut [&mut a, &mut b]).unwrap().game(), "a");
    }

    #[test]
    fn says_why_nothing_opened() {
        let (mut a, mut b) = (
            missing(SourceError::Unsupported("x".into())),
            missing(SourceError::Unsupported("y".into())),
        );
        let e = pick(&mut [&mut a, &mut b]).err().unwrap();
        assert!(
            matches!(&e, SourceError::Unsupported(m) if m.contains("x") && m.contains("; ")),
            "{e}"
        );
        let (mut a, mut b) = (
            missing(SourceError::Unsupported("x".into())),
            game("b", Err(SourceError::Format("torn".into()))),
        );
        let e = pick(&mut [&mut a, &mut b]).err().unwrap();
        assert!(
            matches!(&e, SourceError::NotRunning(m) if m.contains("torn")),
            "{e}"
        );
    }
}
