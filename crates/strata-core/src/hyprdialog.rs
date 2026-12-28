//! Hyprland's dialogs as a strata card (#456).
//!
//! Hyprland asks the user things by running `hyprland-dialog --title T
//! --text D --buttons "A;B"` and reading the chosen button's label from its
//! stdout: "Application Not Responding" (Terminate / Wait), permission
//! requests, the safe-mode notice. strata puts its own `hyprland-dialog`
//! first in Hyprland's PATH (nix/hm/hyprland.nix), which runs `strata
//! dialog`, which calls `dialog.ask` here.
//!
//! The dialog goes into the `portalDialogs` part as kind `hyprland`, so it
//! takes its turn on the portal card (shell/portal/AccessCard.qml) with the
//! others. The caller hears `dialog.shown` once a shell takes it (on its
//! card, or waiting its turn behind another card or the lock); a dialog no
//! shell takes within [`crate::portal::dialog::SHOWN_TIMEOUT`], or whose
//! shell goes away and is not back within it, fails with
//! `SHELL_UNAVAILABLE`, and `strata dialog` then runs the real
//! hyprland-dialog. Hyprland kills the dialog with SIGKILL when the window
//! recovers or closes: the caller's connection ends, and the dialog goes
//! with it.
//!
//! **The frozen window.** Hyprland names it only in the text ("An
//! application {title} - {class} is not responding", in its locale), so a
//! dialog with two buttons whose text holds a client's "{title} - {class}"
//! is taken for that window's: the body's `window` names it, the card words
//! it as strata does, and the dialog is centred on that app's monitor.

use std::future::Future;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::{codes, RpcError};

use crate::hypr::{Client, Hypr};
use crate::portal::dialog::{Ask, Dialogs};
use crate::rpc::Registry;

/// The dialog's kind in the `portalDialogs` part.
pub const KIND: &str = "hyprland";

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Request {
    #[serde(default)]
    pub title: String,
    /// hyprland-dialog's `--apptitle`, the big title; Hyprland passes none.
    #[serde(default)]
    pub app_title: String,
    #[serde(default)]
    pub text: String,
    pub buttons: Vec<String>,
}

/// The window a not-responding dialog is about: the one whose
/// "{title} - {class}" the text holds, the most recently focused when
/// several do. Only for two buttons (Terminate, Wait). Failing that, one
/// whose " - {class}" the text holds as a whole word: Hyprland writes
/// "(unknown)" for an empty title, and the title may have changed since.
/// Only for text with no markup, which every other dialog of Hyprland's
/// has.
/// Unmatched, the card is a generic one, where Esc gives no answer and
/// Hyprland asks again.
pub fn frozen_window<'a>(request: &Request, clients: &'a [Client]) -> Option<&'a Client> {
    if request.buttons.len() != 2 {
        return None;
    }
    let recent = |c: &&Client| (c.focus_history < 0, c.focus_history);
    let named = clients.iter().filter(|c| !c.class.is_empty());
    let exact = named
        .clone()
        .filter(|c| !c.title.is_empty())
        .filter(|c| request.text.contains(&format!("{} - {}", c.title, c.class)))
        .min_by_key(recent);
    // Hyprland's not-responding text has no markup; its permission
    // requests all do (`<b>{app}</b>`), so they are never taken for it.
    if request.text.contains('<') {
        return exact;
    }
    exact.or_else(|| {
        named
            .filter(|c| holds_class(&request.text, &c.class))
            .min_by_key(recent)
    })
}

/// Whether `text` holds " - {class}" not followed by more of a word.
fn holds_class(text: &str, class: &str) -> bool {
    let needle = format!(" - {class}");
    text.match_indices(&needle).any(|(at, _)| {
        text[at + needle.len()..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric() && c != '.' && c != '-' && c != '_')
    })
}

/// The dialog's body in the part (docs/protocol.md, `hyprland`).
fn body(request: &Request, window: Option<&Client>) -> Value {
    json!({
        "title": request.title,
        "appTitle": request.app_title,
        "text": request.text,
        "buttons": request.buttons,
        "window": window.map(|w| json!({
            "address": w.address,
            "class": w.class,
            "title": w.title,
            "pid": w.pid,
        })),
    })
}

