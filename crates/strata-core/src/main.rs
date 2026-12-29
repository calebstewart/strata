//! strata-core: the daemon that owns desktop state (projects, windows, and
//! later notifications, agents and the lock), talks to Hyprland, and serves
//! it all to the UI and the CLI over a unix socket.
//!
//! Layout, and where a new feature plugs in:
//!
//! - `rpc`: method registry and socket server. A feature registers its
//!   methods from its own `register` function, called below.
//! - `store`: sqlite with numbered migrations. A feature adds a migration
//!   file and a line in `store::MIGRATIONS`.
//! - `state`: the state stream. A feature owns one or more named parts and
//!   publishes them with `StateHub::set`.
//! - `hypr`: Hyprland's sockets. `project` consumes its events.
//! - `project`: projects, their workspaces and terminals, and how long
//!   each had focus (`project::time`).
//! - `notifications`: the D-Bus notification server, the attention router
//!   (toasts, focus mode, history) that agents will also go through.
//! - `palette`: palette ranking, frecency and app launching.
//! - `agents`: coding agents (Claude Code), fed by their hooks, and the ones
//!   strata runs itself through the agent host (the Agent SDK sidecar).
//! - `attention`: joins them: agents to the notification router, comms
//!   notifications to the comms space, counts for the lock screen.
//! - `logind`: the session's lock state and logind inhibitors.
//! - `awake`: keep awake, an idle inhibitor held on request, and who else
//!   holds the machine up (logind's inhibitors, strata-idled's state).
//! - `timers`: timers and alarms set from the palette, rung through the
//!   attention router.
//! - `calendar`: the agenda under the overlay's clock, from calendar feeds
//!   read by their secret iCal address (kept in the login keyring).
//! - `nightlight`: night light, hyprsunset's tint on a schedule or by hand.
//! - `weather`: the desktop's weather card, from Open-Meteo, fetched only
//!   with a location set and while a desktop shows.
//! - `location`: GeoClue's agent, so apps can ask where you are (the
//!   portal's on the Access card), with one switch over all of them; and
//!   night light's and the weather's place, with `location = "geoclue"`.
//! - `power`: the power profile, the battery's charge limit and power saver
//!   at low battery, through
//!   power-profiles-daemon and UPower.
//! - `badges`: app badges (#561), a count, progress and urgent per app, read
//!   from the LauncherEntry signal and tied to the sender's verified app id.
//! - `project::bus`: strata's projects for any app over D-Bus (Projects1,
//!   #554), once the user allows the app on the Access card.
//! - `commands`: commands apps add to the palette over D-Bus (Commands1), shown
//!   once the user allows the app on the Access card.
//! - `grants`: the permissions strata's own surfaces ask for: names, store
//!   entries and card lines, in one place.
//! - `permissions1`: an app asks for several of those at once, on one card
//!   (Permissions1).
//! - `sendto`: share targets apps register over D-Bus (Share1, #574), where a
//!   capture's Send to… goes, once the user allows the app on the Access card.
//! - `extapp`: what the external-app services (tiles, commands) share: who the
//!   caller is, and untrusted dictionaries.
//! - `tiles`: external overlay tiles, asked for over D-Bus by apps and
//!   shown once the user approves them.
//! - `vpn`: NetworkManager's saved VPN and WireGuard connections, brought
//!   up and down.
//! - `wifi`: joining a Wi-Fi network that is not saved yet.
//! - `clipboard`: clipboard history for the palette, in memory, cleared on
//!   lock.
//! - `portal`: strata's xdg-desktop-portal backend, and the portal dialogs
//!   the shell shows; its Inhibit holds logind inhibitors for apps.
//! - `hyprdialog`: Hyprland's own dialogs (not responding, permissions),
//!   shown on the portal card through a stand-in `hyprland-dialog`.
//! - `polkit`: the polkit authentication agent, whose prompt the shell
//!   shows.
//! - `bluetooth`: the BlueZ pairing agent, for the palette's "Pair a
//!   Bluetooth device…" and the shell's pairing card.
//! - `display`: temporary monitor changes from the palette (mirror, left or
//!   right, scale, off) until the monitor is unplugged, and the keyboard
//!   layout, shown and switched.
//! - `drives`: a notice when a removable drive is plugged in, and Mount,
//!   Unlock, Open in terminal and Eject, from udisks.
//! - `firmware`: a notice for each new firmware release fwupd offers,
//!   whose Update runs `fwupdmgr update` in a terminal.
//! - `secrets`: NetworkManager's secret agent, whose prompt the palette
//!   shows.
//! - `fdstore`: systemd's fd store, which keeps keep awake's and the apps'
//!   inhibitors across a restart.
//!
//! The wire protocol is documented in docs/protocol.md.

// Shared with other desktops' daemons, under the names they had here.
use strata_agents as agents;
#[cfg(test)]
use strata_base::test_support;
use strata_base::{rpc, spawn, state, store};

mod attention;
mod awake;
mod badges;
mod bluetooth;
mod calendar;
mod capture;
mod clipboard;
mod commands;
mod config;
mod desktop;
mod display;
mod drives;
mod extapp;
mod fdstore;
mod firmware;
mod grants;
mod hypr;
mod hyprdialog;
mod keyring;
mod keys;
mod location;
mod logind;
mod media;
mod nightlight;
mod notifications;
mod palette;
mod permissions1;
mod polkit;
mod portal;
mod power;
mod project;
mod recording;
mod screenshot;
mod secrets;
mod sendto;
mod share;
mod sysmon;
mod tiles;
mod timers;
mod tray;
mod vpn;
mod weather;
mod wifi;

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::json;
use strata_ipc::RpcError;
use tokio::sync::mpsc;

use config::Config;
use rpc::Registry;
use state::StateHub;

const USAGE: &str = "usage: strata-core [--config FILE]";

fn main() {
    let mut config_path: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--version" | "-V" => {
                println!("strata-core {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--config" => match args.next() {
                Some(path) => config_path = Some(path.into()),
                None => fail(USAGE),
            },
            // wl-paste's watch command (crate::clipboard): not for people.
            clipboard::SIGNAL_ARG => clipboard::signal_main(),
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
        // journald stamps every line already.
        .without_time()
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .with_writer(std::io::stderr)
        .init();

    let mut config = match &config_path {
        Some(path) => Config::load(path).unwrap_or_else(|e| fail(&e)),
        None => Config::default(),
    };
    // The Home project is the user's home directory unless set.
    if config.home.is_none() {
        config.home = std::env::var("HOME").ok().filter(|h| h.starts_with('/'));
    }
    if config.theme.is_none() {
        config.theme = default_theme_path();
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|e| fail(&format!("cannot start the async runtime: {e}")));
    if let Err(err) = runtime.block_on(run(config)) {
        fail(&err);
    }
}

fn fail(message: &str) -> ! {
    eprintln!("strata-core: {message}");
    std::process::exit(1);
}

fn database_path(config: &Config) -> Result<PathBuf, String> {
    if let Some(path) = &config.database {
        return Ok(path.into());
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .ok_or("neither XDG_DATA_HOME nor HOME is set")?;
    Ok(data.join("strata").join("core.sqlite"))
}

/// `$XDG_STATE_HOME/strata/nix-permissions.json` (default
/// `~/.local/state`): what strata wrote to the permission store for Nix
/// (#521).
fn nix_ledger_path() -> Option<PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|p| !p.is_empty())
                .map(|h| PathBuf::from(h).join(".local/state"))
        })
        .map(|d| d.join("strata").join("nix-permissions.json"))
}

