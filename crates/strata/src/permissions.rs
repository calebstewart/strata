//! `strata permissions`: apps' permissions from a shell, as the palette's
//! Permissions mode has them.
//!
//! strata-core lists the grants (`permissions.list`, docs/protocol.md) with
//! a short `name` for each; this picks the ones meant and changes them one
//! by one. The words for a grant's state are those of
//! shell/palette/permissions.js, kept in step by hand: the tests here use
//! the same cases as nix/tests/palette-permissions.qml.

use clap::Subcommand;
use serde_json::{json, Value};
use strata_ipc::Client;

use crate::{call, clean, print_or};

#[derive(Subcommand)]
pub enum PermissionsCommand {
    /// Every app's permissions, or one app's.
    List {
        /// The app id (`""` for apps with no id).
        app: Option<String>,
    },
    /// Forget an app's answer, or all of them. The app is asked again the
    /// next time it wants it, except for what the portal allows without
    /// asking (notifications, background, gamemode, realtime, inhibit):
    /// deny those instead.
    Remove {
        /// The app id, as `list` shows it (`""` for apps with no id).
        app: String,
        /// The permission, as `list` shows it. The part before a `/` alone
        /// (`screen-share`) is all of that kind; without a permission, all
        /// of the app's.
        permission: Option<String>,
    },
    /// Deny an app a permission from now on.
    Deny {
        /// The app id, as `list` shows it (`""` for apps with no id).
        app: String,
        /// The permission, as `list` shows it.
        permission: String,
    },
    /// Have an app ask for a permission every time.
    Ask {
        /// The app id, as `list` shows it (`""` for apps with no id).
        app: String,
        /// The permission, as `list` shows it.
        permission: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    Remove,
    Deny,
    Ask,
}

impl Change {
    /// What it sets the answer to; `None` deletes it.
    fn value(self) -> Option<&'static str> {
        match self {
            Change::Remove => None,
            Change::Deny => Some("no"),
            Change::Ask => Some("ask"),
        }
    }
}

pub fn run(client: &mut Client, command: PermissionsCommand, json_out: bool) -> Result<(), String> {
    let reply = call(client, "permissions.list", Value::Null)?;
    let grants = reply["grants"].as_array().cloned().unwrap_or_default();
    let (change, app, permission) = match command {
        PermissionsCommand::List { app } => {
            let shown: Vec<Value> = grants
                .into_iter()
                .filter(|g| app.as_deref().is_none_or(|a| text(g, "app") == a))
                .collect();
            let reply = json!({ "grants": shown });
            print_or(json_out, &reply, || describe(&shown, app.as_deref()));
            return Ok(());
        }
        PermissionsCommand::Remove { app, permission } => (Change::Remove, app, permission),
        PermissionsCommand::Deny { app, permission } => (Change::Deny, app, Some(permission)),
        PermissionsCommand::Ask { app, permission } => (Change::Ask, app, Some(permission)),
    };

    let (chosen, skipped) = choose(&grants, change, &app, permission.as_deref())?;
    let mut changed = Vec::new();
    let mut failed = Vec::new();
    for mut g in chosen {
        let mut params = json!({ "table": g["table"], "id": g["id"], "app": g["app"] });
        let method = match change.value() {
            None => "permissions.remove",
            Some(value) => {
                params["value"] = json!(value);
                "permissions.set"
            }
        };
        match call(client, method, params) {
            Ok(_) => {
                // As it is now; a removed one, as it was.
                if let Some(value) = change.value() {
                    g["values"] = json!([value]);
                }
                changed.push(g);
            }
            Err(err) => failed.push(clean(&format!("{}: {err}", name(&g)))),
        }
    }
    print_or(json_out, &json!({ "changed": changed }), || {
        let lines: Vec<String> = changed.iter().map(|g| done(g, change)).collect();
        lines.join("\n")
    });
    for g in &skipped {
        eprintln!("kept {}: set in Nix", clean(&name(g)));
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(failed.join("\n"))
    }
}

fn text<'a>(g: &'a Value, field: &str) -> &'a str {
    g[field].as_str().unwrap_or("")
}

fn raw(g: &Value) -> String {
    format!("{}/{}", text(g, "table"), text(g, "id"))
}

