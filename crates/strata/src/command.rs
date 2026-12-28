//! `strata command` (#523): offers palette commands for a shell script,
//! which cannot hold a D-Bus connection open by itself.
//!
//! The command owns the bus name `<app-id>` on its own connection (so
//! strata-core takes its claim, docs/external-commands.md), sets the
//! commands from its flags, and runs until it is stopped:
//!
//! - stdout gets one line per event: `approval approved`, `invoked run`,
//!   `invoked run <token>` (a command that opens a view has a token),
//!   `view <id>` (a view was opened), `chosen <view> <item> <action|-> [<token>]`
//!   (the action is an action id, or `-` for Enter; the token is for the view the item opens) and
//!   `dismissed <view> <reason>` (`back`, `closed` or `expired`) and
//!   `query <view> <serial> <text>` (what was typed in a view with filter
//!   `app`; the text comes last and may be empty).
//! - stdin takes `commands <json>` per line: a JSON array of objects with
//!   `id`, `label` and the other keys (strings and booleans), which replaces
//!   the whole set; `commands []` removes them. A set strata refuses is
//!   reported on stderr and the old one stays. The end of stdin ends
//!   nothing.
//! - Views: `open <token> <json>` opens a view from the pick of a token (a
//!   JSON object of strings and booleans, and `items`, an array of such
//!   objects, each of which may have `actions`, an array of objects too),
//!   `update <view> <json>` sets keys of it, `close <view>` closes
//!   it and those above it. `update` may carry `serial`, a whole number: the
//!   `query` its `items` answer.
//! - Only signals from the service's own connection are believed.
//! - When strata-core starts again, the commands are set again.

use std::collections::HashMap;

use futures_util::StreamExt;
use serde_json::Value as Json;
use zbus::fdo::{DBusProxy, RequestNameFlags, RequestNameReply};
use zbus::names::BusName;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

// strata-core's commands module has the same.
const NAME: &str = "art.calebstew.Strata.Commands";
const PATH: &str = "/art/calebstew/Strata/Commands";
const INTERFACE: &str = "art.calebstew.Strata.Commands1";

type Commands = Vec<HashMap<String, OwnedValue>>;

pub struct Args {
    pub app: String,
    /// `<id>=<label>` from `--command`.
    pub commands: Vec<String>,
    /// Ids from `--opens`.
    pub opens: Vec<String>,
}

fn owned(v: Value<'_>) -> Result<OwnedValue, String> {
    OwnedValue::try_from(v).map_err(|e| e.to_string())
}

/// A `--command` as `(id, label)`: the label may hold `=`.
pub fn pair(flag: &str) -> Result<(String, String), String> {
    let (id, label) = flag
        .split_once('=')
        .ok_or_else(|| format!("{flag:?} is not <id>=<label>"))?;
    let id = id.trim();
    if id.is_empty() {
        return Err(format!("{flag:?} has no id"));
    }
    Ok((id.to_owned(), label.to_owned()))
}

/// The commands of `--command` and `--opens`.
pub fn from_flags(commands: &[String], opens: &[String]) -> Result<Commands, String> {
    let mut out = Vec::with_capacity(commands.len());
    let mut ids = Vec::with_capacity(commands.len());
    for c in commands {
        let (id, label) = pair(c)?;
        let mut d = HashMap::new();
        d.insert("id".to_owned(), owned(Value::from(id.clone()))?);
        d.insert("label".to_owned(), owned(Value::from(label))?);
        ids.push(id);
        out.push(d);
    }
    for o in opens {
        let o = o.trim();
        let Some(i) = ids.iter().position(|id| id == o) else {
            return Err(format!("--opens {o} names no --command"));
        };
        out[i].insert("opens".to_owned(), owned(Value::from(true))?);
    }
    Ok(out)
}

/// A JSON array of objects as commands: strings and booleans only.
pub fn from_json(raw: &str) -> Result<Commands, String> {
    let rows: Vec<serde_json::Map<String, Json>> = serde_json::from_str(raw)
        .map_err(|e| format!("the commands must be a JSON array of objects ({e})"))?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut d = HashMap::new();
        for (k, v) in row {
            let v = match v {
                Json::String(s) => Value::from(s),
                Json::Bool(b) => Value::from(b),
                _ => return Err(format!("{k} must be a string or boolean")),
            };
            d.insert(k, owned(v)?);
        }
        out.push(d);
    }
    Ok(out)
}

