//! `permissions.whoami` (#589): the id xdg-desktop-portal finds for a running
//! app, how it gets there, and so the key for `programs.strata.permissions`.
//! docs/permissions.md has the model.
//!
//! Looked up in the portal's order: a Flatpak's `.flatpak-info`, a Snap's
//! cgroup, else the unit, whose id counts only with a desktop entry. The
//! process is read as the claim checks read it ([`crate::extapp`]): where the
//! portal would fail (the process is gone, its root cannot be read) this
//! fails too, rather than call the process a host app. An id the app
//! registered itself (`org.freedesktop.host.portal.Registry`) is not looked
//! for: [`crate::portal::callers`] has those by bus connection, and only for
//! connections a portal call came from.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use strata_ipc::unit::{in_snap, portal_unit_id, user_unit};
use strata_ipc::RpcError;

use crate::extapp::{read_process, Process, Untold};
use crate::hypr::{normalize_address, Hypr};
use crate::portal::background::Sandbox;
use crate::rpc::Registry;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Flatpak,
    Snap,
    Host,
}

/// What the portal makes of a process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Identity {
    pub pid: u32,
    pub kind: Kind,
    /// Its outermost unit under the user's manager, whatever its name.
    pub unit: Option<String>,
    /// A host app's id, read from `unit`, with a desktop entry or not.
    pub unit_id: Option<String>,
    /// Whether the portal can use `<unit_id>.desktop`. None without a
    /// `unit_id`.
    pub desktop_entry: Option<bool>,
    /// The id answers are kept under: `""` for a host app the portal cannot
    /// identify, None for a Snap (only snapd can say which it is).
    pub app: Option<String>,
    /// `app`, when `programs.strata.permissions` takes it as a key.
    pub nix_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WindowRef {
    pub address: String,
    pub class: String,
    /// An X11 window: the app gave its pid itself.
    pub x11: bool,
}

#[derive(Debug, Serialize)]
struct Reply {
    #[serde(flatten)]
    identity: Identity,
    window: Option<WindowRef>,
}