async fn run(config: Config) -> Result<(), String> {
    let socket = strata_ipc::socket_path().map_err(|e| e.to_string())?;
    let db_path = database_path(&config)?;
    let store = store::Store::open(&db_path)
        .map_err(|e| format!("cannot open {}: {e}", db_path.display()))?;
    tracing::info!("database {}", db_path.display());

    // Inhibitors systemd kept across a restart (fdstore). Claimed first,
    // before anything else could take the descriptors' numbers.
    let mut passed = fdstore::take_passed();
    let hub = Arc::new(StateHub::new());
    hub.set(
        "core",
        json!({
            "version": env!("CARGO_PKG_VERSION"),
            "protocol": strata_ipc::PROTOCOL_VERSION,
            "layout": config.layout,
            // What a project with nothing in it opens with unless it has
            // its own (project::first_open), for the palette to say.
            "firstOpen": config.projects.first_open,
        }),
    );

    let hypr = hypr::Hypr::new(hypr::Locator::Env, config.hyprland.dispatch_syntax);
    // The system monitor's About view (#397), taken before `config` moves.
    let about_sources = sysmon::AboutSources {
        hypr: hypr.clone(),
        terminal: config.terminal.command.first().cloned(),
        config: config.about.clone(),
    };
    let (hypr_tx, hypr_rx) = mpsc::channel(256);
    tokio::spawn(hypr::events::run(hypr.locator().clone(), hypr_tx));

    let notifications = notifications::Notifications::new(store.clone(), hub.clone())?;
    // Timers and alarms (#436): published now, rung once the socket is ours.
    let timers = timers::Timers::new(hub.clone(), notifications.clone(), store.clone())?;
    notifications.set_config_rules(
        &config.notifications.mute,
        &config.notifications.no_toasts,
        &config.notifications.silent,
    );
    // Notification sounds (#387): pw-play, in a task of its own, quiet
    // with the lid shut.
    let sound = &config.notifications.sound;
    notifications.set_sound(notifications::sound::Settings::from_config(sound));
    // The sound level and mute (#425), set while running; the player reads
    // it at each sound, and a change plays a preview through the feedback
    // checks (at each key press, or once after a drag of the slider).
    let sound_level = notifications::level::Level::new(
        Some(store.clone()),
        hub.clone(),
        sound.volume,
        sound.enable,
    );
    if sound.enable {
        notifications.set_chime(Arc::new(notifications::sound::Player::start(
            notifications::sound::PlayerConfig::from_config(sound),
            Arc::new(logind::Lid::default()).into_away(),
            sound_level.subscribe(),
        )));
        let notes = Arc::downgrade(&notifications);
        sound_level.on_preview(Arc::new(move || {
            if let Some(notes) = notes.upgrade() {
                notes.feedback(notifications::sound::Event::Preview);
            }
        }));
    }
    // The volume keys' sound (#422): their script calls it when
    // `events.volume` is on; the feedback checks decide the rest.
    let volume_sound = {
        let notes = Arc::downgrade(&notifications);
        notifications::volume::Paced::new(Arc::new(move || {
            if let Some(notes) = notes.upgrade() {
                notes.feedback(notifications::sound::Event::Volume);
            }
        }))
    };
    let battery = config.battery;
    // Hyprland's events pass the screencast watch on their way to the
    // project service: no toasts while the screen is shared.
    let (cast_tx, cast_rx) = mpsc::channel(256);
    tokio::spawn(attention::screencast::run(
        hypr_rx,
        cast_tx,
        notifications.clone(),
        hypr.locator().clone(),
    ));
    // Then the keys just pressed (#495), which follow the screencasts and
    // strata's binds.
    let keys = keys::Keys::new(hub.clone());
    let (signals_tx, signals_rx) = mpsc::channel(256);
    tokio::spawn(keys::run(cast_rx, signals_tx, keys.clone()));
    tokio::spawn(keys.clone().follow_recording());
    let palette = palette::Palette::new(
        store.clone(),
        config.terminal.clone(),
        Arc::new(spawn::ProcessSpawner),
    );
    let agents = agents::AgentService::new(
        store.clone(),
        hub.clone(),
        agents::adapter::Adapters::builtin(),
        "/proc",
    );
    agents.use_git(config.git.clone());
    agents.use_github(agents::github::Github {
        gh: config.gh.clone(),
        ..Default::default()
    });
    agents.use_claude(config.claude.clone());
    agents.use_approve(config.design.approve.clone());
    if config.remote.enable {
        agents.use_remote(Arc::new(keyring::Keyring));
    }
    match agents::attachment::Stage::default_dir() {
        Some(dir) => agents.use_attachments(agents::attachment::Stage::new(
            dir,
            Box::new(agents::attachment::WlPaste {
                program: config.clipboard.clone(),
            }),
        )),
        None => tracing::warn!("no XDG_RUNTIME_DIR: nothing can be attached to a prompt"),
    }
    if let Some(build) = &config.agent_host.build {
        agents.use_host_build(
            build.clone(),
            Arc::new(agents::upgrade::CommandRestarter(
                config.agent_host.restart.clone(),
            )),
        );
    }
    if !config.design.viewer.is_empty() {
        agents.use_viewer(agents::design::ViewerLauncher {
            command: config.design.viewer.clone(),
            terminal: config.terminal.clone(),
            spawner: Arc::new(spawn::ProcessSpawner),
        });
    }
    tokio::spawn(agents.clone().run());
    notifications.set_activator(attention::comms::Comms::new(
        config.comms.classes.clone(),
        hypr.clone(),
    ));

    let weekly_alert_usd = config.spend.weekly_alert_usd;
    // For the agents' keep awake, started once keep awake has recovered.
    let agents_keep_awake = config
        .agents_keep_awake
        .enable
        .then(|| (agents.clone(), config.agents_keep_awake.max_hours));
    // Screenshots: captured to a private temporary directory, then sent to
    // an agent, saved or copied from their toast.
    let screenshots = match screenshot::Screenshots::default_temp() {
        Some(temp) => {
            let programs = screenshot::Programs {
                grimblast: config.screenshots.grimblast.clone(),
                copy: config.screenshots.copy.clone(),
                open: config.screenshots.open.clone(),
                launcher: config.terminal.launcher.clone(),
                hypr: hypr.locator().clone(),
            };
            let (service, outcomes) = screenshot::Screenshots::new(
                temp,
                screenshot::save_dir(config.screenshots.dir.as_deref()),
                notifications.clone(),
                hub.clone(),
                Arc::new(programs),
                Arc::new(ScreenshotAgents(agents.clone())),
            );
            service
                .set_recordings_dir(screenshot::recordings_dir(config.recordings.dir.as_deref()));
            tokio::spawn(service.clone().run(outcomes));
            Some(service)
        }
        None => {
            tracing::warn!("no XDG_RUNTIME_DIR: no screenshots");
            None
        }
    };
    // The Screenshot portal (#292): strata's capture, and hyprpicker.
    let portal_capture = Arc::new(portal::screenshot::Programs {
        screenshots: screenshots.clone(),
        hyprpicker: config.screenshots.hyprpicker.clone(),
        hypr: hypr.locator().clone(),
    });

    // Clipboard history (#242): started once the socket is ours, below.
    let clipboard_setup = ClipboardSetup {
        config: config.clipboard_history.clone(),
        wl_paste: config.clipboard.clone(),
        wl_copy: config.screenshots.copy.clone(),
        launcher: config.terminal.launcher.clone(),
        hypr: hypr.clone(),
    };

    // The screen-share picker (#289): a region is drawn with slurp.
    let shares = share::Shares::new(
        hub.clone(),
        Arc::new(share::Slurp {
            program: config.share.slurp.clone(),
            hypr: hypr.locator().clone(),
        }),
    );
    // The picker's Keys chip (#495): a pick chosen with it shows the keys.
    // A recording is offered only with strata's share picker, so its own
    // default matters only then. Without strata's binds in the Lua config
    // nothing sends the keys, so no chip is offered.
    if config.share.offer_keys {
        let keys = keys.clone();
        shares.on_keys(
            Arc::new(move |place, recording| keys.show(place, recording)),
            config.recordings.show_keys,
            config.share.show_keys,
        );
    }
    // Screen recordings (#434): gpu-screen-recorder through the portal,
    // whose picker is the share picker above; offered by the screenshot
    // toast once stopped.
    // Only with strata's share picker: xdph's own cannot tell a recording's
    // pick from an app's.
    let recorder = match (recording::Recorder::default_temp(), screenshots.clone()) {
        (Some(temp), Some(screenshots)) if config.recordings.enable => {
            Some(recording::Recorder::new(
                temp,
                std::time::Duration::from_secs(
                    u64::from(config.recordings.max_minutes.max(1)) * 60,
                ),
                config.recordings.audio,
                hub.clone(),
                notifications.clone(),
                Arc::new(recording::Programs {
                    recorder: config.recordings.recorder.clone(),
                    hypr: hypr.locator().clone(),
                }),
                shares.clone(),
                screenshots,
            ))
        }
        _ => None,
    };
    let share_hypr = hypr.clone();
    let whoami_hypr = hypr.clone();
    let dialog_hypr = hypr.clone();
    // Capture in use (#288): read once the project service exists, below.
    let capture_program = config.capture.pw_dump.clone();
    let pause_on_unplug = config.media.pause_on_unplug;
    let capture_terminals = vec![config.terminal.class.clone(), config.scratch.class.clone()];

    // Portal dialogs (#286) are centred on the asking app's monitor.
    let portal_dialogs =
        portal::dialog::Dialogs::new(hub.clone(), Arc::new(PortalPlacer { hypr: hypr.clone() }));
    // What the file chooser (#299) keeps recent files in, and lists git
    // projects with: taken before the projects take theirs.
    let (files_store, files_git) = (store.clone(), config.git.clone());
    // The Settings portal's appearance (#287), from theme.json.
    let portal_settings = portal::settings::Settings::new(
        config.theme.clone().map(PathBuf::from).unwrap_or_default(),
    );
    // Apps' global shortcuts (#293): runtime binds need Hyprland's Lua.
    let app_shortcuts = (config.hyprland.dispatch_syntax == config::DispatchSyntax::Lua)
        .then(|| start_shortcuts(store.clone(), hub.clone(), hypr.clone()));
    // The Background portal (#297).
    let background = start_background(hub.clone(), hypr.clone());
    // Temporary display changes and the keyboard layout (#439).
    let display = start_display(
        hub.clone(),
        hypr.clone(),
        clipboard::WlCopy {
            program: config.screenshots.copy.clone(),
            launcher: config.terminal.launcher.clone(),
        },
    );

    let power_store = store.clone();
    let polkit_config = config.polkit.clone();
    let bluetooth_enable = config.bluetooth.enable;
    let secrets_config = config.secrets.clone();
    // Firmware update notices (#437), started once the socket is ours.
    let firmware_notices = config.firmware.enable.then(|| {
        firmware::Firmware::new(
            &config.firmware,
            notifications.clone(),
            store.clone(),
            firmware::Launcher {
                terminal: config.terminal.clone(),
                spawner: Arc::new(spawn::ProcessSpawner),
                fwupdmgr: config.firmware.fwupdmgr.clone(),
            },
        )
    });
    // Removable drives (#435), followed once the socket is ours.
    let removable_drives = config.drives.enable.then(|| {
        drives::Drives::new(
            hub.clone(),
            notifications.clone(),
            drives::Launcher {
                terminal: config.terminal.clone(),
                spawner: Arc::new(spawn::ProcessSpawner),
            },
        )
    });
    let night_store = store.clone();
    let calendar_store = store.clone();
    let weather_store = store.clone();
    // Weather is opt-in twice over: enabled, and a location set (or asked
    // of GeoClue).
    let weather_location = config.place().filter(|_| config.weather.enable);
    let geoclue_place = config.geoclue();
    let weather_geoclue = geoclue_place && config.weather.enable;
    let location_store = store.clone();
    let weather_units = config.weather.units;
    let lock_agenda = config.calendar.lock;
    let night_config = config.night_light.clone();
    let nix_tiles = config.nix_tiles();
    let nix_commands = config.nix_commands();
    let nix_attention = config.nix_attention();
    let nix_projects = config.nix_projects();
    let nix_share = config.nix_share();
    let nix_grants = portal::permissions::nix_grants(&config.permissions, &nix_tiles);
    // Permissions1 (one card for several): the same Nix answers.
    let nix_batch: Vec<(String, String, bool)> = [
        (grants::PROJECTS.id, &nix_projects),
        (grants::ATTENTION.id, &nix_attention),
        (grants::COMMANDS.id, &nix_commands),
        (grants::SHARE.id, &nix_share),
    ]
    .into_iter()
    .flat_map(|(id, apps)| {
        apps.iter()
            .map(move |(app, allow)| (id.to_owned(), app.clone(), *allow))
    })
    .chain(permissions1::nix_portal(&nix_grants))
    .chain(
        nix_tiles
            .iter()
            .map(|(tile, allow)| (grants::TILES.to_owned(), tile.clone(), *allow)),
    )
    .collect();
    let theme_path = config.theme.clone().map(PathBuf::from);
    let projects = project::ProjectService::new(
        config,
        store,
        hypr,
        hub.clone(),
        Arc::new(spawn::ProcessSpawner),
        project::terminal::ProcFs::default(),
    );
    tokio::spawn(projects.clone().run(signals_rx));
    // Focused time per project (#247), with Hyprland's input idle
    // notification.
    let focus_time = projects.focus_time();
    tokio::spawn(
        focus_time
            .clone()
            .run(project::idle::start(hypr::Locator::Env)),
    );
    let location = {
        let (tx, rx) = mpsc::unbounded_channel();
        // Location (#431): who reads it goes to the capture part.
        let location = location::Location::new(hub.clone(), Some(location_store), Some(tx.clone()));
        let windows: capture::Windows = {
            let projects = projects.clone();
            Arc::new(move || {
                let projects = projects.clone();
                Box::pin(async move { projects.all_windows().await.unwrap_or_default() })
            })
        };
        tokio::spawn(capture::run(hub.clone(), rx, windows, capture_terminals));
        // Pausing media when the output goes away (#567), from the same
        // pw-dump.
        let outputs = pause_on_unplug.then(|| {
            let (outputs_tx, outputs_rx) = mpsc::unbounded_channel();
            tokio::spawn(start_media(hub.clone(), outputs_rx));
            outputs_tx
        });
        tokio::spawn(capture::follow_pipewire(
            capture_program,
            tx.clone(),
            outputs,
        ));
        tokio::spawn(capture::follow_cameras(tx.clone()));
        tokio::spawn(capture::follow_state(hub.clone(), tx.clone()));
        if let Some(recorder) = &recorder {
            let tx = tx.clone();
            recorder.on_capture(Arc::new(move |r| {
                let _ = tx.send(capture::Input::Recording(r));
            }));
        }
        shares.on_pick(Arc::new(move |target, requester| {
            let _ = tx.send(capture::Input::Picked { target, requester });
        }));
        location
    };
    agents.use_terminals(Arc::new(HandOffTerminals(projects.clone())));

    // Agents that need the user go through the attention router; a click
    // on one opens its project, or shows the scratch terminal it runs in.
    let focus: attention::agents::FocusProject = {
        let projects = projects.clone();
        Arc::new(move |project, pid| {
            let projects = projects.clone();
            Box::pin(async move {
                if let Some(pid) = pid {
                    match projects.reveal_scratch(pid).await {
                        Ok(true) => return,
                        Ok(false) => {}
                        Err(err) => {
                            tracing::warn!("cannot show the scratch of {pid}: {}", err.message)
                        }
                    }
                }
                let Some(project) = project else {
                    return;
                };
                if let Err(err) = projects.open_key(&project).await {
                    tracing::warn!("cannot focus project {project}: {}", err.message);
                }
            })
        })
    };
    tokio::spawn(attention::agents::run(
        agents.clone(),
        notifications.clone(),
        focus,
    ));
    tokio::spawn(attention::turns::run(agents.clone(), notifications.clone()));
    tokio::spawn(attention::requests::run(
        agents.clone(),
        hub.clone(),
        notifications.clone(),
    ));
    tokio::spawn(attention::modes::run(
        agents.clone(),
        hub.clone(),
        notifications.clone(),
    ));
    tokio::spawn(attention::limits::run(
        agents.clone(),
        hub.clone(),
        notifications.clone(),
        weekly_alert_usd,
    ));
    let awake = awake::Awake::new(
        hub.clone(),
        Box::<logind::AwakeInhibitor>::default(),
        fd_store(),
        portal::inhibit::recover::path("awake"),
    );
    // Keep awake's inhibitor, `idle` or (locked) `sleep`, if systemd kept it.
    let awake_fds: Vec<(awake::Kind, logind::Held)> = awake::Kind::ALL
        .into_iter()
        .filter_map(|kind| {
            passed
                .remove(kind.fd_name())
                .and_then(|mut fds| fds.pop())
                .map(|fd| (kind, Box::new(fd) as logind::Held))
        })
        .collect();
    // Apps' inhibitors, held for them through the portal (#290), listed on
    // the awake part.
    let inhibits = portal::inhibit::Inhibits::new(portal::inhibit::Parts {
        logind: Box::<logind::Inhibitors>::default(),
        store: fd_store(),
        keep: portal::inhibit::recover::path("inhibit"),
        names: Arc::new(portal::inhibit::names::from_desktop_entries),
        publish: {
            let awake = awake.clone();
            Box::new(move |holders| awake.set_holders(holders))
        },
    });
    // Windows holding idle off (#433), read with Hyprland's windows.
    {
        let awake = awake.clone();
        projects
            .on_idle_windows(Box::new(move |classes| awake.set_windows(classes)))
            .await;
    }
    {
        let saved = portal::inhibit::recover::path("inhibit")
            .and_then(|p| portal::inhibit::recover::load(&p))
            .unwrap_or_default();
        let (ours, stray): (Vec<_>, Vec<_>) = passed
            .drain()
            .partition(|(name, _)| name.starts_with("inhibit-"));
        // Nothing stands for the rest: out of the store.
        let store = fd_store();
        for (name, _) in stray {
            tracing::debug!("fdstore: dropping {name}, which nothing stands for");
            store.remove(&name);
        }
        inhibits.carry_over(saved, ours.into_iter().collect());
    }

    // The power profile and the charge limit, on the system bus.
    let power = match zbus::Connection::system().await {
        Ok(connection) => {
            let dbus = Arc::new(power::dbus::Dbus::new(connection));
            let service = power::PowerService::new(
                hub.clone(),
                power_store,
                Box::new(dbus.clone()),
                battery.power_saver,
            );
            tokio::spawn(power::dbus::follow_profiles(dbus.clone(), service.clone()));
            tokio::spawn(power::dbus::follow_charge(dbus, service.clone()));
            service
        }
        Err(err) => {
            tracing::warn!("no system bus ({err}); no power profiles or charge limit");
            power::PowerService::new(
                hub.clone(),
                power_store,
                Box::new(power::dbus::Unavailable),
                battery.power_saver,
            )
        }
    };

    // Low and critical battery warnings, from UPower, and power saver at
    // low battery (#412) from the same readings. Apps' sleep inhibitors
    // would make logind refuse the critical action, so they go first.
    {
        let (tx, rx) = mpsc::channel(16);
        tokio::spawn(attention::battery::follow_upower(tx));
        let (warn_tx, warn_rx) = mpsc::channel(16);
        // Plug and unplug sounds (#420), from the same readings; silent
        // for the first reading and around sleep.
        let plug = Arc::new(std::sync::Mutex::new(power::plug::Plug::default()));
        let asleep = plug.clone();
        tokio::spawn(logind::watch_sleep(move || {
            asleep
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .sleeping(tokio::time::Instant::now());
        }));
        let router = notifications.clone();
        tokio::spawn(power::feed(
            rx,
            warn_tx,
            power.clone(),
            plug,
            move |event| router.feedback(event),
        ));
        let sleeper_inhibits = inhibits.clone();
        let sleeper_awake = awake.clone();
        tokio::spawn(attention::battery::run(
            battery,
            notifications.clone(),
            warn_rx,
            Arc::new(move |action| {
                let inhibits = sleeper_inhibits.clone();
                let awake = sleeper_awake.clone();
                Box::pin(async move {
                    if action != config::CriticalAction::None {
                        inhibits.release_for_battery().await;
                        awake.let_go_for_suspend("critical battery").await;
                    }
                    logind::sleep(action).await;
                })
            }),
        ));
    }

    // Saved VPNs (#255), through NetworkManager on the system bus.
    let vpn = match zbus::Connection::system().await {
        Ok(connection) => {
            let dbus = Arc::new(vpn::dbus::Dbus::new(connection));
            let service = vpn::VpnService::new(hub.clone(), Box::new(dbus.clone()));
            tokio::spawn(vpn::dbus::follow(dbus, service.clone()));
            service
        }
        Err(err) => {
            tracing::warn!("no system bus ({err}); no VPN");
            vpn::VpnService::new(hub.clone(), Box::new(vpn::dbus::Unavailable))
        }
    };
    // Joining a new Wi-Fi network (#432), through NetworkManager.
    let wifi = {
        let user = polkit::helper::passwd(rustix::process::getuid().as_raw())
            .map(|(name, _)| name)
            .or_else(|| std::env::var("USER").ok())
            .unwrap_or_default();
        let backend: Box<dyn wifi::Backend> = match zbus::Connection::system().await {
            Ok(connection) => Box::new(wifi::dbus::Dbus::new(connection)),
            Err(_) => Box::new(wifi::dbus::Unavailable),
        };
        wifi::WifiService::new(hub.clone(), backend, user)
    };
    // Night light (#252): hyprsunset's tint, on a schedule or by hand.
    let night_light = night_config.enable.then(|| {
        let service = nightlight::NightLight::new(
            hub.clone(),
            &night_config,
            nightlight::Parts::system(night_store),
        );
        tokio::spawn(service.clone().run());
        service
    });

    // The agenda under the overlay's clock (#261).
    let calendar = calendar::Calendar::new(hub.clone(), calendar::Parts::system(calendar_store));
    tokio::spawn(calendar.clone().run());

    // The desktop's weather card (#406), fetched only when enabled and with
    // a location.
    let weather = weather::Weather::new(
        hub.clone(),
        weather_location,
        weather_geoclue,
        weather_units,
        weather::Parts::system(weather_store),
    );
    tokio::spawn(weather.clone().run());
    // Their place from GeoClue, with `location = "geoclue"`.
    let mut located: Vec<location::Located> = Vec::new();
    if geoclue_place {
        if let Some(n) = &night_light {
            let n = n.clone();
            located.push(Arc::new(move |lat, lon| n.locate(lat, lon)));
        }
        if weather_geoclue {
            let w = weather.clone();
            located.push(Arc::new(move |lat, lon| {
                let w = w.clone();
                tokio::spawn(async move { w.locate(lat, lon).await });
            }));
        }
    }

    let mut registry = Registry::new();
    register_core(&mut registry, hub.clone());
    attention::register(&mut registry, hub.clone());
    project::rpc::register(&mut registry, projects.clone());
    palette::register(&mut registry, palette);
    notifications::rpc::register(&mut registry, notifications.clone());
    notifications::level::register(&mut registry, sound_level);
    notifications::volume::register(&mut registry, volume_sound);
    let remote_lock = logind::remote(agents.clone());
    agents::rpc::register(&mut registry, agents);
    if let Some(screenshots) = screenshots.clone() {
        screenshot::register(&mut registry, screenshots);
    }
    if let Some(recorder) = recorder {
        recording::register(&mut registry, recorder);
    }
    awake::rpc::register(&mut registry, awake.clone());
    display::rpc::register(&mut registry, display);
    timers::rpc::register(&mut registry, timers.clone());
    portal::inhibit::rpc::register(&mut registry, inhibits.clone(), awake.clone());
    power::rpc::register(&mut registry, power);
    // The polkit authentication agent (#359).
    let polkit_agent = polkit_agent(&polkit_config, hub.clone());
    let polkit_enable = polkit_config.enable;
    polkit::rpc::register(&mut registry, polkit_agent.clone());
    // The BlueZ pairing agent (#438).
    let bluetooth_agent = bluetooth::Agent::new(
        hub.clone(),
        if bluetooth_enable {
            bluetooth::Status::Starting
        } else {
            bluetooth::Status::Off
        },
    );
    bluetooth::rpc::register(&mut registry, bluetooth_agent.clone());
    if let Some(drives) = &removable_drives {
        drives::rpc::register(&mut registry, drives.clone());
    }
    vpn::rpc::register(&mut registry, vpn);
    wifi::rpc::register(&mut registry, wifi);
    // NetworkManager's secret agent (#432).
    let secrets_agent = secrets::Agent::new(
        hub.clone(),
        Arc::new(secrets::vpn::AuthDialogs {
            dirs: secrets_config
                .vpn_plugin_dirs
                .iter()
                .map(PathBuf::from)
                .collect(),
        }),
        if secrets_config.enable {
            secrets::Status::Starting
        } else {
            secrets::Status::Off
        },
    );
    secrets::rpc::register(&mut registry, secrets_agent.clone());
    if let Some(night_light) = night_light {
        nightlight::rpc::register(&mut registry, night_light);
    }
    calendar::rpc::register(&mut registry, calendar.clone(), lock_agenda);
    weather::rpc::register(&mut registry, weather);
    location::rpc::register(&mut registry, location.clone());
    // The system monitor popup (#397): samples only while it watches.
    sysmon::register(&mut registry, sysmon::Sysmon::new(), about_sources);
    share::register(
        &mut registry,
        shares,
        Arc::new(ShareDesktop {
            projects: projects.clone(),
            hypr: share_hypr,
        }),
    );
    portal::dialog::register(&mut registry, portal_dialogs.clone());
    // Hyprland's dialogs, through the stand-in hyprland-dialog (#456).
    hyprdialog::register(&mut registry, portal_dialogs.clone(), dialog_hypr);
    // Apps' open and save dialogs, in the palette (#299).
    let portal_files = portal::files::rpc::Files::new(
        portal_dialogs.clone(),
        hub.clone(),
        files_store,
        files_git,
        portal::chooser::data_dirs(),
    );
    portal::files::rpc::register(&mut registry, portal_files.clone());
    portal::settings::register(&mut registry, portal_settings.clone());
    if let Some(s) = &app_shortcuts {
        portal::shortcuts::rpc::register(&mut registry, s.clone());
    }
    // What apps were allowed through the portals (#317), external tiles
    // (#367), and the grants set in Nix (#521).
    let permissions = portal::permissions::Permissions::new(portal::permissions::sandbox::system());
    permissions.set_nix(nix_grants, nix_ledger_path());
    portal::permissions::rpc::register(&mut registry, permissions.clone());
    // Whom the portal takes a running app for (#589).
    portal::permissions::whoami::register(
        &mut registry,
        portal::permissions::whoami::Whoami {
            hypr: whoami_hypr,
            sandbox: Arc::new(portal::background::Proc),
            proc: "/proc".into(),
            has_entry: desktop::glib_finds,
        },
    );
    portal::background::rpc::register(&mut registry, background.clone());
    // The system tray (#343).
    let tray = tray::Tray::new(hub.clone(), Arc::new(tray::icon::Disk));
    tray::rpc::register(&mut registry, tray.clone());
    // External overlay tiles (#367).
    let external_tiles = tiles::Tiles::new(hub.clone(), portal_dialogs.clone(), nix_tiles);
    tiles::rpc::register(&mut registry, external_tiles.clone());
    // Commands apps add to the palette (#523).
    let app_commands = commands::Commands::new(hub.clone(), portal_dialogs.clone(), nix_commands);
    commands::rpc::register(&mut registry, app_commands.clone());
    // App badges (#561).
    let app_badges = badges::Badges::new(hub.clone(), portal_dialogs.clone(), nix_attention);
    badges::rpc::register(&mut registry, app_badges.clone());
    // Share targets for any app (#574, Share1): a share target that opens
    // shows its own view, through Commands1.
    let sharing = sendto::Sharing::new(hub.clone(), portal_dialogs.clone(), nix_share);
    sharing.use_tokens(app_commands.clone());
    {
        let sharing = sharing.clone();
        app_commands.watch_shares(Arc::new(move |share, end| sharing.view_ended(share, end)));
    }
    if let Some(screenshots) = &screenshots {
        screenshots.use_sharing(sharing.clone());
    }
    // Projects for any app (#554, Projects1).
    let projects_bus =
        project::bus::Projects::new(portal_dialogs.clone(), nix_projects, theme_path);
    // Several permissions on one card.
    let permission_batch = permissions1::Batch::new(portal_dialogs.clone(), nix_batch);
    {
        let commands = app_commands.clone();
        permission_batch.use_command_labels(Arc::new(move |app: &str| commands.labels(app)));
        let sharing = sharing.clone();
        permission_batch.use_share_labels(Arc::new(move |app: &str| sharing.labels(app)));
    }

    let listener = rpc::server::bind(&socket)
        .map_err(|e| format!("cannot listen on {}: {e}", socket.display()))?;
    let _guard = rpc::server::SocketGuard(socket.clone());
    tracing::info!("listening on {}", socket.display());

    // Only once the socket is ours, so a second strata-core about to fail
    // takes no inhibitor.
    awake.recover(awake_fds).await;
    // Working agent sessions hold suspend off (`agents.keepAwake`). Off, a
    // hold kept across the restart goes after its grace.
    if let Some((agents, max_hours)) = agents_keep_awake {
        tokio::spawn(awake::agents::run(
            agents,
            hub.clone(),
            awake.clone(),
            max_hours,
        ));
    }
    // What else holds the machine up (logind's other block inhibitors:
    // ScreenSaver callers, systemd-inhibit), and what strata-idled counts.
    tokio::spawn(awake::bus::follow_logind(awake.clone()));
    tokio::spawn(awake::bus::follow_idled(awake.clone()));

    // Only once the socket is ours, so a second strata-core about to fail
    // rings nothing. Those due while it was down ring first, once the
    // router has the lock state (`timers.lock_sink()` below); logind's
    // PrepareForSleep (both ways) makes it look again on waking.
    {
        let woke = timers.clone();
        tokio::spawn(logind::watch_sleep(move || woke.wake()));
        tokio::spawn(timers.clone().run());
    }

    // Only once the socket is ours: starting empties the images' directory,
    // which a second strata-core about to fail must leave to the first.
    let clipboard_history = clipboard_setup.start();
    if let Some(history) = &clipboard_history {
        clipboard::register(&mut registry, history.clone());
    }

    // Only after the socket is ours: a second strata-core that is about to
    // fail on it must not take the notification name first.
    tokio::spawn(logind::watch(
        vec![
            logind::notifications(notifications.clone()),
            // After the router's: the timers' first ring waits for it.
            timers.lock_sink(),
            awake.lock_sink(),
            inhibits.lock_sink(),
            focus_time.lock_sink(),
            remote_lock,
            calendar.lock_sink(),
            keys.lock_sink(),
        ]
        .into_iter()
        .chain(clipboard_history.as_ref().map(|h| h.lock_sink()))
        .collect(),
    ));
    tokio::spawn(notifications.clone().follow_projects());
    // Only after the socket is ours, as the names below: a second
    // strata-core about to fail must not register for the session.
    if polkit_enable {
        tokio::spawn(polkit::dbus::run(polkit_agent));
    }
    // Likewise: a second strata-core must not take BlueZ's default agent.
    if bluetooth_enable {
        tokio::spawn(bluetooth::dbus::run(bluetooth_agent));
    }
    if secrets_config.enable {
        tokio::spawn(secrets::dbus::run(secrets_agent));
    }
    // Only once the socket is ours, so a second strata-core announces
    // nothing.
    if let Some(notices) = firmware_notices {
        tokio::spawn(start_firmware(notices));
    }
    // Only once the socket is ours, as the agents above: GeoClue's agent
    // for the user.
    tokio::spawn(start_location(location, portal_dialogs.clone(), located));
    if let Some(drives) = removable_drives {
        tokio::spawn(start_drives(drives));
    }
    // Both intakes' clicks carry a token, so the app's window comes forward.
    // Each token made for an app is remembered a moment: proof of the
    // user's click for Projects1's Show and OpenTerminal (#554).
    let given_tokens = Arc::new(notifications::activation::Given::default());
    let tokens = notifications::activation::recorded(
        notifications::activation::start(hypr::Locator::Env),
        given_tokens.clone(),
    );
    projects_bus.use_actions(project::bus::Actions {
        desk: projects.clone(),
        given: given_tokens,
        proc: project::terminal::ProcFs::default(),
        caller_of: extapp::proc_caller_of(),
        hub: hub.clone(),
    });
    tokio::spawn(start_notification_server(
        notifications.clone(),
        projects,
        tokens.clone(),
    ));
    tokio::spawn(start_permissions(permissions, hub.clone()));
    tokio::spawn(start_tray(tray));
    tokio::spawn(start_tiles(external_tiles));
    tokio::spawn(start_commands(app_commands));
    let portal_callers = portal::callers::Callers::new();
    tokio::spawn(start_permissions1(permission_batch, portal_callers.clone()));
    tokio::spawn(start_sharing(sharing));
    tokio::spawn(start_badges(app_badges));
    tokio::spawn(start_projects_bus(
        projects_bus,
        hub.clone(),
        portal_settings.reloads(),
    ));
    tokio::spawn(start_portal(
        hub.clone(),
        portal_dialogs,
        portal_settings,
        inhibits,
        portal_capture,
        app_shortcuts,
        background,
        portal::notification::Intake::new(
            notifications.clone(),
            portal::inhibit::names::from_desktop_entries,
            Some(tokens),
        ),
        portal_files,
        portal_callers,
    ));

    let mut sigterm = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        .map_err(|e| format!("cannot handle SIGTERM: {e}"))?;
    tokio::select! {
        _ = rpc::server::serve(listener, Arc::new(registry), hub) => {}
        _ = sigterm.recv() => tracing::info!("SIGTERM, exiting"),
        _ = tokio::signal::ctrl_c() => tracing::info!("SIGINT, exiting"),
    }
    Ok(())
}

