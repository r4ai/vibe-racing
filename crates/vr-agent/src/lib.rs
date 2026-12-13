//! The agent side of vibe-racing's frontends: one long-lived ACP session
//! with a coding agent (Claude Code, Codex...), and the policy that answers
//! its permission requests. The radio asks it on the driver's behalf; the
//! studio asks it for coaching. The agent itself reads telemetry with `vr`.

pub mod agent;
pub mod command;
pub mod policy;

/// Claude Code over ACP, pinned: `npx` without a version fetches whatever is
/// newest on every start.
pub const DEFAULT_AGENT: &str = "npx -y @agentclientprotocol/claude-agent-acp@0.107.0";
