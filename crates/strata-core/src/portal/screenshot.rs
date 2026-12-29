//! `org.freedesktop.impl.portal.Screenshot` (#292): an app's screenshot is
//! taken the way strata's keys take one (#236), not with xdph's grim and
//! slurp.
//!
//! **Screenshot.** The capture is grimblast's into strata's private
//! temporary directory (`crate::screenshot`, `capture_for_app`), and the
//! app gets the file's `file://` URI. There is no Send to / Save / Copy
//! toast: the app asked for the image. The file stays until logout, like
//! any other capture; the frontend hands a sandboxed app its own copy
//! through the document portal.
//!
//! What is captured, from the options (version 3):
//!
//! - `target` 1 (the screen): the focused monitor, as strata's screen key.
//! - `target` 2 (a window the user picks) and 4 (an area): a region picked
//!   with the pointer, which takes a window when one is clicked.
//! - `target` 8 (the active window): the focused window.
//! - No `target`: a picked region when `interactive`, else the focused
//!   monitor, as backends did before targets.
//!
//! Escape during a pick answers 1 (cancelled). A capture already under way
//! (from a key or another app) answers 2. Whether a sandboxed app may take
//! a screenshot without asking is the frontend's to check against the
//! permission store (`permission_store_checked`); strata asks nothing more.
//!
//! **PickColor.** Routing the interface to strata routes this method too,
//! so it runs hyprpicker as xdph does: `--format=rgb`, read back as sRGB in
//! [0, 1]. Escape (hyprpicker's exit 2) answers 1.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;

use zbus::message::Header;
use zbus::object_server::ObjectServer;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::callers::Callers;
use super::request::{self, Response};
use crate::screenshot::{file_uri, BoxFuture, Screenshots, Target};

/// `AvailableTargets`: screen, window, area and active window.
pub const AVAILABLE_TARGETS: u32 = 1 | 2 | 4 | 8;
/// The interface version served.
pub const VERSION: u32 = 3;

/// sRGB, each channel in [0, 1].
pub type Rgb = (f64, f64, f64);

/// What the interface needs done. Behind a trait so tests need no
/// compositor. Errors are for the log.
pub trait Capture: Send + Sync {
    /// The capture's path, or `None` when the user cancelled.
    fn screenshot(&self, target: Target) -> BoxFuture<'_, Result<Option<String>, String>>;
    /// The picked colour, or `None` when the user cancelled.
    fn pick_color(&self) -> BoxFuture<'_, Result<Option<Rgb>, String>>;
}

/// The target a call asks for, from its options; `None` for a target this
/// backend does not offer.
pub fn target(options: &HashMap<String, OwnedValue>) -> Option<Target> {
    let interactive = options
        .get("interactive")
        .and_then(|v| bool::try_from(v).ok())
        .unwrap_or(false);
    match options.get("target").map(|v| u32::try_from(v).ok()) {
        None if interactive => Some(Target::Region),
        None => Some(Target::Screen),
        Some(Some(1)) => Some(Target::Screen),
        Some(Some(2 | 4)) => Some(Target::Region),
        Some(Some(8)) => Some(Target::Window),
        Some(_) => None,
    }
}

/// hyprpicker's `--format=rgb` output (`137 180 250`) as sRGB in [0, 1]:
/// the last line that is one.
pub fn parse_rgb(stdout: &str) -> Option<Rgb> {
    stdout.lines().rev().find_map(|line| {
        let channels: Vec<u8> = line
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        match channels[..] {
            [r, g, b] => Some((
                f64::from(r) / 255.0,
                f64::from(g) / 255.0,
                f64::from(b) / 255.0,
            )),
            _ => None,
        }
    })
}

/// What a hyprpicker run picked, from its exit code and output: a colour,
/// `None` when the user cancelled, or `Err` when it failed. hyprpicker
/// 0.4 exits 2 on Escape and 1 on its errors (`hyprpicker.cpp`).
pub fn picked(code: Option<i32>, stdout: &str) -> Result<Option<Rgb>, ()> {
    match (parse_rgb(stdout), code) {
        (Some(rgb), _) => Ok(Some(rgb)),
        (None, Some(0 | 2)) => Ok(None),
        (None, _) => Err(()),
    }
}

