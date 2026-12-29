//! What the user attaches to a prompt (#235): a pasted screenshot, or images
//! and files dropped on the agent window.
//!
//! The socket refuses lines over 1 MiB, and a screenshot is often bigger,
//! so the bytes never travel through it. strata-core *stages* each
//! attachment in a private directory (`$XDG_RUNTIME_DIR/strata/attachments`)
//! and clients refer to it by id: `agent.attachment.paste` (the clipboard's
//! image, read with `wl-paste`), `agent.attachment.add` (a file),
//! `agent.attachment.remove`, and `attachments: [id]` on `agent.prompt` and
//! `agent.spawn`. Only the agent host reads the bytes, just before it hands
//! them to the SDK; strata-core gives it the staged file's path.
//!
//! What goes, by kind:
//!
//! - `image`: PNG, JPEG, GIF or WebP, told by its first bytes (never by its
//!   name or a MIME type someone claims), at most [`MAX_IMAGE_BYTES`]. Sent
//!   as an SDK `image` block. One over that (up to [`MAX_SOURCE_BYTES`]) is
//!   staged `oversize` and not sent until the user picks what to do with it
//!   (#267): `agent.attachment.fit` scales it down ([`Stage::fit`]) or makes
//!   it a `file`, sent as its path.
//! - `text`: a UTF-8 file of at most [`MAX_TEXT_BYTES`], copied when it is
//!   attached (what is sent is what was dropped), sent as its contents.
//! - `file`: anything else, sent as its path and size, for the agent to
//!   read (and ask to) as with any file.
//!
//! Each goes after a one-line marker, `<attachment name=".." .../>` (or
//! the contents inside `<attachment ...>`..`</attachment>`), which names it
//! for the agent and lets the transcript reader show it as a chip
//! (`messages::transcript`): an image block alone has no name.
//!
//! The caps are checked when an attachment is made and again when it is
//! sent; the host checks the size and that the path is in the staging
//! directory once more. Staged entries are kept for a day (a prompt the
//! session ended without taking comes back to the reply box with them) and
//! pruned beyond [`MAX_STAGED`] entries or [`MAX_STAGED_BYTES`].

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use strata_ipc::RpcError;

use super::messages::text::cut_text;

/// The most one image may be: 5 MiB once base64-encoded, the API's limit.
pub const MAX_IMAGE_BYTES: u64 = 5 * 1024 * 1024 / 4 * 3;
/// The most an image may be to be staged whole (and scaled down when the
/// user asks): one bigger is only ever sent as its path.
pub const MAX_SOURCE_BYTES: u64 = 50 * 1024 * 1024;
/// The most oversized images waiting for the user's choice may hold in
/// all: they are never pruned for room (only after [`KEEP`]), so another
/// is refused past it.
pub const MAX_WAITING_BYTES: u64 = 150 * 1024 * 1024;
/// The long edge of a scaled-down image: the most the model looks at
/// (it resizes anything bigger itself), so nothing it would see is lost.
pub const SCALED_EDGE: u32 = 1568;
/// The most of an image decoded to scale it: pixels on a side, and bytes.
const MAX_DECODE_SIDE: u32 = 16384;
const MAX_DECODE_ALLOC: u64 = 512 * 1024 * 1024;
/// The quality of a scaled-down image re-encoded as JPEG.
const JPEG_QUALITY: u8 = 85;
/// The most of a text file sent as its contents (as a prompt may be).
pub const MAX_TEXT_BYTES: u64 = 256 * 1024;
/// The most attachments one prompt carries.
pub const MAX_PER_PROMPT: usize = 10;
/// The most staged bytes one prompt carries.
pub const MAX_PROMPT_BYTES: u64 = 20 * 1024 * 1024;
/// The most entries, and bytes, kept staged: the oldest go first.
pub const MAX_STAGED: usize = 50;
pub const MAX_STAGED_BYTES: u64 = 100 * 1024 * 1024;
/// How long a staged entry is kept.
const KEEP: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a new entry is safe from the caps: long enough for the prompt
/// it was attached to to reach the host.
const FRESH: Duration = Duration::from_secs(10 * 60);
/// The longest name kept, in characters.
const MAX_NAME: usize = 200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Image,
    Text,
    #[default]
    File,
}

/// An image's size in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
}

/// What `agent.attachment.fit` makes of an oversized image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fit {
    /// Scaled down to fit the cap: an `image` still.
    Scaled,
    /// Sent as its path: a `file`.
    Path,
}

/// A staged attachment: what `<id>.json` in the staging directory holds,
/// and what clients get.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Staged {
    pub id: String,
    /// Its file name (`Screenshot 14:02.png` for a pasted image), cleaned.
    pub name: String,
    pub kind: Kind,
    /// An image's type (`image/png`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    /// Its size, in bytes.
    pub bytes: u64,
    /// The file it was taken from: what a `file` sends, and the name a
    /// `text` names. `None` for a pasted image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The staged copy, for an `image` (the composer's thumbnail) and a
    /// `text`. Filled in when read, never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    /// An image over [`MAX_IMAGE_BYTES`], waiting for the user to scale it
    /// down or send it as a path: never sent as it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub oversize: bool,
    /// An oversized or scaled image's size in pixels, when it could be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixels: Option<Pixels>,
    /// A scaled-down image's size before it was scaled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scaled_from: Option<Pixels>,
}

/// What a prompt says it carried: the conversation's and the queue's
/// chips. `id` only while it is still staged (so the reply box can take
/// it back); never shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub kind: Kind,
    pub bytes: u64,
    /// An image scaled down to fit (#267).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub scaled: bool,
}

impl From<&Staged> for Sent {
    fn from(s: &Staged) -> Self {
        Sent {
            id: Some(s.id.clone()),
            name: s.name.clone(),
            kind: s.kind,
            bytes: s.bytes,
            scaled: s.scaled_from.is_some(),
        }
    }
}

/// Reads the clipboard. Behind a trait so tests need no compositor.
pub trait Clipboard: Send + Sync {
    /// The types it offers (`image/png`, `text/plain;charset=utf-8`, ...).
    fn types(&self) -> std::io::Result<Vec<String>>;
    /// Its content of type `mime`, stopping after `limit` bytes.
    fn read(&self, mime: &str, limit: u64) -> std::io::Result<Vec<u8>>;
}

/// `wl-paste` (wl-clipboard).
pub struct WlPaste {
    pub program: String,
}

impl WlPaste {
    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.stdin(Stdio::null()).stderr(Stdio::null());
        // A systemd user service may not have the session's display: take
        // the one Wayland socket in the runtime directory.
        if std::env::var_os("WAYLAND_DISPLAY").is_none() {
            if let Some(display) = wayland_display() {
                cmd.env("WAYLAND_DISPLAY", display);
            }
        }
        cmd
    }
}

/// The only `wayland-*` socket in `$XDG_RUNTIME_DIR`, if there is one.
pub fn wayland_display() -> Option<String> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let mut found = std::fs::read_dir(runtime)
        .ok()?
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("wayland-") && !n.ends_with(".lock"));
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

/// How long `wl-paste` may take: a clipboard owner that never answers
/// must not leave Ctrl+V (or a blocking thread) hanging.
pub const CLIPBOARD_TIMEOUT: Duration = Duration::from_secs(2);