/// What the clipboard history needs from the config, taken before the
/// config moves to the project service.
struct ClipboardSetup {
    config: config::ClipboardHistoryConfig,
    wl_paste: String,
    wl_copy: String,
    launcher: Vec<String>,
    hypr: hypr::Hypr,
}

impl ClipboardSetup {
    /// The history (its images' directory made and emptied) and, when it is
    /// on, its watch.
    fn start(self) -> Option<Arc<clipboard::ClipboardHistory>> {
        let Some(dir) = clipboard::default_dir() else {
            tracing::warn!("no XDG_RUNTIME_DIR: no clipboard history");
            return None;
        };
        let enabled = self.config.enabled;
        let history = clipboard::ClipboardHistory::new(
            self.config,
            dir.clone(),
            Arc::new(agents::attachment::WlPaste {
                program: self.wl_paste.clone(),
            }),
            Arc::new(clipboard::WlCopy {
                program: self.wl_copy,
                launcher: self.launcher,
            }),
            Arc::new(clipboard::HyprFocus(self.hypr)),
        );
        let history = match history {
            Ok(history) => history,
            Err(err) => {
                tracing::warn!(
                    "cannot prepare {}: {err}; no clipboard history",
                    dir.display()
                );
                return None;
            }
        };
        if enabled {
            match std::env::current_exe() {
                Ok(exe) => {
                    let signal = vec![
                        exe.to_string_lossy().into_owned(),
                        clipboard::SIGNAL_ARG.to_owned(),
                    ];
                    tokio::spawn(history.clone().run(self.wl_paste, signal));
                }
                Err(err) => {
                    tracing::warn!(
                        "cannot find strata-core's own path ({err}): no clipboard history"
                    )
                }
            }
        }
        Some(history)
    }
}

