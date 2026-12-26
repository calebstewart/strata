//! `strata dialog`: Hyprland's `hyprland-dialog`, as a strata card (#456).
//!
//! Hyprland runs `hyprland-dialog --title T --text D --buttons "A;B"` to ask
//! the user something (an app not responding, a permission) and reads the
//! chosen button's label from stdout. strata's stand-in hyprland-dialog
//! (nix/hm/hyprland.nix) execs `strata dialog --fallback <real> -- "$@"`:
//! this asks strata-core (`dialog.ask`, see
//! crates/strata-core/src/hyprdialog.rs), prints the label, and exits.
//!
//! Hyprland must always get a dialog, or a frozen window could not be
//! killed. So whenever the card cannot be shown (strata-core is not
//! running, no shell showed it within [`SHOWN_WITHIN`], the connection
//! broke, the arguments are ones strata does not know) this execs the real
//! hyprland-dialog with the same arguments. Exec, so the pid Hyprland
//! holds, and kills with SIGKILL when the window recovers, stays the one
//! showing the dialog.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{json, Value};
use strata_ipc::Client;

/// How long strata-core has to say a shell shows the dialog. Its own limit
/// is 2 s; this is for a strata-core that does not answer at all.
const SHOWN_WITHIN: Duration = Duration::from_secs(5);

/// hyprland-dialog's arguments.
#[derive(Debug, Default, PartialEq)]
pub struct Args {
    pub title: String,
    pub app_title: String,
    pub text: String,
    pub buttons: Vec<String>,
}

/// Parses hyprland-dialog's arguments as it does: `--title`, `--apptitle`,
/// `--text` and `--buttons` (`;`-separated), each with a value. Anything
/// else (`--help` included) is an error, which the real one handles.
pub fn parse(args: &[String]) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{arg} requires a parameter"))
        };
        match arg.as_str() {
            "--title" => parsed.title = value()?,
            "--apptitle" => parsed.app_title = value()?,
            // As hyprland-dialog does, a literal \n is a line break.
            "--text" => parsed.text = value()?.replace("\\n", "\n"),
            "--buttons" => {
                parsed.buttons = value()?
                    .split(';')
                    .map(str::trim)
                    .filter(|b| !b.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if parsed.buttons.is_empty() {
        return Err("no buttons".into());
    }
    Ok(parsed)
}

pub fn run(fallback: Option<&Path>, args: &[String]) -> ExitCode {
    let outcome = parse(args).and_then(|parsed| ask(&parsed));
    match outcome {
        Ok(Some(label)) => {
            println!("{label}");
            ExitCode::SUCCESS
        }
        // Closed without a button, as closing hyprland-dialog's window.
        Ok(None) => ExitCode::SUCCESS,
        Err(err) => {
            let Some(fallback) = fallback else {
                eprintln!("strata dialog: {err}");
                return ExitCode::FAILURE;
            };
            eprintln!(
                "strata dialog: {err}; running {}",
                fallback.to_string_lossy()
            );
            let err = std::process::Command::new(fallback).args(args).exec();
            eprintln!(
                "strata dialog: cannot run {}: {err}",
                fallback.to_string_lossy()
            );
            ExitCode::FAILURE
        }
    }
}

fn ask(args: &Args) -> Result<Option<String>, String> {
    let mut client = Client::connect_default().map_err(|_| "strata is not running".to_owned())?;
    client
        .set_timeout(Some(SHOWN_WITHIN))
        .map_err(|e| e.to_string())?;
    let reply = client
        .call_watching(
            "dialog.ask",
            json!({
                "title": args.title,
                "appTitle": args.app_title,
                "text": args.text,
                "buttons": args.buttons,
            }),
            |message, client| {
                // Shown: from now on it waits for the user, however long.
                if message["method"] == "dialog.shown" {
                    let _ = client.set_timeout(None);
                }
            },
        )
        .map_err(|e| match e {
            strata_ipc::ClientError::Rpc(err) => err.message,
            other => other.to_string(),
        })?;
    Ok(match &reply["label"] {
        Value::String(label) => Some(label.clone()),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_hyprlands_call() {
        let parsed = parse(&args(&[
            "--title",
            "Application Not Responding",
            "--text",
            "An application x - y is not responding.\\nWhat?",
            "--buttons",
            "Terminate;Wait",
        ]))
        .unwrap();
        assert_eq!(
            parsed,
            Args {
                title: "Application Not Responding".into(),
                app_title: String::new(),
                text: "An application x - y is not responding.\nWhat?".into(),
                buttons: vec!["Terminate".into(), "Wait".into()],
            }
        );
    }

    #[test]
    fn unknown_or_incomplete_arguments_fall_back() {
        assert!(parse(&args(&["--help"])).is_err());
        assert!(parse(&args(&["--title"])).is_err());
        assert!(parse(&args(&["--title", "t", "--buttons", ";"])).is_err());
        assert!(parse(&args(&["--title", "t", "--buttons", "A", "--new", "x"])).is_err());
    }

    #[test]
    fn buttons_are_trimmed() {
        let parsed = parse(&args(&["--buttons", " A ; B;"])).unwrap();
        assert_eq!(parsed.buttons, vec!["A", "B"]);
    }
}
