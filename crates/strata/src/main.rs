//! strata: command-line client for strata-core.
//!
//! Every command is a thin JSON-RPC call (see docs/protocol.md); the daemon
//! does the work. `strata call` reaches any method, for scripts and for
//! methods without a dedicated command yet.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use serde_json::{json, Value};
use strata_ipc::{Client, ProjectInfo, WindowInfo};

mod hook;

#[derive(Parser)]
#[command(name = "strata", version, about = "Control the strata desktop")]
struct Cli {
    /// Print the daemon's JSON reply instead of a summary.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Projects: a repository with its own workspace and terminals.
    #[command(subcommand)]
    Project(ProjectCommand),
    /// Notification history and focus mode.
    #[command(subcommand, alias = "notification")]
    Notifications(NotificationsCommand),
    /// Windows strata knows about.
    #[command(subcommand)]
    Window(WindowCommand),
    /// Coding agents (Claude Code) and the hook they report through.
    #[command(subcommand)]
    Agent(AgentCommand),
    /// Print the state the UI draws (and follow it with --watch).
    State {
        /// Keep printing updates, one JSON object per line.
        #[arg(long)]
        watch: bool,
        /// Only these parts (repeatable).
        #[arg(long = "part")]
        parts: Vec<String>,
    },
    /// Check that strata-core is running.
    Ping,
    /// Call any method: `strata call project.list` or
    /// `strata call project.open '{"path": "/src/x"}'`.
    Call {
        method: String,
        /// JSON params.
        params: Option<String>,
    },
}

#[derive(Subcommand)]
enum ProjectCommand {
    /// Open a project (creating it on first use) and switch to it. Its
    /// hidden windows come back and saved terminals are restored.
    Open {
        /// A directory in the repository, or an existing project's name.
        /// Defaults to the current directory.
        target: Option<String>,
    },
    /// List projects, most recently opened first.
    List,
    /// Hide a project's windows. Defaults to the focused project.
    Close { project: Option<String> },
}

#[derive(Subcommand)]
enum NotificationsCommand {
    /// Show the history, newest first (* marks unread).
    List {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Delete the history, closing every open notification.
    Clear,
    /// Turn focus mode on or off for a project (toggles the focused
    /// project by default). In focus mode only critical notifications and
    /// the project's own agents interrupt; the rest go to the history.
    Focus {
        /// A project id, name, workspace or path.
        project: Option<String>,
        #[arg(long, conflicts_with = "off")]
        on: bool,
        #[arg(long)]
        off: bool,
    },
}

#[derive(Subcommand)]
enum AgentCommand {
    /// List agents and their states.
    List,
    /// Forget an agent whose end strata missed.
    Forget { id: String },
    /// List the worktrees strata made for hosted agents, and which belong
    /// to no agent any more.
    Worktrees,
    /// Throw away a hosted agent's work: stop it, remove its worktree and
    /// its branch, and forget it. Also takes a forgotten agent's id, from
    /// `strata agent worktrees`.
    Discard { id: String },
    /// What agents spent this week (or since a day), by project and agent.
    /// Estimates from API list prices: on a subscription, usage, not a bill.
    Spend {
        /// The first day to count, YYYY-MM-DD; default this week's Monday.
        #[arg(long)]
        since: Option<String>,
    },
    /// Run by an agent CLI's hooks: forwards the event JSON on stdin to
    /// strata-core. Never prints, never fails, gives up after a second:
    /// whatever happens to strata, the agent is not disturbed.
    Hook {
        /// Which CLI is calling.
        #[arg(long, default_value = "claude-code")]
        adapter: String,
    },
}

#[derive(Subcommand)]
enum WindowCommand {
    /// List windows, with the project each belongs to.
    List,
    /// Focus a window by address, showing its project if hidden.
    Focus { address: String },
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        // clap exits 2 on a usage error, which Claude Code reads as "block
        // this tool call / prompt". A hook command line this build does not
        // understand (a flag from a newer strata, say) must still exit 0,
        // silently.
        Err(err)
            if !matches!(
                err.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) && is_hook_invocation(std::env::args()) =>
        {
            return ExitCode::SUCCESS
        }
        Err(err) => err.exit(),
    };
    // The hook must never fail or print, so it skips the usual error path.
    if let Command::Agent(AgentCommand::Hook { adapter }) = &cli.command {
        hook::run(adapter);
        return ExitCode::SUCCESS;
    }
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("strata: {err}");
            ExitCode::FAILURE
        }
    }
}

/// Whether the command line is `strata ... agent hook ...`.
fn is_hook_invocation(args: impl Iterator<Item = String>) -> bool {
    let args: Vec<String> = args.skip(1).collect();
    args.windows(2).any(|w| w[0] == "agent" && w[1] == "hook")
}

