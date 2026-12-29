//! Notification bodies: the `body-markup` subset, made safe.
//!
//! strata-core advertises `body-markup`, so D-Bus senders may put a little
//! markup in a body. The shell must never hand a sender's markup to a rich
//! text renderer as it came: [`sanitize`] turns it into two strings instead,
//!
//! - `plain`: the text alone, tags dropped and entities decoded, for
//!   everything that draws plain text (the overlay's history, the CLI);
//! - `markup`: a well-formed string in a tiny subset of Qt's `StyledText`,
//!   for the toast: the text with `&`, `<` and `>` escaped, and only these
//!   tags, written out by this module rather than copied from the input:
//!   `<b>`, `<i>`, `<u>`, `<a href="...">` (http, https and mailto links,
//!   a mailto link without its query, the URL percent-encoded so it
//!   cannot leave its quotes) and their closing tags, properly nested and
//!   all closed at the end.
//!
//! Anything else that looks like a tag (`<img>`, `<span style=...>`, `<p>`)
//! is dropped, keeping its text; the content of `<script>` and `<style>`
//! is dropped too, and `<br>` becomes a newline. A `<` that does not start
//! a tag is text. Entities are decoded (`&amp;`, `&lt;`, `&gt;`, `&quot;`,
//! `&apos;`, `&nbsp;` and numeric ones) and escaped again on the way out;
//! any other `&` is a literal ampersand. Control characters other than
//! newline and tab are dropped.
//!
//! Bodies from agents and strata itself are plain text: [`plain`] escapes
//! them for the same `markup` field.

/// A body for every kind of consumer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Body {
    /// Text only.
    pub plain: String,
    /// The safe `StyledText` subset (see the module docs).
    pub markup: String,
}

/// Open tags deeper than this are dropped (their text stays).
const MAX_DEPTH: usize = 8;
/// A `<` with no `>` within this many bytes is text, not a tag.
const TAG_MAX: usize = 1024;
/// Longer links are dropped (their text stays).
const HREF_MAX: usize = 2048;
/// Tag names are short; anything longer is not one we know.
const NAME_MAX: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tag {
    B,
    I,
    U,
    A,
}

impl Tag {
    fn name(self) -> &'static str {
        match self {
            Self::B => "b",
            Self::I => "i",
            Self::U => "u",
            Self::A => "a",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        match name {
            "b" => Some(Self::B),
            "i" => Some(Self::I),
            "u" => Some(Self::U),
            "a" => Some(Self::A),
            _ => None,
        }
    }
}

/// A plain-text body: the same text, escaped for the `markup` field.
pub fn plain(text: &str) -> Body {
    let mut out = Out::new(usize::MAX);
    for c in text.chars() {
        out.text(c);
    }
    out.finish()
}

/// Escapes `text` for a `StyledText` field.
pub fn escape(text: &str) -> String {
    plain(text).markup
}

/// Sanitizes a `body-markup` body (see the module docs). `max` bounds the
/// markup output in bytes: past it the rest of the input is dropped (the
/// open tags still close).
pub fn sanitize(input: &str, max: usize) -> Body {
    let mut out = Out::new(max);
    let mut rest = input;
    while let Some(c) = rest.chars().next() {
        if out.full() {
            break;
        }
        if c == '<' {
            if let Some(len) = comment(rest) {
                rest = &rest[len..];
                continue;
            }
            if let Some(tag) = parse_tag(rest) {
                rest = &rest[tag.len..];
                if !tag.close && matches!(tag.name.as_str(), "script" | "style") {
                    rest = skip_element(rest, &tag.name);
                } else {
                    out.tag(&tag);
                }
                continue;
            }
        } else if c == '&' {
            if let Some((decoded, len)) = entity(rest) {
                out.text(decoded);
                rest = &rest[len..];
                continue;
            }
        }
        out.text(c);
        rest = &rest[c.len_utf8()..];
    }
    out.finish()
}

struct Out {
    plain: String,
    markup: String,
    open: Vec<Tag>,
    max: usize,
}

impl Out {
    fn new(max: usize) -> Self {
        Self {
            plain: String::new(),
            markup: String::new(),
            open: Vec::new(),
            max,
        }
    }

