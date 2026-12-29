//! `strata share-target` (#574): a share target for a shell script, which
//! cannot hold a D-Bus connection or take a file descriptor by itself.
//!
//! The command owns the bus name `<app-id>` on its own connection (so
//! strata-core takes its claim, docs/external-share.md), sets one target
//! from its flags, and runs until it is stopped. Each time the user sends
//! something to it, it takes the items (`Take`) and runs the program after
//! `--` once per item, with the item on its stdin and `STRATA_SHARE_MIME`,
//! `STRATA_SHARE_NAME` and `STRATA_SHARE_SIZE` set. Every run exiting 0 is
//! `Done("sent")`; any other is `Done("failed")`, saying how it exited.
//!
//! stdout gets one line per event: `approval approved`, `offered <share>
//! <items>` and `done <share> sent|failed`. Only signals from the service's
//! own connection are believed. When strata-core starts again, the target
//! is set again.

use std::collections::HashMap;
use std::os::fd::OwnedFd;
use std::process::{ExitStatus, Stdio};

use futures_util::StreamExt;
use zbus::fdo::{DBusProxy, RequestNameFlags, RequestNameReply};
use zbus::names::BusName;
use zbus::zvariant::{OwnedValue, Value};
use zbus::Connection;

// strata-core's sendto module has the same.
const NAME: &str = "art.calebstew.Strata.Share";
const PATH: &str = "/art/calebstew/Strata/Share";
const INTERFACE: &str = "art.calebstew.Strata.Share1";

pub struct Args {
    pub app: String,
    pub id: String,
    pub label: String,
    pub accepts: Vec<String>,
    pub multiple: bool,
    /// The program and its arguments.
    pub run: Vec<String>,
}

type Dict = HashMap<String, OwnedValue>;

fn owned(v: Value<'_>) -> Result<OwnedValue, String> {
    OwnedValue::try_from(v).map_err(|e| e.to_string())
}

/// The one target the flags describe. The rules (ids, lengths, types) are
/// strata-core's: it refuses what it does not take.
pub fn target(args: &Args) -> Result<Dict, String> {
    if args.accepts.is_empty() {
        return Err("name at least one --accepts type".to_owned());
    }
    let mut d = HashMap::new();
    d.insert("id".to_owned(), owned(Value::from(args.id.clone()))?);
    d.insert("label".to_owned(), owned(Value::from(args.label.clone()))?);
    d.insert(
        "accepts".to_owned(),
        owned(Value::from(args.accepts.clone()))?,
    );
    if args.multiple {
        d.insert("multiple".to_owned(), owned(Value::from(true))?);
    }
    Ok(d)
}

