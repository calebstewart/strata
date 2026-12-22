use std::sync::Mutex;

use super::*;

/// An offer: each type with its bytes.
type Offer = Vec<(String, Vec<u8>)>;

/// A clipboard holding one offer.
#[derive(Default)]
struct FakeClipboard {
    offer: Mutex<Offer>,
    /// Swapped in after this many reads, to stand for a copy made while
    /// the last one was read.
    then: Mutex<Option<(usize, Offer)>>,
    reads: Mutex<usize>,
    /// Every read fails, as a wl-paste that times out does.
    failing: Mutex<bool>,
}

impl FakeClipboard {
    fn set(&self, offer: &[(&str, &[u8])]) {
        *self.offer.lock().unwrap() = offer
            .iter()
            .map(|(t, b)| (t.to_string(), b.to_vec()))
            .collect();
    }
}

impl Clipboard for FakeClipboard {
    fn types(&self) -> std::io::Result<Vec<String>> {
        Ok(self
            .offer
            .lock()
            .unwrap()
            .iter()
            .map(|(t, _)| t.clone())
            .collect())
    }

    fn read(&self, mime: &str, limit: u64) -> std::io::Result<Vec<u8>> {
        if *self.failing.lock().unwrap() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the clipboard did not answer in time",
            ));
        }
        let bytes = self
            .offer
            .lock()
            .unwrap()
            .iter()
            .find(|(t, _)| t == mime)
            .map(|(_, b)| b.iter().copied().take(limit as usize).collect())
            .unwrap_or_default();
        let mut reads = self.reads.lock().unwrap();
        *reads += 1;
        let mut then = self.then.lock().unwrap();
        if then.as_ref().is_some_and(|(after, _)| *reads >= *after) {
            *self.offer.lock().unwrap() = then.take().unwrap().1;
        }
        Ok(bytes)
    }
}

#[derive(Default)]
struct FakeCopier {
    copied: Mutex<Vec<(String, Vec<u8>)>>,
    clears: Mutex<usize>,
}

impl Copier for FakeCopier {
    fn copy<'a>(&'a self, mime: &'a str, data: Vec<u8>) -> BoxFuture<'a, Result<(), String>> {
        self.copied.lock().unwrap().push((mime.to_owned(), data));
        Box::pin(async { Ok(()) })
    }

    fn clear(&self) -> BoxFuture<'_, Result<(), String>> {
        *self.clears.lock().unwrap() += 1;
        Box::pin(async { Ok(()) })
    }
}

struct FakeFocus(Mutex<Result<Option<String>, String>>);

impl Default for FakeFocus {
    fn default() -> Self {
        Self(Mutex::new(Ok(None)))
    }
}

impl FakeFocus {
    fn set(&self, class: &str) {
        *self.0.lock().unwrap() = Ok(Some(class.to_owned()));
    }
}

impl Focus for FakeFocus {
    fn class(&self) -> BoxFuture<'_, Result<Option<String>, String>> {
        let class = self.0.lock().unwrap().clone();
        Box::pin(async move { class })
    }
}

struct Rig {
    history: Arc<ClipboardHistory>,
    clipboard: Arc<FakeClipboard>,
    copier: Arc<FakeCopier>,
    focus: Arc<FakeFocus>,
    _dir: tempfile::TempDir,
}

fn rig(config: ClipboardHistoryConfig) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let clipboard = Arc::new(FakeClipboard::default());
    let copier = Arc::new(FakeCopier::default());
    let focus = Arc::new(FakeFocus::default());
    let history = ClipboardHistory::new(
        config,
        dir.path().join("clipboard"),
        clipboard.clone(),
        copier.clone(),
        focus.clone(),
    )
    .unwrap();
    Rig {
        history,
        clipboard,
        copier,
        focus,
        _dir: dir,
    }
}

impl Rig {
    async fn copy_text(&self, text: &str) {
        self.clipboard.set(&[
            (offer::TEXT, text.as_bytes()),
            ("text/plain", text.as_bytes()),
            ("UTF8_STRING", text.as_bytes()),
        ]);
        self.history.on_change().await;
    }

    fn entries(&self) -> Vec<Value> {
        self.history.list()["entries"].as_array().unwrap().clone()
    }

    fn previews(&self) -> Vec<String> {
        self.entries()
            .iter()
            .map(|e| e["preview"].as_str().unwrap_or("").to_owned())
            .collect()
    }
}