/// Runs `cmd`, reading at most `limit` bytes of its output, for at most
/// `timeout`; then it is killed. The output, and whether it succeeded
/// (`false` once killed for the limit).
pub fn run_bounded(
    mut cmd: Command,
    limit: u64,
    timeout: Duration,
) -> std::io::Result<(Vec<u8>, bool)> {
    let mut child = cmd.stdout(Stdio::piped()).spawn()?;
    let out = child.stdout.take();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = match out {
            Some(out) => out.take(limit).read_to_end(&mut bytes).map(|_| bytes),
            None => Ok(bytes),
        };
        let _ = tx.send(read);
    });
    let deadline = std::time::Instant::now() + timeout;
    let Ok(read) = rx.recv_timeout(timeout) else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "the clipboard did not answer in time",
        ));
    };
    let bytes = read?;
    // It closed its output: let it exit, until the deadline. Over the
    // limit, it may still be writing and need not finish.
    let mut status = None;
    if (bytes.len() as u64) < limit {
        while std::time::Instant::now() < deadline {
            if let Some(done) = child.try_wait()? {
                status = Some(done);
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    Ok((bytes, status.is_some_and(|s| s.success())))
}

impl Clipboard for WlPaste {
    fn types(&self) -> std::io::Result<Vec<String>> {
        let mut cmd = self.command();
        cmd.arg("--list-types");
        let (out, ok) = run_bounded(cmd, 64 * 1024, CLIPBOARD_TIMEOUT)?;
        // Nothing on the clipboard: wl-paste fails, which is no error here.
        if !ok {
            return Ok(Vec::new());
        }
        Ok(String::from_utf8_lossy(&out)
            .lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .collect())
    }

    fn read(&self, mime: &str, limit: u64) -> std::io::Result<Vec<u8>> {
        let mut cmd = self.command();
        cmd.args(["--no-newline", "--type", mime]);
        run_bounded(cmd, limit, CLIPBOARD_TIMEOUT).map(|(bytes, _)| bytes)
    }
}

/// The staging directory and the clipboard.
pub struct Stage {
    dir: PathBuf,
    clipboard: Box<dyn Clipboard>,
    /// Held while entries are written, pruned or removed: a prune must
    /// never see an entry half-written (its data before its record) and
    /// take it for a stray.
    lock: std::sync::Mutex<()>,
    /// Held while an image is scaled down: one at a time, since decoding
    /// a large one takes hundreds of MiB.
    scaling: std::sync::Mutex<()>,
}

/// An image's type, from its first bytes.
pub fn sniff_image(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if head.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// The image types sent as images.
const IMAGE_TYPES: [&str; 4] = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/// An image's record: `oversize`, with its size in pixels, when it is over
/// the cap.
fn image_staged(
    id: String,
    name: String,
    media_type: &str,
    data: &[u8],
    path: Option<String>,
) -> Staged {
    let oversize = data.len() as u64 > MAX_IMAGE_BYTES;
    Staged {
        id,
        name,
        kind: Kind::Image,
        media_type: Some(media_type.into()),
        bytes: data.len() as u64,
        path,
        oversize,
        pixels: if oversize { pixels_of(data) } else { None },
        ..Staged::default()
    }
}

fn extension(media_type: &str) -> &'static str {
    match media_type {
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        _ => "png",
    }
}

/// A name as it is shown and sent: one line, no control characters, cut.
pub fn clean_name(raw: &str) -> String {
    let one: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let (name, _) = cut_text(one.trim(), MAX_NAME);
    if name.is_empty() {
        "attachment".into()
    } else {
        name
    }
}

/// A human size: `1.8 MB`, `20 KB`, `512 B`.
pub fn human_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{} KiB", bytes.div_ceil(1024))
    } else {
        format!("{bytes} B")
    }
}

fn too_big(name: &str) -> RpcError {
    RpcError::invalid_params(format!(
        "{name} is over {}: scale it down, send it as a path, or remove it",
        human_size(MAX_IMAGE_BYTES)
    ))
}

/// An image's size in pixels, from its header; `None` when it cannot be
/// read.
/// As it is shown: a photo turned by its EXIF orientation has its width
/// and height swapped.
fn pixels_of(data: &[u8]) -> Option<Pixels> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let (width, height) = decoder.dimensions();
    let turned = matches!(
        decoder
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms),
        image::metadata::Orientation::Rotate90
            | image::metadata::Orientation::Rotate270
            | image::metadata::Orientation::Rotate90FlipH
            | image::metadata::Orientation::Rotate270FlipH
    );
    Some(if turned {
        Pixels {
            width: height,
            height: width,
        }
    } else {
        Pixels { width, height }
    })
}

/// An image scaled down to fit: its long edge at most [`SCALED_EDGE`],
/// PNG kept PNG (and a GIF made a PNG of its first frame), JPEG and WebP
/// made JPEG; JPEG all the same if it is still over the cap. Its bytes,
/// type and size. Decoding is bounded ([`MAX_DECODE_SIDE`],
/// [`MAX_DECODE_ALLOC`]).
pub fn scale_down(
    data: &[u8],
    media_type: &str,
) -> Result<(Vec<u8>, &'static str, Pixels), String> {
    use image::{codecs::jpeg::JpegEncoder, imageops::FilterType, ImageFormat};
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODE_SIDE);
    limits.max_image_height = Some(MAX_DECODE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);
    reader.limits(limits);
    // Turned as its EXIF orientation says (a phone's portrait photo), since
    // the copy keeps no EXIF.
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = image::ImageDecoder::orientation(&mut decoder)
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    let img = if img.width() > SCALED_EDGE || img.height() > SCALED_EDGE {
        img.resize(SCALED_EDGE, SCALED_EDGE, FilterType::Lanczos3)
    } else {
        img
    };
    let pixels = Pixels {
        width: img.width(),
        height: img.height(),
    };
    let jpeg = |img: &image::DynamicImage| -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        // No alpha in a JPEG: what is clear goes white, not black.
        let rgba = img.to_rgba8();
        let mut rgb = image::RgbImage::new(rgba.width(), rgba.height());
        for (to, from) in rgb.pixels_mut().zip(rgba.pixels()) {
            let a = u16::from(from[3]);
            for c in 0..3 {
                to[c] = ((u16::from(from[c]) * a + 255 * (255 - a)) / 255) as u8;
            }
        }
        JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
            .encode_image(&rgb)
            .map_err(|e| e.to_string())?;
        Ok(out)
    };
    let (out, media) = match media_type {
        "image/png" | "image/gif" => {
            let mut out = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut out), ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            (out, "image/png")
        }
        _ => (jpeg(&img)?, "image/jpeg"),
    };
    if out.len() as u64 <= MAX_IMAGE_BYTES {
        return Ok((out, media, pixels));
    }
    let out = jpeg(&img)?;
    if out.len() as u64 > MAX_IMAGE_BYTES {
        return Err(format!(
            "it is still over {} scaled down",
            human_size(MAX_IMAGE_BYTES)
        ));
    }
    Ok((out, "image/jpeg", pixels))
}

fn io_err(what: &str, err: std::io::Error) -> RpcError {
    RpcError::internal(format!("{what}: {err}"))
}

