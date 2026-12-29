//! `org.freedesktop.impl.portal.FileChooser` (#299): apps' open and save
//! dialogs (Chromium's uploads and downloads, Electron apps) in the
//! palette, instead of GTK's.
//!
//! `OpenFile`, `SaveFile` and `SaveFiles` each put a dialog of kind
//! [`KIND`] in the `portalDialogs` part ([`super::dialog`]), with what the
//! app asked for ([`Request::view`]). The palette is its view
//! (`shell/palette/files.js`); it reads the disk through strata-core, with
//! methods that only work while the dialog waits ([`rpc`]): a folder's
//! entries with the dialog's filter applied, matches anywhere in a git
//! project, and the project's recent files. It answers with paths, which
//! are checked here ([`Request::response`]) and turned into the `file://`
//! URIs the frontend wants.
//!
//! Every option in the spec (1.22.1's `org.freedesktop.impl.portal.
//! FileChooser.xml`) is read: `accept_label`, `modal` (ignored: a layer
//! surface cannot be modal to the app's window), `multiple` and
//! `directory` (OpenFile), `filters` and `current_filter`, `choices`
//! (shared with Access, [`super::access::Choice`]), `current_folder`,
//! `current_name` and `current_file` (SaveFile) and `files` (SaveFiles).
//! Filter globs are case-sensitive, as the spec says; MIME types match by
//! shared-mime-info's globs ([`mime`]).

pub mod glob;
pub mod mime;
pub mod rpc;

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Map, Value as Json};
use zbus::message::Header;
use zbus::object_server::ObjectServer;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::access::{choices_view, chosen, parse_choices, Choice};
use super::callers::Callers;
use super::dialog::{Answer, Ask};
use super::request::{self, Response};

/// The dialog's kind in the `portalDialogs` part.
pub const KIND: &str = "fileChooser";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Open,
    Save,
    SaveFiles,
}

impl Method {
    fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Save => "save",
            Self::SaveFiles => "saveFiles",
        }
    }
}

/// One pattern of a filter.
#[derive(Debug, Clone, PartialEq)]
pub enum Rule {
    /// A glob on the file's name (kind 0).
    Glob(String),
    /// A MIME type, perhaps `type/*` (kind 1).
    Mime(String),
}

/// One of the app's filters: `(sa(us))`.
#[derive(Debug, Clone, PartialEq)]
pub struct Filter {
    pub name: String,
    pub rules: Vec<Rule>,
}

type RawFilter = (String, Vec<(u32, String)>);

impl Filter {
    fn from_raw((name, rules): RawFilter) -> Self {
        Self {
            name,
            rules: rules
                .into_iter()
                .filter(|(_, p)| !p.is_empty())
                .filter_map(|(kind, p)| match kind {
                    0 => Some(Rule::Glob(p)),
                    1 => Some(Rule::Mime(p)),
                    _ => None,
                })
                .collect(),
        }
    }

    fn raw(&self) -> RawFilter {
        (
            self.name.clone(),
            self.rules
                .iter()
                .map(|r| match r {
                    Rule::Glob(p) => (0, p.clone()),
                    Rule::Mime(p) => (1, p.clone()),
                })
                .collect(),
        )
    }

    /// Whether a file called `name` passes. A filter with no patterns lets
    /// everything through.
    pub fn allows(&self, name: &str, types: &mime::MimeDb) -> bool {
        self.rules.is_empty()
            || self.rules.iter().any(|r| match r {
                Rule::Glob(p) => glob::matches(p, name),
                Rule::Mime(m) => types.is(name, m),
            })
    }
}

/// What one call asks.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: Method,
    pub title: String,
    /// The accept button's label without its mnemonic (`_Upload` →
    /// `Upload`), or empty.
    pub accept_label: String,
    pub multiple: bool,
    pub directory: bool,
    pub filters: Vec<Filter>,
    /// Index into `filters` of the one to start with.
    pub current_filter: Option<usize>,
    pub choices: Vec<Choice>,
    pub current_folder: Option<PathBuf>,
    pub current_name: String,
    pub current_file: Option<PathBuf>,
    /// SaveFiles' names.
    pub files: Vec<String>,
}

