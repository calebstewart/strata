//! `org.freedesktop.impl.portal.AppChooser` (#294): "Open `report.pdf`
//! with…" in the palette.
//!
//! The frontend's OpenURI asks with `ChooseApplication` when it cannot pick
//! a handler itself: it passes the apps that say they handle the type
//! (`choices`, desktop ids without `.desktop`) and the type, file name, URI
//! and last choice in `options`. The dialog goes into the `portalDialogs`
//! part as kind [`KIND`] ([`super::dialog`]); the palette lists the
//! choices first and every other app after them, and answers with the app
//! chosen and whether to always use it. `UpdateChoices` (installed apps
//! changed while it waits) rewrites the dialog's `choices` in the part.
//!
//! The reply is `choice`; the frontend launches it and counts the choice in
//! the permission store. **"Always use this"** is strata's, written before
//! the reply ([`Defaults`]):
//!
//! - The permission store's `desktop-used-apps` entry for the type and the
//!   asking app gets the choice with its count at the threshold, so the
//!   frontend opens with it next time without asking. For a file that is
//!   the only thing that stops it asking: it skips the chooser for a
//!   default handler only for web, mail and calendar links and folders
//!   (1.22, `src/open-uri.c`). An entry's own threshold is kept (one
//!   with none is the frontend's 3, as it reads it), so "always ask" still
//!   asks: that is the threshold `G_MAXINT`, or the type's `always-ask`
//!   flag, which is left alone.
//! - `strata-mimeapps.list` in `$XDG_CONFIG_HOME` gets the app as the
//!   type's default, so GIO (the frontend's next `last_choice`, file
//!   managers) follows it too. strata owns that file: it is the desktop's
//!   own list (the session's desktop is `strata:Hyprland`), read before
//!   `mimeapps.list`, which home-manager may manage read-only.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value as Json};
use zbus::message::Header;
use zbus::object_server::ObjectServer;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::Connection;

use super::callers::Callers;
use super::dialog::{Answer, Ask, Dialogs};
use super::request::{self, Response};

/// The dialog's kind in the `portalDialogs` part.
pub const KIND: &str = "appChooser";
/// The frontend's table of apps chosen per type.
pub const PERMISSION_TABLE: &str = "desktop-used-apps";
/// The frontend's own threshold when an entry has none.
const DEFAULT_THRESHOLD: &str = "3";

const STORE_NAME: &str = "org.freedesktop.impl.portal.PermissionStore";
const STORE_PATH: &str = "/org/freedesktop/impl/portal/PermissionStore";

/// What one `ChooseApplication` call asks.
#[derive(Debug, Clone, PartialEq)]
pub struct Chooser {
    /// Desktop ids, without `.desktop`, in the frontend's order.
    pub choices: Vec<String>,
    /// The app chosen last time (or the type's default), or empty.
    pub last_choice: String,
    /// `application/pdf`, `x-scheme-handler/zoommtg`, …; may be empty.
    pub content_type: String,
    /// What the type is called, singular ("PDF document", "zoommtg link").
    pub type_label: String,
    /// The file's base name, for a file.
    pub filename: String,
    pub uri: String,
}

fn string(options: &HashMap<String, OwnedValue>, key: &str) -> String {
    options
        .get(key)
        .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default()
}

impl Chooser {
    /// The call's arguments; options of the wrong type are ignored.
    /// `label` names a content type ([`type_label`]).
    pub fn new(
        choices: Vec<String>,
        options: &HashMap<String, OwnedValue>,
        label: impl Fn(&str) -> String,
    ) -> Self {
        let content_type = string(options, "content_type");
        Self {
            choices: dedup(choices),
            last_choice: string(options, "last_choice"),
            type_label: if content_type.is_empty() {
                String::new()
            } else {
                label(&content_type)
            },
            content_type,
            filename: string(options, "filename"),
            uri: string(options, "uri"),
        }
    }