    fn full(&self) -> bool {
        self.markup.len() >= self.max
    }

    fn text(&mut self, c: char) {
        if c.is_control() && c != '\n' && c != '\t' {
            return;
        }
        self.plain.push(c);
        match c {
            '&' => self.markup.push_str("&amp;"),
            '<' => self.markup.push_str("&lt;"),
            '>' => self.markup.push_str("&gt;"),
            c => self.markup.push(c),
        }
    }

    fn tag(&mut self, tag: &RawTag) {
        if tag.name == "br" && !tag.close {
            self.text('\n');
            return;
        }
        let Some(kind) = Tag::parse(&tag.name) else {
            return;
        };
        if tag.close {
            self.close(kind);
            return;
        }
        if tag.self_closing || self.open.len() >= MAX_DEPTH {
            return;
        }
        if kind == Tag::A {
            // No links in links; and a link we cannot vouch for is text.
            if self.open.contains(&Tag::A) {
                return;
            }
            let Some(href) = attribute(tag.attrs, "href").and_then(|h| safe_href(&h)) else {
                return;
            };
            self.markup.push_str("<a href=\"");
            self.markup.push_str(&href);
            self.markup.push_str("\">");
        } else {
            self.markup.push('<');
            self.markup.push_str(kind.name());
            self.markup.push('>');
        }
        self.open.push(kind);
    }

    /// Closes `kind` and everything opened inside it; a close tag with no
    /// open tag to match is dropped.
    fn close(&mut self, kind: Tag) {
        if !self.open.contains(&kind) {
            return;
        }
        while let Some(top) = self.open.pop() {
            self.markup.push_str("</");
            self.markup.push_str(top.name());
            self.markup.push('>');
            if top == kind {
                break;
            }
        }
    }

    fn finish(mut self) -> Body {
        while let Some(&top) = self.open.last() {
            self.close(top);
        }
        Body {
            plain: self.plain,
            markup: self.markup,
        }
    }
}

/// A tag as written in the input.
struct RawTag<'a> {
    close: bool,
    self_closing: bool,
    /// Lowercase.
    name: String,
    /// Everything between the name and the closing `>` (or `/>`).
    attrs: &'a str,
    /// Bytes from `<` to `>`, both included.
    len: usize,
}

/// `<!-- ... -->`: its length, or the rest of the input when unterminated.
fn comment(s: &str) -> Option<usize> {
    let body = s.strip_prefix("<!--")?;
    Some(match body.find("-->") {
        Some(end) => 4 + end + 3,
        None => s.len(),
    })
}

/// Parses the tag at the start of `s` (which starts with `<`): `<name`,
/// `</name`, then attributes up to the `>` (quotes respected). Anything
/// else (`a < b`, `<3`, a `<` with no `>` close by) is not a tag.
fn parse_tag(s: &str) -> Option<RawTag<'_>> {
    let bytes = s.as_bytes();
    let mut i = 1;
    let close = bytes.get(i) == Some(&b'/');
    if close {
        i += 1;
    }
    let name_start = i;
    if !bytes.get(i)?.is_ascii_alphabetic() {
        return None;
    }
    while bytes.get(i).is_some_and(u8::is_ascii_alphanumeric) {
        i += 1;
    }
    let name = &s[name_start..i];
    if name.len() > NAME_MAX {
        return None;
    }
    // The name ends at whitespace, `/` or `>`.
    match bytes.get(i)? {
        b'>' | b'/' => {}
        c if c.is_ascii_whitespace() => {}
        _ => return None,
    }
    let attrs_start = i;
    let mut quote = None;
    while i < bytes.len() && i <= TAG_MAX {
        let c = bytes[i];
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == b'"' || c == b'\'' => quote = Some(c),
            None if c == b'<' => return None,
            None if c == b'>' => {
                let inner = &s[attrs_start..i];
                // `<br/>`, `<a href="x" />`; not the end of an unquoted
                // value (`<a href=https://e.com/>`).
                let self_closing = inner.trim_end().strip_suffix('/').is_some_and(|before| {
                    before.is_empty()
                        || before
                            .ends_with(|c: char| c.is_ascii_whitespace() || c == '"' || c == '\'')
                });
                return Some(RawTag {
                    close,
                    self_closing,
                    name: name.to_ascii_lowercase(),
                    attrs: inner,
                    len: i + 1,
                });
            }
            None => {}
        }
        i += 1;
    }
    None
}