/// The grant's short name; `table/id` from a strata-core too old to send one.
fn name(g: &Value) -> String {
    g["name"].as_str().map_or_else(|| raw(g), str::to_owned)
}

fn app_text(app: &str) -> String {
    if app.is_empty() {
        "apps with no id".into()
    } else {
        clean(app)
    }
}

/// The grants `wanted` means: those with that name or `table/id`, else every
/// one of that kind, the part of a name before its `/`. A name goes first:
/// `usb` is one, and the kind of `usb/1d6b:0002`.
fn named<'a>(grants: &[&'a Value], wanted: &str) -> Vec<&'a Value> {
    let pick = |is: &dyn Fn(&Value) -> bool| -> Vec<&'a Value> {
        grants.iter().copied().filter(|g| is(g)).collect()
    };
    let exact = pick(&|g| name(g) == wanted || raw(g) == wanted);
    if !exact.is_empty() {
        return exact;
    }
    pick(&|g| {
        name(g)
            .split_once('/')
            .is_some_and(|(kind, _)| kind == wanted)
    })
}

/// Whether the portal allows it with no answer stored, asking nobody, so
/// that forgetting a denial allows it.
fn allowed_unanswered(g: &Value) -> bool {
    matches!(
        text(g, "table"),
        "notifications" | "background" | "gamemode" | "realtime" | "inhibit"
    )
}

/// The grants of `app` a change is for, and those left out as set in Nix
/// (only when others are changed). An error says why there is nothing to
/// change, or which grant cannot be changed so.
fn choose(
    grants: &[Value],
    change: Change,
    app: &str,
    permission: Option<&str>,
) -> Result<(Vec<Value>, Vec<Value>), String> {
    let who = app_text(app);
    let own: Vec<&Value> = grants.iter().filter(|g| text(g, "app") == app).collect();
    if own.is_empty() {
        return Err(format!(
            "no permissions for {who} (see `strata permissions list`)"
        ));
    }
    let matched = match permission {
        Some(p) => named(&own, p),
        None => own.clone(),
    };
    if matched.is_empty() {
        let has: Vec<String> = own.iter().map(|g| clean(&name(g))).collect();
        let (have, they) = if app.is_empty() {
            ("have", "they have")
        } else {
            ("has", "it has")
        };
        return Err(format!(
            "{who} {have} no {} permission; {they}: {}",
            clean(permission.unwrap_or("")),
            has.join(", ")
        ));
    }
    let (fixed, free): (Vec<&Value>, Vec<&Value>) =
        matched.into_iter().partition(|g| g["nix"] == json!(true));
    if free.is_empty() {
        let names: Vec<String> = fixed.iter().map(|g| clean(&name(g))).collect();
        return Err(format!(
            "{} for {who} {} set in Nix; change it there",
            names.join(", "),
            if names.len() == 1 { "is" } else { "are" }
        ));
    }
    for g in &free {
        let settable = g["settable"] == json!(true);
        let name = clean(&name(g));
        match change {
            Change::Deny if !settable => return Err(format!("{name} can't be denied; remove it")),
            Change::Ask if !settable => {
                return Err(format!("{name} can't be set to ask; remove it"))
            }
            Change::Ask if g["ask"] != json!(true) => {
                return Err(format!("{name} can't be set to ask; deny or remove it"))
            }
            _ => {}
        }
    }
    let owned = |v: Vec<&Value>| v.into_iter().cloned().collect();
    Ok((owned(free), owned(fixed)))
}

/// What was done to a grant, with what it does not do.
fn done(g: &Value, change: Change) -> String {
    let name = clean(&name(g));
    let app = app_text(text(g, "app"));
    match change {
        Change::Remove if unasked(g) => format!(
            "removed {name} from {app}\napps outside a sandbox aren't asked for the location; \
             `strata location off` turns it off for all"
        ),
        Change::Remove if allowed_unanswered(g) => format!(
            "removed {name} from {app}\nallowed unless denied: the portal doesn't ask about it"
        ),
        Change::Remove => format!("removed {name} from {app}"),
        Change::Deny if advisory(g) => format!(
            "denied {name} to {app}\nnot enforced: it isn't known to be sandboxed, \
             so it may not have to ask"
        ),
        Change::Deny => format!("denied {name} to {app}"),
        Change::Ask => format!("set {name} to ask every time for {app}"),
    }
}

