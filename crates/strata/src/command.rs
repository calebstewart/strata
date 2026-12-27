//! `strata command` (#523): offers palette commands for a shell script,
//! which cannot hold a D-Bus connection open by itself.
//!
//! The command owns the bus name `<app-id>` on its own connection (so
//! strata-core takes its claim, docs/external-commands.md), sets the
//! commands from its flags, and runs until it is stopped:
//!
//! - stdout gets one line per event: `approval approved`, `invoked run`,
//!   `invoked run <token>` (the token is empty until app views).
//! - stdin takes `commands <json>` per line: a JSON array of objects with
//!   `id`, `label` and the other keys (strings and booleans), which replaces
//!   the whole set; `commands []` removes them. A set strata refuses is
//!   reported on stderr and the old one stays. The end of stdin ends
//!   nothing.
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

/// A stdin line as a set of commands: `commands <json>`.
pub fn line(l: &str) -> Result<Commands, String> {
    match l.strip_prefix("commands") {
        Some(rest) if rest.starts_with(char::is_whitespace) => from_json(rest.trim()),
        _ => Err(format!("{l:?} is not commands <json>")),
    }
}

/// An `Invoked` signal as the line printed for it.
pub fn invoked_line(id: &str, token: &str) -> String {
    if token.is_empty() {
        format!("invoked {id}")
    } else {
        format!("invoked {id} {token}")
    }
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
                match line(l.trim_end_matches('\r')) {
                    Ok(next) => match set_commands(&connection, &args.app, &next).await {
                        Ok(approval) => {
                            println!("approval {approval}");
                            current = next;
                        }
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

    #[test]
    fn json_lines() {
        let got = line(r#"commands [{"id":"a","label":"A","enabled":false}]"#).unwrap();
        assert_eq!(got.len(), 1);
        assert!(!bool::try_from(got[0].get("enabled").unwrap().try_clone().unwrap()).unwrap());
        assert!(line("commands []").unwrap().is_empty());
        assert!(line("commands {}").is_err());
        assert!(line(r#"commands [{"id":1}]"#).is_err());
        assert!(line("label=x").is_err());
    }

    #[test]
    fn invoked_lines() {
        assert_eq!(invoked_line("run", ""), "invoked run");
        assert_eq!(invoked_line("run", "t0k"), "invoked run t0k");
    }
}
