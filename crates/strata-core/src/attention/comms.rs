//! A message notification opens comms on that app.
//!
//! A notification belongs to a comms app when its desktop entry or app name
//! names one of the comms window classes (`programs.strata.spaces.comms
//! .classes`, passed in the daemon config). Activating one (clicking the
//! toast) shows `special:comms` and focuses that app's window. The app also
//! gets `ActionInvoked` if it offered a `default` action, which is how
//! Signal and Discord open the conversation itself; strata only brings the
//! window into view. An app could do that with the click's activation token
//! (#339), but only if it presents its window, and only while
//! `misc:focus_on_activate` is on; strata does it either way.
//!
//! Names are compared case-insensitively after dropping a `.desktop`
//! suffix, and also with a `-desktop` suffix or a reverse-DNS prefix
//! removed: `signal-desktop` and `org.signal.Signal` both name `signal`. The
//! configured classes are matched as plain names here, though the window
//! rule treats them as regular expressions; the defaults are plain names.

use std::sync::Arc;

use crate::hypr::{Dispatch, Hypr, HyprError};
use crate::notifications::{Activated, Activator, Incoming, Source};

/// The special workspace's name (`special:comms`), as `spaces.nix` has it.
pub const SPACE: &str = "comms";

/// The names a notification goes by, normalized.
fn names(app: &str, desktop_entry: Option<&str>) -> Vec<String> {
    let mut names = Vec::new();
    for name in desktop_entry.into_iter().chain([app]) {
        let name = name.trim().to_lowercase();
        let name = name.strip_suffix(".desktop").unwrap_or(&name).to_owned();
        if name.is_empty() {
            continue;
        }
        if let Some(short) = name.strip_suffix("-desktop") {
            names.push(short.to_owned());
        }
        if let Some((_, last)) = name.rsplit_once('.') {
            names.push(last.to_owned());
        }
        names.push(name);
    }
    names
}

/// The comms class that `app` / `desktop_entry` names, if any.
pub fn class_for<'a>(
    classes: &'a [String],
    app: &str,
    desktop_entry: Option<&str>,
) -> Option<&'a str> {
    let names = names(app, desktop_entry);
    classes
        .iter()
        .find(|class| names.iter().any(|n| class.eq_ignore_ascii_case(n)))
        .map(String::as_str)
}

pub struct Comms {
    classes: Vec<String>,
    hypr: Hypr,
}

impl Comms {
    pub fn new(classes: Vec<String>, hypr: Hypr) -> Arc<Self> {
        Arc::new(Self { classes, hypr })
    }
}

impl Activator for Comms {
    fn handles(&self, n: &Incoming) -> bool {
        n.source == Source::App
            && class_for(&self.classes, &n.app, n.desktop_entry.as_deref()).is_some()
    }

    fn activate(&self, n: Activated) {
        if n.source != Source::App {
            return;
        }
        let Some(class) = class_for(&self.classes, &n.app, n.desktop_entry.as_deref()) else {
            return;
        };
        let class = class.to_owned();
        let hypr = self.hypr.clone();
        tokio::spawn(async move {
            if let Err(err) = show(&hypr, &class).await {
                tracing::warn!("comms: cannot show {class}: {err}");
            }
        });
    }
}

