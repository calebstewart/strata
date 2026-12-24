//! The `notifications.*` methods.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::Notifications;
use crate::rpc::Registry;

/// A project by id, or by workspace, name or path.
#[derive(Deserialize)]
#[serde(untagged)]
enum ProjectKey {
    Id(i64),
    Name(String),
}

impl ProjectKey {
    fn into_string(self) -> String {
        match self {
            Self::Id(id) => id.to_string(),
            Self::Name(name) => name,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdParams {
    id: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InvokeParams {
    id: u32,
    action: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyParams {
    id: u32,
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HoldParams {
    id: u32,
    held: bool,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct MarkReadParams {
    /// One notification; all of them when absent.
    id: Option<u32>,
    /// Instead of `id`: those whose `time` is at most this (unix ms).
    until: Option<i64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoParams {}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct FocusParams {
    /// Defaults to the focused project.
    project: Option<ProjectKey>,
    /// Defaults to toggling.
    enabled: Option<bool>,
    /// Turns it on for this long, then off by itself.
    minutes: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleParams {
    app: String,
    /// `"mute"`, `"noToasts"`, `"silent"`, or `null` to clear it.
    rule: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct ListParams {
    limit: Option<usize>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct ClearParams {
    /// Only the notifications sent as this `app`.
    app: Option<String>,
    /// Only those in this notification-centre group (`group` on a history
    /// row). Not with `app`. All of them when neither is given.
    group: Option<String>,
}

pub fn register(registry: &mut Registry, service: Arc<Notifications>) {
    let s = service.clone();
    registry.register("notifications.dismiss", move |p: IdParams| {
        let s = s.clone();
        async move { s.dismiss(p.id).map(|()| Value::Null) }
    });

    // The old name for the notification centre's ×, from when `dismiss`
    // left the entry in the history.
    let s = service.clone();
    registry.register("notifications.remove", move |p: IdParams| {
        let s = s.clone();
        async move { s.dismiss(p.id).map(|()| Value::Null) }
    });

    let s = service.clone();
    registry.register("notifications.invoke", move |p: InvokeParams| {
        let s = s.clone();
        async move { s.invoke(p.id, &p.action).map(|()| Value::Null) }
    });

    let s = service.clone();
    registry.register("notifications.reply", move |p: ReplyParams| {
        let s = s.clone();
        async move { s.reply(p.id, &p.text).map(|()| Value::Null) }
    });

    let s = service.clone();
    registry.register("notifications.hold", move |p: HoldParams| {
        let s = s.clone();
        async move { s.hold(p.id, p.held).map(|()| Value::Null) }
    });

    let s = service.clone();
    registry.register("notifications.markRead", move |p: MarkReadParams| {
        let s = s.clone();
        async move {
            let changed = match (p.id, p.until) {
                (Some(_), Some(_)) => {
                    return Err(RpcError::invalid_params("give `id` or `until`, not both"))
                }
                (None, Some(until)) => s.mark_read_until(until)?,
                (id, None) => s.mark_read(id)?,
            };
            Ok(json!({ "changed": changed }))
        }
    });

    let s = service.clone();
    registry.register("notifications.focus", move |p: FocusParams| {
        let s = s.clone();
        async move {
            let key = p.project.map(ProjectKey::into_string);
            let change = s.set_focus(key.as_deref(), p.enabled, p.minutes)?;
            Ok::<_, RpcError>(json!({
                "project": change.project,
                "enabled": change.enabled,
                "until": change.until,
            }))
        }
    });

    let s = service.clone();
    registry.register("notifications.rule", move |p: RuleParams| {
        let s = s.clone();
        async move {
            let rule = match p.rule.as_deref() {
                None => None,
                Some(text) => Some(super::Rule::parse(text).ok_or_else(|| {
                    RpcError::invalid_params(format!(
                        "unknown rule {text:?}: \"mute\", \"noToasts\", \"silent\" or null"
                    ))
                })?),
            };
            s.set_rule(&p.app, rule)
        }
    });

    let s = service.clone();
    registry.register("notifications.rules", move |_: NoParams| {
        let s = s.clone();
        async move { Ok::<_, RpcError>(s.rules()) }
    });

    let s = service.clone();
    registry.register("notifications.endSharing", move |_: NoParams| {
        let s = s.clone();
        async move {
            let sharing = s.screencast(super::Screencast::AllEnded);
            Ok::<_, RpcError>(json!({ "sharing": sharing }))
        }
    });

    let s = service.clone();
    registry.register("notifications.list", move |p: ListParams| {
        let s = s.clone();
        async move { s.list(p.limit.unwrap_or(super::HISTORY_KEEP)) }
    });

    let s = service;
    registry.register("notifications.clear", move |p: ClearParams| {
        let s = s.clone();
        async move {
            let filter = match (p.app.as_deref(), p.group.as_deref()) {
                (None, None) => super::Clear::All,
                (Some(app), None) => super::Clear::App(app),
                (None, Some(group)) => super::Clear::Group(group),
                (Some(_), Some(_)) => {
                    return Err(RpcError::invalid_params("give app or group, not both"))
                }
            };
            s.clear(filter).map(|n| json!({ "removed": n }))
        }
    });
}
