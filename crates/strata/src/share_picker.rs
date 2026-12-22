//! `strata share-picker`: xdg-desktop-portal-hyprland's picker (#289).
//!
//! xdph runs it (its `screencopy:custom_picker_binary`) when an app asks to
//! share the screen, with the monitors, windows and workspaces it can
//! capture in its environment, and reads the choice from stdout. The
//! lists go to strata-core as given (`share.pick`, which parses them and
//! waits while the palette is up); the line it answers with is printed.
//! See crates/strata-core/src/share.rs for the format.
//!
//! When the palette cannot be shown (strata-core is not running, no
//! shell answers, another share is being picked) the share is cancelled:
//! nothing is printed, the reason goes to stderr (xdph's journal), and a
//! Hyprland notification says so, since strata's own toasts may be what
//! is missing.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::Client;

/// How long the Hyprland notification stays, in milliseconds.
const NOTIFY_MS: u32 = 7000;

pub fn run(allow_token: bool) -> ExitCode {
    match pick(allow_token) {
        Ok(Some(line)) => {
            println!("{line}");
            ExitCode::SUCCESS
        }
        // Cancelled by the user: xdph tells the app.
        Ok(None) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("strata share-picker: {err}");
            notify(&format!("Screen share cancelled: {err}"));
            ExitCode::FAILURE
        }
    }
}

fn pick(allow_token: bool) -> Result<Option<String>, String> {
    let env = |name: &str| std::env::var(name).unwrap_or_default();
    let mut client = Client::connect_default().map_err(|_| "strata is not running".to_owned())?;
    // No timeout: the call returns once the user has chosen.
    let reply = client
        .call(
            "share.pick",
            json!({
                "outputs": env("XDPH_OUTPUT_SHARING_LIST"),
                "windows": env("XDPH_WINDOW_SHARING_LIST"),
                "workspaces": env("XDPH_WORKSPACE_SHARING_LIST_V3"),
                "allowToken": allow_token,
            }),
        )
        .map_err(|e| match e {
            strata_ipc::ClientError::Rpc(err) => err.message,
            other => other.to_string(),
        })?;
    Ok(match &reply["selection"] {
        Value::String(line) if line.starts_with("[SELECTION]") => Some(line.clone()),
        _ => None,
    })
}

/// Hyprland's request socket, as xdph's environment names it.
fn hyprland_socket() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let instance = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    Some(
        PathBuf::from(runtime)
            .join("hypr")
            .join(instance)
            .join(".socket.sock"),
    )
}

/// A Hyprland error notification (`hyprctl notify`), best effort.
fn notify(message: &str) {
    let Some(path) = hyprland_socket() else {
        return;
    };
    let Ok(mut stream) = UnixStream::connect(path) else {
        return;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    // Icon 3 is the error icon; colour 0 is the default.
    let message: String = message.chars().filter(|c| !c.is_control()).collect();
    let _ = stream.write_all(format!("notify 3 {NOTIFY_MS} 0 {message}").as_bytes());
}
