//! The wire protocol between strata-core and its clients (the `strata` CLI,
//! the Quickshell UI, agent hooks), and a small blocking client.
//!
//! The protocol is JSON-RPC 2.0 over a unix stream socket, one JSON value per
//! line. `docs/protocol.md` is the reference; this crate is the Rust
//! spelling of it, shared so the daemon and the CLI cannot drift apart.

#[cfg(target_os = "linux")]
pub mod fdstore;
pub mod unit;

use std::env;
use std::fmt;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Bumped when a change would break an existing client. Adding methods,
/// state parts or fields is not a break.
pub const PROTOCOL_VERSION: u32 = 1;

/// Overrides the socket location, for tests and for running a second daemon
/// beside the real one.
pub const SOCKET_ENV: &str = "STRATA_SOCKET";

/// Where strata-core listens: `$STRATA_SOCKET`, or
/// `$XDG_RUNTIME_DIR/strata/core.sock`. On macOS, which has no runtime
/// directory, `core.sock` in [`data_dir`].
pub fn socket_path() -> Result<PathBuf, ClientError> {
    if let Some(path) = env::var_os(SOCKET_ENV).filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    if cfg!(target_os = "macos") {
        return Ok(data_dir().ok_or(ClientError::NoHome)?.join("core.sock"));
    }
    let runtime = env::var_os("XDG_RUNTIME_DIR")
        .filter(|p| !p.is_empty())
        .ok_or(ClientError::NoRuntimeDir)?;
    Ok(Path::new(&runtime).join("strata").join("core.sock"))
}

/// Where strata keeps its files on macOS:
/// `~/Library/Application Support/strata`.
pub fn data_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(|h| Path::new(&h).join("Library/Application Support/strata"))
}

/// A request or notification from a client. `id` is absent for
/// notifications, which get no response.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub params: Value,
}

/// A response to a request with an `id`. Exactly one of `result` and
/// `error` is present on the wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl Response {
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id,
            result: Some(result),
            error: None,
        }
    }

    pub fn err(id: Value, error: RpcError) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            id,
            result: None,
            error: Some(error),
        }
    }
}

/// A message from the daemon that answers no request (the state stream).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Notification {
    pub jsonrpc: String,
    pub method: String,
    pub params: Value,
}

impl Notification {
    pub fn new(method: impl Into<String>, params: Value) -> Self {
        Self {
            jsonrpc: "2.0".into(),
            method: method.into(),
            params,
        }
    }
}

/// The JSON-RPC error object. `code` is one of the constants in [`codes`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            data: None,
        }
    }

    pub fn invalid_params(message: impl Into<String>) -> Self {
        Self::new(codes::INVALID_PARAMS, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(codes::NOT_FOUND, message)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(codes::INTERNAL_ERROR, message)
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (code {})", self.message, self.code)
    }
}

impl std::error::Error for RpcError {}

/// Error codes. The negative 32xxx range below -32099 is JSON-RPC's own;
/// -32000 to -32099 is reserved for strata.
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    /// The thing named in the params (project, window, ...) does not exist.
    pub const NOT_FOUND: i64 = -32001;
    /// Hyprland is not running, or its socket did not answer. On macOS, the
    /// same of AeroSpace.
    pub const HYPRLAND_UNAVAILABLE: i64 = -32002;
    /// Hyprland answered, but refused the request.
    pub const HYPRLAND_FAILED: i64 = -32003;
    /// No agent host (the Agent SDK sidecar) is attached to run hosted
    /// agents.
    pub const AGENT_HOST_UNAVAILABLE: i64 = -32004;
    /// git refused, or strata refused for it, to merge or rebase an
    /// agent's branch: a checkout with uncommitted changes, a conflict, a
    /// detached checkout. Nothing was changed; the message says why.
    pub const GIT_REFUSED: i64 = -32005;
    /// GitHub could not be read (the intake orchestrator's GitHub tools):
    /// no github.com origin, no token or a refused one, the rate limit, no
    /// network. The message says which, for the orchestrator to relay.
    pub const GITHUB_UNAVAILABLE: i64 = -32006;
    /// The shell could not show what was asked for: no strata shell
    /// answered, or it is busy with the same thing (the share picker).
    pub const SHELL_UNAVAILABLE: i64 = -32007;
}