/// Shows the dialog and waits for the button: `{label}`, `null` when the
/// card was closed without one. `shown` runs once a shell shows it; the
/// dialog is taken down if `gone` resolves first (the caller was killed).
pub async fn ask(
    dialogs: &Dialogs,
    request: Request,
    clients: &[Client],
    shown: impl FnOnce() + Send,
    gone: impl Future<Output = ()>,
) -> Result<Value, RpcError> {
    if request.buttons.is_empty() {
        return Err(RpcError::invalid_params("a dialog needs a button"));
    }
    let window = frozen_window(&request, clients);
    let ask = Ask {
        kind: KIND.to_owned(),
        app_id: window.map(|w| w.class.clone()).unwrap_or_default(),
        parent: String::new(),
        body: body(&request, window),
    };
    let answer = tokio::select! {
        answer = dialogs.ask_watched(ask, |_| {}, shown) => answer,
        () = gone => return Ok(Value::Null),
    };
    match answer.response {
        0 => {
            let index = answer.results.get("button").and_then(Value::as_u64);
            match index.and_then(|i| request.buttons.get(i as usize)) {
                Some(label) => Ok(json!({ "label": label })),
                None => Err(RpcError::internal("the shell answered no such button")),
            }
        }
        1 => Ok(json!({ "label": null })),
        _ => Err(RpcError::new(
            codes::SHELL_UNAVAILABLE,
            "no strata shell showed the dialog",
        )),
    }
}