#[tokio::test]
async fn copies_are_kept_newest_first_and_once() {
    let r = rig(ClipboardHistoryConfig::default());
    r.copy_text("cargo test").await;
    r.copy_text("https://example.org").await;
    r.copy_text("cargo test").await;
    assert_eq!(r.previews(), ["cargo test", "https://example.org"]);
    let first = &r.entries()[0];
    assert_eq!(first["kind"], "text");
    assert_eq!(first["lines"], 1);
    assert_eq!(first["search"], "cargo test");
}

#[tokio::test]
async fn whitespace_and_unknown_offers_are_not_kept() {
    let r = rig(ClipboardHistoryConfig::default());
    r.copy_text("  \n\t").await;
    r.clipboard.set(&[("text/html", b"<b>x</b>")]);
    r.history.on_change().await;
    r.clipboard.set(&[]);
    r.history.on_change().await;
    assert!(r.entries().is_empty());
}

#[tokio::test]
async fn a_password_manager_hint_is_never_kept() {
    let r = rig(ClipboardHistoryConfig::default());
    r.clipboard
        .set(&[(offer::TEXT, b"hunter2"), (offer::SECRET_HINT, b"secret")]);
    r.history.on_change().await;
    assert!(r.entries().is_empty());
    // Not even read: only the types were listed.
    assert_eq!(*r.clipboard.reads.lock().unwrap(), 0);
}

#[tokio::test]
async fn lastpass_in_chromium_is_never_kept() {
    let r = rig(ClipboardHistoryConfig::default());
    r.focus.set("chromium-browser");
    let url: &[u8] = b"chrome-extension://hdokiejnpimakedhajhdlcegeplioahd/offscreen.html";
    r.clipboard.set(&[
        ("text/plain", b"hunter2"),
        (offer::TEXT, b"hunter2"),
        ("UTF8_STRING", b"hunter2"),
        (offer::SOURCE_URL, url),
    ]);
    r.history.on_change().await;
    assert!(r.entries().is_empty());
    // A copy from a web page in the same browser is kept.
    r.clipboard.set(&[
        (offer::TEXT, b"some text"),
        (offer::SOURCE_URL, b"https://example.org/"),
    ]);
    r.history.on_change().await;
    assert_eq!(r.previews(), ["some text"]);
}

#[tokio::test]
async fn an_excluded_window_class_is_never_kept() {
    let r = rig(ClipboardHistoryConfig::default());
    r.focus.set("org.keepassxc.KeePassXC");
    r.copy_text("hunter2").await;
    assert!(r.entries().is_empty());
    r.focus.set("Alacritty");
    r.copy_text("ls -la").await;
    assert_eq!(r.previews(), ["ls -la"]);
}

#[tokio::test]
async fn a_clip_over_its_cap_is_skipped_whole() {
    let r = rig(ClipboardHistoryConfig {
        max_text_bytes: 8,
        ..Default::default()
    });
    r.copy_text("123456789").await;
    assert!(r.entries().is_empty());
    r.copy_text("12345678").await;
    assert_eq!(r.previews(), ["12345678"]);
}

#[tokio::test]
async fn a_clip_that_changed_while_read_is_left_for_the_next_change() {
    let r = rig(ClipboardHistoryConfig::default());
    *r.clipboard.then.lock().unwrap() = Some((1, vec![(offer::TEXT.into(), b"newer".to_vec())]));
    r.copy_text("older").await;
    assert!(r.entries().is_empty());
    r.history.on_change().await;
    assert_eq!(r.previews(), ["newer"]);
}

#[tokio::test]
async fn files_are_kept_as_their_uris() {
    let r = rig(ClipboardHistoryConfig::default());
    let list: &[u8] = b"file:///home/u/docs/a%20b.md\r\nfile:///home/u/c.txt\r\n";
    r.clipboard.set(&[
        (offer::URI_LIST, list),
        (
            "x-special/gnome-copied-files",
            b"copy\nfile:///home/u/docs/a%20b.md",
        ),
        (offer::TEXT, b"/home/u/docs/a b.md"),
    ]);
    r.history.on_change().await;
    let entries = r.entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["kind"], "files");
    assert_eq!(entries[0]["files"][0]["name"], "a b.md");
    assert_eq!(entries[0]["files"][0]["dir"], "/home/u/docs/");
    // Copied as GTK file managers offer them: put back that way, as a
    // copy (never a cut), for Thunar, Nemo and Caja to paste.
    let id = entries[0]["id"].as_u64().unwrap();
    r.history.copy(id).await.unwrap();
    let copied = r.copier.copied.lock().unwrap();
    assert_eq!(copied[0].0, offer::GNOME_FILES);
    assert_eq!(
        copied[0].1,
        b"copy\nfile:///home/u/docs/a%20b.md\nfile:///home/u/c.txt"
    );
}