/// Send to agent and Send to…, from a screenshot's toast.
struct ScreenshotAgents(Arc<agents::AgentService>);

impl screenshot::Agents for ScreenshotAgents {
    fn send(
        &self,
        to: &screenshot::SendTo,
        path: &std::path::Path,
        media: screenshot::Media,
    ) -> Result<(), String> {
        let (agent, project) = match to {
            screenshot::SendTo::Agent(id) => (Some(id.as_str()), None),
            screenshot::SendTo::Project(id) => (None, Some(*id)),
        };
        let path = path.to_string_lossy();
        match media {
            screenshot::Media::Screenshot => self.0.attach_to_window(agent, project, &path),
            screenshot::Media::Recording => self.0.attach_file_to_window(agent, project, &path),
        }
        .map(|_| ())
        .map_err(|e| e.message)
    }
}

/// Serves `org.freedesktop.Notifications` on the session bus, if no other
/// notification daemon has it (see notifications::dbus).
/// Follows udisks on the system bus for removable drives, for the
/// daemon's lifetime. Without a system bus the part says `unavailable`.
async fn start_drives(drives: Arc<drives::Drives>) {
    let (tx, rx) = mpsc::channel(1);
    let udisks: Option<Arc<dyn drives::Udisks>> = match zbus::Connection::system().await {
        Ok(connection) => {
            let dbus = Arc::new(drives::dbus::Dbus::new(connection));
            // Subscribed before run's first look.
            if let Some(stream) = dbus.subscribe().await {
                tokio::spawn(drives::dbus::Dbus::follow(stream, tx));
            }
            Some(dbus)
        }
        Err(err) => {
            tracing::info!("drives: no system bus ({err}); no drive notices");
            None
        }
    };
    drives.run(udisks, rx).await;
}

