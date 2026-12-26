//! What an agenda row can open (#376): an event's meeting link, its own
//! page, and the description the shade's detail card shows.
//!
//! Feeds are untrusted. A link is kept only when it is `https://`, has no
//! user, password or port, and is at most [`MAX_LINK_LEN`] long. A meeting
//! link must also be on a service in [`is_meeting`]'s list, with that
//! service's path. Free text is never guessed at: the first https address
//! in a location is not taken to be a meeting unless it is one of those.
//! The shell checks the scheme again before it opens anything.

/// The longest link kept, in bytes.
pub const MAX_LINK_LEN: usize = 1024;
/// The longest description kept, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 500;
/// How much of a DESCRIPTION is read for it, in characters: room for
/// markup and Google's block before the text that is kept.
const MAX_DESCRIPTION_SOURCE: usize = 16 * 1024;

/// A checked `https://` link split into its lowercased host and its path
/// (up to `?` or `#`), or `None`.
fn split(url: &str) -> Option<(String, &str)> {
    if url.len() > MAX_LINK_LEN {
        return None;
    }
    let scheme = url.get(..8)?;
    if !scheme.eq_ignore_ascii_case("https://") {
        return None;
    }
    let rest = &url[8..];
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    // No user or port (`@`, `:`), nothing escaped, no empty label.
    if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        || host.split('.').any(str::is_empty)
    {
        return None;
    }
    // Nothing a browser would not take as part of a URL.
    if url
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '<' | '>' | '\\' | '`'))
    {
        return None;
    }
    let after = &rest[end..];
    let path = &after[..after.find(['?', '#']).unwrap_or(after.len())];
    Some((host.to_ascii_lowercase(), path))
}

/// `url` as an https link worth opening, or `None`.
pub fn https(url: &str) -> Option<String> {
    let url = url.trim();
    split(url).map(|_| url.to_owned())
}

fn on(host: &str, domain: &str) -> bool {
    host == domain
        || host
            .strip_suffix(domain)
            .is_some_and(|sub| sub.ends_with('.'))
}

fn all(s: &str, ok: impl Fn(u8) -> bool) -> bool {
    !s.is_empty() && s.bytes().all(ok)
}