fn string(options: &HashMap<String, OwnedValue>, key: &str) -> String {
    options
        .get(key)
        .and_then(|v| String::try_from(v.try_clone().ok()?).ok())
        .unwrap_or_default()
}

fn boolean(options: &HashMap<String, OwnedValue>, key: &str) -> bool {
    options
        .get(key)
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false)
}

/// A byte string (`ay`, perhaps NUL-terminated) as text: `None` if it is
/// not UTF-8, which the part could not carry as it is.
fn bytes_text(bytes: &[u8]) -> Option<String> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end]).ok().map(str::to_owned)
}

fn bytes(options: &HashMap<String, OwnedValue>, key: &str) -> Option<Vec<u8>> {
    options
        .get(key)
        .and_then(|v| Vec::<u8>::try_from(v.try_clone().ok()?).ok())
}

/// An absolute path option: `None` unless it is one.
fn path_option(options: &HashMap<String, OwnedValue>, key: &str) -> Option<PathBuf> {
    let text = bytes_text(&bytes(options, key)?)?;
    normalize(Path::new(&text))
}

/// `path` without `.` and `..` (lexically: symlinks are not resolved), or
/// `None` when it is not absolute.
pub fn normalize(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut out = PathBuf::from("/");
    for c in path.components() {
        match c {
            Component::Normal(part) => out.push(part),
            Component::ParentDir => {
                out.pop();
            }
            Component::RootDir | Component::CurDir | Component::Prefix(_) => {}
        }
    }
    Some(out)
}

/// Whether `name` can be a file's name in a folder: not empty, no `/`,
/// not `.` or `..`, no NUL.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\0'])
}

/// `_Open` → `Open`; `__` is a `_`.
pub fn without_mnemonic(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '_' {
            if chars.peek() == Some(&'_') {
                chars.next();
                out.push('_');
            }
            continue;
        }
        out.push(c);
    }
    out
}

impl Request {
    /// The call's arguments, the options its method has; options of the
    /// wrong type are ignored. `Err` for a SaveFiles name that could leave
    /// the folder chosen (`../x`, `a/b`): that call is refused.
    pub fn new(
        method: Method,
        title: String,
        options: &HashMap<String, OwnedValue>,
    ) -> Result<Self, String> {
        let filtered = matches!(method, Method::Open | Method::Save);
        let mut filters: Vec<Filter> = if filtered {
            options
                .get("filters")
                .and_then(|v| Vec::<RawFilter>::try_from(v.try_clone().ok()?).ok())
                .unwrap_or_default()
                .into_iter()
                .map(Filter::from_raw)
                .collect()
        } else {
            Vec::new()
        };
        let current = if filtered {
            options
                .get("current_filter")
                .and_then(|v| RawFilter::try_from(v.try_clone().ok()?).ok())
                .map(Filter::from_raw)
        } else {
            None
        };
        // One of the list (by value, else by name), or used on its own:
        // the spec allows a current filter with no list, and one not in
        // it is still what the app wants first.
        let current_filter = current.map(|c| {
            if let Some(i) = filters.iter().position(|f| *f == c) {
                i
            } else if let Some(i) = filters.iter().position(|f| f.name == c.name) {
                i
            } else {
                filters.push(c);
                filters.len() - 1
            }
        });
        let files = if method == Method::SaveFiles {
            let raw: Vec<Vec<u8>> = options
                .get("files")
                .and_then(|v| Vec::<Vec<u8>>::try_from(v.try_clone().ok()?).ok())
                .unwrap_or_default();
            let mut names = Vec::new();
            for b in raw {
                let name = bytes_text(&b).ok_or("a file name that is not UTF-8")?;
                if !valid_name(&name) {
                    return Err(format!("{name:?} is not a file name"));
                }
                names.push(name);
            }
            names
        } else {
            Vec::new()
        };
        let current_name = if method == Method::Save {
            // A name, not a path: only its last part.
            let name = string(options, "current_name");
            name.rsplit('/').next().unwrap_or_default().to_owned()
        } else {
            String::new()
        };
        Ok(Self {
            method,
            title,
            accept_label: without_mnemonic(&string(options, "accept_label")),
            multiple: method == Method::Open && boolean(options, "multiple"),
            directory: method == Method::Open && boolean(options, "directory"),
            filters,
            current_filter,
            choices: parse_choices(options),
            current_folder: path_option(options, "current_folder"),
            current_name,
            current_file: if method == Method::Save {
                path_option(options, "current_file")
            } else {
                None
            },
            files,
        })
    }