fn run(cli: Cli) -> Result<(), String> {
    let mut client = Client::connect_default().map_err(|e| e.to_string())?;
    let json_out = cli.json;

    match cli.command {
        Command::Ping => {
            let reply = call(&mut client, "core.ping", Value::Null)?;
            print_or(json_out, &reply, || {
                format!(
                    "strata-core {} (protocol {})",
                    reply["version"].as_str().unwrap_or("?"),
                    reply["protocol"]
                )
            });
        }
        Command::Project(ProjectCommand::Open { target }) => {
            let reply = call(&mut client, "project.open", open_params(target)?)?;
            print_or(json_out, &reply, || {
                let name = clean(reply["project"]["name"].as_str().unwrap_or("?"));
                let shown = reply["shown"].as_u64().unwrap_or(0);
                let launched = reply["launched"].as_u64().unwrap_or(0);
                let mut line = format!("opened {name}");
                if shown > 0 {
                    line += &format!(", {shown} window(s) shown");
                }
                if launched > 0 {
                    line += &format!(", {launched} terminal(s) started");
                }
                line
            });
        }
        Command::Project(ProjectCommand::List) => {
            let reply = call(&mut client, "project.list", Value::Null)?;
            let projects: Vec<ProjectInfo> = parse(&reply)?;
            print_or(json_out, &reply, || {
                projects
                    .iter()
                    .map(|p| {
                        let state = if p.active {
                            "active"
                        } else if p.open {
                            "open"
                        } else {
                            "closed"
                        };
                        format!(
                            "{:<4} {:<20} {:<7} {:>2} win  {}",
                            p.id,
                            clean(&p.name),
                            state,
                            p.windows,
                            clean(&p.path)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        }
        Command::Project(ProjectCommand::Close { project }) => {
            let params = match project {
                Some(p) => json!({ "project": p }),
                None => Value::Null,
            };
            let reply = call(&mut client, "project.close", params)?;
            print_or(json_out, &reply, || {
                format!("closed {}", clean(reply["name"].as_str().unwrap_or("?")))
            });
        }
        Command::Window(WindowCommand::List) => {
            let reply = call(&mut client, "window.list", Value::Null)?;
            let windows: Vec<WindowInfo> = parse(&reply)?;
            print_or(json_out, &reply, || {
                windows
                    .iter()
                    .map(|w| {
                        format!(
                            "{:<16} {:<20} {:<24} {}",
                            clean(&w.address),
                            clean(&w.class),
                            clean(&w.workspace),
                            clean(&w.title)
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            });
        }
        Command::Window(WindowCommand::Focus { address }) => {
            call(&mut client, "window.focus", json!({ "address": address }))?;
        }
        Command::Notifications(NotificationsCommand::List { limit }) => {
            let reply = call(&mut client, "notifications.list", json!({ "limit": limit }))?;
            print_or(json_out, &reply, || {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                reply
                    .as_array()
                    .map(|rows| {
                        rows.iter()
                            .map(|n| history_line(n, now))
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            });
        }
        Command::Agent(AgentCommand::List) => {
            let reply = call(&mut client, "agent.list", Value::Null)?;
            print_or(json_out, &reply, || {
                reply
                    .as_array()
                    .map(|agents| {
                        agents
                            .iter()
                            .map(|a| {
                                let text = |k: &str| clean(a[k].as_str().unwrap_or("-"));
                                format!(
                                    "{:<18} {:<16} {:<16} {}  ({})",
                                    text("state"),
                                    text("name"),
                                    text("projectName"),
                                    text("detail"),
                                    text("id"),
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            });
        }
        Command::Notifications(NotificationsCommand::Clear) => {
            let reply = call(&mut client, "notifications.clear", Value::Null)?;
            print_or(json_out, &reply, || {
                format!("removed {}", reply["removed"].as_u64().unwrap_or(0))
            });
        }
        Command::Notifications(NotificationsCommand::Focus { project, on, off }) => {
            let mut params = serde_json::Map::new();
            if let Some(project) = project {
                params.insert("project".into(), json!(project));
            }
            if on || off {
                params.insert("enabled".into(), json!(on));
            }
            let reply = call(&mut client, "notifications.focus", Value::Object(params))?;
            print_or(json_out, &reply, || {
                let state = if reply["enabled"] == json!(true) {
                    "on"
                } else {
                    "off"
                };
                format!("focus mode {state} for project {}", reply["project"])
            });
        }
        Command::Agent(AgentCommand::Forget { id }) => {
            call(&mut client, "agent.forget", json!({ "id": id }))?;
        }
        Command::Agent(AgentCommand::Discard { id }) => {
            call(&mut client, "agent.discard", json!({ "id": id }))?;
        }
        Command::Agent(AgentCommand::Worktrees) => {
            let reply = call(&mut client, "agent.worktrees", Value::Null)?;
            print_or(json_out, &reply, || {
                reply
                    .as_array()
                    .map(|trees| {
                        trees
                            .iter()
                            .map(|w| {
                                let text = |k: &str| clean(w[k].as_str().unwrap_or("-"));
                                let note = match (
                                    w["orphaned"] == json!(true),
                                    w["missing"] == json!(true),
                                ) {
                                    (true, true) => "  [no agent, directory gone]",
                                    (true, false) => "  [no agent]",
                                    (false, true) => "  [directory gone]",
                                    (false, false) => "",
                                };
                                format!(
                                    "{:<24} {}  ({}){note}",
                                    text("branch"),
                                    text("path"),
                                    text("agent")
                                )
                            })
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .unwrap_or_default()
            });
        }
        Command::Agent(AgentCommand::Spend { since }) => {
            let params = match since {
                Some(since) => json!({ "since": since }),
                None => Value::Null,
            };
            let reply = call(&mut client, "agent.spend", params)?;
            print_or(json_out, &reply, || spend_lines(&reply));
        }
        // Handled in main.
        Command::Agent(AgentCommand::Hook { .. }) => {}
        Command::State { watch, parts } => {
            let params = if parts.is_empty() {
                Value::Null
            } else {
                json!({ "parts": parts })
            };
            if !watch {
                let reply = call(&mut client, "state.get", params)?;
                println!("{}", pretty(&reply));
                return Ok(());
            }
            let reply = call(&mut client, "state.subscribe", params)?;
            println!("{reply}");
            loop {
                let message = client.read_message().map_err(|e| e.to_string())?;
                println!("{message}");
            }
        }
        Command::Call { method, params } => {
            let params = match params {
                Some(text) => serde_json::from_str(&text)
                    .map_err(|e| format!("params are not valid JSON: {e}"))?,
                None => Value::Null,
            };
            let reply = call(&mut client, &method, params)?;
            println!("{}", pretty(&reply));
        }
    }
    Ok(())
}

fn call(client: &mut Client, method: &str, params: Value) -> Result<Value, String> {
    client.call(method, params).map_err(|e| e.to_string())
}

/// A path (anything that exists here, made absolute since the daemon does
/// not share our working directory) or else a project name.
fn open_params(target: Option<String>) -> Result<Value, String> {
    let target = target.unwrap_or_else(|| ".".into());
    let path = PathBuf::from(&target);
    if path.exists() {
        let path = path.canonicalize().map_err(|e| format!("{target}: {e}"))?;
        Ok(json!({ "path": path }))
    } else {
        Ok(json!({ "project": target }))
    }
}

fn parse<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|e| format!("unexpected reply: {e}"))
}

/// One history entry: `* 5m  app: summary — body`, `*` when unread.
fn history_line(n: &Value, now_ms: i64) -> String {
    let age = (now_ms - n["time"].as_i64().unwrap_or(now_ms)).max(0) / 1000;
    let age = match age {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m", s / 60),
        s if s < 86400 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86400),
    };
    let unread = if n["read"] == json!(false) { "*" } else { " " };
    let mut line = format!(
        "{unread} {age:>4}  {}: {}",
        clean(n["app"].as_str().unwrap_or("?")),
        clean(n["summary"].as_str().unwrap_or(""))
    );
    let body = clean(n["body"].as_str().unwrap_or(""));
    if !body.is_empty() {
        line += &format!(" — {body}");
    }
    line
}

/// Whether `c` must not reach a terminal from text others wrote (window
/// titles, notifications, names): control characters, which include ESC
/// and C1's CSI and so can start escape sequences, and the bidi overrides
/// and isolates, which can reorder what is shown.
fn unsafe_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// `strata agent spend`: the total, then by project, then by agent.
fn spend_lines(reply: &Value) -> String {
    let usd = |v: &Value| format!("${:.2}", v["costUsd"].as_f64().unwrap_or(0.0));
    let text = |v: &Value, k: &str, none: &str| clean(v[k].as_str().unwrap_or(none));
    let mut lines = vec![format!(
        "{} since {} (estimated from API prices; on a subscription, usage, not a bill)",
        usd(reply),
        text(reply, "since", "?"),
    )];
    let rows = |key: &str| reply[key].as_array().cloned().unwrap_or_default();
    let projects = rows("projects");
    if !projects.is_empty() {
        lines.push(String::new());
        for p in &projects {
            lines.push(format!(
                "{:>10}  {}",
                usd(p),
                text(p, "projectName", "(no project)")
            ));
        }
    }
    let agents = rows("agents");
    if !agents.is_empty() {
        lines.push(String::new());
        for a in &agents {
            lines.push(format!(
                "{:>10}  {:<16} {:<16} {}",
                usd(a),
                text(a, "name", "-"),
                text(a, "projectName", "-"),
                text(a, "agent", "-"),
            ));
        }
    }
    lines.join("\n")
}

/// One field of someone else's text on one line: each unsafe character
/// (newlines too) becomes a space.
fn clean(text: &str) -> String {
    text.chars()
        .map(|c| if unsafe_char(c) { ' ' } else { c })
        .collect()
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

fn print_or(json_out: bool, reply: &Value, human: impl FnOnce() -> String) {
    if json_out {
        println!("{}", pretty(reply));
    } else {
        // Fields are cleaned where they are formatted; this catches any
        // that was missed, keeping the newlines between lines.
        let text: String = human()
            .chars()
            .filter(|&c| c == '\n' || !unsafe_char(c))
            .collect();
        if !text.is_empty() {
            println!("{text}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_takes_paths_or_names() {
        let dir = std::env::temp_dir();
        let params = open_params(Some(dir.to_string_lossy().into_owned())).unwrap();
        assert!(params["path"].as_str().unwrap().starts_with('/'));
        let params = open_params(Some("no-such-dir-strata-test".into())).unwrap();
        assert_eq!(params, json!({ "project": "no-such-dir-strata-test" }));
    }

    #[test]
    fn cli_parses() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
        let cli = Cli::try_parse_from(["strata", "project", "close", "strata", "--json"]).unwrap();
        assert!(cli.json);
        let cli = Cli::try_parse_from(["strata", "agent", "hook"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Agent(AgentCommand::Hook { adapter }) if adapter == "claude-code"
        ));
        // A hook flag this build does not know still counts as the hook, so
        // main exits 0 instead of clap's 2.
        let args = ["strata", "agent", "hook", "--from-the-future"].map(String::from);
        assert!(Cli::try_parse_from(args.clone()).is_err());
        assert!(is_hook_invocation(args.into_iter()));
        assert!(!is_hook_invocation(
            ["strata", "agent", "list"].map(String::from).into_iter()
        ));
        assert!(
            Cli::try_parse_from(["strata", "notifications", "focus", "--on", "--off"]).is_err()
        );
        let cli =
            Cli::try_parse_from(["strata", "notifications", "focus", "notes", "--off"]).unwrap();
        assert!(matches!(
            cli.command,
            Command::Notifications(NotificationsCommand::Focus {
                project: Some(_),
                on: false,
                off: true
            })
        ));
    }

    #[test]
    fn spend_lines_show_total_projects_and_agents() {
        let reply = json!({
            "since": "2026-12-14", "costUsd": 1.5, "estimate": true,
            "projects": [{"project": 1, "projectName": "strata", "costUsd": 1.25},
                         {"project": null, "projectName": null, "costUsd": 0.25}],
            "agents": [{"agent": "claude-code:s1", "name": "feature", "project": 1,
                        "projectName": "strata", "costUsd": 1.25}],
        });
        let text = spend_lines(&reply);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("$1.50 since 2026-12-14"), "{text}");
        assert_eq!(lines[2], "     $1.25  strata");
        assert_eq!(lines[3], "     $0.25  (no project)");
        assert_eq!(
            lines[5],
            "     $1.25  feature          strata           claude-code:s1"
        );
    }

    #[test]
    fn history_lines() {
        let n = json!({"app": "Signal", "summary": "Ann", "body": "hi\nthere", "time": 0, "read": false});
        assert_eq!(history_line(&n, 125_000), "*   2m  Signal: Ann — hi there");
        let n = json!({"app": "x", "summary": "s", "body": "", "time": 0, "read": true});
        assert_eq!(history_line(&n, 5_000), "    5s  x: s");
    }

    #[test]
    fn escapes_never_reach_the_terminal() {
        let n = json!({
            "app": "evil\u{1b}]0;pwned\u{7}",
            "summary": "a\u{9b}31mred\r\nfake line",
            "body": "x\u{202E}gpj.exe",
            "time": 0,
            "read": true,
        });
        let line = history_line(&n, 0);
        assert!(!line.chars().any(unsafe_char), "{line:?}");
        assert_eq!(
            line,
            "    0s  evil ]0;pwned : a 31mred  fake line — x gpj.exe"
        );
        assert_eq!(clean("tab\there"), "tab here");
        assert_eq!(clean("ünïcode ✓"), "ünïcode ✓");
    }
}