/// The process `pid`, from the proc file system at `proc`. `has_entry` is
/// [`crate::desktop::glib_finds`]. Blocking: it reads files.
pub fn identify(
    proc: &Path,
    pid: u32,
    has_entry: impl Fn(&str) -> bool,
) -> Result<Identity, RpcError> {
    // The claim checks' own lookup (#586).
    let Process {
        flatpak, cgroup, ..
    } = read_process(proc, pid).map_err(|why| match why {
        Untold::Io(err) if err.kind() == ErrorKind::NotFound => {
            RpcError::not_found(format!("no process {pid}"))
        }
        Untold::Io(err) => RpcError::invalid_params(format!(
            "cannot look into process {pid} ({err}): is it another user's?"
        )),
        Untold::NoAppId => {
            RpcError::invalid_params(format!("process {pid}'s .flatpak-info names no app"))
        }
    })?;
    let (kind, unit_id) = match &flatpak {
        Some(_) => (Kind::Flatpak, None),
        None if in_snap(&cgroup) => (Kind::Snap, None),
        None => (Kind::Host, portal_unit_id(&cgroup)),
    };
    let desktop_entry = unit_id.as_deref().map(has_entry);
    let app = match kind {
        Kind::Flatpak => flatpak,
        Kind::Snap => None,
        Kind::Host => Some(
            unit_id
                .clone()
                .filter(|_| desktop_entry == Some(true))
                .unwrap_or_default(),
        ),
    };
    Ok(Identity {
        pid,
        kind,
        unit: user_unit(&cgroup).map(str::to_owned),
        unit_id,
        desktop_entry,
        nix_key: app.clone().filter(|a| crate::extapp::valid_app_id(a)),
        app,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WhoamiParams {
    #[serde(default)]
    pid: Option<u32>,
    #[serde(default)]
    window: Option<String>,
}

/// The daemon's sources: `proc` is `/proc`, `has_entry`
/// [`crate::desktop::glib_finds`].
#[derive(Clone)]
pub struct Whoami {
    pub hypr: Hypr,
    pub sandbox: Arc<dyn Sandbox>,
    pub proc: PathBuf,
    pub has_entry: fn(&str) -> bool,
}

impl Whoami {
    async fn window(&self, address: &str) -> Result<(u32, WindowRef), RpcError> {
        let address = normalize_address(address);
        let client = self
            .hypr
            .clients()
            .await?
            .into_iter()
            .find(|c| c.mapped && normalize_address(&c.address) == address)
            .ok_or_else(|| RpcError::not_found(format!("no window {address}")))?;
        let pid = u32::try_from(client.pid)
            .ok()
            .filter(|p| *p > 0)
            .ok_or_else(|| RpcError::not_found(format!("window {address} has no pid")))?;
        if client.xwayland {
            // A sandboxed X11 app gives its pid in the sandbox, which
            // outside is some other process.
            let sandbox = self.sandbox.clone();
            let apps =
                tokio::task::spawn_blocking(move || sandbox.apps_with_inner_pid(i64::from(pid)))
                    .await
                    .map_err(|e| RpcError::internal(e.to_string()))?;
            if !apps.is_empty() {
                return Err(RpcError::invalid_params(format!(
                    "window {address} is an X11 window that gives pid {pid}, which may be a pid \
                     inside a sandbox ({}): give the app's pid instead",
                    apps.join(", ")
                )));
            }
        }
        let window = WindowRef {
            address,
            class: client.class,
            x11: client.xwayland,
        };
        Ok((pid, window))
    }

    async fn reply(&self, params: WhoamiParams) -> Result<Reply, RpcError> {
        let (pid, window) = match (params.pid, params.window) {
            (Some(pid), None) if pid > 0 => (pid, None),
            (None, Some(address)) => {
                let (pid, window) = self.window(&address).await?;
                (pid, Some(window))
            }
            _ => {
                return Err(RpcError::invalid_params(
                    "give a pid (above 0) or a window's address, one of them",
                ))
            }
        };
        let (proc, has_entry) = (self.proc.clone(), self.has_entry);
        let identity = tokio::task::spawn_blocking(move || identify(&proc, pid, has_entry))
            .await
            .map_err(|e| RpcError::internal(e.to_string()))??;
        Ok(Reply { identity, window })
    }
}

pub fn register(registry: &mut Registry, whoami: Whoami) {
    registry.register("permissions.whoami", move |p: WhoamiParams| {
        let whoami = whoami.clone();
        async move { whoami.reply(p).await }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DispatchSyntax;
    use crate::extapp::{read_caller, Caller};
    use crate::hypr::mock::MockHyprland;
    use crate::hypr::Locator;
    use serde_json::{json, Value};
    use strata_ipc::codes;

    const APPS: &str = "0::/user.slice/user-1000.slice/user@1000.service/app.slice";

    /// `proc/<pid>` in `unit`, with a `.flatpak-info` if given.
    fn process(proc: &Path, pid: u32, unit: &str, flatpak: Option<&str>) {
        let root = proc.join(pid.to_string()).join("root");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("../cgroup"), format!("{APPS}/{unit}\n")).unwrap();
        if let Some(info) = flatpak {
            std::fs::write(root.join(".flatpak-info"), info).unwrap();
        }
    }

    fn has_entry(id: &str) -> bool {
        matches!(id, "discord" | "a+b")
    }

    #[test]
    fn a_host_app_has_its_units_id_only_with_a_desktop_entry() {
        let d = tempfile::tempdir().unwrap();
        process(d.path(), 1, "app-discord-1.scope", None);
        process(d.path(), 2, "app-org.chromium.Chromium-2.scope", None);
        process(d.path(), 3, "strata-shell.service", None);
        process(d.path(), 4, "app-a+b-4.scope", None);
        let of = |pid| identify(d.path(), pid, has_entry).unwrap();
        assert_eq!(
            of(1),
            Identity {
                pid: 1,
                kind: Kind::Host,
                unit: Some("app-discord-1.scope".into()),
                unit_id: Some("discord".into()),
                desktop_entry: Some(true),
                app: Some("discord".into()),
                nix_key: Some("discord".into()),
            }
        );
        // The id is shown, but the portal does not take it.
        let spotify = of(2);
        assert_eq!(spotify.unit_id.as_deref(), Some("org.chromium.Chromium"));
        assert_eq!(spotify.desktop_entry, Some(false));
        assert_eq!(spotify.app.as_deref(), Some(""));
        assert_eq!(spotify.nix_key, None);
        let shell = of(3);
        assert_eq!(shell.unit.as_deref(), Some("strata-shell.service"));
        assert_eq!((shell.unit_id, shell.desktop_entry), (None, None));
        assert_eq!(shell.app.as_deref(), Some(""));
        // An id the portal takes and Nix does not.
        let odd = of(4);
        assert_eq!(odd.app.as_deref(), Some("a+b"));
        assert_eq!(odd.nix_key, None);
    }

    #[test]
    fn a_sandboxed_app_is_not_named_by_its_unit() {
        let d = tempfile::tempdir().unwrap();
        let info = "[Application]\nname=org.gnome.Maps\n\n[Instance]\ninstance-id=7\n";
        process(d.path(), 1, "app-discord-1.scope", Some(info));
        process(d.path(), 2, "snap.spotify.spotify-1a.scope", None);
        let maps = identify(d.path(), 1, has_entry).unwrap();
        assert_eq!(maps.kind, Kind::Flatpak);
        assert_eq!(maps.app.as_deref(), Some("org.gnome.Maps"));
        assert_eq!(maps.nix_key.as_deref(), Some("org.gnome.Maps"));
        assert_eq!((maps.unit_id, maps.desktop_entry), (None, None));
        let snap = identify(d.path(), 2, has_entry).unwrap();
        assert_eq!(snap.kind, Kind::Snap);
        assert_eq!((snap.app, snap.nix_key), (None, None));
    }

    #[test]
    fn a_process_that_cannot_be_read_is_not_called_a_host_app() {
        let d = tempfile::tempdir().unwrap();
        let code = |pid| identify(d.path(), pid, has_entry).unwrap_err().code;
        assert_eq!(code(9), codes::NOT_FOUND);
        // Exiting: its root is gone.
        process(d.path(), 1, "app-discord-1.scope", None);
        std::fs::remove_dir(d.path().join("1/root")).unwrap();
        assert_eq!(code(1), codes::NOT_FOUND);
        // Unreadable: here a directory, as root ignores a file's mode.
        process(d.path(), 2, "app-discord-2.scope", None);
        std::fs::create_dir(d.path().join("2/root/.flatpak-info")).unwrap();
        assert_eq!(code(2), codes::INVALID_PARAMS);
        process(d.path(), 3, "app-discord-3.scope", Some("[Runtime]\n"));
        assert_eq!(code(3), codes::INVALID_PARAMS);
    }

    /// What `whoami` names, the claim checks take for the same thing, and
    /// what it refuses, they do not know.
    #[test]
    fn whoami_and_the_claim_checks_read_a_process_alike() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let agree = |pid| {
            let caller = read_caller(d.path(), pid);
            match identify(d.path(), pid, has_entry) {
                Ok(id) => {
                    assert!(!caller.unknown, "{pid}");
                    assert_eq!(caller.snap, id.kind == Kind::Snap, "{pid}");
                    let flatpak = id.app.filter(|_| id.kind == Kind::Flatpak);
                    assert_eq!(caller.flatpak, flatpak, "{pid}");
                    if id.kind == Kind::Host {
                        assert_eq!(caller.unit, id.unit_id, "{pid}");
                    }
                    None
                }
                Err(err) => {
                    assert_eq!(caller, Caller::unknown(), "{pid}");
                    Some(err.code)
                }
            }
        };
        process(d.path(), 1, "app-discord-1.scope", None);
        assert_eq!(agree(1), None);
        let info = "[Application]\nname=org.gnome.Maps\n";
        process(d.path(), 2, "app-discord-2.scope", Some(info));
        assert_eq!(agree(2), None);
        process(d.path(), 3, "snap.spotify.spotify-1a.scope", None);
        assert_eq!(agree(3), None);
        process(d.path(), 4, "app-discord-4.scope", Some("[Runtime]\n"));
        assert_eq!(agree(4), Some(codes::INVALID_PARAMS));
        process(d.path(), 5, "app-discord-5.scope", None);
        std::fs::remove_file(d.path().join("5/cgroup")).unwrap();
        assert_eq!(agree(5), Some(codes::NOT_FOUND));
        assert_eq!(agree(9), Some(codes::NOT_FOUND));
        // A root that can be passed through and not opened, which reading
        // the whole path would miss. Root opens anything.
        if !rustix::process::getuid().is_root() {
            process(d.path(), 6, "app-discord-6.scope", None);
            let root = d.path().join("6/root");
            let mode = |m| std::fs::set_permissions(&root, std::fs::Permissions::from_mode(m));
            mode(0o100).unwrap();
            let got = agree(6);
            mode(0o700).unwrap();
            assert_eq!(got, Some(codes::INVALID_PARAMS));
        }
    }

    /// Pid 2 is a pid inside a Flatpak's sandbox.
    struct Inner;

    impl Sandbox for Inner {
        fn app_of(&self, _pid: i64) -> Option<String> {
            None
        }
        fn apps_with_inner_pid(&self, pid: i64) -> Vec<String> {
            (pid == 2)
                .then(|| "com.valvesoftware.Steam".to_owned())
                .into_iter()
                .collect()
        }
        fn processes(&self, _instance: &str) -> Vec<i32> {
            Vec::new()
        }
        fn signal(&self, _pid: i32, _signal: i32) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn a_window_is_its_process() {
        let d = tempfile::tempdir().unwrap();
        process(d.path(), 2, "app-other-2.scope", None);
        process(d.path(), 71, "app-discord-71.scope", None);
        let hypr = MockHyprland::start().await;
        hypr.add_client("0xa1", "discord", 71, "1", 0);
        hypr.add_client("0xa2", "steam", 2, "1", 0);
        hypr.add_client("0xa3", "none", -1, "1", 0);
        hypr.add_client("0xa4", "xapp", 71, "1", 0);
        for i in [1, 3] {
            hypr.state.lock().unwrap().clients[i]["xwayland"] = json!(true);
        }
        let mut registry = Registry::new();
        register(
            &mut registry,
            Whoami {
                hypr: Hypr::new(Locator::Dir(hypr.path()), DispatchSyntax::Lua),
                sandbox: Arc::new(Inner),
                proc: d.path().to_owned(),
                has_entry,
            },
        );
        let ask = |params: Value| registry.call("permissions.whoami", params);
        let discord = json!({
            "pid": 71, "kind": "host", "unit": "app-discord-71.scope", "unitId": "discord",
            "desktopEntry": true, "app": "discord", "nixKey": "discord", "window": null,
        });
        assert_eq!(ask(json!({"pid": 71})).await.unwrap(), discord);
        let mut by_window = discord.clone();
        by_window["window"] = json!({"address": "0xa1", "class": "discord", "x11": false});
        assert_eq!(ask(json!({"window": "0xa1"})).await.unwrap(), by_window);
        let x11 = ask(json!({"window": "a4"})).await.unwrap();
        assert_eq!(x11["window"]["x11"], true);
        assert_eq!(x11["app"], "discord");
        for (params, code) in [
            // The pid is the sandbox's, not process 2.
            (json!({"window": "0xa2"}), codes::INVALID_PARAMS),
            (json!({"window": "0xa3"}), codes::NOT_FOUND),
            (json!({"window": "0xff"}), codes::NOT_FOUND),
            (json!({}), codes::INVALID_PARAMS),
            (json!({"pid": 0}), codes::INVALID_PARAMS),
            (json!({"pid": -1}), codes::INVALID_PARAMS),
            (json!({"pid": 71, "window": "0xa1"}), codes::INVALID_PARAMS),
        ] {
            let err = ask(params.clone()).await.unwrap_err();
            assert_eq!(err.code, code, "{params}: {}", err.message);
        }
    }
}