/// An item's `actions`: an array of objects of strings and booleans. The
/// rules (at most 3, no `-`) are strata-core's.
fn item_actions(acts: Vec<Json>) -> Result<Value<'static>, String> {
    let mut out: Commands = Vec::with_capacity(acts.len());
    for a in acts {
        let Json::Object(a) = a else {
            return Err("items.actions must be an array of objects".to_owned());
        };
        let mut d = HashMap::new();
        for (ak, av) in a {
            let av = match av {
                Json::String(s) => Value::from(s),
                Json::Bool(b) => Value::from(b),
                _ => return Err(format!("items.actions.{ak} must be a string or boolean")),
            };
            d.insert(ak, owned(av)?);
        }
        out.push(d);
    }
    Ok(Value::from(out))
}

/// A JSON object as a view or its changes: strings and booleans, `serial`
/// (a whole number, sent as `u`), and `items`, an array of objects of the
/// same, each of which may have `actions`, an array of such objects too.
pub fn view_from_json(raw: &str) -> Result<HashMap<String, OwnedValue>, String> {
    let row: serde_json::Map<String, Json> =
        serde_json::from_str(raw).map_err(|e| format!("the view must be a JSON object ({e})"))?;
    let mut out = HashMap::new();
    for (k, v) in row {
        let v = match v {
            Json::String(s) => Value::from(s),
            Json::Bool(b) => Value::from(b),
            Json::Number(n) if k == "serial" => {
                let n = n
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .ok_or_else(|| {
                        "serial must be a whole number from 0 to 4294967295".to_owned()
                    })?;
                Value::from(n)
            }
            Json::Array(rows) if k == "items" => {
                let mut items: Commands = Vec::with_capacity(rows.len());
                for r in rows {
                    let Json::Object(r) = r else {
                        return Err("items must be an array of objects".to_owned());
                    };
                    let mut d = HashMap::new();
                    for (ik, iv) in r {
                        let iv = match iv {
                            Json::String(s) => Value::from(s),
                            Json::Bool(b) => Value::from(b),
                            Json::Array(acts) if ik == "actions" => item_actions(acts)?,
                            _ => return Err(format!("items.{ik} must be a string or boolean")),
                        };
                        d.insert(ik, owned(iv)?);
                    }
                    items.push(d);
                }
                Value::from(items)
            }
            _ => return Err(format!("{k} must be a string or boolean")),
        };
        out.insert(k, owned(v)?);
    }
    Ok(out)
}

/// A stdin line.
pub enum Input {
    Commands(Commands),
    Open {
        token: String,
        view: HashMap<String, OwnedValue>,
    },
    Update {
        view: String,
        changes: HashMap<String, OwnedValue>,
    },
    Close {
        view: String,
    },
}

/// `l` after `word`, when `word` is followed by whitespace.
fn after<'a>(l: &'a str, word: &str) -> Option<&'a str> {
    l.strip_prefix(word)
        .filter(|rest| rest.starts_with(char::is_whitespace))
        .map(str::trim)
}

/// The first word of `rest` and what follows it.
fn word(rest: &str, what: &str) -> Result<(String, String), String> {
    let (w, json) = rest
        .split_once(char::is_whitespace)
        .ok_or_else(|| format!("{rest:?} needs a {what} and a JSON object"))?;
    Ok((w.to_owned(), json.trim().to_owned()))
}

/// A stdin line: `commands <json>`, `open <token> <json>`,
/// `update <view> <json>` or `close <view>`.
pub fn input(l: &str) -> Result<Input, String> {
    if let Some(rest) = after(l, "commands") {
        return from_json(rest).map(Input::Commands);
    }
    if let Some(rest) = after(l, "open") {
        let (token, json) = word(rest, "token")?;
        return Ok(Input::Open {
            token,
            view: view_from_json(&json)?,
        });
    }
    if let Some(rest) = after(l, "update") {
        let (view, json) = word(rest, "view")?;
        return Ok(Input::Update {
            view,
            changes: view_from_json(&json)?,
        });
    }
    if let Some(rest) = after(l, "close") {
        let mut words = rest.split_whitespace();
        return match (words.next(), words.next()) {
            (Some(view), None) => Ok(Input::Close {
                view: view.to_owned(),
            }),
            _ => Err("close takes one view".to_owned()),
        };
    }
    Err(format!(
        "{l:?} is not commands <json>, open <token> <json>, update <view> <json> or close <view>"
    ))
}