#[tokio::test]
async fn files_without_the_gnome_type_go_back_as_a_uri_list() {
    let r = rig(ClipboardHistoryConfig::default());
    r.clipboard.set(&[
        (offer::URI_LIST, b"file:///a\nfile:///b\n"),
        (offer::TEXT, b"/a"),
    ]);
    r.history.on_change().await;
    let id = r.entries()[0]["id"].as_u64().unwrap();
    r.history.copy(id).await.unwrap();
    assert_eq!(
        r.copier.copied.lock().unwrap()[0],
        (
            offer::URI_LIST.to_owned(),
            b"file:///a\r\nfile:///b\r\n".to_vec()
        )
    );
}

#[tokio::test]
async fn an_unreadable_source_url_is_not_kept() {
    let r = rig(ClipboardHistoryConfig::default());
    // Offered, but wl-paste got nothing (it failed or timed out).
    r.clipboard
        .set(&[(offer::TEXT, b"hunter2"), (offer::SOURCE_URL, b"")]);
    r.history.on_change().await;
    assert!(r.entries().is_empty());
    *r.clipboard.failing.lock().unwrap() = true;
    r.clipboard
        .set(&[(offer::TEXT, b"hunter2"), (offer::SOURCE_URL, b"x")]);
    r.history.on_change().await;
    assert!(r.entries().is_empty());
}

#[tokio::test]
async fn an_unknown_focus_is_not_kept() {
    let r = rig(ClipboardHistoryConfig::default());
    *r.focus.0.lock().unwrap() = Err("Hyprland is not answering".into());
    r.copy_text("hunter2").await;
    assert!(r.entries().is_empty());
    // With no classes to exclude, the focus does not matter.
    let r = rig(ClipboardHistoryConfig {
        exclude_classes: Vec::new(),
        ..Default::default()
    });
    *r.focus.0.lock().unwrap() = Err("Hyprland is not answering".into());
    r.copy_text("ls").await;
    assert_eq!(r.previews(), ["ls"]);
}

#[tokio::test]
async fn the_focus_when_the_change_came_is_the_one_checked() {
    let r = rig(ClipboardHistoryConfig::default());
    // Bitwarden hid itself after copying: Alacritty is focused by the time
    // the clip is read, but Bitwarden was when the change came.
    r.focus.set("Alacritty");
    r.clipboard.set(&[(offer::TEXT, b"hunter2")]);
    r.history.on_change_with(Ok(Some("Bitwarden".into()))).await;
    assert!(r.entries().is_empty());
}

#[tokio::test]
async fn a_failed_read_leaves_nothing_current() {
    let r = rig(ClipboardHistoryConfig::default());
    r.copy_text("old").await;
    let old = r.entries()[0]["id"].as_u64().unwrap();
    // A new copy that cannot be read: the old clip is no longer on the
    // clipboard, so forgetting it must not empty the clipboard.
    *r.clipboard.failing.lock().unwrap() = true;
    r.clipboard.set(&[("image/png", b"png bytes")]);
    r.history.on_change().await;
    r.history.forget(old).await.unwrap();
    assert_eq!(*r.copier.clears.lock().unwrap(), 0);
}

#[tokio::test]
async fn a_change_during_the_read_leaves_nothing_current() {
    let r = rig(ClipboardHistoryConfig::default());
    r.copy_text("old").await;
    let old = r.entries()[0]["id"].as_u64().unwrap();
    *r.clipboard.then.lock().unwrap() = Some((2, vec![(offer::TEXT.into(), b"newer".to_vec())]));
    r.copy_text("middle").await;
    r.history.forget(old).await.unwrap();
    assert_eq!(*r.copier.clears.lock().unwrap(), 0);
}