/// Skips to just after `</name ...>` (case-insensitive), or to the end.
fn skip_element<'a>(s: &'a str, name: &str) -> &'a str {
    let needle = format!("</{name}");
    let lower = s.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find(&needle) {
        let start = from + at;
        if let Some(tag) = parse_tag(&s[start..]) {
            if tag.close && tag.name == name {
                return &s[start + tag.len..];
            }
        }
        from = start + needle.len();
    }
    ""
}

/// The value of attribute `wanted` (entities decoded), if present.
fn attribute(attrs: &str, wanted: &str) -> Option<String> {
    let mut rest = attrs;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if rest.is_empty() {
            return None;
        }
        let name_len = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
            .unwrap_or(rest.len());
        let name = &rest[..name_len];
        rest = rest[name_len..].trim_start();
        let mut value = None;
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let (raw, next) = match after.chars().next() {
                Some(q @ ('"' | '\'')) => match after[1..].find(q) {
                    Some(end) => (&after[1..1 + end], &after[end + 2..]),
                    None => (&after[1..], ""),
                },
                _ => {
                    let end = after
                        .find(|c: char| c.is_ascii_whitespace())
                        .unwrap_or(after.len());
                    (&after[..end], &after[end..])
                }
            };
            value = Some(raw);
            rest = next;
        }
        if name.eq_ignore_ascii_case(wanted) {
            return value.map(decode);
        }
    }
}

/// Decodes the entities in an attribute value.
fn decode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        if c == '&' {
            if let Some((decoded, len)) = entity(rest) {
                out.push(decoded);
                rest = &rest[len..];
                continue;
            }
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

/// The entity at the start of `s` (which starts with `&`), and its length.
fn entity(s: &str) -> Option<(char, usize)> {
    // Only a short way ahead, so a body of bare `&`s stays linear.
    let end = s.bytes().take(12).position(|b| b == b';')?;
    let name = &s[1..end];
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    u32::from_str_radix(hex, 16).ok()?
                }
                None if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
                    digits.parse().ok()?
                }
                _ => return None,
            };
            char::from_u32(code)?
        }
    };
    Some((c, end + 1))
}

