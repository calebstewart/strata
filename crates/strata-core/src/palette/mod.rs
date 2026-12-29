//! The palette's daemon side (#8): ranking, which every desktop shares
//! (`strata_base::palette`), and app launching.
//!
//! The Quickshell palette builds its entries (projects from the state
//! stream, windows from `window.list`, desktop apps from Quickshell's own
//! desktop-entry index, actions), has them ranked, and starts an app with
//! `app.launch {argv, ...}`, in its own systemd scope. See docs/protocol.md.

pub(crate) use strata_base::palette::{now, rank, record, scores};

pub(crate) use strata_base::launch::{self, random_suffix};

use std::path::PathBuf;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;
use strata_ipc::RpcError;

use crate::config::TerminalConfig;
use crate::rpc::Registry;
use crate::spawn::Spawner;
use crate::store::Store;

pub struct Palette {
    store: Store,
    terminal: TerminalConfig,
    spawner: Arc<dyn Spawner>,
}

impl Palette {
    pub fn new(store: Store, terminal: TerminalConfig, spawner: Arc<dyn Spawner>) -> Arc<Self> {
        Arc::new(Self {
            store,
            terminal,
            spawner,
        })
    }

    fn launch(&self, p: LaunchParams) -> Result<serde_json::Value, RpcError> {
        let suffix = random_suffix();
        let program = match (&p.exec, &p.argv) {
            (Some(exec), None) => launch::parse_exec(exec).map_err(RpcError::invalid_params)?,
            (None, Some(argv)) => argv.clone(),
            _ => {
                return Err(RpcError::invalid_params(
                    "give exactly one of exec and argv",
                ))
            }
        };
        let name = p
            .name
            .as_deref()
            .unwrap_or_else(|| launch::fallback_id(program.first().map_or("", |a| a)));
        let argv = launch::command(&self.terminal, &program, name, p.terminal, &suffix)
            .map_err(RpcError::invalid_params)?;
        // A launched app starts where its desktop entry says, else at home:
        // the daemon's own working directory means nothing to it.
        let cwd = p
            .cwd
            .filter(|dir| dir.is_absolute() && dir.is_dir())
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("/"));
        let pid = self
            .spawner
            .spawn(&argv, &cwd)
            .map_err(|e| RpcError::internal(format!("cannot start {}: {e}", argv[0])))?;
        tracing::info!("launched {name} (pid {pid})");
        Ok(json!({ "pid": pid }))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LaunchParams {
    /// A desktop entry's raw `Exec` value (Quickshell's `execString`), parsed
    /// here per the Desktop Entry spec. Give this or `argv`.
    #[serde(default)]
    exec: Option<String>,
    /// The program and its arguments, literally; nothing in it is
    /// interpreted (no field codes, no quoting). Never a shell string.
    #[serde(default)]
    argv: Option<Vec<String>>,
    /// Names the systemd unit (the desktop id, normally).
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    cwd: Option<PathBuf>,
    /// Run inside the configured terminal (`Terminal=true` entries).
    #[serde(default)]
    terminal: bool,
}

pub fn register(registry: &mut Registry, palette: Arc<Palette>) {
    strata_base::palette::register(registry, palette.store.clone());
    let p = palette;
    registry.register("app.launch", move |params: LaunchParams| {
        let p = p.clone();
        async move { p.launch(params) }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;
    use std::path::Path;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<Vec<String>>>);

    impl Spawner for Recorder {
        fn spawn(&self, argv: &[String], _cwd: &Path) -> io::Result<i64> {
            self.0.lock().unwrap().push(argv.to_vec());
            Ok(42)
        }
    }

    fn palette(spawner: Arc<Recorder>) -> Arc<Palette> {
        let terminal = TerminalConfig {
            launcher: vec!["systemd-run".into(), "--user".into(), "--scope".into()],
            ..TerminalConfig::default()
        };
        Palette::new(Store::open_in_memory().unwrap(), terminal, spawner)
    }

    #[test]
    fn launch_goes_through_the_launcher() {
        let spawner = Arc::new(Recorder::default());
        let p = palette(spawner.clone());
        let out = p
            .launch(LaunchParams {
                exec: Some("firefox %u".into()),
                argv: None,
                name: Some("firefox".into()),
                cwd: None,
                terminal: false,
            })
            .unwrap();
        assert_eq!(out["pid"], 42);
        let ran = spawner.0.lock().unwrap();
        assert_eq!(ran.len(), 1);
        assert_eq!(&ran[0][..3], ["systemd-run", "--user", "--scope"]);
        assert!(ran[0][3].starts_with("--unit=app-firefox-"));
        assert_eq!(&ran[0][4..], ["--", "firefox"]);
    }

    #[test]
    fn an_argv_without_a_name_is_named_after_its_program() {
        let spawner = Arc::new(Recorder::default());
        let p = palette(spawner.clone());
        p.launch(LaunchParams {
            exec: None,
            argv: Some(vec!["/usr/bin/my-tool".into(), "--x".into()]),
            name: None,
            cwd: None,
            terminal: false,
        })
        .unwrap();
        let ran = spawner.0.lock().unwrap();
        assert!(
            ran[0][3].starts_with(r"--unit=app-my\x2dtool-"),
            "{:?}",
            ran[0]
        );
    }

    #[test]
    fn argv_is_literal_and_exec_is_parsed() {
        let spawner = Arc::new(Recorder::default());
        let p = palette(spawner.clone());
        let run = |exec: Option<&str>, argv: Option<Vec<String>>| {
            p.launch(LaunchParams {
                exec: exec.map(String::from),
                argv,
                name: Some("x".into()),
                cwd: None,
                terminal: false,
            })
        };
        run(None, Some(vec!["foo".into(), "%%u".into()])).unwrap();
        run(Some("foo --fmt=%%u"), None).unwrap();
        assert!(run(None, None).is_err());
        assert!(run(Some("foo"), Some(vec!["foo".into()])).is_err());
        let ran = spawner.0.lock().unwrap();
        assert_eq!(ran[0].last().unwrap(), "%%u");
        assert_eq!(ran[1].last().unwrap(), "--fmt=%u");
    }

    #[test]
    fn launching_nothing_is_invalid() {
        let p = palette(Arc::default());
        let err = p
            .launch(LaunchParams {
                exec: None,
                argv: Some(vec![]),
                name: None,
                cwd: None,
                terminal: false,
            })
            .unwrap_err();
        assert_eq!(err.code, strata_ipc::codes::INVALID_PARAMS);
    }

    #[test]
    fn suffixes_differ() {
        assert_ne!(random_suffix(), random_suffix());
    }
}