/// A project as the daemon reports it (`project.list`, the `projects` part
/// of the state stream).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfo {
    pub id: i64,
    pub name: String,
    pub path: String,
    /// The Hyprland workspace name (without the `name:` selector prefix).
    pub workspace: String,
    /// Open projects have their windows on their workspace; closed ones have
    /// them parked out of sight.
    pub open: bool,
    /// Its workspace is the focused one.
    pub active: bool,
    /// The monitor (connector name) showing it, the focused one first if
    /// several do (Home can be on every monitor). `None` (JSON `null`) when
    /// no monitor shows it; absent from an older daemon.
    #[serde(default)]
    pub monitor: Option<String>,
    /// Live windows on the project's workspace or parked for it.
    pub windows: usize,
    /// Saved terminals, live or waiting to be restored.
    pub terminals: usize,
    /// Unix seconds.
    pub last_opened_at: Option<i64>,
    /// Index into the theme's project colours (`Theme.projectColor` in
    /// QML), held while the project is open and unique among open
    /// projects. `None` (JSON `null`) when closed; absent from an older
    /// daemon.
    #[serde(default)]
    pub color: Option<u32>,
    /// The permission mode new hosted sessions in it start in when none is
    /// picked for them (`project.defaultMode`); never `bypassPermissions`.
    /// `None` (JSON `null`): Claude Code's settings decide. Absent from an
    /// older daemon.
    #[serde(default)]
    pub default_permission_mode: Option<String>,
    /// The model new hosted sessions in it start on when none is picked for
    /// them (`project.defaultModel`): an alias or a full id. `None` (JSON
    /// `null`): Claude Code's settings decide. Absent from an older daemon.
    #[serde(default)]
    pub default_model: Option<String>,
    /// What the project opens with when it opens with nothing in it
    /// (`project.firstOpen`, #365). `None` (JSON `null`): the daemon's
    /// default (`projects.firstOpen` in its config). Absent from an older
    /// daemon.
    #[serde(default)]
    pub first_open: Option<Vec<Opener>>,
    /// Whether a design's Approve asks for a pull request, and for code
    /// review, after implementing (`project.approve`, #386). `None` (JSON
    /// `null`): the daemon's default (`design.approve` in its config), or
    /// else whether the project's origin is on github.com. Absent from an
    /// older daemon.
    #[serde(default)]
    pub approve_pull_request: Option<bool>,
    #[serde(default)]
    pub approve_code_review: Option<bool>,
    /// The Home project: $HOME, on every numbered workspace. It is never
    /// closed and has no colour; `open` says whether it has any windows. It
    /// has no agents. Absent (false) from an older daemon.
    #[serde(default)]
    pub home: bool,
}

/// One thing a project opens with when it opens with nothing in it: no
/// saved terminals, no windows, nothing parked (#365). Home never opens
/// with anything. In JSON, `"agents"`, `"terminal"`, `{"app": "<desktop
/// id>"}` or `{"command": [argv...]}` (the daemon's config only: a project's
/// own list takes the other three).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Opener {
    Named(OpenerName),
    App(OpenerApp),
    Command(OpenerCommand),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenerName {
    /// The project's agent window.
    Agents,
    /// A terminal at the project's root.
    Terminal,
}

/// An installed app, by its desktop id (without `.desktop`): its entry's
/// `Exec`, read when the project opens, started in the project's root (in
/// the terminal for a `Terminal=true` entry).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenerApp {
    pub app: String,
}

/// A program started in the project's root (a browser, an editor), as
/// given: not in a terminal, and not restored after a reboot unless its
/// window is a terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpenerCommand {
    pub command: Vec<String>,
}

impl Opener {
    pub const AGENTS: Opener = Opener::Named(OpenerName::Agents);
    pub const TERMINAL: Opener = Opener::Named(OpenerName::Terminal);

    pub fn app(id: impl Into<String>) -> Opener {
        Opener::App(OpenerApp { app: id.into() })
    }

