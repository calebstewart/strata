//! strata-core-macos: strata's daemon on macOS. It owns the projects, drives
//! AeroSpace, and serves both over the same socket protocol as strata-core
//! (docs/protocol.md), so the `strata` command works with either.
//!
//! The design and what is left to build: #601.

mod aerospace;
mod awake;
mod clipboard;
mod config;
mod power;
mod project;
mod ringing;
mod wm;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use strata_agents::adapter::Adapters;
use strata_agents::attachment::Stage;
use strata_agents::github::Github;
use strata_agents::keep_awake;
use strata_agents::process::Processes;
use strata_agents::upgrade::CommandRestarter;
use strata_agents::AgentService;
use strata_base::palette;
use strata_base::rpc::{self, Registry};
use strata_base::spawn::ProcessSpawner;
use strata_base::state::StateHub;
use strata_base::store::Store;
use strata_base::timers::{self, Timers};
use tokio::signal::unix::{signal, SignalKind};

use config::Config;

const USAGE: &str = "usage: strata-core-macos [--config FILE]";

/// How often AeroSpace is read besides its callbacks, which do not cover
/// every change (a window closing, a title).
const POLL: Duration = Duration::from_secs(5);

fn main() {
    let mut config_path: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("strata-core-macos {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--config" => match args.next() {
                Some(path) => config_path = Some(path.into()),
                None => fail(USAGE),
            },
            "--help" | "-h" => {
                println!("{USAGE}");
                return;
            }
            other => fail(&format!("unknown argument {other}\n{USAGE}")),
        }
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_writer(std::io::stderr)
        .init();

    let config = match &config_path {
        Some(path) => Config::load(path).unwrap_or_else(|e| fail(&e)),
        None => Config::default(),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|e| fail(&format!("cannot start the async runtime: {e}")));
    if let Err(err) = runtime.block_on(run(config)) {
        fail(&err);
    }
}

fn fail(message: &str) -> ! {
    eprintln!("strata-core-macos: {message}");
    std::process::exit(1);
}

async fn run(config: Config) -> Result<(), String> {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|h| h.is_absolute())
        .ok_or("HOME is not set")?;
    // Bound first: it is what keeps a second daemon off the database.
    let socket = strata_ipc::socket_path().map_err(|e| e.to_string())?;
    let listener = rpc::server::bind(&socket)
        .map_err(|e| format!("cannot listen on {}: {e}", socket.display()))?;
    let _guard = rpc::server::SocketGuard(socket.clone());

    let database = match config.database {
        Some(path) => path,
        None => strata_ipc::data_dir()
            .ok_or("HOME is not set")?
            .join("core.sqlite"),
    };
    let store =
        Store::open(&database).map_err(|e| format!("cannot open {}: {e}", database.display()))?;
    tracing::info!("database {}", database.display());

    let hub = Arc::new(StateHub::new());
    hub.set(
        "core",
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "protocol": strata_ipc::PROTOCOL_VERSION,
        }),
    );
    let agents = AgentService::new(
        store.clone(),
        hub.clone(),
        Adapters::builtin(),
        Processes::system(),
    );
    agents.use_git(config.git);
    agents.use_github(Github {
        gh: config.gh,
        ..Default::default()
    });
    agents.use_claude(config.claude);
    if let Some(dir) = Stage::default_dir() {
        agents.use_attachments(Stage::new(dir, Box::new(clipboard::Pasteboard::default())));
    }
    if let Some(build) = config.agent_host.build {
        agents.use_host_build(build, Arc::new(CommandRestarter(config.agent_host.restart)));
    }
    tokio::spawn(agents.clone().run());

    let projects = project::ProjectService::new(
        store.clone(),
        hub.clone(),
        Box::new(aerospace::AeroSpace::new(config.aerospace)),
        Arc::new(ProcessSpawner),
        config.terminal,
        config.spaces,
        &home,
    )?;

    agents.use_terminals(Arc::new(project::HandOffTerminals(projects.clone())));

    let ringing = ringing::Ringing::new(hub.clone());
    let timers = Timers::new(hub.clone(), ringing.clone(), store.clone())?;
    // The app's cards are behind the lock like any window.
    timers.lock_known();
    tokio::spawn(timers.clone().run());

    let awake = awake::Awake::new(
        hub.clone(),
        Box::new(power::System),
        database.with_file_name("awake.json"),
    );
    if config.agents_keep_awake.enable {
        let awake = awake.clone();
        tokio::spawn(keep_awake::follow(
            agents.clone(),
            hub.clone(),
            config.agents_keep_awake.max_hours,
            move |holders, attached| {
                awake.set_agents(holders, attached);
                std::future::ready(())
            },
        ));
    }

    let mut registry = Registry::new();
    rpc::register_core(&mut registry, hub.clone());
    project::register(&mut registry, &projects);
    palette::register(&mut registry, store);
    timers::rpc::register(&mut registry, timers.clone());
    ringing::register(&mut registry, ringing, timers.clone());
    awake::register(&mut registry, awake.clone());
    strata_agents::rpc::register(&mut registry, agents);

    tokio::spawn(async move {
        let mut tick = tokio::time::interval(POLL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            // Nothing says that the Mac woke, and its sleep stops the clock
            // the timers wait by.
            timers.wake();
            // Nor that the screen locked, and a sleep stops a clock here too.
            awake.look();
            let projects = projects.clone();
            let _ = tokio::task::spawn_blocking(move || projects.refresh()).await;
        }
    });

    let mut terminate = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|e| e.to_string())?;
    tracing::info!("listening on {}", socket.display());
    tokio::select! {
        () = rpc::server::serve(listener, Arc::new(registry), hub) => {}
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
    }
    tracing::info!("stopping");
    Ok(())
}
