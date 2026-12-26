//! strata-idled: strata's idle chain (lock, screens off, suspend) and
//! `org.freedesktop.ScreenSaver`, in place of hypridle (#491).
//!
//! - **Idle** from Hyprland's `ext_idle_notifier_v1`, one notification per
//!   step ([`wayland`]); Wayland idle inhibitors hold them back there.
//! - **Inhibitors** from logind's `BlockInhibited`: `idle` holds every step,
//!   `sleep` holds suspend, and a held suspend runs once it is let go
//!   ([`policy`]). Keep awake (strata-core) and apps through the portal are
//!   logind inhibitors too, so this daemon never asks strata-core anything
//!   and runs the chain with it down.
//! - **ScreenSaver** callers become logind `idle` inhibitors held for them
//!   ([`screensaver`]), so the tile and `systemd-inhibit --list` name them.
//! - **State** for the tile on `art.calebstew.Strata.Idle` ([`dbus`]).
//!
//! Its own process: strata-core restarts on every update and can crash,
//! and while it is down nothing would lock or suspend.

mod config;
mod dbus;
mod logind;
mod policy;
mod screensaver;
mod wayland;

use std::collections::HashSet;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use tokio::sync::mpsc;
use zbus::fdo::{RequestNameFlags, RequestNameReply};

use crate::config::Config;
use crate::dbus::{
    IdleState, ScreenSaver, IDLE_NAME, IDLE_PATH, SCREENSAVER_NAME, SCREENSAVER_PATHS,
};
use crate::logind::Logind;
use crate::policy::{Action, Policy, Step};
use crate::screensaver::Holders;

const USAGE: &str = "usage: strata-idled --config <file.json>

Runs strata's idle chain and owns org.freedesktop.ScreenSaver. The file
(written by home-manager) names the steps:
  { \"lockAfter\": 180, \"screenOffAfter\": 300, \"suspendAfter\": 600,
    \"suspendCommand\": \"systemctl suspend\",
    \"screensOff\": [argv], \"screensOn\": [argv] }";

/// The longest a screens command may run before it is left to itself.
const COMMAND_WAIT: Duration = Duration::from_secs(10);

fn args() -> Result<Config, String> {
    let mut args = std::env::args().skip(1);
    let mut path = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => path = args.next(),
            "-h" | "--help" => return Err(USAGE.into()),
            other => return Err(format!("unknown argument {other:?}\n\n{USAGE}")),
        }
    }
    let path = path.ok_or_else(|| USAGE.to_owned())?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    Config::parse(&text).map_err(|e| format!("{path}: {e}"))
}

enum Event {
    Blocks(String),
    Woke,
    Activity,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();
    let config = match args() {
        Ok(c) => c,
        Err(err) => {
            eprintln!("{err}");
            return ExitCode::from(2);
        }
    };
    match run(config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!("{err}");
            ExitCode::FAILURE
        }
    }
}