/// What `Done` says after the program's runs: `("sent", "")` when each
/// exited 0, else `("failed", how the first other one ended)`.
pub fn outcome(program: &str, runs: &[Result<ExitStatus, String>]) -> (&'static str, String) {
    for r in runs {
        match r {
            Ok(s) if s.success() => {}
            Ok(s) => {
                let how = match s.code() {
                    Some(code) => format!("exited with status {code}"),
                    None => "was stopped by a signal".to_owned(),
                };
                return ("failed", format!("{program} {how}"));
            }
            Err(err) => return ("failed", format!("{program} did not start: {err}")),
        }
    }
    ("sent", String::new())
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

async fn set_target(connection: &Connection, app: &str, target: &Dict) -> Result<String, String> {
    let reply = connection
        .call_method(
            Some(NAME),
            PATH,
            Some(INTERFACE),
            "SetTargets",
            &(app, vec![target]),
        )
        .await
        .map_err(error_text)?;
    reply
        .body()
        .deserialize::<String>()
        .map_err(|e| e.to_string())
}

/// One item handed over: its type, name, size and descriptor.
struct Handed {
    mime: String,
    name: String,
    size: u64,
    fd: OwnedFd,
}

fn text_of(d: &Dict, key: &str) -> String {
    d.get(key)
        .and_then(|v| match &**v {
            Value::Str(s) => Some(s.to_string()),
            _ => None,
        })
        .unwrap_or_default()
}

fn handed(d: &Dict) -> Result<Handed, String> {
    let fd = match d.get("fd").map(|v| &**v) {
        Some(Value::Fd(fd)) => fd.try_clone().map_err(|e| e.to_string())?,
        _ => return Err("an item came without its fd".to_owned()),
    };
    let size = match d.get("size").map(|v| &**v) {
        Some(Value::U64(n)) => *n,
        _ => 0,
    };
    Ok(Handed {
        mime: text_of(d, "mime"),
        name: text_of(d, "name"),
        size,
        fd: OwnedFd::from(zbus::zvariant::OwnedFd::from(fd)),
    })
}

/// Takes share `share`, runs the program once per item, and says how it
/// went.
async fn handle(connection: Connection, run: Vec<String>, share: String) {
    let taken = connection
        .call_method(
            Some(NAME),
            PATH,
            Some(INTERFACE),
            "Take",
            &(share.as_str(),),
        )
        .await
        .map_err(error_text)
        .and_then(|m| {
            m.body()
                .deserialize::<Vec<Dict>>()
                .map_err(|e| e.to_string())
        })
        .and_then(|items| items.iter().map(handed).collect::<Result<Vec<_>, _>>());
    let items = match taken {
        Ok(items) => items,
        Err(err) => {
            eprintln!("strata share-target: cannot take {share}: {err}");
            return;
        }
    };
    println!("offered {share} {}", items.len());
    let program = run[0].clone();
    let runs = tokio::task::spawn_blocking(move || {
        items
            .into_iter()
            .map(|i| {
                std::process::Command::new(&run[0])
                    .args(&run[1..])
                    .env("STRATA_SHARE_MIME", &i.mime)
                    .env("STRATA_SHARE_NAME", &i.name)
                    .env("STRATA_SHARE_SIZE", i.size.to_string())
                    .stdin(Stdio::from(i.fd))
                    .status()
                    .map_err(|e| e.to_string())
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_else(|e| vec![Err(e.to_string())]);
    let (done, message) = outcome(&program, &runs);
    match connection
        .call_method(
            Some(NAME),
            PATH,
            Some(INTERFACE),
            "Done",
            &(share.as_str(), done, message.as_str()),
        )
        .await
    {
        Ok(_) => println!("done {share} {done}"),
        Err(err) => eprintln!(
            "strata share-target: cannot say how {share} went: {}",
            error_text(err)
        ),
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
    if args.run.is_empty() {
        return Err("name the program to run after --".to_owned());
    }
    let target = target(&args)?;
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
    // Subscribed before SetTargets, so no signal is missed.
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
        set_target(&connection, &args.app, &target).await?
    );
    loop {
        tokio::select! {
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
                    Some("Offered") => {
                        if let Ok((share, _, _, _)) =
                            body.deserialize::<(String, String, Vec<Dict>, String)>()
                        {
                            tokio::spawn(handle(connection.clone(), args.run.clone(), share));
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
                    match set_target(&connection, &args.app, &target).await {
                        Ok(approval) => println!("approval {approval}"),
                        Err(err) => eprintln!("strata share-target: {err}"),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    fn args(accepts: &[&str]) -> Args {
        Args {
            app: "org.example.Up".into(),
            id: "upload".into(),
            label: "Upload".into(),
            accepts: accepts.iter().map(|s| (*s).to_owned()).collect(),
            multiple: false,
            run: vec!["cat".into()],
        }
    }

    #[test]
    fn the_flags_make_one_target() {
        let t = target(&args(&["image/png", "image/jpeg"])).unwrap();
        assert_eq!(text_of(&t, "id"), "upload");
        assert_eq!(text_of(&t, "label"), "Upload");
        let Value::Array(a) = &*t["accepts"] else {
            panic!("accepts is an array");
        };
        assert_eq!(a.len(), 2);
        assert!(!t.contains_key("multiple"));
        assert!(target(&args(&[])).is_err());
    }

    #[test]
    fn done_follows_the_exit_statuses() {
        let ok = ExitStatus::from_raw(0);
        let bad = ExitStatus::from_raw(3 << 8);
        let killed = ExitStatus::from_raw(9);
        assert_eq!(outcome("up", &[Ok(ok), Ok(ok)]), ("sent", String::new()));
        assert_eq!(
            outcome("up", &[Ok(ok), Ok(bad)]),
            ("failed", "up exited with status 3".to_owned())
        );
        assert_eq!(
            outcome("up", &[Ok(killed)]),
            ("failed", "up was stopped by a signal".to_owned())
        );
        assert_eq!(
            outcome("up", &[Err("no such file".into())]),
            ("failed", "up did not start: no such file".to_owned())
        );
    }
}