/// Asks fwupd on the system bus for firmware updates, for the daemon's
/// lifetime. Without a system bus the notices say nothing.
async fn start_firmware(notices: Arc<firmware::Firmware>) {
    let (tx, rx) = mpsc::channel(1);
    let fwupd: Arc<dyn firmware::Fwupd> = match zbus::Connection::system().await {
        Ok(connection) => {
            let dbus = Arc::new(firmware::dbus::Dbus::new(connection));
            let follower = dbus.clone();
            tokio::spawn(async move { follower.follow(tx).await });
            dbus
        }
        Err(err) => {
            tracing::info!("firmware: no system bus ({err}); no firmware notices");
            Arc::new(firmware::dbus::Unavailable)
        }
    };
    notices.run(fwupd, rx).await;
}

async fn start_notification_server(
    router: Arc<notifications::Notifications>,
    projects: Arc<project::ProjectService>,
    tokens: notifications::activation::Tokens,
) {
    let builder = match zbus::connection::Builder::session() {
        Ok(builder) => builder,
        Err(err) => {
            tracing::warn!("notifications: no session bus ({err})");
            router.set_server(notifications::ServerStatus::Unavailable);
            return;
        }
    };
    let resolver: notifications::dbus::Resolver = Arc::new(move |pid| {
        let projects = projects.clone();
        Box::pin(async move {
            // Scratch terminals included: a program run in one notifies as
            // its project's.
            let windows = projects.all_windows().await.ok()?;
            // Reading /proc is blocking file I/O: keep it off the executor.
            let chain = tokio::task::spawn_blocking(move || notifications::dbus::ancestry(pid))
                .await
                .ok()?;
            notifications::dbus::project_for(&windows, &chain)
        })
    });
    notifications::dbus::start(builder, router, Some(resolver), Some(tokens)).await;
}

