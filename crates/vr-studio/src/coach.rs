//! The AI coach: one ACP session with a coding agent (Claude Code by
//! default), kept for as long as the studio runs. The studio sends it the
//! brief of what is on screen ([`vr_lab::coach::brief`]); the agent answers
//! and may run `vr lab` to look further. Its permission requests are
//! answered by the radio's safe policy: reads and `vr` commands only.

use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;

use agent_client_protocol::AcpAgent;
use iced::futures::{SinkExt, Stream};
use tokio::sync::mpsc::UnboundedSender;
use vr_agent::agent::{AgentCmd, AgentEvent, AgentLink, Renew, SessionConfig};
use vr_agent::policy::Permissions;

/// Starts the agent. Called on the runtime of the studio's tasks.
pub type Connect = Arc<dyn Fn() -> AgentLink + Send + Sync>;

/// What the coach's session tells the studio.
#[derive(Debug, Clone)]
pub enum Event {
    /// Where to send the prompts.
    Ready(UnboundedSender<AgentCmd>),
    Agent(AgentEvent),
}

/// The rules sent with the first question: how to coach, and how to
/// answer on the board.
pub fn primer() -> String {
    format!("{}\n{}", vr_lab::coach::PRIMER, vr_lab::board::PRIMER)
}

/// How the coach's session is set up.
pub fn session(cwd: PathBuf) -> SessionConfig {
    SessionConfig {
        cwd,
        permissions: Permissions::Safe,
        options: Vec::new(),
        primer: Some(primer()),
        // Questions about one session are few; the cache keeps them cheap.
        renew: Renew::NEVER,
    }
}

/// The agent of a command line (`npx ...` or an ACP JSON config).
pub fn command(command: &str, cwd: PathBuf) -> Connect {
    let command = vr_agent::command::resolve(command);
    Arc::new(move || match AcpAgent::from_str(&command) {
        Ok(acp) => AgentLink::spawn(acp, session(cwd.clone())),
        Err(e) => AgentLink::failed(format!("エージェントのコマンドが読めません: {e}")),
    })
}

/// Starts the agent and passes on what it says, until it closes.
pub fn stream(connect: Connect) -> impl Stream<Item = Event> {
    iced::stream::channel(64, async move |mut out| {
        let mut link = connect();
        if out.send(Event::Ready(link.tx.clone())).await.is_err() {
            return;
        }
        while let Some(event) = link.rx.recv().await {
            let closed = matches!(event, AgentEvent::Closed { .. });
            if out.send(Event::Agent(event)).await.is_err() {
                return;
            }
            if closed {
                return;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use iced::futures::StreamExt;
    use vr_agent::agent::fake;

    use super::*;

    #[tokio::test]
    async fn the_stream_hands_over_the_sender_then_what_the_agent_says() {
        let prompts = Arc::new(Mutex::new(Vec::new()));
        let seen = prompts.clone();
        let connect: Connect = Arc::new(move || {
            AgentLink::spawn(
                fake::agent(&["ブレーキを", "5 m 奥へ。"], seen.clone()),
                session(std::env::temp_dir()),
            )
        });
        let mut events = Box::pin(stream(connect));
        let next = async |s: &mut std::pin::Pin<Box<_>>| {
            tokio::time::timeout(Duration::from_secs(5), StreamExt::next(s))
                .await
                .expect("coach event timed out")
                .expect("coach stream ended")
        };
        let Event::Ready(tx) = next(&mut events).await else {
            panic!("the sender comes first");
        };
        let Event::Agent(AgentEvent::Ready { name }) = next(&mut events).await else {
            panic!("then the agent");
        };
        assert_eq!(name, "fake-agent");
        tx.send(AgentCmd::Prompt {
            turn: 1,
            text: "T1 は？".into(),
            keep: true,
        })
        .unwrap();
        let mut said = String::new();
        loop {
            match next(&mut events).await {
                Event::Agent(AgentEvent::Chunk { turn: 1, text }) => said.push_str(&text),
                Event::Agent(AgentEvent::TurnEnd { turn: 1, .. }) => break,
                _ => {}
            }
        }
        assert_eq!(said, "ブレーキを5 m 奥へ。");
        let sent = prompts.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert!(
            sent[0].starts_with(&primer()) && sent[0].ends_with("T1 は？"),
            "the rules come with the first question: {sent:?}"
        );
    }

    #[tokio::test]
    async fn a_closed_agent_ends_the_stream() {
        let connect: Connect = Arc::new(|| AgentLink::failed("no agent".into()));
        let events: Vec<Event> = stream(connect).collect().await;
        assert_eq!(events.len(), 2, "{events:?}");
        assert!(matches!(
            &events[1],
            Event::Agent(AgentEvent::Closed { error: Some(e) }) if e == "no agent"
        ));
    }

    #[test]
    fn a_bad_command_closes_with_why() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mut link = command("{not json", std::env::temp_dir())();
            let ev = link.rx.recv().await.unwrap();
            assert!(
                matches!(&ev, AgentEvent::Closed { error: Some(e) } if e.starts_with("エージェントのコマンドが読めません")),
                "{ev:?}"
            );
        });
        let s = session(PathBuf::from("/x"));
        assert_eq!(s.permissions, Permissions::Safe);
        assert_eq!(s.primer, Some(primer()));
        assert!(primer().contains("【ダッシュボードで答える】"));
        assert_eq!(s.renew, Renew::NEVER);
    }
}
