//! `vr mcp`: every question `vr` answers, as tools of a Model Context
//! Protocol server on stdin/stdout. The tools are the CLI's own commands,
//! read from its definition, so a command added to `vr` is a tool at once;
//! each call runs `vr` itself, exactly as an agent would on the shell.

use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

use clap::{Arg, ArgAction};
use serde_json::{Map, Value, json};

/// The protocol versions spoken, newest first.
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

/// Commands that are not questions: they run for long, or change things
/// outside the race (installing, recording), or are this server.
const NOT_TOOLS: [&str; 6] = ["serve", "record", "watch", "skill", "mcp", "help"];
/// Subcommands that change or move the kept sessions: the driver's to do.
const NOT_SUBTOOLS: [&str; 3] = ["sessions_delete", "sessions_import", "sessions_export"];
/// Arguments a tool does not take: streaming, and the globals the server
/// itself was started with.
const NOT_ARGS: [&str; 10] = [
    "hz", "format", "server", "game", "host", "file", "speed", "until", "help", "version",
];

/// A tool: the command path and its arguments.
#[derive(Debug, Clone)]
pub struct Tool {
    pub name: String,
    pub path: Vec<String>,
    pub description: String,
    pub args: Vec<ToolArg>,
}

#[derive(Debug, Clone)]
pub struct ToolArg {
    pub name: String,
    pub help: String,
    pub kind: Kind,
    pub positional: bool,
    pub required: bool,
    pub choices: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Flag,
    Text,
    /// Several words (`vr channels oil temp`).
    Many,
}

/// Every question `vr` answers, from its command definition.
pub fn tools(root: &clap::Command) -> Vec<Tool> {
    let mut out = Vec::new();
    walk(root, &mut Vec::new(), &mut out);
    out
}

fn walk(cmd: &clap::Command, path: &mut Vec<String>, out: &mut Vec<Tool>) {
    for sub in cmd.get_subcommands() {
        let name = sub.get_name().to_string();
        if path.is_empty() && NOT_TOOLS.contains(&name.as_str()) || name == "help" {
            continue;
        }
        path.push(name);
        if sub.has_subcommands() {
            walk(sub, path, out);
        } else if !NOT_SUBTOOLS.contains(&path.join("_").as_str()) {
            out.push(Tool {
                name: path.join("_").replace('-', "_"),
                path: path.clone(),
                description: sub
                    .get_long_about()
                    .or(sub.get_about())
                    .map(|s| s.to_string())
                    .unwrap_or_default(),
                args: sub
                    .get_arguments()
                    .filter(|a| !NOT_ARGS.contains(&a.get_id().as_str()) && !a.is_global_set())
                    .map(tool_arg)
                    .collect(),
            });
        }
        path.pop();
    }
}

fn tool_arg(a: &Arg) -> ToolArg {
    let flag = matches!(a.get_action(), ArgAction::SetTrue | ArgAction::SetFalse);
    let many = matches!(a.get_action(), ArgAction::Append)
        || a.get_num_args().is_some_and(|n| n.max_values() > 1);
    let mut help = a.get_help().map(|s| s.to_string()).unwrap_or_default();
    if let Some(d) = a.get_default_values().first().filter(|_| !flag) {
        help = format!("{help} (default {})", d.to_string_lossy())
            .trim()
            .to_string();
    }
    ToolArg {
        name: a.get_id().to_string(),
        help,
        kind: if flag {
            Kind::Flag
        } else if many {
            Kind::Many
        } else {
            Kind::Text
        },
        positional: a.is_positional(),
        required: a.is_required_set(),
        choices: if flag {
            Vec::new()
        } else {
            a.get_possible_values()
                .iter()
                .filter(|v| !v.is_hide_set())
                .map(|v| v.get_name().to_string())
                .collect()
        },
    }
}

impl Tool {
    /// The JSON schema of the tool's input.
    pub fn schema(&self) -> Value {
        let mut props = Map::new();
        let mut required = Vec::new();
        for a in &self.args {
            let mut p = match a.kind {
                Kind::Flag => json!({"type": "boolean"}),
                Kind::Many => json!({"type": "array", "items": {"type": "string"}}),
                Kind::Text => json!({"type": "string"}),
            };
            if !a.help.is_empty() {
                p["description"] = a.help.clone().into();
            }
            if !a.choices.is_empty() {
                p["enum"] = a.choices.clone().into();
            }
            if a.required {
                required.push(a.name.clone());
            }
            props.insert(a.name.clone(), p);
        }
        props.insert(
            "format".into(),
            json!({"type": "string", "enum": ["text", "json"], "description": "text (default): compact lines for answering on the radio; json: every field"}),
        );
        props.insert(
            "select".into(),
            json!({"type": "string", "description": "Only these values of the JSON answer: a path like `ahead.gap_s`, `rows[0].car.number`, `frame.cars[number=23].extra`, `laps[*].time_s`, `laps[-1]`; several separated by commas"}),
        );
        json!({"type": "object", "properties": props, "required": required})
    }