/// An `Invoked` signal as the line printed for it.
pub fn invoked_line(id: &str, token: &str) -> String {
    if token.is_empty() {
        format!("invoked {id}")
    } else {
        format!("invoked {id} {token}")
    }
}

/// `chosen <view> <item> <action> [<token>]`: `-` is Enter, which `read`
/// would lose as an empty field.
pub fn chosen_line(view: &str, item: &str, action: &str, token: &str) -> String {
    let action = if action.is_empty() { "-" } else { action };
    if token.is_empty() {
        format!("chosen {view} {item} {action}")
    } else {
        format!("chosen {view} {item} {action} {token}")
    }
}

pub fn dismissed_line(view: &str, reason: &str) -> String {
    format!("dismissed {view} {reason}")
}

/// `query <view> <serial> <text>`: the text last, so `read -r` keeps its
/// spaces; it may be empty.
pub fn query_line(view: &str, serial: u32, text: &str) -> String {
    let text = text.replace(['\n', '\r'], " ");
    format!("query {view} {serial} {text}")
}

fn error_text(err: zbus::Error) -> String {
    match err {
        zbus::Error::MethodError(name, Some(msg), _) => {
            let short = name.rsplit('.').next().unwrap_or_default().to_owned();
            format!("{short}: {msg}")
        }
        other => other.to_string(),
    }
}

async fn set_commands(
    connection: &Connection,
    app: &str,
    commands: &Commands,
) -> Result<String, String> {
    let reply = connection
        .call_method(
            Some(NAME),
            PATH,
            Some(INTERFACE),
            "SetCommands",
            &(app, commands),
        )
        .await
        .map_err(error_text)?;
    reply
        .body()
        .deserialize::<String>()
        .map_err(|e| e.to_string())
}

/// Calls a view method of the service.
async fn call<B>(connection: &Connection, member: &str, body: &B) -> Result<zbus::Message, String>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    connection
        .call_method(Some(NAME), PATH, Some(INTERFACE), member, body)
        .await
        .map_err(error_text)
}

/// One view line: what it prints on success.
async fn view_line(connection: &Connection, input: &Input) -> Result<Option<String>, String> {
    match input {
        Input::Open { token, view } => {
            let reply = call(connection, "OpenView", &(token, view)).await?;
            let id: String = reply.body().deserialize().map_err(|e| e.to_string())?;
            Ok(Some(format!("view {id}")))
        }
        Input::Update { view, changes } => {
            call(connection, "UpdateView", &(view, changes)).await?;
            Ok(None)
        }
        Input::Close { view } => {
            call(connection, "CloseView", &(view,)).await?;
            Ok(None)
        }
        Input::Commands(_) => Ok(None),
    }
}

pub fn run(args: Args) -> Result<(), String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(serve(args))
}