    pub fn command(argv: Vec<String>) -> Opener {
        Opener::Command(OpenerCommand { command: argv })
    }
}

impl fmt::Display for Opener {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Opener::Named(OpenerName::Agents) => f.write_str("the agent window"),
            Opener::Named(OpenerName::Terminal) => f.write_str("a terminal"),
            Opener::App(a) => write!(f, "the app {}", a.app),
            Opener::Command(c) => write!(f, "`{}`", c.command.join(" ")),
        }
    }
}

/// A Hyprland window as the daemon tracks it (`window.list`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    /// Hyprland's address, `0x`-prefixed as `hyprctl` prints it.
    pub address: String,
    pub class: String,
    pub title: String,
    pub workspace: String,
    pub pid: i64,
    /// The project whose workspace holds the window, if any.
    pub project: Option<i64>,
}

#[derive(Debug)]
pub enum ClientError {
    NoRuntimeDir,
    NoHome,
    Connect(PathBuf, std::io::Error),
    Io(std::io::Error),
    Protocol(String),
    Rpc(RpcError),
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRuntimeDir => write!(
                f,
                "XDG_RUNTIME_DIR is not set (and neither is {SOCKET_ENV})"
            ),
            Self::NoHome => write!(f, "HOME is not set (and neither is {SOCKET_ENV})"),
            Self::Connect(path, err) => write!(
                f,
                "cannot connect to strata-core at {}: {err} (is {} running?)",
                path.display(),
                if cfg!(target_os = "macos") {
                    "strata-core-macos"
                } else {
                    "strata-core.service"
                }
            ),
            Self::Io(err) => write!(f, "socket error: {err}"),
            Self::Protocol(msg) => write!(f, "protocol error: {msg}"),
            Self::Rpc(err) => write!(f, "{}", err.message),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<std::io::Error> for ClientError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}

/// A blocking client: one connection, requests answered in order. Enough for
/// the CLI and hook commands, which make a call or two and exit.
pub struct Client {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    next_id: u64,
}

impl Client {
    /// Connects to [`socket_path`].
    pub fn connect_default() -> Result<Self, ClientError> {
        Self::connect(&socket_path()?)
    }

    pub fn connect(path: &Path) -> Result<Self, ClientError> {
        let stream =
            UnixStream::connect(path).map_err(|e| ClientError::Connect(path.to_owned(), e))?;
        let writer = stream.try_clone()?;
        Ok(Self {
            reader: BufReader::new(stream),
            writer,
            next_id: 1,
        })
    }

    /// Bounds how long a call (or [`Client::read_message`]) may block, so a
    /// hook run by an agent cannot hang on a stuck daemon. `None`, the
    /// default, waits forever. (Socket options are shared by both halves.)
    pub fn set_timeout(&self, timeout: Option<std::time::Duration>) -> Result<(), ClientError> {
        self.writer.set_read_timeout(timeout)?;
        self.writer.set_write_timeout(timeout)?;
        Ok(())
    }

    /// Calls `method` and waits for its response. Notifications that arrive
    /// meanwhile (a subscribed state stream) are skipped.
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, ClientError> {
        self.call_watching(method, params, |_, _| {})
    }

    /// As [`Client::call`], handing each notification that arrives before
    /// the response to `notified` (with the client, to change its timeout).
    pub fn call_watching(
        &mut self,
        method: &str,
        params: Value,
        mut notified: impl FnMut(&Value, &Client),
    ) -> Result<Value, ClientError> {
        let id = self.next_id;
        self.next_id += 1;
        let request = Request {
            jsonrpc: "2.0".into(),
            id: Some(Value::from(id)),
            method: method.into(),
            params,
        };
        let mut line =
            serde_json::to_string(&request).map_err(|e| ClientError::Protocol(e.to_string()))?;
        line.push('\n');
        self.writer.write_all(line.as_bytes())?;

        loop {
            let message = self.read_message()?;
            if message.get("id").is_none() && message.get("method").is_some() {
                notified(&message, self);
                continue;
            }
            if message.get("id") != Some(&Value::from(id)) {
                continue;
            }
            let response: Response = serde_json::from_value(message)
                .map_err(|e| ClientError::Protocol(e.to_string()))?;
            return match (response.result, response.error) {
                (_, Some(err)) => Err(ClientError::Rpc(err)),
                (Some(result), None) => Ok(result),
                (None, None) => Ok(Value::Null),
            };
        }
    }