    /// The dialog's `body` in the part.
    pub fn view(&self) -> Json {
        json!({
            "choices": self.choices,
            "lastChoice": self.last_choice,
            "contentType": self.content_type,
            "typeLabel": self.type_label,
            "filename": self.filename,
            "uri": self.uri,
        })
    }
}

fn dedup(choices: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    choices
        .into_iter()
        .map(|c| c.strip_suffix(".desktop").map(str::to_owned).unwrap_or(c))
        .filter(|c| !c.is_empty() && seen.insert(c.clone()))
        .collect()
}

/// Whether `id` can be a desktop id: what the Desktop Entry spec allows in
/// a file name under `applications/` (with `-` for its subdirectories), so
/// nothing that reaches a path or a command line.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 255
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
}

/// The shell's answer: the app chosen (`results.choice`, `.desktop` or
/// not) and `results.always`. `None` unless it chose an app that can be.
pub fn chosen(answer: &Answer) -> Option<(String, bool)> {
    if answer.response != 0 {
        return None;
    }
    let choice = answer.results.get("choice")?.as_str()?;
    let choice = choice.strip_suffix(".desktop").unwrap_or(choice);
    if !valid_id(choice) {
        return None;
    }
    let always = answer.results.get("always").and_then(Json::as_bool) == Some(true);
    Some((choice.to_owned(), always))
}

/// The call's response for the shell's answer.
pub fn response(answer: &Answer) -> Response {
    match answer.response {
        0 => match chosen(answer) {
            Some((choice, _)) => {
                let mut results = HashMap::new();
                if let Ok(v) = OwnedValue::try_from(Value::from(choice)) {
                    results.insert("choice".to_owned(), v);
                }
                Response::Success(results)
            }
            None => {
                tracing::warn!("portal: the app chooser answered with no app it can open");
                Response::Other
            }
        },
        1 => Response::Cancelled,
        _ => Response::Other,
    }
}

// --- naming the type -----------------------------------------------------

/// The data directories, as the XDG base directory spec orders them.
pub fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var("XDG_DATA_HOME")
        .ok()
        .filter(|d| d.starts_with('/'))
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var("HOME")
                .ok()
                .filter(|h| h.starts_with('/'))
                .map(|h| PathBuf::from(h).join(".local/share"))
        });
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(
            dirs.split(':')
                .filter(|d| d.starts_with('/'))
                .map(PathBuf::from),
        )
        .collect()
}

/// What `content_type` is called, singular: a link's scheme
/// ("zoommtg link"), else shared-mime-info's comment ("PDF document") from
/// the first of `dirs` that has the type, else the type itself.
pub fn type_label(content_type: &str, dirs: &[PathBuf]) -> String {
    if let Some(scheme) = content_type.strip_prefix("x-scheme-handler/") {
        return format!("{scheme} link");
    }
    // `type/subtype`, nothing that leaves the `mime` directory.
    if content_type
        .split_once('/')
        .is_some_and(|(a, b)| valid_id(a) && valid_id(b))
    {
        for dir in dirs {
            let file = dir.join("mime").join(format!("{content_type}.xml"));
            if let Some(comment) = std::fs::read_to_string(&file)
                .ok()
                .and_then(|xml| comment(&xml))
            {
                return comment;
            }
        }
    }
    content_type.to_owned()
}