async fn serve(args: Args) -> Result<(), String> {
    let mut current = from_flags(&args.commands, &args.opens)?;
    let connection = Connection::session()
        .await
        .map_err(|e| format!("no session bus: {e}"))?;
    match connection
        .request_name_with_flags(args.app.as_str(), RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {}
        Ok(_) | Err(zbus::Error::NameTaken) => {
            return Err(format!("another process owns the bus name {}", args.app))
        }
        Err(err) => {
            return Err(format!(
                "{} is not a bus name strata can check: {err}",
                args.app
            ))
        }
    }
    // Subscribed before SetCommands, so no signal is missed.
    let mut messages = zbus::MessageStream::from(&connection);
    let dbus = DBusProxy::new(&connection)
        .await
        .map_err(|e| e.to_string())?;
    let mut restarts = dbus
        .receive_name_owner_changed_with_args(&[(0, NAME)])
        .await
        .map_err(|e| e.to_string())?;
    let service = BusName::try_from(NAME).map_err(|e| e.to_string())?;
    // Only the service's own signals count: any peer can send this
    // connection a signal with the same interface and path.
    let mut owner = dbus
        .get_name_owner(service.clone())
        .await
        .map(|o| o.to_string())
        .ok();
    println!(
        "approval {}",
        set_commands(&connection, &args.app, &current).await?
    );

    // Whole lines, read on a task of their own: a line half read when a
    // signal comes in is not lost (read_line is not cancel safe).
    let (lines_tx, mut lines) = tokio::sync::mpsc::channel::<String>(64);
    tokio::spawn(async move {
        use tokio::io::AsyncBufReadExt;
        let mut stdin = tokio::io::BufReader::new(tokio::io::stdin()).lines();
        while let Ok(Some(l)) = stdin.next_line().await {
            if lines_tx.send(l).await.is_err() {
                break;
            }
        }
    });
    loop {
        tokio::select! {
            Some(l) = lines.recv() => {
                if l.trim().is_empty() {
                    continue;
                }
                match input(l.trim_end_matches('\r')) {
                    Ok(Input::Commands(next)) => {
                        match set_commands(&connection, &args.app, &next).await {
                            Ok(approval) => {
                                println!("approval {approval}");
                                current = next;
                            }
                            Err(err) => eprintln!("strata command: {err}"),
                        }
                    }
                    Ok(view) => match view_line(&connection, &view).await {
                        Ok(Some(out)) => println!("{out}"),
                        Ok(None) => {}
                        Err(err) => eprintln!("strata command: {err}"),
                    },
                    Err(err) => eprintln!("strata command: {err}"),
                }
            }
            Some(m) = messages.next() => {
                let Ok(m) = m else { continue };
                let h = m.header();
                if h.message_type() != zbus::message::Type::Signal
                    || h.interface().is_none_or(|i| i.as_str() != INTERFACE)
                    || h.path().is_none_or(|p| p.as_str() != PATH)
                    || owner.is_none()
                    || h.sender().map(|s| s.to_string()) != owner
                {
                    continue;
                }
                let body = m.body();
                match h.member().map(|n| n.as_str()) {
                    Some("Approval") => {
                        if let Ok(approval) = body.deserialize::<String>() {
                            println!("approval {approval}");
                        }
                    }
                    Some("Invoked") => {
                        if let Ok((id, token)) = body.deserialize::<(String, String)>() {
                            println!("{}", invoked_line(&id, &token));
                        }
                    }
                    Some("Chosen") => {
                        if let Ok((view, item, action, token)) =
                            body.deserialize::<(String, String, String, String)>()
                        {
                            println!("{}", chosen_line(&view, &item, &action, &token));
                        }
                    }
                    Some("Dismissed") => {
                        if let Ok((view, reason)) = body.deserialize::<(String, String)>() {
                            println!("{}", dismissed_line(&view, &reason));
                        }
                    }
                    Some("Query") => {
                        if let Ok((view, text, serial)) =
                            body.deserialize::<(String, String, u32)>()
                        {
                            println!("{}", query_line(&view, serial, &text));
                        }
                    }
                    _ => {}
                }
            }
            Some(change) = restarts.next() => {
                let Ok(a) = change.args() else { continue };
                if *a.name() != service {
                    continue;
                }
                owner = a.new_owner().as_ref().map(|o| o.to_string());
                if owner.is_some() {
                    match set_commands(&connection, &args.app, &current).await {
                        Ok(approval) => println!("approval {approval}"),
                        Err(err) => eprintln!("strata command: {err}"),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs() {
        assert_eq!(
            pair("run=Back up now").unwrap(),
            ("run".to_owned(), "Back up now".to_owned())
        );
        assert_eq!(pair("x=a=b").unwrap().1, "a=b");
        assert!(pair("nolabel").is_err());
        assert!(pair("=x").is_err());
    }

    #[test]
    fn flags() {
        let got = from_flags(
            &["run=Back up now".to_owned(), "logs=Show logs".to_owned()],
            &["logs".to_owned()],
        )
        .unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(
            Value::from(got.clone()).value_signature().to_string(),
            "aa{sv}"
        );
        assert!(!got[0].contains_key("opens"));
        assert!(bool::try_from(got[1].get("opens").unwrap().try_clone().unwrap()).unwrap());
        assert_eq!(
            String::try_from(got[0].get("label").unwrap().try_clone().unwrap()).unwrap(),
            "Back up now"
        );
        assert!(from_flags(&["run=Run".to_owned()], &["nope".to_owned()]).is_err());
    }

    fn commands(l: &str) -> Result<Commands, String> {
        match input(l)? {
            Input::Commands(c) => Ok(c),
            _ => Err("not commands".into()),
        }
    }

    #[test]
    fn json_lines() {
        let got = commands(r#"commands [{"id":"a","label":"A","enabled":false}]"#).unwrap();
        assert_eq!(got.len(), 1);
        assert!(!bool::try_from(got[0].get("enabled").unwrap().try_clone().unwrap()).unwrap());
        assert!(commands("commands []").unwrap().is_empty());
        assert!(commands("commands {}").is_err());
        assert!(commands(r#"commands [{"id":1}]"#).is_err());
        assert!(commands("label=x").is_err());
    }

    #[test]
    fn view_lines() {
        let Ok(Input::Open { token, view }) =
            input(r#"open t0k {"title":"T","items":[{"id":"a","label":"A","opens":true}]}"#)
        else {
            panic!("not an open");
        };
        assert_eq!(token, "t0k");
        assert_eq!(
            String::try_from(view.get("title").unwrap().try_clone().unwrap()).unwrap(),
            "T"
        );
        assert_eq!(
            view.get("items").unwrap().value_signature().to_string(),
            "aa{sv}"
        );
        let Ok(Input::Open { view, .. }) = input(
            r#"open t0k {"items":[{"id":"a","label":"A","actions":[{"id":"delete","label":"Delete"}]}]}"#,
        ) else {
            panic!("not an open");
        };
        assert_eq!(
            view.get("items").unwrap().value_signature().to_string(),
            "aa{sv}"
        );
        let items =
            Vec::<HashMap<String, OwnedValue>>::try_from(view["items"].try_clone().unwrap())
                .unwrap();
        assert_eq!(items[0]["actions"].value_signature().to_string(), "aa{sv}");
        assert!(matches!(
            input(r#"update v1 {"busy":true}"#),
            Ok(Input::Update { view, .. }) if view == "v1"
        ));
        assert!(matches!(
            input("close v1"),
            Ok(Input::Close { view }) if view == "v1"
        ));
        let Ok(Input::Update { changes, .. }) = input(r#"update v1 {"serial":3,"items":[]}"#)
        else {
            panic!("not an update");
        };
        assert_eq!(
            changes.get("serial").unwrap().value_signature().to_string(),
            "u"
        );
        for bad in [
            r#"update v1 {"serial":-1}"#,
            r#"update v1 {"serial":1.5}"#,
            r#"update v1 {"serial":4294967296}"#,
            r#"open t0k {"items":[{"serial":1}]}"#,
            "open t0k",
            r#"open {"a":1}"#,
            r#"open t0k {"n":1}"#,
            "open t0k []",
            r#"open t0k {"items":[1]}"#,
            r#"open t0k {"items":[{"n":1}]}"#,
            r#"open t0k {"items":[{"actions":[1]}]}"#,
            r#"open t0k {"items":[{"actions":[{"n":1}]}]}"#,
            r#"open t0k {"actions":[]}"#,
            "update v1",
            "close",
            "close v1 v2",
            "opened t0k {}",
        ] {
            assert!(input(bad).is_err(), "{bad} was taken");
        }
    }

    #[test]
    fn chosen_and_dismissed_lines() {
        assert_eq!(chosen_line("v1", "gen-42", "", ""), "chosen v1 gen-42 -");
        assert_eq!(
            chosen_line("v1", "gen-42", "", "t0k"),
            "chosen v1 gen-42 - t0k"
        );
        assert_eq!(
            chosen_line("v1", "gen-42", "delete", ""),
            "chosen v1 gen-42 delete"
        );
        assert_eq!(dismissed_line("v1", "back"), "dismissed v1 back");
    }

    #[test]
    fn query_lines() {
        assert_eq!(query_line("v1", 3, "gen 42"), "query v1 3 gen 42");
        assert_eq!(query_line("v1", 1, "a\nb"), "query v1 1 a b");
        assert_eq!(query_line("v1", 1, ""), "query v1 1 ");
    }

    #[test]
    fn invoked_lines() {
        assert_eq!(invoked_line("run", ""), "invoked run");
        assert_eq!(invoked_line("run", "t0k"), "invoked run t0k");
    }
}
