//! What a clipboard offer is, judged from its MIME types alone: a secret,
//! files, text, an image, or nothing kept. No I/O here.

/// Password managers add this type to mark a copy as a secret (Klipper's
/// convention; KeePassXC, Firefox and `wl-copy --sensitive` set it).
pub const SECRET_HINT: &str = "x-kde-passwordManagerHint";

/// Chromium adds this to its offers: the URL of the page or extension that
/// copied.
pub const SOURCE_URL: &str = "chromium/x-source-url";

/// Copied files, one URI a line.
pub const URI_LIST: &str = "text/uri-list";

/// Copied files as GTK file managers (Nautilus, Thunar, Nemo, Caja) offer
/// and paste them: `copy` or `cut`, then one URI a line.
pub const GNOME_FILES: &str = "x-special/gnome-copied-files";

/// The type text is put back on the clipboard as. wl-copy also offers the
/// usual aliases (`text/plain`, `UTF8_STRING`, ...) for it.
pub const TEXT: &str = "text/plain;charset=utf-8";

/// Plain text types, best first. `STRING` and `TEXT` (X11's) come last:
/// they need not be UTF-8, and a clip that isn't is skipped.
const TEXT_TYPES: [&str; 5] = [TEXT, "UTF8_STRING", "text/plain", "STRING", "TEXT"];

/// What to read from an offer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// A list of files: read `text/uri-list`.
    Files,
    /// Text, read as this type.
    Text(String),
    /// An image of this type.
    Image(String),
}

/// What the offer's types say about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// Marked as a secret: never kept, never read.
    Secret,
    Keep(Kind),
    /// Nothing strata keeps (only `text/html`, an app's private type, or an
    /// empty clipboard).
    Skip,
}

/// Judges an offer by its types. Files come first (a file manager offers
/// text too), then text (an office app offers an image of a selection as
/// well), then an image.
pub fn judge(types: &[String]) -> Verdict {
    if types.iter().any(|t| t == SECRET_HINT) {
        return Verdict::Secret;
    }
    if types.iter().any(|t| t == URI_LIST) {
        return Verdict::Keep(Kind::Files);
    }
    for wanted in TEXT_TYPES {
        if types.iter().any(|t| t == wanted) {
            return Verdict::Keep(Kind::Text(wanted.to_owned()));
        }
    }
    if types.iter().any(|t| t == "image/png") {
        return Verdict::Keep(Kind::Image("image/png".to_owned()));
    }
    match types.iter().find(|t| t.starts_with("image/")) {
        Some(t) => Verdict::Keep(Kind::Image(t.clone())),
        None => Verdict::Skip,
    }
}

/// Whether a copy from the window of `class` is excluded (case-insensitive).
pub fn excluded_class(class: &str, excluded: &[String]) -> bool {
    !class.is_empty() && excluded.iter().any(|c| c.eq_ignore_ascii_case(class))
}

/// Whether a copy whose source URL is `url` is excluded: it starts with one
/// of the excluded prefixes (an extension's origin, say).
pub fn excluded_source(url: &str, excluded: &[String]) -> bool {
    let url = url.trim();
    excluded
        .iter()
        .any(|prefix| !prefix.is_empty() && url.starts_with(prefix.as_str()))
}

/// The URIs of a `text/uri-list`: one a line, `#` lines are comments.
pub fn uris(list: &str) -> Vec<String> {
    list.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect()
}

/// A URI's file name and the folder it is in, for showing. A `file://` URI
/// is percent-decoded; anything else is shown whole as the name.
pub fn file_parts(uri: &str) -> (String, String) {
    let Some(path) = uri.strip_prefix("file://") else {
        return (uri.to_owned(), String::new());
    };
    // `file://host/path`: the path starts at the first slash.
    let path = &path[path.find('/').unwrap_or(path.len())..];
    let path = percent_decode(path);
    let path = path.trim_end_matches('/');
    match path.rfind('/') {
        Some(i) => (path[i + 1..].to_owned(), path[..=i].to_owned()),
        None => (path.to_owned(), String::new()),
    }
}

/// Percent-decoding, lossy: invalid UTF-8 after decoding is replaced.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// How many lines a preview shows, and where a long line is cut.
pub const PREVIEW_LINES: usize = 8;
pub const PREVIEW_LINE_CHARS: usize = 400;
/// How much of a text clip the palette searches.
pub const SEARCH_BYTES: usize = 4096;