/// `$XDG_CONFIG_HOME/strata/theme.json`, or `~/.config/strata/theme.json`.
fn default_theme_path() -> Option<String> {
    let config = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|d| d.starts_with('/'))
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|h| h.starts_with('/'))
                .map(|h| format!("{h}/.config"))
        })?;
    Some(format!("{config}/strata/theme.json"))
}

/// Reaches the portal frontend's permission store, and follows it, on a
/// session bus connection of its own: the palette lists it whether or not
/// the backend's name is ours.
/// GeoClue's agent on the system bus, and the portal's `location` table on
/// the session bus's permission store (#431).
async fn start_location(
    location: Arc<location::Location>,
    dialogs: Arc<portal::dialog::Dialogs>,
    located: Vec<location::Located>,
) {
    match zbus::Connection::session().await {
        Ok(session) => {
            tokio::spawn(location::dbus::follow_store(location.clone(), session));
        }
        Err(err) => tracing::warn!("location: no session bus ({err})"),
    }
    match zbus::Connection::system().await {
        Ok(system) => location::dbus::run(location, Some(dialogs), system, located).await,
        Err(err) => {
            tracing::warn!("location: no system bus ({err})");
            location.set_status(false, Some("no system bus".into()));
        }
    }
}

/// Pauses the MPRIS players on the session bus when the output goes away
/// (#567, crate::media).
async fn start_media(
    hub: Arc<StateHub>,
    outputs: mpsc::UnboundedReceiver<Option<capture::Outputs>>,
) {
    match zbus::Connection::session().await {
        Ok(session) => {
            let mpris = media::Mpris::new(session);
            let pause: media::PausePlaying = Arc::new(move || {
                let mpris = mpris.clone();
                Box::pin(async move { mpris.pause_playing().await })
            });
            media::run(hub, outputs, pause).await;
        }
        Err(err) => tracing::warn!("media: no session bus ({err})"),
    }
}