async fn run(config: Config) -> Result<(), String> {
    // Claimed first: systemd passes the store's fds to this process only.
    let passed = strata_ipc::fdstore::take_passed();
    let notify = strata_ipc::fdstore::notify_socket();
    // strata-core tells this daemon's inhibitors (ScreenSaver callers) by
    // their pid, and one kept across a restart carries the pid before.
    strata_ipc::fdstore::note_pid("idled");

    let logind = Logind::connect()
        .await
        .map_err(|e| format!("cannot reach logind: {e}"))?;
    let locked_now = logind.session.locked_hint().await.unwrap_or(false);
    let locked = Arc::new(AtomicBool::new(locked_now));

    let store: Box<dyn screensaver::Store> = match &notify {
        Some(socket) => Box::new(screensaver::Systemd(socket.clone())),
        None => Box::new(screensaver::NoStore),
    };
    let keep = screensaver::keep_path();
    let holders = Arc::new(Holders::new(
        Box::new(logind.manager.clone()),
        store,
        keep.clone(),
    ));

    let (activity_tx, mut activity_rx) = mpsc::unbounded_channel::<()>();
    let state = IdleState {
        lock_after: config.after(Step::Lock).unwrap_or(0),
        screen_off_after: config.after(Step::ScreensOff).unwrap_or(0),
        suspend_after: config.after(Step::Suspend).unwrap_or(0),
        shown: Default::default(),
    };
    let saver = || ScreenSaver {
        holders: holders.clone(),
        logind: logind.clone(),
        locked: locked.clone(),
        activity: activity_tx.clone(),
    };
    let connection = zbus::connection::Builder::session()
        .and_then(|b| b.serve_at(IDLE_PATH, state))
        .and_then(|b| b.serve_at(SCREENSAVER_PATHS[0], saver()))
        .and_then(|b| b.serve_at(SCREENSAVER_PATHS[1], saver()))
        .map_err(|e| e.to_string())?
        .build()
        .await
        .map_err(|e| format!("cannot reach the session bus: {e}"))?;

    let flags = RequestNameFlags::DoNotQueue.into();
    match connection.request_name_with_flags(IDLE_NAME, flags).await {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {}
        Ok(_) => {
            return Err(format!(
                "{IDLE_NAME} is taken: is another strata-idled running?"
            ))
        }
        Err(e) => return Err(format!("cannot own {IDLE_NAME}: {e}")),
    }
    match connection
        .request_name_with_flags(SCREENSAVER_NAME, flags)
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => {
            tracing::info!("serving {SCREENSAVER_NAME}");
        }
        Ok(_) => tracing::warn!(
            "{SCREENSAVER_NAME} is owned by another program (hypridle?); its callers will not be held for"
        ),
        Err(e) => tracing::warn!("cannot own {SCREENSAVER_NAME}: {e}"),
    }

    let dbus = zbus::fdo::DBusProxy::new(&connection)
        .await
        .map_err(|e| e.to_string())?;
    // Follow callers leaving before bringing any back, so none is missed.
    let mut owners = dbus
        .receive_name_owner_changed()
        .await
        .map_err(|e| e.to_string())?;
    if let Some(path) = &keep {
        let saved = screensaver::load(path);
        let mut alive = HashSet::new();
        for h in &saved.holders {
            if let Ok(name) = zbus::names::BusName::try_from(h.owner.as_str()) {
                if dbus.name_has_owner(name).await.unwrap_or(false) {
                    alive.insert(h.owner.clone());
                }
            }
        }
        holders.recover(saved, passed, |o| alive.contains(o)).await;
    }
    holders.set_locked(locked_now).await;

    if let Some(socket) = &notify {
        if let Err(err) = strata_ipc::fdstore::notify(socket, "READY=1", None) {
            tracing::warn!("cannot tell systemd it is ready: {err}");
        }
    }

    // Callers leaving the bus.
    {
        let holders = holders.clone();
        tokio::spawn(async move {
            while let Some(signal) = owners.next().await {
                let Ok(args) = signal.args() else { continue };
                if args.new_owner().is_none() && args.name().starts_with(':') {
                    holders.left(args.name()).await;
                }
            }
        });
    }

    let (events_tx, mut events) = mpsc::unbounded_channel::<Event>();

    // BlockInhibited (emits-change).
    {
        let manager = logind.manager.clone();
        let tx = events_tx.clone();
        tokio::spawn(async move {
            let mut changes = manager.receive_block_inhibited_changed().await;
            match manager.block_inhibited().await {
                Ok(v) => {
                    let _ = tx.send(Event::Blocks(v));
                }
                Err(e) => tracing::warn!("cannot read logind's BlockInhibited: {e}"),
            }
            while let Some(change) = changes.next().await {
                match change.get().await {
                    Ok(v) => {
                        let _ = tx.send(Event::Blocks(v));
                    }
                    Err(e) => tracing::warn!("unreadable BlockInhibited: {e}"),
                }
            }
        });
    }

    // Waking from sleep.
    {
        let manager = logind.manager.clone();
        let tx = events_tx.clone();
        tokio::spawn(async move {
            let Ok(mut sleeps) = manager.receive_prepare_for_sleep().await else {
                tracing::warn!("cannot follow sleep; the screens may stay off after a resume");
                return;
            };
            while let Some(signal) = sleeps.next().await {
                if let Ok(args) = signal.args() {
                    if !args.start {
                        let _ = tx.send(Event::Woke);
                    }
                }
            }
        });
    }

    // The lock: the ScreenSaver holders let go while locked, and ActiveChanged.
    {
        let session = logind.session.clone();
        let holders = holders.clone();
        let locked = locked.clone();
        let connection = connection.clone();
        tokio::spawn(async move {
            let mut changes = session.receive_locked_hint_changed().await;
            while let Some(change) = changes.next().await {
                let Ok(now) = change.get().await else {
                    continue;
                };
                if locked.swap(now, Ordering::SeqCst) == now {
                    continue;
                }
                holders.set_locked(now).await;
                for path in SCREENSAVER_PATHS {
                    if let Ok(emitter) = zbus::object_server::SignalEmitter::new(&connection, path)
                    {
                        let _ = ScreenSaver::active_changed(&emitter, now).await;
                    }
                }
            }
        });
    }

    // SimulateUserActivity.
    {
        let tx = events_tx.clone();
        tokio::spawn(async move {
            while activity_rx.recv().await.is_some() {
                let _ = tx.send(Event::Activity);
            }
        });
    }

    let (wl_tx, mut wl) = mpsc::unbounded_channel();
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    tokio::spawn(wayland::run(config.steps(), wl_tx, cmd_rx));

    let iface = connection
        .object_server()
        .interface::<_, IdleState>(IDLE_PATH)
        .await
        .map_err(|e| e.to_string())?;
    let mut policy = Policy::default();
    let mut generation = 0u64;
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|e| e.to_string())?;
    let mut shown = policy.shown();
    loop {
        let actions = tokio::select! {
            Some(event) = wl.recv() => match event {
                wayland::Event::Fresh(g) => {
                    generation = g;
                    policy.recreated()
                }
                wayland::Event::Idled(g, step) if g == generation => {
                    tracing::info!("idle: {} is due", step.as_str());
                    policy.idled(step)
                }
                wayland::Event::Resumed(g, step) if g == generation => policy.resumed(step),
                _ => Vec::new(),
            },
            Some(event) = events.recv() => match event {
                Event::Blocks(value) => {
                    let (idle, sleep) = policy::parse_blocked(&value);
                    policy.blocks(idle, sleep)
                }
                Event::Woke => policy.woke(),
                Event::Activity => policy.activity(),
            },
            _ = term.recv() => {
                tracing::info!("stopping");
                return Ok(());
            }
        };
        for action in actions {
            perform(action, &config, &logind, &cmd_tx).await;
        }
        let now = policy.shown();
        if now != shown {
            publish(&iface, &shown, &now).await;
            shown = now;
        }
    }
}