    /// The dialog's `body` in the part. `home` is `$HOME`, for the shell's
    /// `~`.
    pub fn view(&self, home: &str) -> Json {
        let path = |p: &Option<PathBuf>| p.as_ref().and_then(|p| p.to_str().map(str::to_owned));
        json!({
            "method": self.method.as_str(),
            "title": self.title,
            "acceptLabel": self.accept_label,
            "multiple": self.multiple,
            "directory": self.directory,
            "filters": self.filters.iter().map(|f| json!({
                "name": f.name,
                "patterns": f.rules.iter().map(|r| match r {
                    Rule::Glob(p) | Rule::Mime(p) => p.clone(),
                }).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "currentFilter": self.current_filter,
            "choices": choices_view(&self.choices),
            "currentFolder": path(&self.current_folder),
            "currentName": self.current_name,
            "currentFile": path(&self.current_file),
            "files": self.files,
            "home": home,
        })
    }

    /// The filter at `index`, if it is one of this call's.
    pub fn filter(&self, index: Option<usize>) -> Option<&Filter> {
        self.filters.get(index?)
    }

    /// The paths the shell's answer chose, checked against the disk and
    /// the call (see the module docs); for SaveFiles, the folder joined
    /// with each name. `Err` says what is wrong with it.
    pub fn chosen_paths(&self, results: &Map<String, Json>) -> Result<Vec<PathBuf>, String> {
        let absolute = |v: &Json| -> Result<PathBuf, String> {
            let s = v.as_str().ok_or("a path that is not a string")?;
            normalize(Path::new(s)).ok_or_else(|| format!("{s:?} is not an absolute path"))
        };
        match self.method {
            Method::Open => {
                let paths = results
                    .get("paths")
                    .and_then(Json::as_array)
                    .ok_or("no paths")?
                    .iter()
                    .map(absolute)
                    .collect::<Result<Vec<_>, _>>()?;
                if paths.is_empty() {
                    return Err("no paths".into());
                }
                if paths.len() > 1 && !self.multiple {
                    return Err("several paths for one file".into());
                }
                for p in &paths {
                    let meta = std::fs::metadata(p).map_err(|e| format!("{}: {e}", p.display()))?;
                    if self.directory && !meta.is_dir() {
                        return Err(format!("{} is not a folder", p.display()));
                    }
                    if !self.directory && meta.is_dir() {
                        return Err(format!("{} is a folder", p.display()));
                    }
                }
                Ok(paths)
            }
            Method::Save => {
                let path = absolute(results.get("path").ok_or("no path")?)?;
                let name = path
                    .file_name()
                    .and_then(OsStr::to_str)
                    .filter(|n| valid_name(n))
                    .ok_or("no file name")?;
                let folder = path.parent().ok_or("no folder")?;
                if !folder.is_dir() {
                    return Err(format!("{} is not a folder", folder.display()));
                }
                if path.is_dir() {
                    return Err(format!("{name} is a folder"));
                }
                Ok(vec![path])
            }
            Method::SaveFiles => {
                let folder = absolute(results.get("folder").ok_or("no folder")?)?;
                if !folder.is_dir() {
                    return Err(format!("{} is not a folder", folder.display()));
                }
                let paths: Vec<PathBuf> = self.files.iter().map(|n| folder.join(n)).collect();
                if let Some(p) = paths.iter().find(|p| p.is_dir()) {
                    return Err(format!("{} is a folder", p.display()));
                }
                Ok(paths)
            }
        }
    }

    /// The call's response for the shell's answer, and the paths chosen
    /// (for the recent files), when it chose some.
    pub fn response(&self, answer: &Answer) -> (Response, Vec<PathBuf>) {
        match answer.response {
            0 => match self.chosen_paths(&answer.results) {
                Ok(paths) => (Response::Success(self.results(&paths, answer)), paths),
                Err(err) => {
                    tracing::warn!("portal: the file chooser's answer is refused: {err}");
                    (Response::Other, Vec::new())
                }
            },
            1 => (Response::Cancelled, Vec::new()),
            _ => (Response::Other, Vec::new()),
        }
    }

    fn results(&self, paths: &[PathBuf], answer: &Answer) -> HashMap<String, OwnedValue> {
        let mut results = HashMap::new();
        let mut put = |key: &str, value: Value<'_>| {
            if let Ok(v) = OwnedValue::try_from(value) {
                results.insert(key.to_owned(), v);
            }
        };
        let uris: Vec<String> = paths.iter().map(|p| uri(p)).collect();
        put("uris", Value::from(uris));
        if !self.choices.is_empty() {
            put(
                "choices",
                Value::from(chosen(&self.choices, &answer.results)),
            );
        }
        if self.method != Method::SaveFiles && !self.filters.is_empty() {
            let answered = answer
                .results
                .get("filter")
                .and_then(Json::as_u64)
                .map(|i| i as usize)
                .filter(|&i| i < self.filters.len());
            if let Some(f) = self.filter(answered.or(self.current_filter)) {
                put("current_filter", Value::from(f.raw()));
            }
        }
        results
    }
}

/// `path` as a `file://` URI: every byte but the unreserved ones and `/`
/// percent-encoded.
pub fn uri(path: &Path) -> String {
    let mut out = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

// --- the interface -------------------------------------------------------

pub struct Interface {
    pub files: Arc<rpc::Files>,
    pub callers: Arc<Callers>,
}

impl Interface {
    #[allow(clippy::too_many_arguments)]
    async fn run(
        &self,
        server: &ObjectServer,
        header: &Header<'_>,
        method: Method,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        self.callers.learn(header, &handle, &app_id);
        let owner = header.sender().map(|s| s.to_string());
        let request = match Request::new(method, title, &options) {
            Ok(r) => Arc::new(r),
            Err(err) => {
                tracing::warn!("portal: a {} call is refused: {err}", method.as_str());
                return Response::Other.into_reply();
            }
        };
        let ask = Ask {
            kind: KIND.into(),
            app_id,
            parent: parent_window,
            body: request.view(&self.files.home()),
        };
        let files = self.files.clone();
        let listed: Arc<Mutex<Option<u64>>> = Arc::default();
        let slot = listed.clone();
        let mine = request.clone();
        let response = request::run(server, handle, owner, async move {
            let answer = files
                .dialogs
                .ask_with(ask, |id| {
                    *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
                    files.begin(id, mine);
                })
                .await;
            let (response, paths) = request.response(&answer);
            files.chosen(&paths);
            response
        })
        .await;
        // However it ended (answered, closed by the frontend), its methods
        // stop working.
        if let Some(id) = *listed.lock().unwrap_or_else(|e| e.into_inner()) {
            self.files.end(id);
        }
        response.into_reply()
    }
}

#[zbus::interface(name = "org.freedesktop.impl.portal.FileChooser")]
impl Interface {
    #[allow(clippy::too_many_arguments)]
    async fn open_file(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        self.run(
            server,
            &header,
            Method::Open,
            handle,
            app_id,
            parent_window,
            title,
            options,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn save_file(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        self.run(
            server,
            &header,
            Method::Save,
            handle,
            app_id,
            parent_window,
            title,
            options,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn save_files(
        &self,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
        handle: OwnedObjectPath,
        app_id: String,
        parent_window: String,
        title: String,
        options: HashMap<String, OwnedValue>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        self.run(
            server,
            &header,
            Method::SaveFiles,
            handle,
            app_id,
            parent_window,
            title,
            options,
        )
        .await
    }
}

#[cfg(test)]
mod tests;