/// Shows `special:comms` on the focused monitor, unless it is already
/// shown, and focuses the window of `class` (preferring one in comms).
/// Returns the address focused, if a window was found.
pub async fn show(hypr: &Hypr, class: &str) -> Result<Option<String>, HyprError> {
    let special = format!("special:{SPACE}");
    let clients = hypr.clients().await?;
    let window = clients
        .iter()
        .filter(|c| c.mapped && c.class.eq_ignore_ascii_case(class))
        .min_by_key(|c| c.workspace.key() != special);
    let in_comms = window.is_none_or(|w| w.workspace.key() == special);
    if in_comms {
        let monitors = hypr.monitors().await?;
        let shown = monitors
            .iter()
            .find(|m| m.focused)
            .and_then(|m| m.special_workspace.as_ref())
            .is_some_and(|w| w.key() == special || w.name == special);
        // Toggling is the only way to show a special workspace; checking
        // first keeps it from hiding one that is already up.
        if !shown {
            hypr.dispatch(&Dispatch::ToggleSpecial { name: SPACE.into() })
                .await?;
        }
    }
    // A window the user moved out of comms is focused where it is.
    if let Some(window) = window {
        hypr.dispatch(&Dispatch::FocusWindow {
            address: window.address.clone(),
        })
        .await?;
    }
    Ok(window.map(|w| w.address.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DispatchSyntax;
    use crate::hypr::mock::MockHyprland;
    use crate::hypr::Locator;

    fn classes() -> Vec<String> {
        ["signal", "vesktop", "equibop", "legcord", "discord"]
            .map(String::from)
            .to_vec()
    }

    #[test]
    fn notifications_match_comms_apps() {
        let c = classes();
        assert_eq!(class_for(&c, "Signal", None), Some("signal"));
        assert_eq!(class_for(&c, "x", Some("signal-desktop")), Some("signal"));
        assert_eq!(
            class_for(&c, "x", Some("org.signal.Signal")),
            Some("signal")
        );
        assert_eq!(
            class_for(&c, "Vesktop", Some("vesktop.desktop")),
            Some("vesktop")
        );
        assert_eq!(
            class_for(&c, "", Some("com.discordapp.Discord")),
            Some("discord")
        );
        assert_eq!(class_for(&c, "notify-send", None), None);
        assert_eq!(class_for(&c, "Signalling", None), None);
        assert_eq!(class_for(&[], "Signal", None), None);
    }

    #[test]
    fn only_app_notifications_are_claimed() {
        let comms = Comms {
            classes: classes(),
            hypr: Hypr::new(Locator::Dir("/nonexistent".into()), DispatchSyntax::Lua),
        };
        let mut n = Incoming {
            app: "Signal".into(),
            ..Incoming::default()
        };
        assert!(comms.handles(&n));
        n.source = Source::Agent;
        assert!(!comms.handles(&n));
        n.source = Source::App;
        n.app = "make".into();
        assert!(!comms.handles(&n));
    }

    #[tokio::test]
    async fn shows_comms_and_focuses_the_app() {
        let mock = MockHyprland::start().await;
        let hypr = Hypr::new(Locator::Dir(mock.path()), DispatchSyntax::Lua);
        mock.add_client("0xa", "Alacritty", 10, "1", 0);
        mock.add_client("0xs", "signal", 20, "special:comms", 0);
        mock.add_client("0xd", "vesktop", 30, "special:comms", 0);

        assert_eq!(show(&hypr, "signal").await.unwrap(), Some("0xs".into()));
        assert_eq!(
            mock.dispatches(),
            vec![
                r#"hl.dsp.workspace.toggle_special("comms")"#.to_owned(),
                r#"hl.dsp.focus({ window = "address:0xs" })"#.to_owned(),
            ]
        );
        assert_eq!(mock.state.lock().unwrap().special, "special:comms");

        // Already shown: not toggled away.
        assert_eq!(show(&hypr, "vesktop").await.unwrap(), Some("0xd".into()));
        assert_eq!(mock.dispatches().len(), 3);
        assert_eq!(mock.state.lock().unwrap().special, "special:comms");

        // The app is not running: comms still opens (here, stays open).
        assert_eq!(show(&hypr, "discord").await.unwrap(), None);
        assert_eq!(mock.dispatches().len(), 3);
    }

    #[tokio::test]
    async fn comms_slides_over_the_focused_monitor_only() {
        let mock = MockHyprland::start().await;
        let hypr = Hypr::new(Locator::Dir(mock.path()), DispatchSyntax::Lua);
        mock.add_monitor("DP-2", "2", "strata");
        mock.add_client("0xs", "signal", 20, "special:comms", 0);

        // Shown from DP-2: over DP-2, not over the other monitor.
        mock.focus_monitor("DP-2");
        show(&hypr, "signal").await.unwrap();
        assert_eq!(mock.state.lock().unwrap().special, "special:comms");
        assert_eq!(mock.shown("DP-2"), "strata");
        mock.focus_monitor("mock-1");
        assert_eq!(mock.state.lock().unwrap().special, "");

        // Comms up on DP-2 does not count as shown where focus is now: it
        // is toggled onto this monitor.
        show(&hypr, "signal").await.unwrap();
        assert_eq!(mock.state.lock().unwrap().special, "special:comms");
        assert_eq!(mock.shown("mock-1"), "1");
    }

    #[tokio::test]
    async fn a_window_moved_out_of_comms_is_focused_where_it_is() {
        let mock = MockHyprland::start().await;
        let hypr = Hypr::new(Locator::Dir(mock.path()), DispatchSyntax::Lua);
        mock.add_client("0xs", "Signal", 20, "3", 0);
        assert_eq!(show(&hypr, "signal").await.unwrap(), Some("0xs".into()));
        assert_eq!(
            mock.dispatches(),
            vec![r#"hl.dsp.focus({ window = "address:0xs" })"#.to_owned()]
        );
    }
}