/// The first `PREVIEW_LINES` lines of `text`, each cut at
/// `PREVIEW_LINE_CHARS` characters.
pub fn preview(text: &str) -> String {
    text.lines()
        .take(PREVIEW_LINES)
        .map(|l| match l.char_indices().nth(PREVIEW_LINE_CHARS) {
            Some((i, _)) => format!("{}…", &l[..i]),
            None => l.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// The start of `text`, at most `SEARCH_BYTES` long, cut on a character
/// boundary.
pub fn search_text(text: &str) -> &str {
    if text.len() <= SEARCH_BYTES {
        return text;
    }
    let mut end = SEARCH_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The number of lines, as an editor counts them (a final newline does not
/// start another).
pub fn line_count(text: &str) -> usize {
    text.lines().count().max(1)
}

/// The file extension an image type is stored with, so the palette's image
/// loader knows the format from the name too.
pub fn image_extension(mime: &str) -> &str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/bmp" => "bmp",
        "image/svg+xml" => "svg",
        "image/tiff" => "tiff",
        _ => "img",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_password_manager_hint_wins_over_everything() {
        let t = types(&[TEXT, "UTF8_STRING", SECRET_HINT]);
        assert_eq!(judge(&t), Verdict::Secret);
    }

    #[test]
    fn lastpass_in_chromium_is_text_with_a_source_url() {
        // As listed on the author's machine after a LastPass copy.
        let t = types(&[
            "text/plain",
            TEXT,
            "UTF8_STRING",
            "chromium/x-internal-source-rfh-token",
            TEXT,
            "TEXT",
            "STRING",
            SOURCE_URL,
        ]);
        assert_eq!(judge(&t), Verdict::Keep(Kind::Text(TEXT.into())));
        assert!(t.iter().any(|x| x == SOURCE_URL));
        let excluded = vec!["chrome-extension://hdokiejnpimakedhajhdlcegeplioahd/".to_owned()];
        assert!(excluded_source(
            "chrome-extension://hdokiejnpimakedhajhdlcegeplioahd/offscreen.html\n",
            &excluded
        ));
        assert!(!excluded_source("https://github.com/", &excluded));
        assert!(!excluded_source(
            "chrome-extension://other/x.html",
            &excluded
        ));
        assert!(!excluded_source("anything", &["".to_owned()]));
    }

    #[test]
    fn files_before_text_before_images() {
        assert_eq!(
            judge(&types(&[URI_LIST, TEXT, "x-special/gnome-copied-files"])),
            Verdict::Keep(Kind::Files)
        );
        assert_eq!(
            judge(&types(&["image/png", "text/plain", "text/html"])),
            Verdict::Keep(Kind::Text("text/plain".into()))
        );
        assert_eq!(
            judge(&types(&["text/html", "image/jpeg", "image/png"])),
            Verdict::Keep(Kind::Image("image/png".into()))
        );
        assert_eq!(
            judge(&types(&["text/html", "image/bmp"])),
            Verdict::Keep(Kind::Image("image/bmp".into()))
        );
        assert_eq!(judge(&types(&["text/html"])), Verdict::Skip);
        assert_eq!(judge(&[]), Verdict::Skip);
    }

    #[test]
    fn utf8_types_are_preferred_over_x11_ones() {
        assert_eq!(
            judge(&types(&["STRING", "UTF8_STRING"])),
            Verdict::Keep(Kind::Text("UTF8_STRING".into()))
        );
    }

    #[test]
    fn classes_match_without_case() {
        let excluded = vec!["org.keepassxc.KeePassXC".to_owned()];
        assert!(excluded_class("org.keepassxc.keepassxc", &excluded));
        assert!(!excluded_class("chromium", &excluded));
        assert!(!excluded_class("", &["".to_owned()]));
    }

    #[test]
    fn uri_lists_and_file_names() {
        let list = "# comment\r\nfile:///home/u/My%20Docs/report.pdf\r\nfile:///home/u/src/\r\n";
        let all = uris(list);
        assert_eq!(
            all,
            vec!["file:///home/u/My%20Docs/report.pdf", "file:///home/u/src/"]
        );
        assert_eq!(
            file_parts(&all[0]),
            ("report.pdf".into(), "/home/u/My Docs/".into())
        );
        assert_eq!(file_parts(&all[1]), ("src".into(), "/home/u/".into()));
        assert_eq!(
            file_parts("file://host/etc/hosts"),
            ("hosts".into(), "/etc/".into())
        );
        assert_eq!(
            file_parts("https://example.org/x"),
            ("https://example.org/x".into(), String::new())
        );
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("%zz%41"), "%zzA");
    }

    #[test]
    fn previews_are_bounded() {
        let text = (1..=20)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        let p = preview(&text);
        assert_eq!(p.lines().count(), PREVIEW_LINES);
        assert_eq!(line_count(&text), 20);
        assert_eq!(line_count("one\n"), 1);
        assert_eq!(line_count(""), 1);
        let long = "é".repeat(PREVIEW_LINE_CHARS + 5);
        assert_eq!(preview(&long).chars().count(), PREVIEW_LINE_CHARS + 1);
        let big = "ü".repeat(SEARCH_BYTES);
        assert!(search_text(&big).len() <= SEARCH_BYTES);
        assert!(search_text(&big).len() >= SEARCH_BYTES - 1);
    }
}