/// A 2×1 PNG.
fn png() -> Vec<u8> {
    let mut out = Vec::new();
    let img = image::RgbaImage::new(2, 1);
    img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

#[tokio::test]
async fn images_live_in_private_files_until_forgotten() {
    let r = rig(ClipboardHistoryConfig::default());
    let bytes = png();
    r.clipboard
        .set(&[("image/png", &bytes), ("text/html", b"<img>")]);
    r.history.on_change().await;
    let entries = r.entries();
    assert_eq!(entries[0]["kind"], "image");
    assert_eq!(entries[0]["width"], 2);
    assert_eq!(entries[0]["height"], 1);
    let path = PathBuf::from(entries[0]["path"].as_str().unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    // Named for this run too: ids start again at 1 after a restart.
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(name, format!("{}-1.png", r.history.run_tag));
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let id = entries[0]["id"].as_u64().unwrap();
    r.history.copy(id).await.unwrap();
    assert_eq!(
        r.copier.copied.lock().unwrap()[0],
        ("image/png".into(), bytes)
    );

    // It is on the clipboard: forgetting it empties the clipboard too.
    r.history.forget(id).await.unwrap();
    assert!(!path.exists());
    assert!(r.entries().is_empty());
    assert_eq!(*r.copier.clears.lock().unwrap(), 1);
}

#[tokio::test]
async fn forgetting_an_older_clip_leaves_the_clipboard_alone() {
    let r = rig(ClipboardHistoryConfig::default());
    r.copy_text("old").await;
    r.copy_text("new").await;
    let old = r.entries()[1]["id"].as_u64().unwrap();
    r.history.forget(old).await.unwrap();
    assert_eq!(r.previews(), ["new"]);
    assert_eq!(*r.copier.clears.lock().unwrap(), 0);
    assert!(r.history.forget(old).await.is_err());
}

#[tokio::test]
async fn the_byte_budget_drops_old_images() {
    let bytes = png();
    let r = rig(ClipboardHistoryConfig {
        max_total_bytes: bytes.len() as u64 + 4,
        ..Default::default()
    });
    r.clipboard.set(&[("image/png", &bytes)]);
    r.history.on_change().await;
    let path = PathBuf::from(r.entries()[0]["path"].as_str().unwrap());
    r.copy_text("12345").await;
    assert_eq!(r.previews(), ["12345"]);
    assert!(!path.exists());
}

#[tokio::test]
async fn locking_drops_everything_and_keeps_nothing_until_unlocked() {
    let r = rig(ClipboardHistoryConfig::default());
    let bytes = png();
    r.clipboard.set(&[("image/png", &bytes)]);
    r.history.on_change().await;
    let path = PathBuf::from(r.entries()[0]["path"].as_str().unwrap());
    r.copy_text("before").await;
    r.history.set_locked(true);
    assert!(r.entries().is_empty());
    assert!(!path.exists());
    r.copy_text("while locked").await;
    assert!(r.entries().is_empty());
    r.history.set_locked(false);
    r.copy_text("after").await;
    assert_eq!(r.previews(), ["after"]);
}

#[tokio::test]
async fn clear_empties_the_history_and_the_clipboard() {
    let r = rig(ClipboardHistoryConfig::default());
    r.copy_text("a").await;
    r.copy_text("b").await;
    r.history.clear().await.unwrap();
    assert!(r.entries().is_empty());
    assert_eq!(*r.copier.clears.lock().unwrap(), 1);
}

#[tokio::test]
async fn copy_puts_text_back_as_utf8() {
    let r = rig(ClipboardHistoryConfig::default());
    r.copy_text("héllo\nworld").await;
    let entry = &r.entries()[0];
    assert_eq!(entry["lines"], 2);
    r.history.copy(entry["id"].as_u64().unwrap()).await.unwrap();
    assert_eq!(
        r.copier.copied.lock().unwrap()[0],
        (offer::TEXT.to_owned(), "héllo\nworld".as_bytes().to_vec())
    );
    assert!(r.history.copy(999).await.is_err());
}

#[test]
fn leftover_images_are_removed_at_start() {
    let dir = tempfile::tempdir().unwrap();
    let images = dir.path().join("clipboard");
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(images.join("7.png"), b"old").unwrap();
    let _ = ClipboardHistory::new(
        ClipboardHistoryConfig::default(),
        images.clone(),
        Arc::new(FakeClipboard::default()),
        Arc::new(FakeCopier::default()),
        Arc::new(FakeFocus::default()),
    )
    .unwrap();
    assert_eq!(std::fs::read_dir(&images).unwrap().count(), 0);
    let mode = std::fs::metadata(&images).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
}
