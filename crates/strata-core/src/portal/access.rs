//! `org.freedesktop.impl.portal.Access` (#291): the generic "may this
//! app…?" dialog. The frontend's Camera portal asks with it, and other
//! dialog portals (the GlobalShortcuts approval, …) will.
//!
//! `AccessDialog` shows the shell's `access` card ([`super::dialog`]) with
//! the frontend's title, subtitle, body, labels, icon and `choices`, and
//! answers 0 (granted), 1 (denied) or 2 (closed, no shell). strata stores
//! nothing: the frontend keeps what was granted, and any "remember" choice,
//! in the permission store, so `flatpak permission-*` keeps working.
//!
//! **Choices** come as `a(ssa(ss)s)`: id, label, options and initial value.
//! One with no options is a checkbox (`"true"` or `"false"`), one with
//! options a combo. A grant returns every choice as `a(ss)`, id and value.
//! The shell's answer is checked here: an unknown id is dropped, and a
//! value that is not one of the choice's own leaves its initial value.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{json, Map, Value as Json};
use zbus::message::Header;
use zbus::object_server::ObjectServer;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::callers::Callers;
use super::dialog::{Answer, Ask, Dialogs};
use super::permissions::sandbox::{Sandbox, SandboxOf};
use super::request::{self, Response};

/// The dialog's kind in the `portalDialogs` part.
pub const KIND: &str = "access";

/// One of the dialog's `choices` (FileChooser's too: the same
/// `a(ssa(ss)s)`, [`super::files`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// `(id, label)`. Empty for a checkbox.
    pub options: Vec<(String, String)>,
    /// `"true"` or `"false"` for a checkbox; one of the options' ids for a
    /// combo.
    pub initial: String,
}

impl Choice {
    fn new(id: String, label: String, options: Vec<(String, String)>, initial: String) -> Self {
        let initial = if options.is_empty() {
            if initial == "true" { "true" } else { "false" }.to_owned()
        } else if options.iter().any(|(o, _)| *o == initial) {
            initial
        } else {
            options[0].0.clone()
        };
        Self {
            id,
            label,
            options,
            initial,
        }
    }

    pub(crate) fn allows(&self, value: &str) -> bool {
        if self.options.is_empty() {
            value == "true" || value == "false"
        } else {
            self.options.iter().any(|(o, _)| o == value)
        }
    }
}

/// What one `AccessDialog` call asks.
#[derive(Debug, Clone, PartialEq)]
pub struct Dialog {
    pub title: String,
    pub subtitle: String,
    pub body: String,
    pub grant_label: String,
    pub deny_label: String,
    /// A themed icon name, or empty.
    pub icon: String,
    pub modal: bool,
    pub choices: Vec<Choice>,
    /// A denial does not bind the app (#588; docs/permissions.md, What a
    /// "no" is worth): the card says so.
    pub advisory: bool,
}

type RawChoice = (String, String, Vec<(String, String)>, String);