/// Whether `id` could be one of ours (and so names nothing outside the
/// directory).
fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn new_id() -> Result<String, RpcError> {
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| RpcError::internal(format!("no randomness for an attachment id: {e}")))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Stage {
    pub fn new(dir: PathBuf, clipboard: Box<dyn Clipboard>) -> Self {
        Self {
            dir,
            clipboard,
            lock: std::sync::Mutex::new(()),
            scaling: std::sync::Mutex::new(()),
        }
    }

    /// `$XDG_RUNTIME_DIR/strata/attachments`, or on macOS `attachments` in
    /// [`strata_ipc::data_dir`]. The agent host reads from the same place
    /// (sidecar/strata_sidecar/attachments.py).
    pub fn default_dir() -> Option<PathBuf> {
        if cfg!(target_os = "macos") {
            return strata_ipc::data_dir().map(|d| d.join("attachments"));
        }
        std::env::var_os("XDG_RUNTIME_DIR")
            .map(|d| PathBuf::from(d).join("strata").join("attachments"))
    }

    #[cfg(test)]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn data_path(&self, id: &str) -> PathBuf {
        self.dir.join(id)
    }

    fn meta_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// Where a pasted image sent as its path is: its data, named with its
    /// type's extension so the agent's tools open it as an image.
    fn named_path(&self, id: &str, media_type: &str) -> PathBuf {
        self.dir.join(format!("{id}.{}", extension(media_type)))
    }

    fn ensure_dir(&self) -> Result<(), RpcError> {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)
            .map_err(|e| io_err("cannot make the attachments directory", e))?;
        // One made before by something else: ours alone, all the same.
        let _ = std::fs::set_permissions(&self.dir, std::fs::Permissions::from_mode(0o700));
        Ok(())
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Stages `data` (if any) and its record. Prunes first.
    fn save(&self, mut staged: Staged, data: Option<&[u8]>) -> Result<Staged, RpcError> {
        self.ensure_dir()?;
        let _held = self.locked();
        self.prune_locked(SystemTime::now());
        if staged.oversize && self.waiting_bytes() + staged.bytes > MAX_WAITING_BYTES {
            return Err(RpcError::invalid_params(format!(
                "{} is over {} and other large images are waiting: scale them down, send them as paths, or remove them first",
                staged.name,
                human_size(MAX_IMAGE_BYTES)
            )));
        }
        if let Some(data) = data {
            std::fs::write(self.data_path(&staged.id), data)
                .map_err(|e| io_err("cannot stage the attachment", e))?;
        }
        let record = serde_json::to_vec(&staged).map_err(|e| RpcError::internal(e.to_string()))?;
        std::fs::write(self.meta_path(&staged.id), record)
            .map_err(|e| io_err("cannot stage the attachment", e))?;
        if data.is_some() {
            staged.preview = Some(self.data_path(&staged.id).to_string_lossy().into_owned());
        }
        Ok(staged)
    }

    /// The clipboard's image, staged; `None` when the clipboard offers text
    /// (the reply box pastes that) or no image.
    pub fn paste(&self) -> Result<Option<Staged>, RpcError> {
        let types = self
            .clipboard
            .types()
            .map_err(|e| io_err("cannot read the clipboard", e))?;
        let text = types
            .iter()
            .any(|t| t.starts_with("text/plain") || t == "UTF8_STRING" || t == "STRING");
        if text {
            return Ok(None);
        }
        let Some(mime) = IMAGE_TYPES
            .into_iter()
            .find(|m| types.iter().any(|t| t == m))
        else {
            return Ok(None);
        };
        let data = self
            .clipboard
            .read(mime, MAX_SOURCE_BYTES + 1)
            .map_err(|e| io_err("cannot read the clipboard", e))?;
        let Some(media_type) = sniff_image(&data) else {
            return Err(RpcError::invalid_params(
                "the clipboard's image is not a PNG, JPEG, GIF or WebP",
            ));
        };
        let name = format!("Pasted image.{}", extension(media_type));
        if data.len() as u64 > MAX_SOURCE_BYTES {
            return Err(RpcError::invalid_params(format!(
                "{name} is over {}: images that big are not attached",
                human_size(MAX_SOURCE_BYTES)
            )));
        }
        let staged = image_staged(new_id()?, name, media_type, &data, None);
        self.save(staged, Some(&data)).map(Some)
    }

    /// A dropped file, staged: an image, a small text file's contents, or
    /// just its path.
    pub fn add(&self, path: &str) -> Result<Staged, RpcError> {
        if !path.starts_with('/') {
            return Err(RpcError::invalid_params(format!(
                "{path} is not an absolute path"
            )));
        }
        let meta = std::fs::metadata(path)
            .map_err(|e| RpcError::invalid_params(format!("cannot attach {path}: {e}")))?;
        if !meta.is_file() {
            return Err(RpcError::invalid_params(format!(
                "{path} is not a file: only files can be attached"
            )));
        }
        let name = clean_name(
            Path::new(path)
                .file_name()
                .map(|n| n.to_string_lossy())
                .as_deref()
                .unwrap_or(path),
        );
        let size = meta.len();
        let mut file = std::fs::File::open(path)
            .map_err(|e| RpcError::invalid_params(format!("cannot attach {path}: {e}")))?;
        let read_err =
            |e: std::io::Error| RpcError::invalid_params(format!("cannot read {path}: {e}"));
        let mut data = Vec::new();
        (&mut file)
            .take(12)
            .read_to_end(&mut data)
            .map_err(read_err)?;
        // As much as could be staged, and one byte more to tell it is over:
        // an image whole (to scale it down if it is over the cap), anything
        // else as much as a text file may be.
        let limit = if sniff_image(&data).is_some() {
            MAX_SOURCE_BYTES
        } else {
            MAX_TEXT_BYTES
        } + 1;
        (&mut file)
            .take(limit.saturating_sub(data.len() as u64))
            .read_to_end(&mut data)
            .map_err(read_err)?;
        let id = new_id()?;
        let owned = Some(path.to_owned());
        if let Some(media_type) = sniff_image(&data) {
            if data.len() as u64 <= MAX_SOURCE_BYTES {
                let staged = image_staged(id, name, media_type, &data, owned);
                return self.save(staged, Some(&data));
            }
            // Too big even to scale: only its path goes.
            let staged = Staged {
                id,
                name,
                kind: Kind::File,
                bytes: size,
                path: owned,
                ..Staged::default()
            };
            return self.save(staged, None);
        }
        let text = data.len() as u64 <= MAX_TEXT_BYTES
            && !data.contains(&0)
            && std::str::from_utf8(&data).is_ok();
        if text {
            let staged = Staged {
                id,
                name,
                kind: Kind::Text,
                bytes: data.len() as u64,
                path: owned,
                ..Staged::default()
            };
            return self.save(staged, Some(&data));
        }
        let staged = Staged {
            id,
            name,
            kind: Kind::File,
            bytes: size,
            path: owned,
            ..Staged::default()
        };
        self.save(staged, None)
    }

    /// What the user picked for the oversized image `id`: scaled down to
    /// fit, or sent as its path (a dropped image's own; a pasted one's
    /// staged copy, named with its extension). The replacement, under the
    /// same id.
    pub fn fit(&self, id: &str, how: Fit) -> Result<Staged, RpcError> {
        let gone = || RpcError::invalid_params(format!("attachment {id} is gone: attach it again"));
        let not_oversize =
            || RpcError::invalid_params(format!("attachment {id} is not an image over the cap"));
        let staged = self.get(id).ok_or_else(gone)?;
        if !staged.oversize {
            return Err(not_oversize());
        }
        let media_type = staged
            .media_type
            .clone()
            .unwrap_or_else(|| "image/png".into());
        let mut fitted = Staged {
            oversize: false,
            preview: None,
            ..staged.clone()
        };
        let _scaling =
            (how == Fit::Scaled).then(|| self.scaling.lock().unwrap_or_else(|e| e.into_inner()));
        let data = match how {
            Fit::Scaled => {
                let source = std::fs::read(self.data_path(id))
                    .map_err(|e| io_err("cannot read the attachment", e))?;
                let (data, media, pixels) = scale_down(&source, &media_type).map_err(|e| {
                    RpcError::invalid_params(format!("{} cannot be scaled down: {e}", staged.name))
                })?;
                fitted.media_type = Some(media.into());
                fitted.bytes = data.len() as u64;
                fitted.scaled_from = staged.pixels.or_else(|| pixels_of(&source));
                fitted.pixels = Some(pixels);
                if media != media_type && staged.path.is_none() {
                    fitted.name = format!("Pasted image.{}", extension(media));
                }
                Some(data)
            }
            Fit::Path => {
                fitted.kind = Kind::File;
                fitted.media_type = None;
                fitted.pixels = None;
                None
            }
        };
        let _held = self.locked();
        // Removed, pruned or fitted while it was being scaled.
        match self.get(id) {
            None => return Err(gone()),
            Some(s) if s != staged => return Err(not_oversize()),
            Some(_) => {}
        }
        let named = self.named_path(id, &media_type);
        if data.is_none() && staged.path.is_none() {
            // A pasted image: its staged copy, where the agent can open it.
            fitted.path = Some(named.to_string_lossy().into_owned());
        }
        // Both written aside first (what can fail for want of room), then
        // swapped in by renames: a failure leaves the entry as it was.
        let record = serde_json::to_vec(&fitted).map_err(|e| RpcError::internal(e.to_string()))?;
        let data_tmp = self.dir.join(format!("{id}.data.tmp"));
        let meta_tmp = self.dir.join(format!("{id}.json.tmp"));
        let written = (|| {
            if let Some(data) = &data {
                std::fs::write(&data_tmp, data)?;
            }
            std::fs::write(&meta_tmp, &record)
        })();
        if let Err(e) = written {
            let _ = std::fs::remove_file(&data_tmp);
            let _ = std::fs::remove_file(&meta_tmp);
            return Err(io_err("cannot stage the attachment", e));
        }
        let swapped = (|| {
            match (&data, &staged.path) {
                (Some(_), _) => std::fs::rename(&data_tmp, self.data_path(id))?,
                (None, None) => std::fs::rename(self.data_path(id), &named)?,
                (None, Some(_)) => {}
            }
            std::fs::rename(&meta_tmp, self.meta_path(id))
        })();
        if let Err(e) = swapped {
            let _ = std::fs::remove_file(&data_tmp);
            let _ = std::fs::remove_file(&meta_tmp);
            return Err(io_err("cannot stage the attachment", e));
        }
        if data.is_none() && staged.path.is_some() {
            // The user's own file is what goes: the staged copy is not needed.
            let _ = std::fs::remove_file(self.data_path(id));
        }
        if data.is_some() {
            fitted.preview = Some(self.data_path(id).to_string_lossy().into_owned());
        }
        Ok(fitted)
    }

    /// What the oversized images waiting for a choice hold, in bytes.
    /// Called with the lock held.
    fn waiting_bytes(&self) -> u64 {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return 0;
        };
        entries
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let id = name.strip_suffix(".json").filter(|id| valid_id(id))?;
                self.get(id).filter(|s| s.oversize).map(|s| s.bytes)
            })
            .sum()
    }

    /// Unstages `id`. One already gone is no error.
    pub fn remove(&self, id: &str) -> Result<(), RpcError> {
        if !valid_id(id) {
            return Err(RpcError::invalid_params(format!(
                "{id} is not an attachment"
            )));
        }
        let _held = self.locked();
        self.remove_files(id);
        Ok(())
    }

    fn remove_files(&self, id: &str) {
        let _ = std::fs::remove_file(self.data_path(id));
        for media_type in IMAGE_TYPES {
            let _ = std::fs::remove_file(self.named_path(id, media_type));
        }
        let _ = std::fs::remove_file(self.meta_path(id));
    }

    /// The staged attachment `id`, or `None` once it is gone (pruned, or
    /// its staged copy lost).
    pub fn get(&self, id: &str) -> Option<Staged> {
        if !valid_id(id) {
            return None;
        }
        let record = std::fs::read(self.meta_path(id)).ok()?;
        let mut staged: Staged = serde_json::from_slice(&record).ok()?;
        if staged.id != id {
            return None;
        }
        if staged.kind != Kind::File {
            let data = self.data_path(id);
            let len = std::fs::metadata(&data).ok()?.len();
            if len != staged.bytes {
                return None;
            }
            staged.preview = Some(data.to_string_lossy().into_owned());
        }
        Some(staged)
    }

    /// The attachments `ids` names, for a prompt: each staged still, none
    /// twice, within the per-prompt caps.
    pub fn resolve(&self, ids: &[String]) -> Result<Vec<Staged>, RpcError> {
        if ids.len() > MAX_PER_PROMPT {
            return Err(RpcError::invalid_params(format!(
                "too many attachments (at most {MAX_PER_PROMPT})"
            )));
        }
        let mut out: Vec<Staged> = Vec::new();
        let mut total = 0u64;
        for id in ids {
            if out.iter().any(|s| &s.id == id) {
                continue;
            }
            let staged = self.get(id).ok_or_else(|| {
                RpcError::invalid_params(format!("attachment {id} is gone: attach it again"))
            })?;
            // Caps as when it was made, in case they changed since.
            if staged.kind == Kind::Image && (staged.oversize || staged.bytes > MAX_IMAGE_BYTES) {
                return Err(too_big(&staged.name));
            }
            if staged.kind == Kind::Text && staged.bytes > MAX_TEXT_BYTES {
                return Err(RpcError::invalid_params(format!(
                    "{} is over {}",
                    staged.name,
                    human_size(MAX_TEXT_BYTES)
                )));
            }
            if staged.kind != Kind::File {
                total += staged.bytes;
            }
            out.push(staged);
        }
        if total > MAX_PROMPT_BYTES {
            return Err(RpcError::invalid_params(format!(
                "the attachments are over {} in all",
                human_size(MAX_PROMPT_BYTES)
            )));
        }
        Ok(out)
    }

    /// The prompt's attachments as content blocks for the host, each after
    /// its marker; the host puts the prompt's text before them. Nothing
    /// staged is read here, so the line to the host stays small whatever
    /// is attached: an image is its staged file (`path`), which the host
    /// reads into `source`; a text file is its staged copy (`text_file`:
    /// `path` and the marker's opening, `open`), which the host reads into
    /// a text block.
    pub fn blocks(&self, staged: &[Staged]) -> Value {
        let mut blocks = Vec::new();
        for s in staged {
            let path = self.data_path(&s.id).to_string_lossy().into_owned();
            match s.kind {
                Kind::Image => {
                    let media_type = s.media_type.as_deref().unwrap_or("image/png");
                    blocks.push(json!({"type": "text", "text": marker(s, None)}));
                    blocks.push(json!({"type": "image", "path": path, "media_type": media_type}));
                }
                Kind::Text => {
                    blocks.push(json!({"type": "text_file", "path": path, "open": open_tag(s)}));
                }
                Kind::File => {
                    blocks.push(json!({"type": "text", "text": marker(s, None)}));
                }
            }
        }
        Value::Array(blocks)
    }

    /// Removes entries past [`KEEP`], records without their data, stray
    /// files, and the oldest beyond [`MAX_STAGED`] or [`MAX_STAGED_BYTES`]
    /// (but none made in the last [`FRESH`], which a prompt on its way may
    /// still need).
    pub fn prune(&self, now: SystemTime) {
        let _held = self.locked();
        self.prune_locked(now);
    }

    fn prune_locked(&self, now: SystemTime) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut kept: Vec<(SystemTime, String, u64)> = Vec::new();
        let mut names = Vec::new();
        for e in entries.flatten() {
            if let Ok(name) = e.file_name().into_string() {
                names.push(name);
            }
        }
        for name in &names {
            let Some(id) = name.strip_suffix(".json").filter(|id| valid_id(id)) else {
                // A data file is kept with its record (a pasted image sent
                // as its path, with its extension); anything else goes.
                let stem = match name.split_once('.') {
                    Some((stem, ext)) if IMAGE_TYPES.iter().any(|t| extension(t) == ext) => stem,
                    _ => name,
                };
                if !(valid_id(stem) && names.contains(&format!("{stem}.json"))) {
                    let _ = std::fs::remove_file(self.dir.join(name));
                }
                continue;
            };
            let at = std::fs::metadata(self.meta_path(id))
                .and_then(|m| m.modified())
                .unwrap_or(now);
            let old = now.duration_since(at).unwrap_or_default() > KEEP;
            match self.get(id) {
                // Waiting for the user's choice: never pruned for room
                // (bounded by MAX_WAITING_BYTES instead).
                Some(s) if !old && s.oversize => {}
                Some(s) if !old => {
                    // What it holds here: nothing for a file sent as the
                    // user's own path.
                    let bytes = match (s.kind, &s.path) {
                        (Kind::File, Some(p)) if !p.starts_with(&*self.dir.to_string_lossy()) => 0,
                        (Kind::File, _) => s
                            .path
                            .as_deref()
                            .and_then(|p| std::fs::metadata(p).ok())
                            .map_or(0, |m| m.len()),
                        _ => s.bytes,
                    };
                    kept.push((at, id.to_owned(), bytes));
                }
                _ => self.remove_files(id),
            }
        }
        kept.sort();
        let mut total: u64 = kept.iter().map(|k| k.2).sum();
        let mut count = kept.len();
        for (at, id, bytes) in kept {
            if count < MAX_STAGED && total <= MAX_STAGED_BYTES {
                break;
            }
            if now.duration_since(at).unwrap_or_default() < FRESH {
                continue;
            }
            self.remove_files(&id);
            count -= 1;
            total -= bytes;
        }
    }
}