/// The real thing: the screenshot service and hyprpicker.
pub struct Programs {
    /// None without `XDG_RUNTIME_DIR`: no screenshots at all.
    pub screenshots: Option<Arc<Screenshots>>,
    pub hyprpicker: String,
    pub hypr: crate::hypr::Locator,
}

impl Capture for Programs {
    fn screenshot(&self, target: Target) -> BoxFuture<'_, Result<Option<String>, String>> {
        Box::pin(async move {
            let Some(screenshots) = &self.screenshots else {
                return Err("no XDG_RUNTIME_DIR for screenshots".into());
            };
            let path = screenshots.capture_for_app(target).await?;
            Ok(path.as_deref().map(file_uri))
        })
    }

    fn pick_color(&self) -> BoxFuture<'_, Result<Option<Rgb>, String>> {
        Box::pin(async move {
            let mut cmd = tokio::process::Command::new(&self.hyprpicker);
            cmd.args(["--format=rgb", "--no-fancy"])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true);
            crate::screenshot::session_env(&mut cmd, &self.hypr);
            let out = cmd
                .output()
                .await
                .map_err(|e| format!("cannot run {}: {e}", self.hyprpicker))?;
            picked(out.status.code(), &String::from_utf8_lossy(&out.stdout))
                .map_err(|()| format!("hyprpicker failed ({})", out.status))
        })
    }
}

pub struct Interface(pub Arc<dyn Capture>, pub Arc<Callers>);

fn owned(value: Value<'_>) -> OwnedValue {
    // Only a value holding a file descriptor can fail to convert.
    OwnedValue::try_from(value).expect("a value without fds converts")
}

fn sender(header: &Header<'_>) -> Option<String> {
    header.sender().map(|s| s.to_string())
}

#[zbus::interface(name = "org.freedesktop.impl.portal.Screenshot")]
impl Interface {
    async fn screenshot(
        &self,
        handle: OwnedObjectPath,
        app_id: &str,
        _parent_window: &str,
        options: HashMap<String, OwnedValue>,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        self.1.learn(&header, &handle, app_id);
        let capture = self.0.clone();
        let app = app_id.to_owned();
        let work = async move {
            let Some(target) = target(&options) else {
                tracing::warn!("portal: screenshot for {app:?}: a target strata does not offer");
                return Response::Other;
            };
            match capture.screenshot(target).await {
                Ok(Some(uri)) => {
                    let mut results = HashMap::new();
                    results.insert("uri".to_owned(), owned(Value::from(uri)));
                    Response::Success(results)
                }
                Ok(None) => Response::Cancelled,
                Err(err) => {
                    tracing::warn!("portal: screenshot for {app:?}: {err}");
                    Response::Other
                }
            }
        };
        request::run(server, handle, sender(&header), work)
            .await
            .into_reply()
    }

    async fn pick_color(
        &self,
        handle: OwnedObjectPath,
        app_id: &str,
        _parent_window: &str,
        _options: HashMap<String, OwnedValue>,
        #[zbus(object_server)] server: &ObjectServer,
        #[zbus(header)] header: Header<'_>,
    ) -> (u32, HashMap<String, OwnedValue>) {
        self.1.learn(&header, &handle, app_id);
        let capture = self.0.clone();
        let app = app_id.to_owned();
        let work = async move {
            match capture.pick_color().await {
                Ok(Some(rgb)) => {
                    let mut results = HashMap::new();
                    results.insert("color".to_owned(), owned(Value::from(rgb)));
                    Response::Success(results)
                }
                Ok(None) => Response::Cancelled,
                Err(err) => {
                    tracing::warn!("portal: color pick for {app:?}: {err}");
                    Response::Other
                }
            }
        };
        request::run(server, handle, sender(&header), work)
            .await
            .into_reply()
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn available_targets(&self) -> u32 {
        AVAILABLE_TARGETS
    }

    /// Lower case, as the spec names it.
    #[zbus(property(emits_changed_signal = "const"), name = "version")]
    fn version(&self) -> u32 {
        VERSION
    }
}
