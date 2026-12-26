//! A VPN plugin's fields, from its own auth dialog (#432).
//!
//! Each NetworkManager VPN plugin installs a `.name` file naming its
//! service and its auth dialog. A dialog that supports it is run in
//! `--external-ui-mode`, as GNOME Shell runs it: it reads the connection's
//! data (and any secrets it already has) on its input and, instead of
//! opening a window, prints a key file of the fields to ask for. strata
//! asks for them in the palette and gives them to NetworkManager in the
//! setting's `secrets` dictionary. A plugin without such a dialog gets a
//! single password field (see [`super::fields::vpn_fallback`]).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::{BoxFuture, Connection, Dialogs, Field, Plan};

/// How long a dialog has to print its fields.
const TIMEOUT: Duration = Duration::from_secs(10);

/// What a plugin's `.name` file says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plugin {
    pub service: String,
    pub auth_dialog: String,
    pub external_ui: bool,
}

/// A key file's groups, in order: (name, [(key, value)]).
pub type KeyFile = Vec<(String, Vec<(String, String)>)>;

/// GLib's key file escapes in values.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// Parses a GLib key file, loosely: comments and lines outside a group
/// are skipped, and a localised key (`Label[de]`) is left as it is.
pub fn parse_key_file(text: &str) -> KeyFile {
    let mut groups: KeyFile = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            groups.push((name.to_owned(), Vec::new()));
            continue;
        }
        let (Some((key, value)), Some(group)) = (line.split_once('='), groups.last_mut()) else {
            continue;
        };
        group
            .1
            .push((key.trim().to_owned(), unescape(value.trim_start())));
    }
    groups
}

fn get<'a>(group: &'a [(String, String)], key: &str) -> Option<&'a str> {
    group
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn truthy(value: Option<&str>) -> bool {
    matches!(value, Some("true" | "1" | "yes"))
}

/// A `.name` file's plugin.
pub fn parse_name_file(text: &str) -> Option<Plugin> {
    let groups = parse_key_file(text);
    let group = |name: &str| groups.iter().find(|(n, _)| n == name).map(|(_, g)| g);
    let service = get(group("VPN Connection")?, "service")?.to_owned();
    let gnome = group("GNOME")?;
    let auth_dialog = get(gnome, "auth-dialog")?.to_owned();
    Some(Plugin {
        service,
        auth_dialog,
        external_ui: truthy(get(gnome, "supports-external-ui-mode")),
    })
}

/// The fields a dialog printed in external UI mode: the ones it should
/// ask for, in its order, with its title as the message. None when it
/// printed no `VPN Plugin UI` group.
pub fn parse_external_ui(text: &str) -> Option<Plan> {
    let groups = parse_key_file(text);
    let (_, ui) = groups.iter().find(|(n, _)| n == "VPN Plugin UI")?;
    let message = get(ui, "Description")
        .or_else(|| get(ui, "Title"))
        .unwrap_or("")
        .to_owned();
    let fields = groups
        .iter()
        .filter(|(n, _)| n != "VPN Plugin UI")
        .filter(|(_, g)| truthy(get(g, "ShouldAsk")))
        .map(|(key, g)| Field {
            key: key.clone(),
            label: get(g, "Label").unwrap_or(key).to_owned(),
            secret: truthy(get(g, "IsSecret")),
        })
        .collect();
    Some(Plan {
        kind: "vpn",
        fields,
        message,
    })
}

/// What the dialog reads on its input: the connection's data and the
/// secrets NetworkManager already has (so the dialog asks only for what is
/// missing), then `DONE`, as NetworkManager's
/// `nm_vpn_service_plugin_read_vpn_details` takes it. The format is a line
/// per key and value, so a key or value with a newline in it is left out.
/// The caller wipes the result.
pub fn dialog_input(connection: &Connection) -> String {
    let fits = |k: &str, v: &str| !k.contains('\n') && !v.contains('\n');
    let mut input = String::new();
    for (key, value) in &connection.vpn_data {
        if fits(key, value) {
            input.push_str(&format!("DATA_KEY={key}\nDATA_VAL={value}\n\n"));
        }
    }
    for (key, value) in &connection.vpn_secrets {
        if fits(key, value) {
            input.push_str(&format!("SECRET_KEY={key}\nSECRET_VAL={value}\n\n"));
        }
    }
    input.push_str("DONE\n\n");
    input
}

/// The auth dialogs of the plugins installed in `dirs`.
pub struct AuthDialogs {
    pub dirs: Vec<PathBuf>,
}

impl AuthDialogs {
    /// The plugin for `service`, from the first `.name` file naming it.
    fn plugin(&self, service: &str) -> Option<Plugin> {
        for dir in &self.dirs {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            let mut paths: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "name"))
                .collect();
            paths.sort();
            for path in paths {
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                if let Some(plugin) = parse_name_file(&text).filter(|p| p.service == service) {
                    return Some(plugin);
                }
            }
        }
        None
    }

    async fn run(
        dialog: &Path,
        connection: &Connection,
        hints: &[String],
        retry: bool,
    ) -> Option<Plan> {
        let mut command = tokio::process::Command::new(dialog);
        command
            .args(["-u", &connection.uuid, "-n", &connection.id])
            .args(["-s", &connection.vpn_service, "-i", "--external-ui-mode"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        // NetworkManager's hints (a challenge to answer, a message), as
        // GNOME Shell passes them.
        for hint in hints {
            command.args(["-t", hint]);
        }
        if retry {
            command.arg("-r");
        }
        let mut child = match command.spawn() {
            Ok(c) => c,
            Err(err) => {
                tracing::warn!("secrets: cannot run {}: {err}", dialog.display());
                return None;
            }
        };
        let mut stdin = child.stdin.take()?;
        let mut stdout = child.stdout.take()?;
        let mut input = dialog_input(connection);
        let talk = async move {
            let wrote = stdin.write_all(input.as_bytes()).await;
            crate::polkit::wipe(&mut input);
            wrote.ok()?;
            drop(stdin);
            let mut out = String::new();
            stdout.read_to_string(&mut out).await.ok()?;
            Some(out)
        };
        let out = match tokio::time::timeout(TIMEOUT, talk).await {
            Ok(Some(out)) => out,
            _ => {
                tracing::warn!("secrets: {} printed no fields", dialog.display());
                return None;
            }
        };
        let _ = child.wait().await;
        parse_external_ui(&out)
    }
}

impl Dialogs for AuthDialogs {
    fn fields<'a>(
        &'a self,
        connection: &'a Connection,
        hints: &'a [String],
        retry: bool,
    ) -> BoxFuture<'a, Option<Plan>> {
        Box::pin(async move {
            let plugin = self.plugin(&connection.vpn_service)?;
            if !plugin.external_ui {
                tracing::info!(
                    "secrets: {}'s auth dialog has no external UI mode; asking for a password",
                    plugin.service
                );
                return None;
            }
            Self::run(Path::new(&plugin.auth_dialog), connection, hints, retry).await
        })
    }
}
