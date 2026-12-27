//! `strata tile` (#367): offers an overlay tile for a shell script, which
//! cannot hold a D-Bus connection open by itself.
//!
//! The command owns the bus name `<app-id>` on its own connection (so
//! strata-core takes its claim, docs/external-tiles.md), registers the tile
//! from its flags, and runs until it is stopped:
//!
//! - stdout gets one line per event: `approval approved`, `action toggle
//!   true`, `action select music`, `action level 0.4`, `action press`,
//!   `action open true`.
//! - stdin takes one update per line, `key=value`: `on`, `enabled`,
//!   `busy` are `true` or `false`; `level`, `step`, `progress` numbers; `items` a JSON array of
//!   rows; anything else a string. An update strata refuses is reported on
//!   stderr and the command goes on. The end of stdin ends nothing.
//! - Only signals from the service's own connection are believed.
//! - When strata-core starts again, the tile is registered again with
//!   every update so far.

use std::collections::HashMap;

use futures_util::StreamExt;
use serde_json::Value as Json;
use zbus::fdo::{DBusProxy, RequestNameFlags, RequestNameReply};
use zbus::names::BusName;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

// strata-core's tiles module has the same.
const NAME: &str = "art.calebstew.Strata.Tiles";
const PATH: &str = "/art/calebstew/Strata/Tiles";
const INTERFACE: &str = "art.calebstew.Strata.Tiles1";

pub struct Args {
    pub app: String,
    pub id: String,
    /// `key=value` pairs from the flags, `kind` first.
    pub keys: Vec<(String, String)>,
}

/// A `key=value` as the value D-Bus takes for that key.
pub fn value(key: &str, raw: &str) -> Result<OwnedValue, String> {
    let v = match key {
        "on" | "enabled" | "busy" => match raw {
            "true" => Value::from(true),
            "false" => Value::from(false),
            _ => return Err(format!("{key} must be true or false")),
        },
        "level" | "step" | "progress" => Value::from(
            raw.parse::<f64>()
                .map_err(|_| format!("{key} must be a number"))?,
        ),
        "items" => {
            let rows: Vec<serde_json::Map<String, Json>> = serde_json::from_str(raw)
                .map_err(|e| format!("items must be a JSON array of objects ({e})"))?;
            let mut out: Vec<HashMap<String, OwnedValue>> = Vec::with_capacity(rows.len());
            for row in rows {
                let mut r = HashMap::new();
                for (k, v) in row {
                    let v = match v {
                        Json::String(s) => Value::from(s),
                        Json::Bool(b) => Value::from(b),
                        Json::Number(n) => Value::from(n.as_f64().unwrap_or_default()),
                        _ => return Err(format!("items.{k} must be a string, boolean or number")),
                    };
                    r.insert(k, owned(v)?);
                }
                out.push(r);
            }
            Value::from(out)
        }
        _ => Value::from(raw.to_owned()),
    };
    owned(v)
}

fn owned(v: Value<'_>) -> Result<OwnedValue, String> {
    OwnedValue::try_from(v).map_err(|e| e.to_string())
}

/// A stdin line as an update: `key=value`.
pub fn line(l: &str) -> Result<(String, OwnedValue), String> {
    let (k, v) = l
        .split_once('=')
        .ok_or_else(|| format!("{l:?} is not key=value"))?;
    let k = k.trim();
    if k == "kind" {
        return Err("the kind is fixed when the tile is registered".into());
    }
    Ok((k.to_owned(), value(k, v)?))
}

/// An `Action` signal's body as the line printed for it.
pub fn action_line(action: &str, v: &Value<'_>) -> String {
    let shown = match v {
        Value::Value(inner) => return action_line(action, inner),
        Value::Bool(b) => b.to_string(),
        Value::Str(s) => s.to_string(),
        Value::F64(n) => n.to_string(),
        _ => String::new(),
    };
    if shown.is_empty() {
        format!("action {action}")
    } else {
        format!("action {action} {shown}")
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

async fn register(
    connection: &Connection,
    args: &Args,
    dict: &HashMap<String, OwnedValue>,
) -> Result<String, String> {
    let reply = connection
        .call_method(
            Some(NAME),
            PATH,
            Some(INTERFACE),
            "Register",
            &(args.app.as_str(), args.id.as_str(), dict),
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
    let mut dict = HashMap::new();
    for (k, v) in &args.keys {
        dict.insert(k.clone(), value(k, v)?);
    }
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
    // Subscribed before Register, so no signal is missed.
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
    println!("approval {}", register(&connection, &args, &dict).await?);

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
                    Ok((k, v)) => {
                        let change = HashMap::from([(k.clone(), v.try_clone().map_err(|e| e.to_string())?)]);
                        match connection
                            .call_method(Some(NAME), PATH, Some(INTERFACE), "Update", &(args.id.as_str(), &change))
                            .await
                        {
                            Ok(_) => {
                                dict.insert(k, v);
                            }
                            Err(err) => eprintln!("strata tile: {}", error_text(err)),
                        }
                    }
                    Err(err) => eprintln!("strata tile: {err}"),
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
                    Some("Action") => {
                        if let Ok((tile, action, v)) = body.deserialize::<(String, String, Value)>() {
                            if tile == args.id {
                                println!("{}", action_line(&action, &v));
                            }
                        }
                    }
                    Some("Approval") => {
                        if let Ok((tile, approval)) = body.deserialize::<(String, String)>() {
                            if tile == args.id {
                                println!("approval {approval}");
                            }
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
                    match register(&connection, &args, &dict).await {
                        Ok(approval) => println!("approval {approval}"),
                        Err(err) => eprintln!("strata tile: {err}"),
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
    fn values_by_key() {
        assert!(bool::try_from(value("on", "true").unwrap()).unwrap());
        assert!(value("on", "yes").is_err());
        assert_eq!(f64::try_from(value("level", "0.4").unwrap()).unwrap(), 0.4);
        assert!(value("level", "lots").is_err());
        assert_eq!(
            f64::try_from(value("progress", "0.44").unwrap()).unwrap(),
            0.44
        );
        assert!(value("progress", "44%").is_err());
        assert!(!bool::try_from(value("busy", "false").unwrap()).unwrap());
        assert!(value("busy", "1").is_err());
        assert_eq!(
            String::try_from(value("value", "Up to date").unwrap()).unwrap(),
            "Up to date"
        );
        let items = value("items", r#"[{"id":"a","label":"A","current":true}]"#).unwrap();
        assert_eq!(items.value_signature().to_string(), "aa{sv}");
        assert!(value("items", r#"[{"id":["x"]}]"#).is_err());
        assert!(value("items", "nope").is_err());
    }

    #[test]
    fn lines() {
        let (k, v) = line("detail=since 14:02 = soon").unwrap();
        assert_eq!(k, "detail");
        assert_eq!(String::try_from(v).unwrap(), "since 14:02 = soon");
        assert!(line("no equals").is_err());
        assert!(line("kind=button").is_err());
    }

    #[test]
    fn action_lines() {
        assert_eq!(
            action_line("toggle", &Value::from(true)),
            "action toggle true"
        );
        assert_eq!(action_line("press", &Value::from("")), "action press");
        assert_eq!(
            action_line("select", &Value::from("music")),
            "action select music"
        );
        assert_eq!(action_line("level", &Value::from(0.4)), "action level 0.4");
    }
}