/// Whether `url` is a Google Meet, Zoom or Teams meeting.
pub fn is_meeting(url: &str) -> bool {
    let Some((host, path)) = split(url) else {
        return false;
    };
    let path = path.strip_suffix('/').unwrap_or(path);
    if host == "meet.google.com" {
        // abc-defg-hij
        let groups: Vec<&str> = path.trim_start_matches('/').split('-').collect();
        return path.starts_with('/')
            && groups.len() == 3
            && groups
                .iter()
                .zip([3, 4, 3])
                .all(|(g, n)| g.len() == n && all(g, |b| b.is_ascii_lowercase()));
    }
    if on(&host, "zoom.us") || on(&host, "zoomgov.com") {
        let mut parts = path.trim_start_matches('/').split('/');
        let (Some(kind), Some(id), None) = (parts.next(), parts.next(), parts.next()) else {
            return false;
        };
        return match kind {
            "j" | "w" => all(id, |b| b.is_ascii_digit()),
            "my" => all(id, |b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
            _ => false,
        };
    }
    if host == "teams.microsoft.com" {
        return ["/l/meetup-join/", "/meet/"]
            .iter()
            .any(|p| path.len() > p.len() && path.starts_with(p));
    }
    if host == "teams.live.com" {
        return path.len() > "/meet/".len() && path.starts_with("/meet/");
    }
    false
}

/// Whether `url` is an event's page on Google Calendar.
fn is_google_event(url: &str) -> bool {
    let Some((host, path)) = split(url) else {
        return false;
    };
    let query = url.split_once('?').map(|(_, q)| q).unwrap_or("");
    // /calendar/event, or /calendar/u/0/event for a signed-in account.
    let account = path
        .strip_prefix("/calendar/u/")
        .and_then(|p| p.strip_suffix("/event"))
        .is_some_and(|n| all(n, |b| b.is_ascii_digit()));
    let page = match host.as_str() {
        "calendar.google.com" => path == "/calendar/event" || account,
        "www.google.com" => path == "/calendar/event",
        _ => false,
    };
    page && query
        .split(['&', '#'])
        .any(|kv| kv.starts_with("eid=") && kv.len() > 4)
}

/// The addresses written out in `text`, as the shell's links.js finds
/// them: `http://` or `https://` (any case), not run on from a letter or
/// digit, up to a space, a quote, `<`, `>` or a backtick, without trailing
/// punctuation or an unpaired closing bracket.
fn addresses(text: &str) -> impl Iterator<Item = &str> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    let mut found = Vec::new();
    while let Some(i) = lower[from..].find("http").map(|i| i + from) {
        from = i + 4;
        let rest = &lower[i..];
        if !(rest.starts_with("https://") || rest.starts_with("http://")) {
            continue;
        }
        if text[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        {
            continue;
        }
        let len = text[i..]
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`'))
            .unwrap_or(text.len() - i);
        from = i + len.max(1);
        // Too long to be kept anyway; trimming it would cost a count per
        // character.
        if len > MAX_LINK_LEN + 8 {
            continue;
        }
        let mut url = &text[i..i + len];
        while let Some(c) = url.chars().next_back() {
            let opener = match c {
                ')' => Some('('),
                ']' => Some('['),
                '}' => Some('{'),
                _ => None,
            };
            let unpaired = opener.is_some_and(|o| url.matches(o).count() < url.matches(c).count());
            if ".,;:!?'*".contains(c) || unpaired {
                url = &url[..url.len() - 1];
            } else {
                break;
            }
        }
        found.push(url);
    }
    found.into_iter()
}

/// The first meeting link written out in `text`.
pub fn meeting_in(text: &str) -> Option<String> {
    addresses(text).find(|u| is_meeting(u)).map(str::to_owned)
}

/// The first Google Calendar event page written out in `text`.
pub fn event_page_in(text: &str) -> Option<String> {
    addresses(text)
        .find(|u| is_google_event(u))
        .map(str::to_owned)
}

/// HTML tags Google writes into some descriptions, dropped from the text
/// (a `<br>` or a block ends a line). Any other `<…>`, such as the
/// `<https://…>` Teams wraps its links in, stays.
const TAGS: &[&str] = &[
    "a", "b", "i", "u", "em", "strong", "span", "font", "p", "div", "br", "ul", "ol", "li", "html",
    "body", "small", "big",
];
const BREAKS: &[&str] = &["br", "p", "div", "li", "ul", "ol"];

/// `text` without the tags in [`TAGS`] and with the common entities decoded.
fn strip_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    // The next `>` at or after `at`, found once and reused, so text full
    // of `<` costs one pass rather than one per `<`.
    let mut close: Option<usize> = None;
    while let Some(i) = text[at..].find('<').map(|i| i + at) {
        out.push_str(&text[at..i]);
        if close.is_none_or(|c| c < i) {
            close = text[i..].find('>').map(|c| c + i);
        }
        let name: String = text[i + 1..]
            .trim_start_matches('/')
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .take(8)
            .collect::<String>()
            .to_ascii_lowercase();
        match close {
            Some(end) if TAGS.contains(&name.as_str()) => {
                if BREAKS.contains(&name.as_str()) {
                    out.push('\n');
                }
                at = end + 1;
            }
            _ => {
                out.push('<');
                at = i + 1;
            }
        }
    }
    let rest = &text[at..];
    out.push_str(rest);
    for (entity, c) in [
        ("&nbsp;", " "),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ] {
        out = out.replace(entity, c);
    }
    out
}

/// What the detail card shows of a DESCRIPTION, already unescaped (with
/// its line breaks): Google's invitation block (`-::~:~::~:…` to
/// `…::~:~::-`, the Meet and dial-in boilerplate) cut out, tags dropped,
/// control characters but line breaks made spaces, blank lines folded to
/// one, cut to [`MAX_DESCRIPTION_CHARS`]. `None` when nothing is left.
pub fn description(text: &str) -> Option<String> {
    // Far more than is kept, so a huge description costs little.
    let text = match text.char_indices().nth(MAX_DESCRIPTION_SOURCE) {
        Some((cut, _)) => &text[..cut],
        None => text,
    };
    let mut kept = String::with_capacity(text.len().min(4 * MAX_DESCRIPTION_CHARS));
    let mut rest = text;
    // The block opens and closes with the same marker line; one that never
    // closes runs to the end.
    let marker_end = |s: &str| s.find("::-").map(|e| e + 3);
    while let Some(i) = rest.find("-::~") {
        kept.push_str(&rest[..i]);
        let after_open = marker_end(&rest[i..]).map(|e| &rest[i + e..]).unwrap_or("");
        rest = after_open
            .find("-::~")
            .and_then(|j| marker_end(&after_open[j..]).map(|e| &after_open[j + e..]))
            .unwrap_or("");
    }
    kept.push_str(rest);
    let flat: String = strip_html(&kept)
        .chars()
        .map(|c| if c != '\n' && c.is_control() { ' ' } else { c })
        .collect();
    let mut lines: Vec<String> = Vec::new();
    for line in flat.split('\n') {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() && lines.last().is_none_or(|l| l.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    let joined = lines.join("\n");
    if joined.is_empty() {
        return None;
    }
    if joined.chars().count() <= MAX_DESCRIPTION_CHARS {
        return Some(joined);
    }
    let mut cut: String = joined.chars().take(MAX_DESCRIPTION_CHARS - 1).collect();
    cut.truncate(cut.trim_end().len());
    cut.push('…');
    Some(cut)
}