pub fn register(registry: &mut Registry, dialogs: Arc<Dialogs>, hypr: Hypr) {
    registry.register_peer("dialog.ask", move |request: Request, peer| {
        let dialogs = dialogs.clone();
        let hypr = hypr.clone();
        async move {
            let clients = hypr.clients().await.unwrap_or_default();
            let notify = peer.clone();
            let shown = move || {
                tokio::spawn(async move {
                    notify.notify("dialog.shown", Value::Null).await;
                });
            };
            ask(&dialogs, request, &clients, shown, async move {
                peer.closed().await
            })
            .await
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::portal::dialog::{BoxFuture, Placer};
    use crate::state::StateHub;
    use serde_json::Map;
    use std::sync::atomic::{AtomicBool, Ordering};

    struct NoPlace;
    impl Placer for NoPlace {
        fn monitor<'a>(&'a self, _: &'a str) -> BoxFuture<'a, Option<String>> {
            Box::pin(async { None })
        }
    }

    fn client(title: &str, class: &str, focus: i64) -> Client {
        serde_json::from_value(json!({
            "address": format!("0x{focus}"),
            "class": class,
            "title": title,
            "pid": 40 + focus,
            "workspace": {"id": 1, "name": "1"},
            "focusHistoryID": focus,
        }))
        .unwrap()
    }

    fn anr(title: &str, class: &str) -> Request {
        Request {
            title: "Application Not Responding".into(),
            text: format!(
                "An application {title} - {class} is not responding.\nWhat do you want to do with it?"
            ),
            buttons: vec!["Terminate".into(), "Wait".into()],
            ..Request::default()
        }
    }

    #[test]
    fn finds_the_frozen_window_by_title_and_class() {
        let clients = [
            client("notes", "alacritty", 0),
            client("untitled-1.xcf", "gimp", 3),
            client("untitled-1.xcf", "gimp", 1),
        ];
        let found = frozen_window(&anr("untitled-1.xcf", "gimp"), &clients).unwrap();
        assert_eq!(found.focus_history, 1);
    }

    #[test]
    fn an_unknown_or_changed_title_matches_by_class() {
        let clients = [client("", "foot", 2), client("new title", "gimp", 0)];
        let found = frozen_window(&anr("(unknown)", "foot"), &clients).unwrap();
        assert_eq!(found.class, "foot");
        let found = frozen_window(&anr("old title", "gimp"), &clients).unwrap();
        assert_eq!(found.class, "gimp");
        // Never for markup, as Hyprland's permission requests have.
        let mut request = anr("old title", "gimp");
        request.text = "An application <b>x</b> - gimp wants to".into();
        assert!(frozen_window(&request, &clients).is_none());
        // Not a class that only starts the same.
        let clients = [client("x", "gim", 0)];
        assert!(frozen_window(&anr("old", "gimp"), &clients).is_none());
    }

    #[test]
    fn no_window_for_other_dialogs() {
        let clients = [client("obs", "obs", 0)];
        let mut request = anr("obs", "obs");
        request.buttons.push("Third".into());
        assert!(frozen_window(&request, &clients).is_none());
        // The class alone is not enough.
        let request = Request {
            text: "An application <b>obs</b> is trying to capture your screen.".into(),
            buttons: vec!["Deny".into(), "Allow".into()],
            ..Request::default()
        };
        assert!(frozen_window(&request, &clients).is_none());
    }

    fn dialogs() -> (Arc<StateHub>, Arc<Dialogs>) {
        let hub = Arc::new(StateHub::new());
        let dialogs = Dialogs::new(hub.clone(), Arc::new(NoPlace));
        (hub, dialogs)
    }

    fn listed(hub: &StateHub) -> Vec<Value> {
        hub.snapshot()
            .parts
            .get("portalDialogs")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    }

    async fn first_listed(hub: &StateHub) -> Value {
        loop {
            if let Some(d) = listed(hub).into_iter().next() {
                return d;
            }
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test]
    async fn answers_the_buttons_label() {
        let (hub, dialogs) = dialogs();
        let clients = [client("untitled-1.xcf", "gimp", 0)];
        let shown = Arc::new(AtomicBool::new(false));
        let flag = shown.clone();
        let asking = {
            let dialogs = dialogs.clone();
            tokio::spawn(async move {
                ask(
                    &dialogs,
                    anr("untitled-1.xcf", "gimp"),
                    &clients,
                    move || flag.store(true, Ordering::SeqCst),
                    std::future::pending(),
                )
                .await
            })
        };
        let d = first_listed(&hub).await;
        assert_eq!(d["kind"], KIND);
        assert_eq!(d["appId"], "gimp");
        assert_eq!(d["body"]["window"]["title"], "untitled-1.xcf");
        assert_eq!(d["body"]["buttons"], json!(["Terminate", "Wait"]));
        let id = d["id"].as_u64().unwrap();
        dialogs.shown(id).unwrap();
        let mut results = Map::new();
        results.insert("button".into(), json!(1));
        // Shown is heard before the answer is taken.
        while !shown.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        assert!(dialogs.answer(id, 0, results).unwrap());
        assert_eq!(asking.await.unwrap().unwrap(), json!({"label": "Wait"}));
        assert!(listed(&hub).is_empty());
    }

    #[tokio::test]
    async fn closed_without_a_button_is_null() {
        let (hub, dialogs) = dialogs();
        let request = Request {
            title: "Permission request".into(),
            text: "x".into(),
            buttons: vec!["Deny".into(), "Allow".into()],
            ..Request::default()
        };
        let asking = {
            let dialogs = dialogs.clone();
            tokio::spawn(
                async move { ask(&dialogs, request, &[], || {}, std::future::pending()).await },
            )
        };
        let id = first_listed(&hub).await["id"].as_u64().unwrap();
        assert_eq!(first_listed(&hub).await["body"]["window"], Value::Null);
        dialogs.shown(id).unwrap();
        dialogs.answer(id, 1, Map::new()).unwrap();
        assert_eq!(asking.await.unwrap().unwrap(), json!({"label": null}));
    }

    #[tokio::test(start_paused = true)]
    async fn unshown_dialog_is_shell_unavailable() {
        let (_hub, dialogs) = dialogs();
        let err = ask(&dialogs, anr("a", "b"), &[], || {}, std::future::pending())
            .await
            .unwrap_err();
        assert_eq!(err.code, codes::SHELL_UNAVAILABLE);
    }

    #[tokio::test(start_paused = true)]
    async fn the_shell_going_away_after_showing_is_shell_unavailable() {
        // strata dialog then runs the real hyprland-dialog.
        let (hub, dialogs) = dialogs();
        let asking = {
            let dialogs = dialogs.clone();
            tokio::spawn(async move {
                ask(&dialogs, anr("a", "b"), &[], || {}, std::future::pending()).await
            })
        };
        let id = first_listed(&hub).await["id"].as_u64().unwrap();
        let shell = crate::portal::dialog::open_peer();
        dialogs.take(id, shell.clone()).unwrap();
        tokio::time::sleep(crate::portal::dialog::SHOWN_TIMEOUT * 3).await;
        assert!(!asking.is_finished());
        shell.close();
        let err = asking.await.unwrap().unwrap_err();
        assert_eq!(err.code, codes::SHELL_UNAVAILABLE);
        assert!(listed(&hub).is_empty());
    }

    #[tokio::test]
    async fn caller_gone_takes_the_dialog_down() {
        let (hub, dialogs) = dialogs();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let asking = {
            let dialogs = dialogs.clone();
            tokio::spawn(async move {
                ask(&dialogs, anr("a", "b"), &[], || {}, async move {
                    let _ = rx.await;
                })
                .await
            })
        };
        first_listed(&hub).await;
        drop(tx);
        assert_eq!(asking.await.unwrap().unwrap(), Value::Null);
        assert!(listed(&hub).is_empty());
    }

    #[tokio::test]
    async fn needs_a_button() {
        let (_hub, dialogs) = dialogs();
        let request = Request::default();
        let err = ask(&dialogs, request, &[], || {}, std::future::pending())
            .await
            .unwrap_err();
        assert_eq!(err.code, codes::INVALID_PARAMS);
    }
}