    /// The command line of a call.
    pub fn argv(&self, input: &Map<String, Value>) -> Result<Vec<String>, String> {
        let mut argv = self.path.clone();
        for a in &self.args {
            let Some(v) = input.get(&a.name).filter(|v| !v.is_null()) else {
                if a.required {
                    return Err(format!("`{}` is needed", a.name));
                }
                continue;
            };
            let flag = format!("--{}", a.name.replace('_', "-"));
            match a.kind {
                Kind::Flag => {
                    if v.as_bool().unwrap_or(false) {
                        argv.push(flag);
                    }
                }
                Kind::Many => {
                    let words: Vec<String> = match v {
                        Value::Array(a) => a.iter().map(word).collect(),
                        other => word(other).split_whitespace().map(str::to_string).collect(),
                    };
                    if !a.positional {
                        for w in words {
                            argv.push(flag.clone());
                            argv.push(w);
                        }
                    } else {
                        argv.extend(words);
                    }
                }
                Kind::Text => {
                    if !a.positional {
                        argv.push(flag);
                    }
                    argv.push(word(v));
                }
            }
        }
        let known: Vec<&str> = self
            .args
            .iter()
            .map(|a| a.name.as_str())
            .chain(["format", "select"])
            .collect();
        if let Some(k) = input.keys().find(|k| !known.contains(&k.as_str())) {
            return Err(format!("`{}` takes no `{k}`", self.name));
        }
        if let Some(f) = input.get("format").and_then(Value::as_str) {
            argv.extend(["--format".to_string(), f.to_string()]);
        }
        if let Some(s) = input.get("select").and_then(Value::as_str) {
            argv.extend(["--select".to_string(), s.to_string()]);
        }
        Ok(argv)
    }
}

