use std::path::PathBuf;

use clap::Parser;
use shadcn_iced::prelude::*;
use vr_server::SessionStore;
use vr_studio::app::App;

/// Analyse kept sessions: laps on one distance, corner by corner.
#[derive(Debug, Parser)]
#[command(name = "vr-studio", version)]
struct Args {
    /// Where sessions are kept (default: where `vr serve` keeps them).
    #[arg(long)]
    sessions: Option<PathBuf>,
    /// The AI coach: an ACP agent's command line, or its JSON config.
    #[arg(long, env = "VR_STUDIO_AGENT", default_value = vr_agent::DEFAULT_AGENT)]
    agent: String,
    /// Where the agent works (default: here). Its `vr` and its skill are
    /// the ones found from there.
    #[arg(long)]
    cwd: Option<PathBuf>,
}

fn main() -> iced::Result {
    let args = Args::parse();
    let dir = args.sessions.unwrap_or_else(vr_server::sessions_dir);
    let cwd = args
        .cwd
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let coach = vr_studio::coach::command(&args.agent, std::path::absolute(&cwd).unwrap_or(cwd));
    // Before `.shadcn_iced()`, which reads the family for the default font.
    shadcn_iced::font::set_sans(vr_studio::fonts::FAMILY);
    iced::application(
        move || {
            let (app, task) = App::boot(SessionStore::new(dir.clone()));
            (app.with_coach(coach.clone()), task)
        },
        App::update,
        App::view,
    )
    .title(App::title)
    .subscription(App::subscription)
    .theme(|_: &App| shadcn_iced::theme::zinc(Mode::Dark).build())
    // Before the fonts and `.shadcn_iced()`, which add to these.
    .settings(iced::Settings {
        default_text_size: vr_studio::scale::BODY.into(),
        ..Default::default()
    })
    .window(iced::window::Settings {
        size: iced::Size::new(1440.0, 900.0),
        min_size: Some(iced::Size::new(1100.0, 640.0)),
        ..Default::default()
    })
    .shadcn_iced()
    .font(vr_studio::fonts::FILES[0])
    .font(vr_studio::fonts::FILES[1])
    .font(vr_studio::fonts::FILES[2])
    .run()
}