/// A shared-mime-info file's untranslated `<comment>`.
fn comment(xml: &str) -> Option<String> {
    let start = xml.find("<comment>")? + "<comment>".len();
    let end = start + xml[start..].find("</comment>")?;
    let text = xml[start..end]
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

// --- "Always use this" ---------------------------------------------------

/// `text` (a mimeapps.list) with `desktop` (`<id>.desktop`) as the
/// default for `content_type`, everything else kept.
pub fn set_default(text: &str, content_type: &str, desktop: &str) -> String {
    const SECTION: &str = "[Default Applications]";
    let line = format!("{content_type}={desktop};");
    let mut out: Vec<String> = Vec::new();
    let mut in_section = false;
    let mut section_end: Option<usize> = None;
    let mut done = false;
    for l in text.lines() {
        let trimmed = l.trim();
        if trimmed.starts_with('[') {
            if in_section && section_end.is_none() {
                section_end = Some(out.len());
            }
            in_section = trimmed == SECTION;
        } else if in_section && !done {
            if let Some((key, _)) = trimmed.split_once('=') {
                if key.trim() == content_type {
                    out.push(line.clone());
                    done = true;
                    continue;
                }
            }
        }
        out.push(l.to_owned());
    }
    if !done {
        let has_section = text.lines().any(|l| l.trim() == SECTION);
        if has_section {
            let at = section_end.unwrap_or(out.len());
            // After the section's last entry, before blank lines.
            let mut at = at;
            while at > 0 && out[at - 1].trim().is_empty() {
                at -= 1;
            }
            out.insert(at, line);
        } else {
            while out.last().is_some_and(|l| l.trim().is_empty()) {
                out.pop();
            }
            if !out.is_empty() {
                out.push(String::new());
            }
            out.push(SECTION.into());
            out.push(line);
        }
    }
    let mut s = out.join("\n");
    s.push('\n');
    s
}

/// Where "Always use this" is kept, and the permission store it tells.
pub struct Defaults {
    /// `strata-mimeapps.list`; `None` with no config directory.
    pub mimeapps: Option<PathBuf>,
}

impl Defaults {
    /// `$XDG_CONFIG_HOME/strata-mimeapps.list` (or `~/.config/…`).
    pub fn from_env() -> Arc<Self> {
        let config = std::env::var("XDG_CONFIG_HOME")
            .ok()
            .filter(|d| d.starts_with('/'))
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .filter(|h| h.starts_with('/'))
                    .map(|h| PathBuf::from(h).join(".config"))
            });
        Arc::new(Self {
            mimeapps: config.map(|c| c.join("strata-mimeapps.list")),
        })
    }

    /// Makes `choice` what opens `content_type` from now on (see the
    /// module docs). Failures are logged: the file still opens.
    pub async fn always(
        &self,
        connection: &Connection,
        app_id: &str,
        content_type: &str,
        choice: &str,
    ) {
        if content_type.is_empty() {
            return;
        }
        if let Err(err) = set_permission(connection, app_id, content_type, choice).await {
            tracing::warn!(
                "portal: cannot keep {choice} for {content_type} in the permission store: {err}"
            );
        }
        if let Some(path) = &self.mimeapps {
            if let Err(err) = write_default(path, content_type, choice) {
                tracing::warn!("portal: cannot write {}: {err}", path.display());
            }
        }
    }
}

/// Writes `choice` as `content_type`'s default in the list at `path`,
/// through a temporary file, so a reader never sees half of it.
pub fn write_default(path: &Path, content_type: &str, choice: &str) -> std::io::Result<()> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let next = set_default(&text, content_type, &format!("{choice}.desktop"));
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("list.tmp");
    std::fs::write(&tmp, next)?;
    std::fs::rename(&tmp, path)
}

/// The entry for (`content_type`, `app_id`): `choice`, chosen as often as
/// the entry's threshold, so the frontend uses it without asking.
async fn set_permission(
    connection: &Connection,
    app_id: &str,
    content_type: &str,
    choice: &str,
) -> zbus::Result<()> {
    let store = zbus::Proxy::new(connection, STORE_NAME, STORE_PATH, STORE_NAME).await?;
    // No entry for the type yet is an error from Lookup; the threshold is
    // then the frontend's default.
    let looked: Result<(HashMap<String, Vec<String>>, OwnedValue), _> = store
        .call("Lookup", &(PERMISSION_TABLE, content_type))
        .await;
    let threshold = looked
        .ok()
        .and_then(|(apps, _)| apps.get(app_id).and_then(|p| p.get(2).cloned()))
        .map(|t| t.trim().to_owned())
        .filter(|t| t.parse::<u32>().is_ok())
        .unwrap_or_else(|| DEFAULT_THRESHOLD.to_owned());
    let permissions = vec![choice.to_owned(), threshold.clone(), threshold];
    store
        .call::<_, _, ()>(
            "SetPermission",
            &(PERMISSION_TABLE, true, content_type, app_id, permissions),
        )
        .await
}