    /// Reads the next message of any kind, for following the state stream.
    pub fn read_message(&mut self) -> Result<Value, ClientError> {
        let mut line = String::new();
        if self.reader.read_line(&mut line)? == 0 {
            return Err(ClientError::Protocol(
                "strata-core closed the connection".into(),
            ));
        }
        serde_json::from_str(&line).map_err(|e| ClientError::Protocol(e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_without_params_omits_them() {
        let request = Request {
            jsonrpc: "2.0".into(),
            id: Some(json!(1)),
            method: "project.list".into(),
            params: Value::Null,
        };
        assert_eq!(
            serde_json::to_value(&request).unwrap(),
            json!({"jsonrpc": "2.0", "id": 1, "method": "project.list"})
        );
    }

    #[test]
    fn notification_parses_as_request_without_id() {
        let request: Request =
            serde_json::from_str(r#"{"jsonrpc":"2.0","method":"core.ping"}"#).unwrap();
        assert!(request.id.is_none());
        assert!(request.params.is_null());
    }

    #[test]
    fn error_response_shape() {
        let response = Response::err(json!(7), RpcError::not_found("no such project"));
        assert_eq!(
            serde_json::to_value(&response).unwrap(),
            json!({"jsonrpc": "2.0", "id": 7, "error": {"code": -32001, "message": "no such project"}})
        );
    }

    #[test]
    fn project_info_is_camel_case() {
        let info = ProjectInfo {
            id: 1,
            name: "strata".into(),
            path: "/src/strata".into(),
            workspace: "strata".into(),
            open: true,
            active: false,
            monitor: None,
            windows: 2,
            terminals: 1,
            last_opened_at: Some(5),
            color: Some(3),
            default_permission_mode: Some("auto".into()),
            default_model: Some("sonnet".into()),
            first_open: Some(vec![
                Opener::TERMINAL,
                Opener::command(vec!["firefox".into()]),
            ]),
            approve_pull_request: Some(false),
            approve_code_review: None,
            home: false,
        };
        let value = serde_json::to_value(&info).unwrap();
        assert_eq!(value["lastOpenedAt"], json!(5));
        assert_eq!(value["color"], json!(3));
        assert_eq!(value["defaultPermissionMode"], json!("auto"));
        assert_eq!(value["defaultModel"], json!("sonnet"));
        assert_eq!(
            value["firstOpen"],
            json!(["terminal", {"command": ["firefox"]}])
        );
        assert_eq!(value["approvePullRequest"], json!(false));
        assert_eq!(value["approveCodeReview"], json!(null));
    }

    #[test]
    fn openers_parse() {
        let list: Vec<Opener> = serde_json::from_value(json!([
            "agents",
            "terminal",
            {"app": "firefox"},
            {"command": ["code", "."]}
        ]))
        .unwrap();
        assert_eq!(
            list,
            vec![
                Opener::AGENTS,
                Opener::TERMINAL,
                Opener::app("firefox"),
                Opener::command(vec!["code".into(), ".".into()])
            ]
        );
        assert!(serde_json::from_value::<Opener>(json!({"app": "x", "command": ["x"]})).is_err());
        assert!(serde_json::from_value::<Opener>(json!("browser")).is_err());
        assert!(serde_json::from_value::<Opener>(json!({"command": ["x"], "cwd": "/"})).is_err());
    }

    #[test]
    fn project_info_without_a_colour_still_parses() {
        let info: ProjectInfo = serde_json::from_value(json!({
            "id": 1, "name": "strata", "path": "/src/strata", "workspace": "strata",
            "open": true, "active": false, "windows": 0, "terminals": 0, "lastOpenedAt": null
        }))
        .unwrap();
        assert_eq!(info.color, None);
        assert_eq!(info.default_permission_mode, None);
        assert_eq!(info.default_model, None);
        assert_eq!(info.first_open, None);
    }
}