/// Escapes an attribute value or element text.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' | '\r' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// An attachment's marker: `<attachment name=".." .../>`, or its contents
/// inside `<attachment ...>`..`</attachment>`.
pub fn marker(s: &Staged, contents: Option<&str>) -> String {
    let open = attributes(s);
    match contents {
        // The contents as they are: the agent reads the file, not markup.
        Some(c) => format!("{open}>\n{c}\n</attachment>"),
        None => format!("{open}/>"),
    }
}

/// A text file's marker up to its contents: `<attachment ...>`.
pub fn open_tag(s: &Staged) -> String {
    format!("{}>", attributes(s))
}

/// `<attachment name=".." ...`, without its end.
fn attributes(s: &Staged) -> String {
    let mut open = format!("<attachment name=\"{}\"", escape(&s.name));
    if let Some(t) = &s.media_type {
        open.push_str(&format!(" type=\"{}\"", escape(t)));
    }
    if s.kind != Kind::Image {
        if let Some(p) = &s.path {
            open.push_str(&format!(" path=\"{}\"", escape(p)));
        }
    }
    open.push_str(&format!(" bytes=\"{}\"", s.bytes));
    if let Some(from) = s.scaled_from {
        open.push_str(&format!(" scaled-from=\"{}x{}\"", from.width, from.height));
    }
    open
}

