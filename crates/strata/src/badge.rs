//! `strata badge` (#561): sends an app's badge (the LauncherEntry `Update`
//! signal, docs/external-badges.md) from a script, for trying badges and
//! for tests.
//!
//! A badge lives as long as the connection that sent it, so the command
//! runs until it is stopped. It owns the bus name `<app-id>` when it can, so
//! strata-core takes its claim; an id that is not a bus name (`firefox`)
//! holds only when the command runs in that app's unit
//! (`systemd-run --user --scope --unit app-test-firefox-1 strata badge
//! firefox count=3`).
//!
//! The arguments, and each line on stdin after them, are updates of
//! `key=value`: `count` a whole number, `progress` 0 to 1, `count-visible`,
//! `progress-visible` and `urgent` `true` or `false`. A `count` or
//! `progress` given without its `-visible` key shows it (a count above 0).
//! The end of stdin ends nothing.

use std::collections::HashMap;

use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

// strata-core's badges module has the same.
const INTERFACE: &str = "com.canonical.Unity.LauncherEntry";
const MEMBER: &str = "Update";
const PATH: &str = "/com/canonical/unity/launcherentry/strata";

pub struct Args {
    pub app: String,
    pub updates: Vec<String>,
}

/// `key=value` as the LauncherEntry key and its value.
pub fn pair(raw: &str) -> Result<(String, OwnedValue), String> {
    let (k, v) = raw
        .split_once('=')
        .ok_or_else(|| format!("{raw:?} is not key=value"))?;
    let (k, v) = (k.trim(), v.trim());
    let value = match k {
        "count" => Value::from(
            v.parse::<i64>()
                .map_err(|_| "count must be a whole number".to_owned())?,
        ),
        "progress" => Value::from(
            v.parse::<f64>()
                .ok()
                .filter(|p| p.is_finite())
                .ok_or_else(|| "progress must be a number".to_owned())?,
        ),
        "count-visible" | "progress-visible" | "urgent" => match v {
            "true" => Value::from(true),
            "false" => Value::from(false),
            _ => return Err(format!("{k} must be true or false")),
        },
        _ => {
            return Err(format!(
                "unknown key {k:?}: count, count-visible, progress, progress-visible or urgent"
            ))
        }
    };
    let value = OwnedValue::try_from(value).map_err(|e| e.to_string())?;
    Ok((k.to_owned(), value))
}

/// One update from `pairs`: a `count` or `progress` without its
/// `-visible` key shows it.
pub fn update(pairs: &[String]) -> Result<HashMap<String, OwnedValue>, String> {
    let mut out = HashMap::new();
    for p in pairs {
        let (k, v) = pair(p)?;
        out.insert(k, v);
    }
    let shown = |b: bool| OwnedValue::try_from(Value::from(b)).map_err(|e| e.to_string());
    if let Some(n) = out.get("count").and_then(|v| i64::try_from(v).ok()) {
        if !out.contains_key("count-visible") {
            out.insert("count-visible".to_owned(), shown(n > 0)?);
        }
    }
    if out.contains_key("progress") && !out.contains_key("progress-visible") {
        out.insert("progress-visible".to_owned(), shown(true)?);
    }
    Ok(out)
}

pub fn run(args: Args) -> Result<(), String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?
        .block_on(serve(args))
}

async fn send(
    connection: &Connection,
    app: &str,
    update: &HashMap<String, OwnedValue>,
) -> Result<(), String> {
    let uri = format!("application://{app}.desktop");
    connection
        .emit_signal(
            None::<&str>,
            PATH,
            INTERFACE,
            MEMBER,
            &(uri.as_str(), update),
        )
        .await
        .map_err(|e| e.to_string())
}

async fn serve(args: Args) -> Result<(), String> {
    let first = update(&args.updates)?;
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
        // Not a bus name: only the app's unit can make the claim hold.
        Err(_) => eprintln!(
            "strata badge: {} is not a bus name; the badge shows only when this runs in its app unit",
            args.app
        ),
    }
    if !first.is_empty() {
        send(&connection, &args.app, &first).await?;
    }
    use tokio::io::AsyncBufReadExt;
    let mut stdin = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    while let Ok(Some(l)) = stdin.next_line().await {
        let words: Vec<String> = l.split_whitespace().map(str::to_owned).collect();
        if words.is_empty() {
            continue;
        }
        match update(&words) {
            Ok(u) => send(&connection, &args.app, &u).await?,
            Err(err) => eprintln!("strata badge: {err}"),
        }
    }
    // The badge goes with the connection: hold it until stopped.
    std::future::pending::<()>().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(u: &HashMap<String, OwnedValue>) -> Vec<&str> {
        let mut k: Vec<&str> = u.keys().map(String::as_str).collect();
        k.sort_unstable();
        k
    }

    #[test]
    fn pairs_take_their_types() {
        let (k, v) = pair("count=3").unwrap();
        assert_eq!(k, "count");
        assert_eq!(i64::try_from(&v).unwrap(), 3);
        assert_eq!(
            f64::try_from(&pair("progress=0.5").unwrap().1).unwrap(),
            0.5
        );
        assert!(bool::try_from(&pair("urgent=true").unwrap().1).unwrap());
        assert!(pair("count=x").is_err());
        assert!(pair("progress=nan").is_err());
        assert!(pair("urgent=yes").is_err());
        assert!(pair("quicklist=/x").is_err());
        assert!(pair("count").is_err());
    }

    #[test]
    fn a_count_or_progress_shows_itself() {
        let u = update(&["count=3".into()]).unwrap();
        assert_eq!(keys(&u), ["count", "count-visible"]);
        assert!(bool::try_from(&u["count-visible"]).unwrap());
        let u = update(&["count=0".into()]).unwrap();
        assert!(!bool::try_from(&u["count-visible"]).unwrap());
        let u = update(&["count=3".into(), "count-visible=false".into()]).unwrap();
        assert!(!bool::try_from(&u["count-visible"]).unwrap());
        let u = update(&["progress=0.2".into()]).unwrap();
        assert_eq!(keys(&u), ["progress", "progress-visible"]);
        let u = update(&["urgent=true".into()]).unwrap();
        assert_eq!(keys(&u), ["urgent"]);
    }
}