fn word(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// How a call is answered: the command line and how long it may take.
pub trait Runner {
    fn run(&self, argv: &[String]) -> (bool, String);
}

/// Runs `vr` itself with the globals the server was started with.
pub struct SelfRunner {
    pub exe: std::path::PathBuf,
    pub globals: Vec<String>,
    pub timeout: Duration,
}

impl Runner for SelfRunner {
    fn run(&self, argv: &[String]) -> (bool, String) {
        let child = Command::new(&self.exe)
            .args(argv)
            .args(&self.globals)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let child = match child {
            Ok(c) => c,
            Err(e) => return (false, format!("cannot run vr: {e}")),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let id = child.id();
        std::thread::spawn(move || {
            let _ = tx.send(child.wait_with_output());
        });
        match rx.recv_timeout(self.timeout) {
            Ok(Ok(out)) => {
                let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
                let err = String::from_utf8_lossy(&out.stderr);
                // Exit 3: no data yet. Still an answer, not a failure.
                let ok = out.status.success() || out.status.code() == Some(3);
                if !err.trim().is_empty() && (!ok || text.trim().is_empty()) {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(err.trim());
                }
                (ok, text)
            }
            Ok(Err(e)) => (false, format!("vr failed: {e}")),
            Err(_) => {
                kill(id);
                (false, format!("no answer within {:?}", self.timeout))
            }
        }
    }
}

fn kill(pid: u32) {
    #[cfg(unix)]
    let _ = Command::new("kill").arg(pid.to_string()).status();
    #[cfg(windows)]
    let _ = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/F"])
        .status();
}

const INSTRUCTIONS: &str = "Live race telemetry for a race engineer. Start with `brief` (position, gaps and their trend, pace, fuel, flags, latest events); \
then the tool the question needs: `driver` for any car, `gap`, `standings`, `laps`, `sectors`, `strategy`, `forecast`, `fuel`, `car`, `handling`, `setup`. \
`query` asks the kept sessions and the race right now anything in SQL (DuckDB; `query` with `schema` tells the tables). \
`channels` and `info` read every value the game publishes under its own name. Every tool takes `select` to return only some values of its JSON.";

/// The answer to one request, or none for a notification.
pub fn handle(tools: &[Tool], runner: &dyn Runner, req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(Value::Null);
    let result: Result<Value, (i64, String)> = match method {
        "initialize" => {
            let asked = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(VERSIONS[0]);
            let version = VERSIONS
                .iter()
                .find(|v| **v == asked)
                .copied()
                .unwrap_or(VERSIONS[0]);
            Ok(json!({
                "protocolVersion": version,
                "capabilities": {"tools": {"listChanged": false}, "prompts": {"listChanged": false}},
                "serverInfo": {"name": "vibe-racing", "version": env!("CARGO_PKG_VERSION")},
                "instructions": INSTRUCTIONS,
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({
            "tools": tools.iter().map(|t| json!({
                "name": t.name,
                "description": t.description,
                "inputSchema": t.schema(),
            })).collect::<Vec<_>>()
        })),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let empty = Map::new();
            let input = params
                .get("arguments")
                .and_then(Value::as_object)
                .unwrap_or(&empty);
            match tools.iter().find(|t| t.name == name) {
                None => Err((-32602, format!("no tool `{name}`"))),
                Some(t) => Ok(match t.argv(input) {
                    Err(e) => json!({"content": [{"type": "text", "text": e}], "isError": true}),
                    Ok(argv) => {
                        let (ok, text) = runner.run(&argv);
                        json!({"content": [{"type": "text", "text": text}], "isError": !ok})
                    }
                }),
            }
        }
        "prompts/list" => Ok(json!({"prompts": [{
            "name": "race-engineer",
            "description": "How to answer a driver on the radio as a race engineer, with these tools",
        }]})),
        "prompts/get" => match params.get("name").and_then(Value::as_str) {
            Some("race-engineer") => Ok(json!({
                "description": "Race engineer",
                "messages": [{"role": "user", "content": {"type": "text", "text": crate::skill::text()}}],
            })),
            other => Err((-32602, format!("no prompt `{}`", other.unwrap_or("")))),
        },
        // Notifications want no answer.
        m if m.starts_with("notifications/") => return None,
        m => Err((-32601, format!("no method `{m}`"))),
    };
    let id = id?;
    Some(match result {
        Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
        Err((code, message)) => {
            json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
        }
    })
}

/// Serves requests, one JSON object per line, until stdin ends.
pub fn serve(
    tools: &[Tool],
    runner: &dyn Runner,
    input: impl BufRead,
    mut output: impl Write,
) -> std::io::Result<()> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(Value::Array(batch)) => {
                let all: Vec<Value> = batch
                    .iter()
                    .filter_map(|r| handle(tools, runner, r))
                    .collect();
                (!all.is_empty()).then_some(Value::Array(all))
            }
            Ok(req) => handle(tools, runner, &req),
            Err(e) => Some(json!({
                "jsonrpc": "2.0", "id": null,
                "error": {"code": -32700, "message": format!("not JSON: {e}")},
            })),
        };
        if let Some(a) = answer {
            writeln!(output, "{a}")?;
            output.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use std::cell::RefCell;

    #[derive(Parser)]
    struct Cli {
        #[command(subcommand)]
        cmd: Cmd,
        #[arg(long, global = true)]
        format: Option<String>,
    }

    #[derive(clap::Subcommand)]
    enum Cmd {
        /// The race in a few lines.
        Brief,
        /// One car.
        Driver {
            /// Which car.
            car: Option<String>,
            /// Laps averaged.
            #[arg(long, default_value_t = 5)]
            laps: usize,
            #[arg(long)]
            overall: bool,
            /// Updates a second.
            #[arg(long, default_value_t = 1.0)]
            hz: f64,
        },
        /// Values by name.
        Channels {
            filter: Vec<String>,
        },
        Info {
            #[arg(required = true)]
            path: String,
        },
        Sessions {
            #[command(subcommand)]
            cmd: Sub,
        },
        Serve,
        Mcp,
    }

    #[derive(clap::Subcommand)]
    enum Sub {
        /// Kept sessions.
        List,
        Delete {
            id: String,
        },
    }

    fn all() -> Vec<Tool> {
        tools(&<Cli as clap::CommandFactory>::command())
    }

    fn tool(name: &str) -> Tool {
        all().into_iter().find(|t| t.name == name).unwrap()
    }

    fn args(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    struct Fake {
        calls: RefCell<Vec<Vec<String>>>,
        answer: (bool, String),
    }

    impl Fake {
        fn new(ok: bool, text: &str) -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                answer: (ok, text.into()),
            }
        }
    }

    impl Runner for Fake {
        fn run(&self, argv: &[String]) -> (bool, String) {
            self.calls.borrow_mut().push(argv.to_vec());
            self.answer.clone()
        }
    }

    #[test]
    fn the_questions_are_tools_and_the_rest_are_not() {
        let names: Vec<String> = all().into_iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            ["brief", "driver", "channels", "info", "sessions_list"]
        );
        let d = tool("driver");
        assert_eq!(d.description, "One car");
        assert_eq!(
            d.args.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["car", "laps", "overall"],
            "streaming and global arguments are not the tool's"
        );
    }

    #[test]
    fn the_schema_tells_types_defaults_and_what_is_needed() {
        let s = tool("driver").schema();
        assert_eq!(
            s["properties"]["car"],
            json!({"type": "string", "description": "Which car"})
        );
        assert_eq!(
            s["properties"]["laps"],
            json!({"type": "string", "description": "Laps averaged (default 5)"})
        );
        assert_eq!(s["properties"]["overall"], json!({"type": "boolean"}));
        assert_eq!(s["properties"]["format"]["enum"], json!(["text", "json"]));
        assert_eq!(s["properties"]["select"]["type"], "string");
        assert_eq!(s["required"], json!([]));
        let s = tool("channels").schema();
        assert_eq!(s["properties"]["filter"]["type"], "array");
        assert_eq!(tool("info").schema()["required"], json!(["path"]));
    }

    #[test]
    fn many_values_hidden_choices_and_single_values() {
        use clap::builder::PossibleValue;
        let kind = |a: Arg| tool_arg(&a).kind;
        let set = || Arg::new("x").long("x").action(ArgAction::Set);
        assert!(matches!(kind(set().num_args(1..)), Kind::Many));
        assert!(matches!(kind(set().num_args(2)), Kind::Many));
        assert!(matches!(kind(set().num_args(1)), Kind::Text));
        assert!(matches!(kind(set()), Kind::Text));
        let c = tool_arg(&set().value_parser([
            PossibleValue::new("shown"),
            PossibleValue::new("hidden").hide(true),
        ]));
        assert_eq!(c.choices, ["shown"]);
    }

    #[test]
    fn a_call_is_a_command_line() {
        let d = tool("driver");
        assert_eq!(
            d.argv(&args(json!({
                "car": "ahead", "laps": 3, "overall": true, "format": "json", "select": "car"
            })))
            .unwrap(),
            [
                "driver",
                "ahead",
                "--laps",
                "3",
                "--overall",
                "--format",
                "json",
                "--select",
                "car"
            ]
        );
        assert_eq!(
            d.argv(&args(json!({"overall": false, "car": null})))
                .unwrap(),
            ["driver"]
        );
        let c = tool("channels");
        assert_eq!(
            c.argv(&args(json!({"filter": ["oil", "temp"]}))).unwrap(),
            ["channels", "oil", "temp"]
        );
        assert_eq!(
            c.argv(&args(json!({"filter": "oil temp"}))).unwrap(),
            ["channels", "oil", "temp"]
        );
        assert_eq!(
            tool("sessions_list").argv(&Map::new()).unwrap(),
            ["sessions", "list"]
        );
        assert_eq!(
            tool("info").argv(&Map::new()).unwrap_err(),
            "`path` is needed"
        );
        assert_eq!(
            d.argv(&args(json!({"nope": 1}))).unwrap_err(),
            "`driver` takes no `nope`"
        );
    }

    fn call(runner: &dyn Runner, req: Value) -> Value {
        handle(&all(), runner, &req).unwrap()
    }

    #[test]
    fn the_protocol_is_spoken() {
        let r = Fake::new(true, "P4");
        let init = call(
            &r,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                   "params": {"protocolVersion": "2025-03-26"}}),
        );
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init["result"]["serverInfo"]["name"], "vibe-racing");
        let newer = call(
            &r,
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                   "params": {"protocolVersion": "2099-01-01"}}),
        );
        assert_eq!(newer["result"]["protocolVersion"], VERSIONS[0]);
        assert_eq!(
            call(&r, json!({"jsonrpc": "2.0", "id": "a", "method": "ping"})),
            json!({"jsonrpc": "2.0", "id": "a", "result": {}})
        );
        assert_eq!(
            handle(
                &all(),
                &r,
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"})
            ),
            None
        );
        assert_eq!(
            handle(
                &all(),
                &r,
                &json!({"jsonrpc": "2.0", "id": 9, "method": "notifications/cancelled"})
            ),
            None,
            "a notification is not answered, even with an id"
        );
        let list = call(
            &r,
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        );
        assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 5);
        assert_eq!(list["result"]["tools"][0]["name"], "brief");

        let ok = call(
            &r,
            json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
                   "params": {"name": "driver", "arguments": {"car": "p1"}}}),
        );
        assert_eq!(
            ok["result"],
            json!({"content": [{"type": "text", "text": "P4"}], "isError": false})
        );
        assert_eq!(
            *r.calls.borrow(),
            [vec!["driver".to_string(), "p1".to_string()]]
        );
        let bad = call(
            &r,
            json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call",
                   "params": {"name": "info", "arguments": {}}}),
        );
        assert_eq!(bad["result"]["isError"], true);
        assert_eq!(r.calls.borrow().len(), 1, "a bad call runs nothing");
        let failed = call(
            &Fake::new(false, "not found: car #9"),
            json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call",
                   "params": {"name": "brief"}}),
        );
        assert_eq!(failed["result"]["isError"], true);
        assert_eq!(failed["result"]["content"][0]["text"], "not found: car #9");
        let none = call(
            &r,
            json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call",
                   "params": {"name": "serve"}}),
        );
        assert_eq!(none["error"]["code"], -32602);
        let unknown = call(&r, json!({"jsonrpc": "2.0", "id": 7, "method": "nope"}));
        assert_eq!(unknown["error"]["code"], -32601);

        let prompts = call(
            &r,
            json!({"jsonrpc": "2.0", "id": 8, "method": "prompts/list"}),
        );
        assert_eq!(prompts["result"]["prompts"][0]["name"], "race-engineer");
        let prompt = call(
            &r,
            json!({"jsonrpc": "2.0", "id": 9, "method": "prompts/get",
                   "params": {"name": "race-engineer"}}),
        );
        let text = prompt["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap();
        assert!(text.contains("<!-- SKILL.md -->"), "{}", &text[..80]);
        assert!(text.contains("<!-- references/commands.md -->"));
        let no = call(
            &r,
            json!({"jsonrpc": "2.0", "id": 10, "method": "prompts/get", "params": {"name": "x"}}),
        );
        assert_eq!(no["error"]["code"], -32602);
    }

    #[test]
    fn lines_and_batches_are_answered_in_turn() {
        let r = Fake::new(true, "ok");
        let input = [
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
            "",
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"[{"jsonrpc":"2.0","id":2,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/x"}]"#,
            r#"[{"jsonrpc":"2.0","method":"notifications/x"}]"#,
            "not json",
        ]
        .join("\n");
        let mut out = Vec::new();
        serve(&all(), &r, input.as_bytes(), &mut out).unwrap();
        let lines: Vec<Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0]["id"], 1);
        assert_eq!(lines[1], json!([{"jsonrpc": "2.0", "id": 2, "result": {}}]));
        assert_eq!(lines[2]["error"]["code"], -32700);
        assert_eq!(lines[2]["id"], Value::Null);
    }

    #[test]
    fn vr_itself_answers_and_slow_answers_are_cut() {
        #[cfg(unix)]
        {
            let sh = |script: &str, timeout_ms: u64| {
                SelfRunner {
                    exe: "/bin/sh".into(),
                    globals: vec![],
                    timeout: Duration::from_millis(timeout_ms),
                }
                .run(&["-c".to_string(), script.to_string()])
            };
            assert_eq!(sh("echo P4", 5000), (true, "P4\n".to_string()));
            assert_eq!(
                sh("echo no data >&2; exit 3", 5000),
                (true, "no data".to_string()),
                "no data yet is an answer"
            );
            assert_eq!(
                sh("echo half; echo broken >&2; exit 1", 5000),
                (false, "half\n\nbroken".to_string())
            );
            assert_eq!(
                sh("echo fine; echo warn >&2", 5000),
                (true, "fine\n".to_string()),
                "warnings beside an answer are left out"
            );
            let (ok, text) = sh("sleep 5", 100);
            assert!(!ok && text.starts_with("no answer within"), "{text}");
        }
        let missing = SelfRunner {
            exe: "/no/such/vr".into(),
            globals: vec![],
            timeout: Duration::from_secs(1),
        }
        .run(&[]);
        assert!(
            !missing.0 && missing.1.starts_with("cannot run vr"),
            "{missing:?}"
        );
    }
}