/// A link the toast may show: http, https or mailto, with no whitespace or
/// control characters, percent-encoded so it can sit in double quotes.
pub fn safe_href(raw: &str) -> Option<String> {
    let href = raw.trim_matches(|c: char| c.is_ascii_whitespace());
    if href.is_empty()
        || href.len() > HREF_MAX
        || href.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let (scheme, rest) = href.split_once(':')?;
    let mut chars = scheme.chars();
    if !chars.next()?.is_ascii_alphabetic()
        || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let mut rest = rest;
    let ok = match scheme.as_str() {
        "http" | "https" => rest.len() > 2 && rest.starts_with("//"),
        "mailto" => {
            // The addresses only: some mail clients take `?attach=` (a
            // local file) from a mailto link, so its query goes.
            rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
            !rest.is_empty()
        }
        _ => false,
    };
    if !ok {
        return None;
    }
    let mut out = scheme;
    out.push(':');
    for b in rest.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:/?#[]@!$&()*+,;=%".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn markup(input: &str) -> String {
        sanitize(input, usize::MAX).markup
    }

    fn text(input: &str) -> String {
        sanitize(input, usize::MAX).plain
    }

    #[test]
    fn plain_text_passes_and_is_escaped() {
        assert_eq!(markup("hello"), "hello");
        assert_eq!(markup("a < b && c > d"), "a &lt; b &amp;&amp; c &gt; d");
        assert_eq!(text("a < b && c > d"), "a < b && c > d");
        assert_eq!(markup("<3 and < 3 and <"), "&lt;3 and &lt; 3 and &lt;");
        assert_eq!(markup("line\nnext\tx"), "line\nnext\tx");
        assert_eq!(plain("<b>x</b> & y").markup, "&lt;b&gt;x&lt;/b&gt; &amp; y");
        assert_eq!(plain("<b>x</b>").plain, "<b>x</b>");
        assert_eq!(escape("\"'"), "\"'");
    }

    #[test]
    fn the_allowed_tags_survive() {
        assert_eq!(markup("<b>bold</b>"), "<b>bold</b>");
        assert_eq!(text("<b>bold</b>"), "bold");
        assert_eq!(
            markup("<B>x</B> <I>y</i> <u>z</U>"),
            "<b>x</b> <i>y</i> <u>z</u>"
        );
        assert_eq!(markup("<b class=\"x\">x</b >"), "<b>x</b>");
        assert_eq!(
            markup("<a href=\"https://example.com/?a=1&amp;b=2\">link</a>"),
            "<a href=\"https://example.com/?a=1&b=2\">link</a>"
        );
        assert_eq!(text("<a href=\"https://example.com\">link</a>"), "link");
        assert_eq!(
            markup("<a href='mailto:me@example.com'>me</a>"),
            "<a href=\"mailto:me@example.com\">me</a>"
        );
        // A mailto link loses its query (`attach=` in some mail clients).
        assert_eq!(
            safe_href("mailto:me@example.com?attach=/home/me/.ssh/id_ed25519&subject=x"),
            Some("mailto:me@example.com".into())
        );
        assert_eq!(
            safe_href("MAILTO:a@b#x?attach=y"),
            Some("mailto:a@b".into())
        );
        assert_eq!(safe_href("mailto:?attach=/etc/passwd"), None);
        assert_eq!(
            safe_href("https://e.com/?q=1#f"),
            Some("https://e.com/?q=1#f".into())
        );
        assert_eq!(
            markup("<a title=x href=http://example.com>x</a>"),
            "<a href=\"http://example.com\">x</a>"
        );
        assert_eq!(markup("a<br>b<br/>c<BR />d"), "a\nb\nc\nd");
        // An unquoted URL ending in `/` is not a self-closing tag.
        assert_eq!(
            markup("<a href=https://e.com/>x</a>"),
            "<a href=\"https://e.com/\">x</a>"
        );
        assert_eq!(markup("<a href=\"https://e.com/\"/>x</a>"), "x");
    }

    #[test]
    fn unbalanced_tags_are_balanced() {
        assert_eq!(markup("<b>open"), "<b>open</b>");
        assert_eq!(markup("close</b> me"), "close me");
        assert_eq!(markup("<b><i>x</b>y</i>"), "<b><i>x</i></b>y");
        assert_eq!(markup("<b><b><b>x"), "<b><b><b>x</b></b></b>");
        assert_eq!(markup("</a></a><a>"), "");
        let deep = "<b>".repeat(100) + "x";
        let out = markup(&deep);
        assert_eq!(out.matches("<b>").count(), MAX_DEPTH);
        assert_eq!(out.matches("</b>").count(), MAX_DEPTH);
    }

    #[test]
    fn links_must_be_safe() {
        for bad in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            " javascript:alert(1)",
            "java\tscript:alert(1)",
            "jav&#x09;ascript:alert(1)",
            "&#106;avascript:alert(1)",
            "data:text/html,<script>alert(1)</script>",
            "file:///etc/passwd",
            "vbscript:x",
            "/relative",
            "//example.com",
            "http:example.com",
            "https://",
            "https://exa mple.com",
            "",
        ] {
            let input = format!("<a href=\"{bad}\">x</a>");
            assert_eq!(markup(&input), "x", "{bad}");
        }
        assert_eq!(markup("<a>no href</a>"), "no href");
        // The URL cannot leave its quotes.
        assert_eq!(
            markup("<a href='https://e.com/\"><img src=x onerror=alert(1)>'>x</a>"),
            "x",
            "the spaces inside the quotes make it no URL at all"
        );
        assert_eq!(
            markup("<a href='https://e.com/\"<>`'>x</a>"),
            "<a href=\"https://e.com/%22%3C%3E%60\">x</a>"
        );
        assert_eq!(
            markup("<a href=\"https://e.com/\u{e9}\">x</a>"),
            "<a href=\"https://e.com/%C3%A9\">x</a>"
        );
        // No links in links.
        assert_eq!(
            markup("<a href=\"http://a.b\">1<a href=\"http://c.d\">2</a>3</a>"),
            "<a href=\"http://a.b\">12</a>3"
        );
        // Too long for a tag at all: it is text.
        let long = format!("<a href=\"https://e.com/{}\">x</a>", "a".repeat(HREF_MAX));
        assert!(markup(&long).starts_with("&lt;a href="));
        assert_eq!(
            safe_href(&format!("https://e.com/{}", "a".repeat(HREF_MAX))),
            None
        );
    }

    #[test]
    fn other_tags_are_dropped() {
        assert_eq!(markup("<img src=\"x\" onerror=\"alert(1)\">pic"), "pic");
        assert_eq!(markup("<img src=x/>"), "");
        assert_eq!(markup("<span style=\"color:red\">red</span>"), "red");
        assert_eq!(markup("<p>para</p><font color=red>f</font>"), "paraf");
        assert_eq!(markup("<style>body { color: red }</style>after"), "after");
        assert_eq!(
            markup("<SCRIPT type=x>alert('</b>')</script >after"),
            "after"
        );
        assert_eq!(markup("<script>never closed <b>x</b>"), "");
        assert_eq!(markup("a<!-- <b>hidden</b> -->b"), "ab");
        assert_eq!(markup("a<!-- unterminated"), "a");
        assert_eq!(markup("<b onclick=\"x\">y</b>"), "<b>y</b>");
        assert_eq!(markup("<!DOCTYPE html>"), "&lt;!DOCTYPE html&gt;");
        // A quote inside a tag swallows a `>` until it closes.
        assert_eq!(markup("<i title=\">\">x</i>"), "<i>x</i>");
        // A `<` inside a would-be tag means it was not one.
        assert_eq!(markup("<b <i>x</i>"), "&lt;b <i>x</i>");
    }

    #[test]
    fn entities() {
        assert_eq!(
            text("&amp; &lt; &gt; &quot; &apos; &#65; &#x42; &#X43;"),
            "& < > \" ' A B C"
        );
        assert_eq!(
            markup("&lt;b&gt;not bold&lt;/b&gt;"),
            "&lt;b&gt;not bold&lt;/b&gt;"
        );
        assert_eq!(text("&lt;b&gt;not bold&lt;/b&gt;"), "<b>not bold</b>");
        assert_eq!(markup("&#60;script&#62;"), "&lt;script&gt;");
        assert_eq!(
            markup("AT&T &unknown; &amp &#; &#xZZ; &#99999999999;"),
            "AT&amp;T &amp;unknown; &amp;amp &amp;#; &amp;#xZZ; &amp;#99999999999;"
        );
        assert_eq!(text("&nbsp;"), "\u{a0}");
        // Control characters go, decoded or not.
        assert_eq!(text("a&#0;b&#7;c\u{1b}[31md"), "abc[31md");
        // Entities do not make tags.
        assert_eq!(markup("&lt;img src=x&gt;"), "&lt;img src=x&gt;");
    }

    #[test]
    fn long_and_hostile_input_stays_bounded() {
        let long = "<b>".repeat(10_000) + &"&".repeat(100_000);
        let body = sanitize(&long, 4096);
        assert!(
            body.markup.len() <= 4096 + MAX_DEPTH * 4 + 8,
            "{}",
            body.markup.len()
        );
        assert!(body.markup.ends_with("</b>"));

        // Many `<` with no `>`: linear enough to finish at once.
        let many = "<a ".repeat(20_000);
        let start = std::time::Instant::now();
        let body = sanitize(&many, usize::MAX);
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        assert!(!body.markup.contains('<'));

        // Multi-byte text around tags.
        assert_eq!(markup("é<b>ü</b>🦀"), "é<b>ü</b>🦀");
        assert_eq!(markup("<é>"), "&lt;é&gt;");
    }

    /// Checks that `markup` is in the subset: text has only `&amp;`, `&lt;`
    /// and `&gt;` entities and no raw `<` or `>`, tags are exactly ours and
    /// balanced, and links are safe and quoted.
    fn assert_in_subset(markup: &str, input: &str) {
        let mut open: Vec<&str> = Vec::new();
        let mut rest = markup;
        while let Some(c) = rest.chars().next() {
            match c {
                '<' => {
                    let end = rest
                        .find('>')
                        .unwrap_or_else(|| panic!("{input:?}: {markup:?}"));
                    let tag = &rest[..=end];
                    match tag {
                        "<b>" | "<i>" | "<u>" => open.push(&tag[1..2]),
                        "</b>" | "</i>" | "</u>" | "</a>" => {
                            assert_eq!(open.pop(), Some(&tag[2..3]), "{input:?}: {markup:?}");
                        }
                        _ => {
                            let href = tag
                                .strip_prefix("<a href=\"")
                                .and_then(|t| t.strip_suffix("\">"))
                                .unwrap_or_else(|| panic!("tag {tag:?} from {input:?}"));
                            assert!(!open.contains(&"a"), "{input:?}: {markup:?}");
                            assert!(
                                href.starts_with("http://")
                                    || href.starts_with("https://")
                                    || href.starts_with("mailto:"),
                                "{href:?} from {input:?}"
                            );
                            assert!(
                                href.bytes()
                                    .all(|b| b.is_ascii_graphic() && !b"\"'<>`\\".contains(&b)),
                                "{href:?} from {input:?}"
                            );
                            open.push("a");
                        }
                    }
                    rest = &rest[end + 1..];
                }
                '&' => {
                    assert!(
                        ["&amp;", "&lt;", "&gt;"]
                            .iter()
                            .any(|e| rest.starts_with(e)),
                        "{input:?}: {markup:?}"
                    );
                    rest = &rest[1..];
                }
                '>' => panic!("raw > from {input:?}: {markup:?}"),
                c => {
                    assert!(!c.is_control() || c == '\n' || c == '\t', "{input:?}");
                    rest = &rest[c.len_utf8()..];
                }
            }
        }
        assert!(open.is_empty(), "{input:?}: {markup:?}");
    }

    #[test]
    fn adversarial_inputs_stay_in_the_subset() {
        let cases = [
            "<a href=\"https://e.com\"><a href=\"https://f.com\">x</a></a>",
            "<a href=\"https://e.com\"><b>x</a></b>",
            "<b><a href=\"https://e.com\">x</b>y</a>",
            "<a href=\"https://e.com\">unclosed",
            "<a href=https://e.com/>x</a>",
            "<a href=\"https://e.com/\" onclick=\"x\">x</a>",
            "<a href=\"https://e.com/\nx\">x</a>",
            "<a href=\"https://e.com/>\">x</a>",
            "<a href=\"https://e.com/&quot;&gt;&lt;img src=x&gt;\">x</a>",
            "<a href=\"https://e.com/&amp;quot;\">x</a>",
            "<a href=\"https://e.com/&#34;onmouseover=x\">x</a>",
            "<a href=\"https://e.com/'\">x</a>",
            "<a href=\"https:&#x2f;&#x2f;e.com\">x</a>",
            "<a href=\"&#x68;ttps://e.com\">x</a>",
            "<a href=\"javascript&colon;alert(1)\">x</a>",
            "<a href=\"javascript&#58;alert(1)\">x</a>",
            "<a href=\"\u{0}javascript:alert(1)\">x</a>",
            "<a href=\"java\u{0}script:alert(1)\">x</a>",
            "<a href=\"\u{feff}javascript:alert(1)\">x</a>",
            "<a href=\"\u{a0}javascript:alert(1)\">x</a>",
            "<a href=\"mailto:x@y?body=<img src=x>\">x</a>",
            "<A HREF=\"HTTPS://E.COM\">x</A>",
            "<a\nhref=\"https://e.com\">x</a>",
            "<a href=\"https://e.com\"\n>x</a\n>",
            "<img src=\"file:///etc/passwd\">",
            "<IMG SRC=x>",
            "<img\nsrc=x>",
            "<img/src=x>",
            "<<img src=x>img src=x>",
            "<<b>>",
            "<b<img src=x>>",
            "&lt;img src=x&gt;",
            "&#60;img src=x&#62;",
            "&#x3c;img src=x&#x3E;",
            "&lt img src=x &gt",
            "&amp;lt;img src=x&amp;gt;",
            "<font color=red size=7>x</font>",
            "<span style=\"font-size:999px\">x</span>",
            "<p>x</p><ul><li>y</li></ul><h1>z</h1><pre>w</pre><br>",
            "<!-->x<img src=y>",
            "<!--->x-->",
            "<![CDATA[<img src=x>]]>",
            "<?xml version=\"1.0\"?><img src=x>",
            "<!DOCTYPE x [<!ENTITY e \"<img src=x>\">]>&e;",
            "<script>x</script><img src=x>",
            "<script><!--</script><img src=x>-->",
            "<style><img src=x></style>",
            "<scr<script>ipt>x</script>",
            "</script><img src=x>",
            "<b \"x>\">y</b>",
            "<b 'x>'>y</b>",
            "<b x=\"unterminated>y</b>",
            "<a href=\"https://e.com",
            "<a href='https://e.com'\"\">x</a>",
            "\u{0}<\u{0}b>x",
            "<b\u{0}>x</b>",
            "<\u{301}b>x",
            "<b>\u{202e}gpj.exe</b>",
            "<i><u><b><a href=\"http://x.y\">deep</a></b></u></i></i></u></b>",
        ];
        for input in cases {
            let body = sanitize(input, usize::MAX);
            assert_in_subset(&body.markup, input);
            assert!(
                !body
                    .plain
                    .chars()
                    .any(|c| c.is_control() && c != '\n' && c != '\t'),
                "{input:?}"
            );
            // No image, font or style tag ever survives.
            let out = body.markup.to_ascii_lowercase();
            for bad in ["<img", "<font", "<span", "<p>", "<br", "<script", "<style"] {
                assert!(!out.contains(bad), "{bad} in {out:?} from {input:?}");
            }
        }
    }

    #[test]
    fn random_inputs_stay_in_the_subset() {
        const PIECES: &[&str] = &[
            "<",
            ">",
            "</",
            "/>",
            "/",
            "&",
            ";",
            "#",
            "x",
            "X",
            "3",
            "c",
            "\"",
            "'",
            "=",
            " ",
            "\n",
            "\t",
            "\u{0}",
            "\u{1b}",
            "é",
            "🦀",
            "a",
            "b",
            "i",
            "u",
            "br",
            "img",
            "src",
            "href",
            "script",
            "style",
            "font",
            "<!--",
            "-->",
            "&amp;",
            "&lt;",
            "&gt;",
            "&#60;",
            "&#x3c;",
            "&#0;",
            "&quot;",
            "http://",
            "https://e.com/",
            "mailto:",
            "javascript:",
            "<a href=\"",
            "<a href='",
            "<a href=",
            "<b>",
            "</b>",
            "<i>",
            "</a>",
            "<a>",
            "<img ",
        ];
        let mut state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..50_000 {
            let len = (next() % 40) as usize;
            let input: String = (0..len)
                .map(|_| PIECES[(next() % PIECES.len() as u64) as usize])
                .collect();
            assert_in_subset(&sanitize(&input, usize::MAX).markup, &input);
            assert_in_subset(&sanitize(&input, 16).markup, &input);
        }
    }

    #[test]
    fn many_script_tags_stay_fast() {
        // Each <script> looks ahead for its end; the body is cut to 16 KiB
        // before it gets here, but try 64 KiB.
        let input = "<script></script>".repeat(64 * 1024 / 17);
        let start = std::time::Instant::now();
        let body = sanitize(&input, 32 * 1024);
        assert!(body.markup.is_empty());
        assert!(
            start.elapsed() < std::time::Duration::from_secs(2),
            "{:?}",
            start.elapsed()
        );
    }
}