/// What a text block that starts with a marker says was attached, or
/// `None` for any other text. Read from transcripts, so never trusted:
/// only its name, kind and size are taken, and shown as plain text.
pub fn parse_marker(text: &str) -> Option<Sent> {
    let t = text.trim_start();
    let rest = t.strip_prefix("<attachment ")?;
    let end = rest.find('>')?;
    let self_closing = rest[..end].ends_with('/');
    let attrs = rest[..end].trim_end_matches('/');
    let attr = |name: &str| {
        let key = format!("{name}=\"");
        let at = attrs.find(&key)? + key.len();
        let len = attrs[at..].find('"')?;
        Some(unescape(&attrs[at..at + len]))
    };
    let name = clean_name(&attr("name")?);
    let bytes = attr("bytes").and_then(|b| b.parse().ok()).unwrap_or(0);
    let kind = if attr("type").is_some_and(|t| t.starts_with("image/")) {
        Kind::Image
    } else if self_closing {
        Kind::File
    } else {
        Kind::Text
    };
    Some(Sent {
        id: None,
        name,
        kind,
        bytes,
        scaled: kind == Kind::Image && attr("scaled-from").is_some(),
    })
}

/// An image block with no marker before it (sent by something else): a
/// chip named for its type.
pub fn unnamed_image(block: &Value) -> Sent {
    let media = block
        .get("source")
        .and_then(|s| s.get("media_type"))
        .and_then(Value::as_str)
        .and_then(|m| m.strip_prefix("image/"))
        .map(|m| m.to_ascii_uppercase())
        .filter(|m| m.len() <= 8 && m.chars().all(|c| c.is_ascii_alphanumeric()));
    let bytes = block
        .get("source")
        .and_then(|s| s.get("data"))
        .and_then(Value::as_str)
        .map(|d| d.len() as u64 / 4 * 3)
        .unwrap_or(0);
    Sent {
        id: None,
        name: match media {
            Some(m) => format!("image · {m}"),
            None => "image".into(),
        },
        kind: Kind::Image,
        bytes,
        scaled: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct FakeClipboard {
        types: Vec<String>,
        data: Vec<u8>,
        asked: Mutex<Vec<(String, u64)>>,
    }

    impl Clipboard for FakeClipboard {
        fn types(&self) -> std::io::Result<Vec<String>> {
            Ok(self.types.clone())
        }
        fn read(&self, mime: &str, limit: u64) -> std::io::Result<Vec<u8>> {
            self.asked.lock().unwrap().push((mime.into(), limit));
            Ok(self.data.iter().copied().take(limit as usize).collect())
        }
    }

    fn png(len: usize) -> Vec<u8> {
        let mut d = b"\x89PNG\r\n\x1a\n".to_vec();
        d.resize(len, 7);
        d
    }

    fn make(types: &[&str], data: Vec<u8>) -> (tempfile::TempDir, Stage) {
        let dir = tempfile::tempdir().unwrap();
        let clip = FakeClipboard {
            types: types.iter().map(|t| t.to_string()).collect(),
            data,
            asked: Mutex::new(Vec::new()),
        };
        let stage = Stage::new(dir.path().join("attachments"), Box::new(clip));
        (dir, stage)
    }

    #[test]
    fn a_clipboard_that_never_answers_times_out() {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 5"]);
        let started = std::time::Instant::now();
        let err = run_bounded(cmd, 10, Duration::from_millis(200)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(3));
        // One that answers: its output, cut at the limit.
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "printf 'image/png\\ntext/plain\\n'"]);
        let (out, ok) = run_bounded(cmd, 1024, Duration::from_secs(5)).unwrap();
        assert_eq!(
            (out.as_slice(), ok),
            (&b"image/png\ntext/plain\n"[..], true)
        );
        let mut cmd = Command::new("sh");
        cmd.args(["-c", "yes"]);
        let (out, _) = run_bounded(cmd, 100, Duration::from_secs(5)).unwrap();
        assert_eq!(out.len(), 100);
    }

    #[test]
    fn sniffs_images_by_their_bytes() {
        assert_eq!(sniff_image(&png(16)), Some("image/png"));
        assert_eq!(sniff_image(b"\xff\xd8\xff\xe0...."), Some("image/jpeg"));
        assert_eq!(sniff_image(b"GIF89a......"), Some("image/gif"));
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WAVEfmt "), None);
        assert_eq!(sniff_image(b"<svg xmlns="), None);
        assert_eq!(sniff_image(b""), None);
    }

    #[test]
    fn pastes_an_image_and_stages_it_privately() {
        let (_d, stage) = make(&["image/png", "image/bmp"], png(1000));
        let staged = stage.paste().unwrap().unwrap();
        assert_eq!(staged.kind, Kind::Image);
        assert_eq!(staged.media_type.as_deref(), Some("image/png"));
        assert_eq!(staged.bytes, 1000);
        assert_eq!(staged.name, "Pasted image.png");
        let preview = staged.preview.clone().unwrap();
        assert_eq!(std::fs::read(&preview).unwrap(), png(1000));
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(stage.dir()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert_eq!(stage.get(&staged.id), Some(staged));
    }

    #[test]
    fn paste_leaves_text_to_the_reply_box() {
        let (_d, stage) = make(&["text/plain;charset=utf-8", "image/png"], png(100));
        assert_eq!(stage.paste().unwrap(), None);
        let (_d, stage) = make(&[], Vec::new());
        assert_eq!(stage.paste().unwrap(), None);
    }

    #[test]
    fn paste_stages_an_image_over_the_cap_to_ask_about_it() {
        let (_d, stage) = make(&["image/png"], png(MAX_IMAGE_BYTES as usize + 500));
        let a = stage.paste().unwrap().unwrap();
        assert!(a.oversize);
        assert_eq!(a.kind, Kind::Image);
        // Not sent as it is.
        let err = stage.resolve(std::slice::from_ref(&a.id)).unwrap_err();
        assert!(err.message.contains("scale it down"), "{}", err.message);
    }

    #[test]
    fn paste_refuses_an_image_too_big_to_stage_without_reading_all_of_it() {
        let (_d, stage) = make(&["image/png"], png(MAX_SOURCE_BYTES as usize + 500));
        let err = stage.paste().unwrap_err();
        assert!(err.message.contains("not attached"), "{}", err.message);
        assert!(
            std::fs::read_dir(stage.dir())
                .map(|d| d.count())
                .unwrap_or(0)
                == 0
        );
    }

    #[test]
    fn paste_refuses_what_only_claims_to_be_an_image() {
        let (_d, stage) = make(&["image/png"], b"<svg/>".to_vec());
        assert!(stage.paste().is_err());
    }

    #[test]
    fn adds_files_by_what_they_are() {
        let (d, stage) = make(&[], Vec::new());
        let img = d.path().join("shot.png");
        std::fs::write(&img, png(64)).unwrap();
        let log = d.path().join("build.log");
        std::fs::write(&log, "error: it broke\n").unwrap();
        let bin = d.path().join("dump.bin");
        std::fs::write(&bin, [0u8, 1, 2, 3]).unwrap();
        let big = d.path().join("big.txt");
        std::fs::write(&big, "a".repeat(MAX_TEXT_BYTES as usize + 1)).unwrap();

        let a = stage.add(img.to_str().unwrap()).unwrap();
        assert_eq!(
            (a.kind, a.name.as_str(), a.bytes),
            (Kind::Image, "shot.png", 64)
        );
        let b = stage.add(log.to_str().unwrap()).unwrap();
        assert_eq!((b.kind, b.bytes), (Kind::Text, 16));
        let c = stage.add(bin.to_str().unwrap()).unwrap();
        assert_eq!((c.kind, c.bytes), (Kind::File, 4));
        assert!(c.preview.is_none());
        let e = stage.add(big.to_str().unwrap()).unwrap();
        assert_eq!(e.kind, Kind::File);

        assert!(stage.add("relative.txt").is_err());
        assert!(stage.add(d.path().to_str().unwrap()).is_err());
        assert!(stage.add("/no/such/file").is_err());
    }

    /// A PNG of noise (which hardly compresses), `width` by `height`.
    fn noise_png(width: u32, height: u32) -> Vec<u8> {
        let mut seed = 0x2545_f491u32;
        let img = image::RgbaImage::from_fn(width, height, |_, _| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            image::Rgba(seed.to_le_bytes())
        });
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[test]
    fn a_dropped_image_over_the_cap_waits_and_scales_down() {
        let (d, stage) = make(&[], Vec::new());
        let img = d.path().join("wide.png");
        let data = noise_png(4000, 300);
        assert!(data.len() as u64 > MAX_IMAGE_BYTES);
        std::fs::write(&img, &data).unwrap();
        let a = stage.add(img.to_str().unwrap()).unwrap();
        assert!(a.oversize);
        assert_eq!(
            a.pixels,
            Some(Pixels {
                width: 4000,
                height: 300
            })
        );
        assert!(stage.resolve(std::slice::from_ref(&a.id)).is_err());

        let b = stage.fit(&a.id, Fit::Scaled).unwrap();
        assert_eq!(
            (b.id.as_str(), b.kind, b.oversize),
            (a.id.as_str(), Kind::Image, false)
        );
        assert_eq!(b.media_type.as_deref(), Some("image/png"));
        assert_eq!(
            b.pixels,
            Some(Pixels {
                width: SCALED_EDGE,
                height: 118
            })
        );
        assert_eq!(b.scaled_from, a.pixels);
        assert!(b.bytes <= MAX_IMAGE_BYTES);
        let staged = std::fs::read(b.preview.as_deref().unwrap()).unwrap();
        assert_eq!(staged.len() as u64, b.bytes);
        assert_eq!(sniff_image(&staged), Some("image/png"));

        let got = stage.resolve(std::slice::from_ref(&a.id)).unwrap();
        assert_eq!(got, vec![b.clone()]);
        let m = marker(&b, None);
        assert!(m.contains("scaled-from=\"4000x300\""), "{m}");
        assert!(parse_marker(&m).unwrap().scaled);
        assert!(Sent::from(&b).scaled);
        // Only once.
        assert!(stage.fit(&a.id, Fit::Scaled).is_err());
        assert!(stage.fit(&a.id, Fit::Path).is_err());
    }

    #[test]
    fn a_scaled_image_still_over_the_cap_goes_as_jpeg() {
        let (d, stage) = make(&[], Vec::new());
        let img = d.path().join("noise.png");
        // Small enough not to resize; as a PNG, still too big.
        std::fs::write(&img, noise_png(1100, 1100)).unwrap();
        let a = stage.add(img.to_str().unwrap()).unwrap();
        assert!(a.oversize);
        let b = stage.fit(&a.id, Fit::Scaled).unwrap();
        assert_eq!(b.media_type.as_deref(), Some("image/jpeg"));
        assert_eq!(
            b.pixels,
            Some(Pixels {
                width: 1100,
                height: 1100
            })
        );
        assert!(b.bytes <= MAX_IMAGE_BYTES);
        // A dropped file keeps its own name.
        assert_eq!(b.name, "noise.png");
    }

    #[test]
    fn an_oversized_image_can_go_as_its_path() {
        let (d, stage) = make(&["image/png"], png(MAX_IMAGE_BYTES as usize + 500));
        // Dropped: its own path, and the staged copy goes.
        let img = d.path().join("huge.png");
        std::fs::write(&img, png(MAX_IMAGE_BYTES as usize + 1)).unwrap();
        let a = stage.add(img.to_str().unwrap()).unwrap();
        let b = stage.fit(&a.id, Fit::Path).unwrap();
        assert_eq!((b.kind, b.media_type.as_deref()), (Kind::File, None));
        assert_eq!(b.path.as_deref(), img.to_str());
        assert!(!stage.dir().join(&a.id).exists());
        assert_eq!(
            stage.resolve(std::slice::from_ref(&a.id)).unwrap(),
            vec![b.clone()]
        );
        assert_eq!(parse_marker(&marker(&b, None)).unwrap().kind, Kind::File);

        // Pasted: its staged copy, named so it opens as an image, kept
        // when pruned and removed with it.
        let p = stage.paste().unwrap().unwrap();
        // Not a real PNG: it cannot be scaled, but can go as its path.
        assert!(stage.fit(&p.id, Fit::Scaled).is_err());
        let q = stage.fit(&p.id, Fit::Path).unwrap();
        let named = stage.dir().join(format!("{}.png", p.id));
        assert_eq!(q.path.as_deref(), named.to_str());
        assert!(named.exists());
        stage.prune(SystemTime::now());
        assert!(named.exists());
        assert!(stage.get(&p.id).is_some());
        stage.remove(&p.id).unwrap();
        assert!(!named.exists());

        assert!(stage.fit(&"0".repeat(32), Fit::Path).is_err());
        // Only an oversized image.
        let small = d.path().join("small.png");
        std::fs::write(&small, png(64)).unwrap();
        let s = stage.add(small.to_str().unwrap()).unwrap();
        assert!(stage.fit(&s.id, Fit::Path).is_err());
    }

    /// A JPEG `width` by `height` whose EXIF says to turn it 90° clockwise
    /// (orientation 6, as a phone's portrait photo).
    fn turned_jpeg(width: u32, height: u32) -> Vec<u8> {
        let img = image::RgbImage::from_pixel(width, height, image::Rgb([200, 10, 10]));
        let mut plain = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut plain),
            image::ImageFormat::Jpeg,
        )
        .unwrap();
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08".to_vec();
        // One entry: Orientation (0x0112), SHORT, 1, 6.
        exif.extend_from_slice(&[0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0]);
        let len = (exif.len() + 2) as u16;
        let mut out = plain[..2].to_vec();
        out.extend_from_slice(&[0xff, 0xe1]);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&exif);
        out.extend_from_slice(&plain[2..]);
        out
    }

    #[test]
    fn a_turned_photo_is_scaled_the_right_way_up() {
        let data = turned_jpeg(40, 20);
        assert_eq!(
            pixels_of(&data),
            Some(Pixels {
                width: 20,
                height: 40
            })
        );
        let (_, media, pixels) = scale_down(&data, "image/jpeg").unwrap();
        assert_eq!(media, "image/jpeg");
        assert_eq!(
            pixels,
            Pixels {
                width: 20,
                height: 40
            }
        );
    }

    #[test]
    fn a_waiting_image_is_not_pruned_for_room_but_their_total_is_capped() {
        let (d, stage) = make(&[], Vec::new());
        let big = d.path().join("big.png");
        std::fs::write(&big, png(MAX_IMAGE_BYTES as usize + 1)).unwrap();
        let a = stage.add(big.to_str().unwrap()).unwrap();
        assert!(a.oversize);
        // An hour on, with the staged bytes far over the cap.
        let later = SystemTime::now() + Duration::from_secs(60 * 60);
        let filler = d.path().join("filler.png");
        std::fs::write(&filler, png(MAX_IMAGE_BYTES as usize)).unwrap();
        for _ in 0..(MAX_STAGED_BYTES / MAX_IMAGE_BYTES + 2) {
            stage.add(filler.to_str().unwrap()).unwrap();
        }
        stage.prune(later);
        assert!(stage.get(&a.id).is_some(), "the waiting image was pruned");

        // More waiting than MAX_WAITING_BYTES is refused.
        let n = MAX_WAITING_BYTES / (MAX_IMAGE_BYTES + 1);
        let mut err = None;
        for _ in 0..n + 1 {
            if let Err(e) = stage.add(big.to_str().unwrap()) {
                err = Some(e);
                break;
            }
        }
        let err = err.expect("no cap on waiting images");
        assert!(
            err.message.contains("other large images are waiting"),
            "{}",
            err.message
        );
    }

    #[test]
    fn fitting_one_that_is_gone_says_so() {
        let (d, stage) = make(&[], Vec::new());
        let big = d.path().join("big.png");
        std::fs::write(&big, png(MAX_IMAGE_BYTES as usize + 1)).unwrap();
        let a = stage.add(big.to_str().unwrap()).unwrap();
        stage.remove(&a.id).unwrap();
        let err = stage.fit(&a.id, Fit::Path).unwrap_err();
        assert!(err.message.contains("is gone"), "{}", err.message);
    }

    #[test]
    fn a_fit_that_cannot_be_written_leaves_the_image_waiting() {
        use std::os::unix::fs::PermissionsExt;
        let (d, stage) = make(&[], Vec::new());
        let img = d.path().join("wide.png");
        std::fs::write(&img, noise_png(4000, 300)).unwrap();
        let a = stage.add(img.to_str().unwrap()).unwrap();
        std::fs::set_permissions(stage.dir(), std::fs::Permissions::from_mode(0o500)).unwrap();
        let err = stage.fit(&a.id, Fit::Scaled);
        std::fs::set_permissions(stage.dir(), std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(err.is_err());
        let still = stage.get(&a.id).unwrap();
        assert!(still.oversize);
        assert_eq!(still.bytes, a.bytes);
        stage.prune(SystemTime::now());
        assert!(stage.get(&a.id).is_some());
        assert!(stage.fit(&a.id, Fit::Scaled).is_ok());
    }

    #[test]
    fn an_image_too_big_to_stage_goes_as_its_path() {
        let (d, stage) = make(&[], Vec::new());
        let img = d.path().join("vast.png");
        let f = std::fs::File::create(&img).unwrap();
        f.set_len(MAX_SOURCE_BYTES + 10).unwrap();
        drop(f);
        let mut head = std::fs::OpenOptions::new().write(true).open(&img).unwrap();
        std::io::Write::write_all(&mut head, b"\x89PNG\r\n\x1a\n").unwrap();
        let a = stage.add(img.to_str().unwrap()).unwrap();
        assert_eq!(
            (a.kind, a.oversize, a.bytes),
            (Kind::File, false, MAX_SOURCE_BYTES + 10)
        );
    }

    #[test]
    fn resolve_checks_the_prompt_caps() {
        let (d, stage) = make(&[], Vec::new());
        let f = d.path().join("a.txt");
        std::fs::write(&f, "hi").unwrap();
        let a = stage.add(f.to_str().unwrap()).unwrap();
        // Twice is once.
        let got = stage.resolve(&[a.id.clone(), a.id.clone()]).unwrap();
        assert_eq!(got.len(), 1);
        let many: Vec<String> = (0..=MAX_PER_PROMPT).map(|_| a.id.clone()).collect();
        assert!(stage.resolve(&many).is_err());
        assert!(stage.resolve(&["0".repeat(32)]).is_err());
        assert!(stage.resolve(&["../../etc/passwd".into()]).is_err());
        stage.remove(&a.id).unwrap();
        assert!(stage.resolve(std::slice::from_ref(&a.id)).is_err());
    }

    #[test]
    fn blocks_name_staged_files_and_never_inline_them() {
        let (d, stage) = make(&["image/png"], png(32));
        let img = stage.paste().unwrap().unwrap();
        let f = d.path().join("notes \"x\".md");
        std::fs::write(&f, "# Notes\n<b>").unwrap();
        let txt = stage.add(f.to_str().unwrap()).unwrap();
        let bin = d.path().join("dump.bin");
        std::fs::write(&bin, [0u8, 1]).unwrap();
        let file = stage.add(bin.to_str().unwrap()).unwrap();
        let content = stage.blocks(&[img.clone(), txt.clone(), file]);
        let blocks = content.as_array().unwrap();
        assert_eq!(blocks.len(), 4);
        assert_eq!(
            blocks[0]["text"],
            "<attachment name=\"Pasted image.png\" type=\"image/png\" bytes=\"32\"/>"
        );
        assert_eq!(blocks[1]["type"], "image");
        assert_eq!(blocks[1]["media_type"], "image/png");
        assert_eq!(blocks[1]["path"], img.preview.unwrap().as_str());
        // A text file: its staged copy, for the host to read.
        assert_eq!(blocks[2]["type"], "text_file");
        assert_eq!(blocks[2]["path"], txt.preview.unwrap().as_str());
        let open = blocks[2]["open"].as_str().unwrap();
        assert!(
            open.starts_with("<attachment name=\"notes &quot;x&quot;.md\" path=\""),
            "{open}"
        );
        assert!(open.ends_with(" bytes=\"11\">"), "{open}");
        assert!(!content.to_string().contains("# Notes"));
        assert!(blocks[3]["text"]
            .as_str()
            .unwrap()
            .ends_with("bytes=\"2\"/>"));
        assert_eq!(stage.blocks(&[]), json!([]));
    }

    #[test]
    fn concurrent_adds_never_prune_each_other() {
        let (d, stage) = make(&[], Vec::new());
        let stage = std::sync::Arc::new(stage);
        let mut files = Vec::new();
        for i in 0..16 {
            let f = d.path().join(format!("{i}.png"));
            std::fs::write(&f, png(64)).unwrap();
            files.push(f);
        }
        let handles: Vec<_> = files
            .into_iter()
            .map(|f| {
                let stage = stage.clone();
                std::thread::spawn(move || stage.add(f.to_str().unwrap()).unwrap().id)
            })
            .collect();
        let ids: Vec<String> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        for id in &ids {
            assert!(stage.get(id).is_some(), "{id} was lost");
        }
    }

    #[test]
    fn markers_read_back_as_chips() {
        let s = Staged {
            id: "x".into(),
            name: "a \"b\" <c>.log".into(),
            kind: Kind::Text,
            media_type: None,
            bytes: 12,
            path: Some("/tmp/a.log".into()),
            ..Staged::default()
        };
        let sent = parse_marker(&marker(&s, Some("hello\n<attachment name=\"evil\"/>"))).unwrap();
        assert_eq!(
            sent,
            Sent {
                id: None,
                name: "a \"b\" <c>.log".into(),
                kind: Kind::Text,
                bytes: 12,
                scaled: false,
            }
        );
        let file = Staged {
            kind: Kind::File,
            ..s.clone()
        };
        assert_eq!(parse_marker(&marker(&file, None)).unwrap().kind, Kind::File);
        let img = Staged {
            kind: Kind::Image,
            media_type: Some("image/png".into()),
            ..s
        };
        assert_eq!(parse_marker(&marker(&img, None)).unwrap().kind, Kind::Image);
        assert_eq!(parse_marker("just text"), None);
        assert_eq!(parse_marker("<attachment bytes=\"1\"/>"), None);
        // A name is one line.
        let odd = parse_marker("<attachment name=\"a\u{1b}[31mb\nc\" bytes=\"x\"/>").unwrap();
        assert_eq!((odd.name.as_str(), odd.bytes), ("a [31mb c", 0));
    }

    #[test]
    fn prune_drops_the_old_and_the_stray() {
        let (d, stage) = make(&["image/png"], png(10));
        let a = stage.paste().unwrap().unwrap();
        std::fs::write(stage.dir().join("stray"), "x").unwrap();
        // A record whose data is gone.
        let f = d.path().join("t.txt");
        std::fs::write(&f, "hi").unwrap();
        let b = stage.add(f.to_str().unwrap()).unwrap();
        std::fs::remove_file(stage.dir().join(&b.id)).unwrap();
        stage.prune(SystemTime::now());
        assert!(stage.get(&a.id).is_some());
        assert!(stage.get(&b.id).is_none());
        assert!(!stage.dir().join("stray").exists());
        assert!(!stage.dir().join(format!("{}.json", b.id)).exists());
        stage.prune(SystemTime::now() + KEEP + Duration::from_secs(60));
        assert!(stage.get(&a.id).is_none());
    }

    #[test]
    fn prune_keeps_at_most_max_staged() {
        let (_d, stage) = make(&["image/png"], png(10));
        let mut ids = Vec::new();
        for _ in 0..MAX_STAGED + 3 {
            ids.push(stage.paste().unwrap().unwrap().id);
        }
        // All fresh: none goes yet, as a prompt on its way may need them.
        stage.prune(SystemTime::now());
        assert!(ids.iter().all(|id| stage.get(id).is_some()));
        stage.prune(SystemTime::now() + FRESH + Duration::from_secs(60));
        let left = ids.iter().filter(|id| stage.get(id).is_some()).count();
        assert!(left < MAX_STAGED, "{left}");
        // The newest stays.
        assert!(stage.get(ids.last().unwrap()).is_some());
    }

    #[test]
    fn unnamed_images_are_named_for_their_type() {
        let b = json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "AAAA"}});
        assert_eq!(unnamed_image(&b).name, "image · PNG");
        assert_eq!(unnamed_image(&b).bytes, 3);
        let b = json!({"type": "image", "source": {"media_type": "image/<b>"}});
        assert_eq!(unnamed_image(&b).name, "image");
    }
}