// --- the interface -------------------------------------------------------

/// A call waiting on the palette, by its handle.
struct Waiting {
    /// The dialog's id, once it is listed.
    id: Option<u64>,
    /// The frontend connection that made the call.
    owner: Option<String>,
    chooser: Chooser,
}

pub struct Interface {
    pub dialogs: Arc<Dialogs>,
    pub defaults: Arc<Defaults>,
    callers: Arc<Callers>,
    waiting: Arc<Mutex<HashMap<String, Waiting>>>,
}

impl Interface {
    pub fn new(dialogs: Arc<Dialogs>, defaults: Arc<Defaults>, callers: Arc<Callers>) -> Self {
        Self {
            dialogs,
            defaults,
            callers,
            waiting: Arc::default(),
        }
    }
}

fn lock(
    m: &Mutex<HashMap<String, Waiting>>,
) -> std::sync::MutexGuard<'_, HashMap<String, Waiting>> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[zbus::interface(name = "org.freedesktop.impl.portal.AppChooser")]
impl Interface {
    #[allow(clippy::too_many_arguments)]
    async fn choose_application(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(connection)] connection: &Connection,
        #[zbus(header)] header: Header<'_>,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        choices: Vec<String>,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        self.callers.learn(&header, &handle, &app_id);
        let owner = header.sender().map(|s| s.to_string());
        let dirs = data_dirs();
        let chooser = Chooser::new(choices, &options, |t| type_label(t, &dirs));
        let ask = Ask {
            kind: KIND.into(),
            app_id: app_id.clone(),
            parent: parent_window,
            body: chooser.view(),
        };
        let key = handle.to_string();
        let content_type = chooser.content_type.clone();
        {
            let mut waiting = lock(&self.waiting);
            // A handle already waiting is another call's (request::run
            // would refuse it too): left alone.
            if waiting.contains_key(&key) {
                tracing::warn!("portal: request handle {key} is in use");
                return Response::Other.into_reply();
            }
            waiting.insert(
                key.clone(),
                Waiting {
                    id: None,
                    owner: owner.clone(),
                    chooser,
                },
            );
        }
        let dialogs = self.dialogs.clone();
        let defaults = self.defaults.clone();
        let waiting = self.waiting.clone();
        let listed_key = key.clone();
        let connection = connection.clone();
        let response = request::run(server, handle, owner, async move {
            let listed_dialogs = dialogs.clone();
            let answer = dialogs
                .ask_with(ask, move |id| {
                    if let Some(w) = lock(&waiting).get_mut(&listed_key) {
                        w.id = Some(id);
                        // UpdateChoices may have come while it was placed.
                        listed_dialogs.update(id, w.chooser.view());
                    }
                })
                .await;
            if let Some((choice, true)) = chosen(&answer) {
                defaults
                    .always(&connection, &app_id, &content_type, &choice)
                    .await;
            }
            response(&answer)
        })
        .await;
        lock(&self.waiting).remove(&key);
        response.into_reply()
    }

    /// The apps that handle the type changed while the palette is up.
    async fn update_choices(
        &self,
        #[zbus(header)] header: Header<'_>,
        handle: OwnedObjectPath,
        choices: Vec<String>,
    ) {
        let mut waiting = lock(&self.waiting);
        let Some(w) = waiting.get_mut(handle.as_str()) else {
            return;
        };
        if !request::from_owner(&header, w.owner.as_deref()) {
            tracing::warn!("portal: UpdateChoices from another connection; ignored");
            return;
        }
        w.chooser.choices = dedup(choices);
        if let Some(id) = w.id {
            self.dialogs.update(id, w.chooser.view());
        }
    }
}