async fn start_permissions(permissions: Arc<portal::permissions::Permissions>, hub: Arc<StateHub>) {
    match zbus::Connection::session().await {
        Ok(connection) => portal::permissions::follow(permissions, hub, connection).await,
        Err(err) => tracing::warn!("permissions: no session bus ({err})"),
    }
}

/// Serves strata's portal backend on the session bus for as long as
/// strata-core runs, if the name is free (see portal).
#[allow(clippy::too_many_arguments)] // One per interface.
async fn start_portal(
    hub: Arc<StateHub>,
    dialogs: Arc<portal::dialog::Dialogs>,
    settings: Arc<portal::settings::Settings>,
    inhibits: Arc<portal::inhibit::Inhibits>,
    capture: Arc<portal::screenshot::Programs>,
    shortcuts: Option<Arc<portal::shortcuts::Shortcuts>>,
    background: Arc<portal::background::Background>,
    notifications: Arc<portal::notification::Intake>,
    files: Arc<portal::files::rpc::Files>,
    callers: Arc<portal::callers::Callers>,
) {
    let builder = match zbus::connection::Builder::session() {
        Ok(builder) => builder,
        Err(err) => {
            tracing::warn!("portal: no session bus ({err})");
            portal::publish(&hub, portal::ServerStatus::Unavailable);
            inhibits.abandon().await;
            return;
        }
    };
    if let Some(backend) = portal::start(
        builder,
        hub,
        dialogs,
        settings,
        Some(inhibits),
        capture,
        shortcuts,
        Some(background),
        Some(notifications),
        portal::chooser::Defaults::from_env(),
        Some(files),
        portal::permissions::sandbox::system(),
        callers,
    )
    .await
    {
        // The connection holds the name: keep it.
        std::future::pending::<()>().await;
        drop(backend);
    }
}

/// Apps' global shortcuts (#293): what was approved, registered with
/// Hyprland's global shortcuts protocol and bound again whenever Hyprland
/// (re)loads its config or its socket comes back.
fn start_shortcuts(
    store: store::Store,
    hub: Arc<StateHub>,
    hypr: hypr::Hypr,
) -> Arc<portal::shortcuts::Shortcuts> {
    let events = hypr.locator().clone();
    let (keys, mut presses) = portal::shortcuts::wayland::Wayland::start(events.clone());
    let shortcuts = portal::shortcuts::Shortcuts::new(
        Some(store),
        hub,
        Arc::new(portal::shortcuts::hypr::Hyprland(hypr)),
        keys,
    );
    let s = shortcuts.clone();
    tokio::spawn(async move {
        while let Some(event) = presses.recv().await {
            match event {
                portal::shortcuts::wayland::Event::Key(name, down, timestamp) => {
                    s.key(name, down, timestamp).await
                }
                // A bound shortcut is shown as working only while it is.
                portal::shortcuts::wayland::Event::Registered(_) => s.publish(),
            }
        }
    });
    // A connection of its own to the event socket: `configreloaded` drops
    // every runtime bind.
    let (tx, mut rx) = mpsc::channel(64);
    tokio::spawn(hypr::events::run(events, tx));
    let s = shortcuts.clone();
    tokio::spawn(async move {
        while let Some(signal) = rx.recv().await {
            match signal {
                hypr::events::Signal::Connected => s.sync().await,
                hypr::events::Signal::Event(e) if e.name == "configreloaded" => s.sync().await,
                _ => {}
            }
        }
    });
    shortcuts
}

/// The Background portal (#297): app states from Hyprland's clients, told
/// to the frontend as windows come and go (on a connection of its own to
/// the event socket).
/// The polkit agent's core; registered with polkitd once the socket is
/// ours, when `polkit.enable` is on.
fn polkit_agent(config: &config::PolkitConfig, hub: Arc<StateHub>) -> Arc<polkit::Agent> {
    let helper = polkit::helper::PolkitHelper {
        socket: config.socket.clone().into(),
        programs: config.helpers.iter().map(PathBuf::from).collect(),
    };
    let status = if config.enable {
        polkit::Status::Starting
    } else {
        polkit::Status::Off
    };
    polkit::Agent::new(
        hub,
        Arc::new(helper),
        Arc::new(polkit::System),
        config.max_failures,
        status,
    )
}

/// Temporary display changes and the keyboard layout (#439), on a
/// connection of its own to the event socket.
fn start_display(
    hub: Arc<StateHub>,
    hypr: hypr::Hypr,
    copier: clipboard::WlCopy,
) -> Arc<display::Display> {
    let events = hypr.locator().clone();
    let syntax = hypr.syntax();
    let display = display::Display::new(
        hub,
        Arc::new(display::Hyprland(hypr)),
        Arc::new(copier),
        syntax,
    );
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(hypr::events::run(events, tx));
    tokio::spawn(display.clone().follow(rx));
    display
}

fn start_background(hub: Arc<StateHub>, hypr: hypr::Hypr) -> Arc<portal::background::Background> {
    let events = hypr.locator().clone();
    let background = portal::background::Background::new(
        hub,
        Arc::new(portal::background::Hyprland(hypr)),
        Arc::new(portal::background::Proc),
    );
    let (tx, rx) = mpsc::channel(64);
    tokio::spawn(hypr::events::run(events, tx));
    tokio::spawn(background.clone().follow(rx));
    background
}

/// Serves the tray's watcher on a session bus connection of its own, for
/// as long as strata-core runs, if no other tray has it (see tray).
async fn start_tray(tray: Arc<tray::Tray>) {
    let builder = match zbus::connection::Builder::session() {
        Ok(builder) => builder,
        Err(err) => {
            tracing::warn!("tray: no session bus ({err})");
            tray.set_status(tray::ServerStatus::Unavailable);
            return;
        }
    };
    let app_of = tray::dbus::proc_app_of(Arc::new(portal::background::Proc));
    if let Some(connection) = tray::dbus::start(builder, tray, app_of).await {
        // The connection holds the name: keep it.
        std::future::pending::<()>().await;
        drop(connection);
    }
}

/// Serves external tiles on a session bus connection of their own, for as
/// long as strata-core runs (see tiles).
async fn start_tiles(tiles: Arc<tiles::Tiles>) {
    tokio::spawn(tiles.clone().run());
    let builder = match zbus::connection::Builder::session() {
        Ok(builder) => builder,
        Err(err) => {
            tracing::warn!("tiles: no session bus ({err})");
            tiles.set_status(tiles::ServerStatus::Unavailable);
            return;
        }
    };
    let caller_of = extapp::proc_caller_of();
    let app_name: extapp::AppName =
        Arc::new(|id: &str| portal::inhibit::names::from_desktop_entries(id));
    if let Some(connection) = tiles::dbus::start(builder, tiles, caller_of, app_name).await {
        // The connection holds the name: keep it.
        std::future::pending::<()>().await;
        drop(connection);
    }
}

/// Reads app badges on a session bus connection of their own, for as long as
/// strata-core runs (see badges).
async fn start_badges(badges: Arc<badges::Badges>) {
    tokio::spawn(badges.clone().run());
    let builder = match zbus::connection::Builder::session() {
        Ok(builder) => builder,
        Err(err) => {
            tracing::warn!("badges: no session bus ({err})");
            badges.set_status(extapp::ServerStatus::Unavailable);
            return;
        }
    };
    let caller_of = extapp::proc_caller_of();
    let app_name: extapp::AppName =
        Arc::new(|id: &str| portal::inhibit::names::from_desktop_entries(id));
    if let Some(connection) = badges::dbus::start(
        builder,
        badges,
        caller_of,
        app_name,
        badges::webapp::WebApps::system(),
    )
    .await
    {
        // The connection holds the name and the match rule: keep it.
        std::future::pending::<()>().await;
        drop(connection);
    }
}