async fn perform(
    action: Action,
    config: &Config,
    logind: &Logind,
    commands: &mpsc::UnboundedSender<wayland::Command>,
) {
    match action {
        Action::Lock => {
            tracing::info!("idle: locking");
            if let Err(err) = logind.session.lock().await {
                tracing::warn!("idle: logind would not lock the session: {err}");
            }
        }
        Action::ScreensOff => {
            tracing::info!("idle: screens off");
            spawn("screens off", &config.screens_off);
        }
        Action::ScreensOn => {
            tracing::info!("idle: screens on");
            spawn("screens on", &config.screens_on);
        }
        Action::Suspend => {
            tracing::info!("idle: suspending ({})", config.suspend_command);
            spawn(
                "suspend",
                &[
                    "/bin/sh".into(),
                    "-c".into(),
                    config.suspend_command.clone(),
                ],
            );
        }
        Action::Recreate => {
            let _ = commands.send(wayland::Command::Recreate);
        }
    }
}

/// Runs `argv` without waiting on it here; a failure is logged.
fn spawn(what: &'static str, argv: &[String]) {
    let Some((program, args)) = argv.split_first() else {
        return;
    };
    let mut command = tokio::process::Command::new(program);
    command.args(args).kill_on_drop(false);
    match command.spawn() {
        Ok(mut child) => {
            tokio::spawn(async move {
                match tokio::time::timeout(COMMAND_WAIT, child.wait()).await {
                    Ok(Ok(status)) if !status.success() => {
                        tracing::warn!("idle: {what} failed: {status}");
                    }
                    Ok(Err(err)) => tracing::warn!("idle: {what}: {err}"),
                    _ => {}
                }
            });
        }
        Err(err) => tracing::warn!("idle: cannot run {what} ({program}): {err}"),
    }
}

async fn publish(
    iface: &zbus::object_server::InterfaceRef<IdleState>,
    before: &policy::Shown,
    now: &policy::Shown,
) {
    let emitter = iface.signal_emitter();
    let mut state = iface.get_mut().await;
    state.shown = now.clone();
    if before.step != now.step {
        let _ = state.step_changed(emitter).await;
    }
    if before.suspend_waiting != now.suspend_waiting {
        let _ = state.suspend_waiting_changed(emitter).await;
    }
    if before.blocked != now.blocked {
        let _ = state.blocked_changed(emitter).await;
    }
}