/// The call's `choices`: of the wrong type, none; an id given twice, the
/// first (it could not be answered for each).
pub(crate) fn parse_choices(options: &HashMap<String, OwnedValue>) -> Vec<Choice> {
    let choices = options
        .get("choices")
        .and_then(|v| Vec::<RawChoice>::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    choices
        .into_iter()
        .filter(|(id, ..)| seen.insert(id.clone()))
        .map(|(id, label, options, initial)| Choice::new(id, label, options, initial))
        .collect()
}

/// `choices` as the part shows them.
pub(crate) fn choices_view(choices: &[Choice]) -> Json {
    json!(choices
        .iter()
        .map(|c| json!({
            "id": c.id,
            "label": c.label,
            "options": c.options.iter().map(|(id, label)| json!({ "id": id, "label": label })).collect::<Vec<_>>(),
            "initial": c.initial,
        }))
        .collect::<Vec<_>>())
}

/// Every choice's value, from the shell's `results.choices` (an object of
/// id to value) where it is one the choice allows, else its initial one.
pub(crate) fn chosen(choices: &[Choice], results: &Map<String, Json>) -> Vec<(String, String)> {
    let answered = results.get("choices").and_then(Json::as_object);
    choices
        .iter()
        .map(|c| {
            let value = answered
                .and_then(|a| a.get(&c.id))
                .and_then(Json::as_str)
                .filter(|v| c.allows(v))
                .unwrap_or(&c.initial);
            (c.id.clone(), value.to_owned())
        })
        .collect()
}

fn string(options: &HashMap<String, OwnedValue>, key: &str) -> Option<String> {
    options
        .get(key)
        .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
        .filter(|s| !s.is_empty())
}

impl Dialog {
    /// The call's arguments; options of the wrong type are ignored.
    pub fn new(
        title: String,
        subtitle: String,
        body: String,
        options: &HashMap<String, OwnedValue>,
    ) -> Self {
        let choices = parse_choices(options);
        Self {
            title,
            subtitle,
            body,
            grant_label: string(options, "grant_label").unwrap_or_else(|| "Allow".into()),
            deny_label: string(options, "deny_label").unwrap_or_else(|| "Deny".into()),
            icon: string(options, "icon").unwrap_or_default(),
            modal: options
                .get("modal")
                .and_then(|v| bool::try_from(v).ok())
                .unwrap_or(true),
            choices,
            advisory: false,
        }
    }

    /// The dialog's `body` in the part.
    pub fn view(&self) -> Json {
        json!({
            "title": self.title,
            "subtitle": self.subtitle,
            "body": self.body,
            "grantLabel": self.grant_label,
            "denyLabel": self.deny_label,
            "icon": self.icon,
            "modal": self.modal,
            "choices": choices_view(&self.choices),
            "advisory": self.advisory,
        })
    }

    /// Every choice's value, from the shell's `results.choices` (an object
    /// of id to value) where it is one the choice allows.
    pub fn chosen(&self, results: &Map<String, Json>) -> Vec<(String, String)> {
        chosen(&self.choices, results)
    }

    /// The call's response for the shell's answer.
    pub fn response(&self, answer: Answer) -> Response {
        match answer.response {
            0 => {
                let mut results = HashMap::new();
                if !self.choices.is_empty() {
                    let chosen = Value::from(self.chosen(&answer.results));
                    if let Ok(v) = OwnedValue::try_from(chosen) {
                        results.insert("choices".to_owned(), v);
                    }
                }
                Response::Success(results)
            }
            1 => Response::Cancelled,
            _ => Response::Other,
        }
    }
}

/// Whether a portal's denial leaves `app_id` able to go round it, as
/// Permissions mode has it: not known to be sandboxed counts.
async fn advisory(sandbox_of: SandboxOf, app_id: String) -> bool {
    // It reads the installed apps.
    let sandbox = tokio::task::spawn_blocking(move || sandbox_of(&app_id))
        .await
        .unwrap_or(Sandbox::Unknown);
    sandbox != Sandbox::Yes
}

pub struct Interface {
    pub dialogs: Arc<Dialogs>,
    pub sandbox_of: SandboxOf,
    pub callers: Arc<Callers>,
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Access")]
impl Interface {
    #[allow(clippy::too_many_arguments)]
    async fn access_dialog(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        subtitle: String,
        body: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        self.callers.learn(&header, &handle, &app_id);
        let owner = header.sender().map(|s| s.to_string());
        let mut dialog = Dialog::new(title, subtitle, body, &options);
        let dialogs = self.dialogs.clone();
        let sandbox_of = self.sandbox_of.clone();
        request::run(server, handle, owner, async move {
            dialog.advisory = advisory(sandbox_of, app_id.clone()).await;
            let ask = Ask {
                kind: KIND.into(),
                app_id,
                parent: parent_window,
                body: dialog.view(),
            };
            let answer = dialogs.ask(ask).await;
            dialog.response(answer)
        })
        .await
        .into_reply()
    }
}