/// `permissions list`: a line per grant under a header, the columns as wide
/// as what is in them.
fn describe(grants: &[Value], app: Option<&str>) -> String {
    if grants.is_empty() {
        return match app {
            Some(app) => format!("no permissions for {}", app_text(app)),
            None => "no permissions".into(),
        };
    }
    let mut rows = vec![["APP", "PERMISSION", "STATE", "DETAIL"].map(str::to_owned)];
    rows.extend(grants.iter().map(|g| {
        let app = match text(g, "app") {
            "" => "(no id)".into(),
            app => clean(app),
        };
        [app, clean(&name(g)), state(g).into(), clean(&detail(g))]
    }));
    let width = |i: usize| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0);
    let (a, p, s) = (width(0), width(1), width(2));
    let lines: Vec<String> = rows
        .iter()
        .map(|[app, name, state, detail]| {
            format!("{app:<a$}  {name:<p$}  {state:<s$}  {detail}")
                .trim_end()
                .to_owned()
        })
        .collect();
    lines.join("\n")
}

fn values(g: &Value) -> Vec<&str> {
    g["values"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// A share made without asking again (a restore token).
fn token(g: &Value) -> bool {
    matches!(
        text(g, "table"),
        "screencast" | "remote-desktop" | "input-capture"
    )
}

/// permissions.js `allows`: whether the grant lets the app do it now.
fn allows(g: &Value) -> bool {
    let v = values(g);
    if token(g) {
        return true;
    }
    if text(g, "table") == "location" {
        return v.first().is_some_and(|a| *a != "NONE");
    }
    if g["settable"] != json!(true) && g["nix"] != json!(true) {
        return !v.is_empty();
    }
    match v.first() {
        Some(&"yes") => true,
        // The portal asks nobody again: allowed.
        Some(&"ask") => g["ask"] != json!(true),
        _ => false,
    }
}

/// permissions.js `advisory`: whether a denial holds only while the app
/// asks.
fn advisory(g: &Value) -> bool {
    matches!(text(g, "sandbox"), "no" | "unknown")
        && !matches!(
            text(g, "table"),
            "strata-tiles" | "strata-commands" | "strata-attention" | "strata-share"
        )
}

/// permissions.js `unasked`: a host app's location, an answer nobody gave.
fn unasked(g: &Value) -> bool {
    text(g, "table") == "location" && text(g, "sandbox") == "no" && allows(g)
}

/// permissions.js `state`.
fn state(g: &Value) -> &'static str {
    if unasked(g) {
        "used"
    } else if allows(g) {
        "allowed"
    } else if g["settable"] == json!(true) && values(g) == ["ask"] {
        "ask"
    } else {
        "denied"
    }
}

/// permissions.js `detail`, with the label of a tile or an app's commands,
/// which the palette has in the row's name.
fn detail(g: &Value) -> String {
    if unasked(g) {
        return "never asked".into();
    }
    let table = text(g, "table");
    let v = values(g);
    let mut parts = Vec::new();
    if matches!(table, "strata-tiles" | "strata-commands") && text(g, "label") != text(g, "app") {
        parts.push(text(g, "label").to_owned());
    }
    if g["nix"] == json!(true) {
        parts.push("set in Nix".into());
    } else if token(g) {
        let shared = &g["detail"];
        parts.push(
            format!("{} {}", text(shared, "kind"), text(shared, "name"))
                .trim()
                .to_owned(),
        );
    } else if table == "location" {
        if allows(g) {
            parts.push(v[0].to_lowercase());
        }
    } else if g["settable"] != json!(true) || !matches!(v[..], ["yes" | "no" | "ask"]) {
        parts.push(v.join(", "));
    }
    if state(g) == "denied" && advisory(g) {
        parts.push("not enforced".into());
    }
    if text(g, "app").is_empty() && !token(g) {
        parts.push("shared by apps with no id".into());
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grant as strata-core sends it, `name` included.
    fn grant(table: &str, id: &str, name: &str, app: &str, values: &[&str]) -> Value {
        let settable = ![
            "location",
            "inhibit",
            "screencast",
            "remote-desktop",
            "input-capture",
        ]
        .contains(&table);
        let ask = ["devices", "screenshot", "background", "wallpaper"].contains(&table);
        json!({ "table": table, "id": id, "name": name, "app": app, "values": values,
                "settable": settable, "ask": ask, "sandbox": "yes" })
    }

    fn with(mut g: Value, extra: Value) -> Value {
        for (k, v) in extra.as_object().unwrap() {
            g[k] = v.clone();
        }
        g
    }

    fn camera(values: &[&str]) -> Value {
        grant("devices", "camera", "camera", "org.mozilla.firefox", values)
    }

    fn notifications(values: &[&str]) -> Value {
        grant(
            "notifications",
            "notification",
            "notifications",
            "org.signal.Signal",
            values,
        )
    }

    fn location(values: &[&str]) -> Value {
        grant("location", "location", "location", "org.gnome.Maps", values)
    }

    fn share(id: &str, name: &str) -> Value {
        grant("screencast", id, name, "com.example.Call", &["yes"])
    }

    fn names(grants: &[Value]) -> Vec<String> {
        grants.iter().map(name).collect()
    }

    // The cases of nix/tests/palette-permissions.qml.
    #[test]
    fn states_and_details_are_the_palettes() {
        let host = json!({ "sandbox": "no" });
        let nix = json!({ "nix": true, "settable": false });
        let inhibit = grant("inhibit", "inhibit", "inhibit", "a", &["logout", "idle"]);
        let tile = grant("strata-tiles", "a/mug", "tile/mug", "a", &["no"]);
        for (g, s, d) in [
            (camera(&["yes"]), "allowed", ""),
            (camera(&["ask"]), "ask", ""),
            (camera(&["no"]), "denied", ""),
            (
                with(camera(&["no"]), host.clone()),
                "denied",
                "not enforced",
            ),
            (
                with(camera(&["no"]), json!({ "sandbox": "unknown" })),
                "denied",
                "not enforced",
            ),
            (with(camera(&["yes"]), nix.clone()), "allowed", "set in Nix"),
            (with(camera(&["no"]), nix), "denied", "set in Nix"),
            (camera(&["maybe"]), "denied", "maybe"),
            (
                with(camera(&["yes"]), json!({ "app": "" })),
                "allowed",
                "shared by apps with no id",
            ),
            // The portal asks nobody again.
            (notifications(&["ask"]), "allowed", ""),
            (location(&["EXACT", "17"]), "allowed", "exact"),
            (location(&["NONE", "0"]), "denied", ""),
            (
                with(location(&["EXACT", "17"]), host.clone()),
                "used",
                "never asked",
            ),
            (inhibit, "allowed", "logout, idle"),
            (share("abc", "screen-share/abc"), "allowed", ""),
            (
                with(
                    share("abc", "screen-share/abc"),
                    json!({ "detail": { "kind": "window", "name": "firefox" } }),
                ),
                "allowed",
                "window firefox",
            ),
            // strata's own to withhold, so a host app's denial holds.
            (
                with(with(tile, host), json!({ "label": "Ember Mug" })),
                "denied",
                "Ember Mug",
            ),
        ] {
            assert_eq!((state(&g), detail(&g).as_str()), (s, d), "{g}");
        }
    }

    #[test]
    fn a_permission_is_its_name_its_kind_or_its_table_and_id() {
        let grants = [
            share("3f2a91c0-1", "screen-share/3f2a91c0"),
            share("77aa0000-2", "screen-share/77aa0000"),
            grant("devices", "camera", "camera", "com.example.Call", &["yes"]),
            camera(&["yes"]),
        ];
        let pick = |p| {
            choose(&grants, Change::Remove, "com.example.Call", p).map(|(chosen, _)| names(&chosen))
        };
        assert_eq!(
            pick(Some("screen-share/77aa0000")).unwrap(),
            ["screen-share/77aa0000"]
        );
        assert_eq!(
            pick(Some("screencast/3f2a91c0-1")).unwrap(),
            ["screen-share/3f2a91c0"]
        );
        assert_eq!(pick(Some("screen-share")).unwrap().len(), 2);
        // Only this app's.
        assert_eq!(pick(None).unwrap().len(), 3);
        assert_eq!(
            pick(Some("screen")).unwrap_err(),
            "com.example.Call has no screen permission; it has: \
             screen-share/3f2a91c0, screen-share/77aa0000, camera"
        );
        assert_eq!(
            choose(&grants, Change::Remove, "com.example", None).unwrap_err(),
            "no permissions for com.example (see `strata permissions list`)"
        );
    }

    #[test]
    fn a_name_that_is_also_a_kind_is_that_one() {
        let one = grant("usb", "usb", "usb", "a", &["yes"]);
        let other = grant("usb", "1d6b:0002", "usb/1d6b:0002", "a", &["yes"]);
        assert_eq!(named(&[&other, &one], "usb"), [&one]);
        assert_eq!(named(&[&other], "usb"), [&other]);
    }

    #[test]
    fn an_older_strata_core_sends_no_names() {
        let mut g = camera(&["yes"]);
        g.as_object_mut().unwrap().remove("name");
        assert_eq!(name(&g), "devices/camera");
        assert_eq!(named(&[&g], "devices/camera"), [&g]);
    }

    #[test]
    fn nix_grants_are_kept() {
        let fixed = with(camera(&["yes"]), json!({ "nix": true, "settable": false }));
        let app = "org.mozilla.firefox";
        let free = grant("screenshot", "screenshot", "screenshot", app, &["yes"]);
        let both = [fixed.clone(), free];
        let (chosen, skipped) = choose(&both, Change::Remove, app, None).unwrap();
        assert_eq!(names(&chosen), ["screenshot"]);
        assert_eq!(names(&skipped), ["camera"]);
        for change in [Change::Remove, Change::Deny, Change::Ask] {
            assert_eq!(
                choose(&both, change, app, Some("camera")).unwrap_err(),
                "camera for org.mozilla.firefox is set in Nix; change it there"
            );
        }
    }

    #[test]
    fn only_what_strata_core_would_set_is_set() {
        let set = |g: Value, change| {
            let app = text(&g, "app").to_owned();
            let permission = name(&g);
            choose(&[g], change, &app, Some(&permission)).map(|_| ())
        };
        assert!(set(camera(&["yes"]), Change::Deny).is_ok());
        assert!(set(camera(&["no"]), Change::Ask).is_ok());
        assert!(set(notifications(&["yes"]), Change::Deny).is_ok());
        assert_eq!(
            set(notifications(&["yes"]), Change::Ask).unwrap_err(),
            "notifications can't be set to ask; deny or remove it"
        );
        assert_eq!(
            set(location(&["EXACT", "17"]), Change::Deny).unwrap_err(),
            "location can't be denied; remove it"
        );
        assert_eq!(
            set(share("abc", "screen-share/abc"), Change::Ask).unwrap_err(),
            "screen-share/abc can't be set to ask; remove it"
        );
    }

    #[test]
    fn says_what_was_done_and_what_it_does_not_do() {
        let host = json!({ "sandbox": "no" });
        assert_eq!(
            done(&camera(&["yes"]), Change::Remove),
            "removed camera from org.mozilla.firefox"
        );
        assert_eq!(
            done(&notifications(&["no"]), Change::Remove),
            "removed notifications from org.signal.Signal\n\
             allowed unless denied: the portal doesn't ask about it"
        );
        assert_eq!(
            done(&camera(&["yes"]), Change::Deny),
            "denied camera to org.mozilla.firefox"
        );
        assert!(
            done(&with(camera(&["yes"]), host.clone()), Change::Deny).contains("\nnot enforced: ")
        );
        assert!(
            done(&with(location(&["EXACT", "17"]), host), Change::Remove)
                .contains("aren't asked for the location")
        );
        assert_eq!(
            done(&with(camera(&["no"]), json!({ "app": "" })), Change::Ask),
            "set camera to ask every time for apps with no id"
        );
    }

    #[test]
    fn columns_fit_and_text_is_cleaned() {
        let app = "art.calebstew.NixOSUpdateManager";
        let tile = with(
            grant("strata-tiles", "x", "tile/updates", app, &["yes"]),
            json!({ "label": "Up\ndates" }),
        );
        assert_eq!(
            describe(&[tile, camera(&["ask"])], None),
            "APP                               PERMISSION    STATE    DETAIL\n\
             art.calebstew.NixOSUpdateManager  tile/updates  allowed  Up dates\n\
             org.mozilla.firefox               camera        ask"
        );
        assert_eq!(describe(&[], None), "no permissions");
        assert_eq!(describe(&[], Some("a")), "no permissions for a");
    }
}
