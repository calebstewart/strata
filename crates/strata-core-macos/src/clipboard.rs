//! The clipboard, for images pasted into a prompt.

use std::process::{Command, Stdio};

use strata_agents::attachment::{run_bounded, Clipboard, CLIPBOARD_TIMEOUT};

const SCRIPT: &str = include_str!("clipboard.js");

/// macOS's clipboard, read by a script: AppKit has no command line program
/// that gives an image (`pbpaste` only does text).
#[derive(Default)]
pub struct Pasteboard {
    /// Another pasteboard than the clipboard, for the test.
    name: Option<String>,
}

impl Pasteboard {
    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("/usr/bin/osascript");
        command
            .args(["-l", "JavaScript", "-e", SCRIPT])
            .args(args)
            .args(&self.name)
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        command
    }
}

impl Clipboard for Pasteboard {
    fn types(&self) -> std::io::Result<Vec<String>> {
        let (out, ok) = run_bounded(self.command(&["types"]), 64 * 1024, CLIPBOARD_TIMEOUT)?;
        if !ok {
            return Err(std::io::Error::other("osascript failed"));
        }
        Ok(String::from_utf8_lossy(&out)
            .lines()
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect())
    }

    fn read(&self, mime: &str, limit: u64) -> std::io::Result<Vec<u8>> {
        run_bounded(self.command(&["read", mime]), limit, CLIPBOARD_TIMEOUT).map(|(out, _)| out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Not in the Nix build, whose user has no pasteboard server:
    /// `cargo nextest run -p strata-core-macos --run-ignored only`.
    #[test]
    #[ignore = "needs a login session"]
    fn a_copied_tiff_is_offered_and_read_as_png() {
        let name = format!("strata-test-{}", std::process::id());
        let copy = r#"
            ObjC.import("AppKit");
            function run([name]) {
              const image = $.NSImage.imageNamed("NSApplicationIcon");
              const board = $.NSPasteboard.pasteboardWithName(name);
              board.clearContents;
              board.setDataForType(image.TIFFRepresentation, "public.tiff");
            }"#;
        let done = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", copy, &name])
            .status()
            .unwrap();
        assert!(done.success());
        let board = Pasteboard { name: Some(name) };
        assert_eq!(board.types().unwrap(), ["image/png"]);
        let png = board.read("image/png", 32 * 1024 * 1024).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    }
}