/// Serves Projects1 on a session bus connection of its own, for as long as
/// strata-core runs (see project::bus). `reloads` is `theme.reload`'s.
async fn start_projects_bus(
    projects: Arc<project::bus::Projects>,
    hub: Arc<state::StateHub>,
    mut reloads: tokio::sync::watch::Receiver<u64>,
) {
    tokio::spawn(projects.clone().follow(hub));
    tokio::spawn(projects.clone().run());
    {
        let projects = projects.clone();
        tokio::spawn(async move {
            while reloads.changed().await.is_ok() {
                projects.reload_colours().await;
            }
        });
    }
    let builder = match zbus::connection::Builder::session() {
        Ok(builder) => builder,
        Err(err) => {
            tracing::warn!("projects bus: no session bus ({err})");
            return;
        }
    };
    let caller_of = extapp::proc_caller_of();
    let app_name: extapp::AppName =
        Arc::new(|id: &str| portal::inhibit::names::from_desktop_entries(id));
    if let Some(connection) =
        project::bus::dbus::start(builder, projects, caller_of, app_name).await
    {
        // The connection holds the name: keep it.
        std::future::pending::<()>().await;
        drop(connection);
    }
}

/// Serves palette commands on a session bus connection of their own, for as
/// long as strata-core runs (see commands).
async fn start_commands(commands: Arc<commands::Commands>) {
    tokio::spawn(commands.clone().run());
    let builder = match zbus::connection::Builder::session() {
        Ok(builder) => builder,
        Err(err) => {
            tracing::warn!("commands: no session bus ({err})");
            commands.set_status(extapp::ServerStatus::Unavailable);
            return;
        }
    };
    let caller_of = extapp::proc_caller_of();
    let app_name: extapp::AppName =
        Arc::new(|id: &str| portal::inhibit::names::from_desktop_entries(id));
    if let Some(connection) = commands::dbus::start(builder, commands, caller_of, app_name).await {
        // The connection holds the name: keep it.
        std::future::pending::<()>().await;
        drop(connection);
    }
}

/// Serves Permissions1 on a session bus connection of its own, for as long
/// as strata-core runs (see permissions1).
async fn start_permissions1(
    batch: Arc<permissions1::Batch>,
    callers: Arc<portal::callers::Callers>,
) {
    let builder = match zbus::connection::Builder::session() {
        Ok(builder) => builder,
        Err(err) => {
            tracing::warn!("permissions1: no session bus ({err})");
            return;
        }
    };
    let caller_of = extapp::proc_caller_of();
    let app_name: extapp::AppName =
        Arc::new(|id: &str| portal::inhibit::names::from_desktop_entries(id));
    if let Some(connection) =
        permissions1::dbus::start(builder, batch, caller_of, app_name, callers).await
    {
        // The connection holds the name: keep it.
        std::future::pending::<()>().await;
        drop(connection);
    }
}

/// Serves Share1 on a session bus connection of its own, for as long as
/// strata-core runs (see sendto).
async fn start_sharing(sharing: Arc<sendto::Sharing>) {
    tokio::spawn(sharing.clone().run());
    let builder = match zbus::connection::Builder::session() {
        Ok(builder) => builder,
        Err(err) => {
            tracing::warn!("sendto: no session bus ({err})");
            sharing.set_status(extapp::ServerStatus::Unavailable);
            return;
        }
    };
    let caller_of = extapp::proc_caller_of();
    let app_name: extapp::AppName =
        Arc::new(|id: &str| portal::inhibit::names::from_desktop_entries(id));
    if let Some(connection) = sendto::dbus::start(builder, sharing, caller_of, app_name).await {
        // The connection holds the name: keep it.
        std::future::pending::<()>().await;
        drop(connection);
    }
}

/// systemd's fd store when strata-core runs under it, else nothing.
fn fd_store() -> Box<dyn fdstore::FdStore> {
    match fdstore::Systemd::from_env() {
        Some(store) => Box::new(store),
        None => Box::new(fdstore::NoStore),
    }
}

/// Picks a portal dialog's monitor: the one showing the most recently
/// focused window of the asking app, else the focused one.
struct PortalPlacer {
    hypr: hypr::Hypr,
}

impl portal::dialog::Placer for PortalPlacer {
    fn monitor<'a>(&'a self, app_id: &'a str) -> portal::dialog::BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            if let Some(workspace) = self.app_workspace(app_id).await {
                let workspaces = self.hypr.workspaces().await.unwrap_or_default();
                if let Some(w) = workspaces.iter().find(|w| w.workspace.key() == workspace) {
                    return Some(w.monitor.clone());
                }
            }
            let monitors = self.hypr.monitors().await.ok()?;
            monitors.into_iter().find(|m| m.focused).map(|m| m.name)
        })
    }
}

impl PortalPlacer {
    /// The workspace of the app's most recently focused window. An app id
    /// is a desktop file name (`org.mozilla.firefox`), which Wayland apps
    /// mostly use as their class too.
    async fn app_workspace(&self, app_id: &str) -> Option<String> {
        let app_id = app_id.trim().trim_end_matches(".desktop");
        if app_id.is_empty() {
            return None;
        }
        let mut clients = self.hypr.clients().await.ok()?;
        clients.retain(|c| c.class.eq_ignore_ascii_case(app_id));
        clients.sort_by_key(|c| (c.focus_history < 0, c.focus_history));
        clients.first().map(|c| c.workspace.key().to_owned())
    }
}

/// Methods that belong to the daemon itself rather than a feature.
fn register_core(registry: &mut Registry, hub: Arc<StateHub>) {
    #[derive(serde::Deserialize)]
    struct NoParams {}

    registry.register("core.ping", |_: NoParams| async {
        Ok::<_, RpcError>(json!({
            "version": env!("CARGO_PKG_VERSION"),
            "protocol": strata_ipc::PROTOCOL_VERSION,
        }))
    });

    #[derive(serde::Deserialize, Default)]
    #[serde(default, deny_unknown_fields)]
    struct GetParams {
        parts: Option<Vec<String>>,
    }
    registry.register("state.get", move |p: GetParams| {
        let hub = hub.clone();
        async move { Ok::<_, RpcError>(hub.snapshot().to_json(p.parts.as_deref())) }
    });
}

/// Opens a hand-off's terminal the way projects open theirs.
struct HandOffTerminals(Arc<project::ProjectService>);

/// What a screen-share pick needs to know of the desktop: which project
/// each window is in, in focus order, and which window is focused.
struct ShareDesktop {
    projects: Arc<project::ProjectService>,
    hypr: hypr::Hypr,
}

impl share::Desktop for ShareDesktop {
    fn context(&self) -> share::BoxFuture<'_, share::Context> {
        Box::pin(async move {
            let mut clients = self.hypr.clients().await.unwrap_or_default();
            // Never focused (-1) last.
            clients.sort_by_key(|c| (c.focus_history < 0, c.focus_history));
            let infos = self.projects.windows().await.unwrap_or_default();
            let project_of = |address: &str| {
                infos
                    .iter()
                    .find(|w| w.address == address)
                    .and_then(|w| w.project)
            };
            let windows = clients
                .iter()
                .map(|c| {
                    let address = hypr::normalize_address(&c.address);
                    let project = project_of(&address);
                    (address, project)
                })
                .collect();
            let projects = self
                .projects
                .list()
                .await
                .unwrap_or_default()
                .into_iter()
                // Home spans every numbered workspace: sharing one of them
                // would not follow it.
                .filter(|p| !p.home)
                .map(|p| (p.id, p.workspace))
                .collect();
            let focused = match self.hypr.active_window().await {
                Ok(Some(c)) => Some((c.class, hypr::normalize_address(&c.address))),
                _ => None,
            };
            share::Context {
                windows,
                projects,
                focused,
            }
        })
    }
}

impl agents::host::TerminalOpener for HandOffTerminals {
    fn open(
        &self,
        project: Option<i64>,
        cwd: PathBuf,
        command: Vec<String>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), RpcError>> + Send>> {
        let projects = self.0.clone();
        Box::pin(async move { projects.open_terminal(project, &cwd, &command).await })
    }
}
