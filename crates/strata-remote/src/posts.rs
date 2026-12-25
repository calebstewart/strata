//! What the relay and the intake channel post (docs/proposals/
//! phone-approvals.md, "Conversation relay" and "Intake channel"): a
//! prompt, a turn's final reply, the working line, a divider, the
//! intake's proposal card and its GitHub notice. Built here from the
//! state alone; `discord` sends them.
//!
//! Everything an agent or the orchestrator wrote is escaped
//! ([`card::escape`], [`render`]), and nothing is ever sent with allowed
//! mentions.

use serde::Deserialize;
use twilight_model::channel::message::component::{ButtonStyle, FileDisplay, UnfurledMediaItem};
use twilight_model::channel::message::Component;

use crate::card::{button, container, escape, row, separator, text};
use crate::relay::{End, Final, Item};
use crate::render;

const REPLY: u32 = 0x5865F2;
const PROMPT: u32 = 0x80848E;
const PROPOSAL: u32 = 0x23A55A;
const GREY: u32 = 0x4E5058;

/// A reply's text in the message, at most: the rest goes in a file. A
/// message holds 4,000 characters of text in all.
pub const REPLY_CHARS: usize = 3400;
/// A prompt's text in the message, at most.
pub const PROMPT_CHARS: usize = 3500;
/// The most of a brief a proposal card shows whole, as Allow's limits.
pub const BRIEF_CHARS: usize = 2500;
pub const BRIEF_LINES: usize = 40;

/// A message to post.
#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub components: Vec<Component>,
    /// `(name, contents)`, attached.
    pub file: Option<(String, String)>,
    /// Sent without a push notification.
    pub silent: bool,
}

fn file_display(name: &str) -> Component {
    Component::File(FileDisplay {
        file: UnfurledMediaItem {
            content_type: None,
            height: None,
            proxy_url: None,
            url: format!("attachment://{name}"),
            width: None,
        },
        id: None,
        spoiler: None,
    })
}

/// A prompt, as the channel shows it: "You · at the desk", or "You ·
/// from phone" for one sent with `/prompt`.
pub fn prompt(item: &Item) -> Message {
    let from = if item.via_phone() {
        "from phone"
    } else {
        "at the desk"
    };
    let mut body = escape(item.text.as_deref().unwrap_or(""), PROMPT_CHARS);
    let notes = item
        .design_notes
        .as_ref()
        .and_then(|n| n["notes"].as_array())
        .map_or(0, Vec::len);
    let mut extra = Vec::new();
    if notes > 0 {
        extra.push(format!("+ {notes} design notes"));
    }
    if !item.attachments.is_empty() {
        extra.push(format!("+ {} attachments", item.attachments.len()));
    }
    if !extra.is_empty() {
        body.push_str(&format!("\n-# {}", extra.join(" · ")));
    }
    Message {
        components: vec![container(
            PROMPT,
            vec![text(format!("-# You · {from}\n{body}"))],
        )],
        file: None,
        silent: true,
    }
}

/// "Read ×9 · Bash ×4 · 6 min · $0.38 so far".
pub fn footer(tools: &[(String, u32)], duration_ms: Option<i64>, cost: Option<f64>) -> String {
    let mut parts: Vec<String> = tools
        .iter()
        .map(|(t, n)| format!("{} ×{n}", escape(t, 40)))
        .collect();
    if let Some(ms) = duration_ms.filter(|ms| *ms > 0) {
        let secs = ms / 1000;
        parts.push(if secs < 60 {
            format!("{secs} s")
        } else {
            format!("{} min", secs / 60)
        });
    }
    if let Some(cost) = cost {
        parts.push(format!("${cost:.2} so far"));
    }
    parts.join(" · ")
}

/// The custom id of the "Open at desk" button on a reply: it also marks
/// the last item the reply covered, for catching up after a restart.
pub fn marker_id(item: &str) -> String {
    format!("od:{item}")
}

/// The item a reply's button marks, from its custom id.
pub fn marker_of(custom_id: &str) -> Option<&str> {
    custom_id.strip_prefix("od:").filter(|i| !i.is_empty())
}

/// A turn's final reply. `who` is the session's title (or "intake").
pub fn reply(who: &str, f: &Final) -> Message {
    let (body, cut) = render::reply(&f.blocks, REPLY_CHARS);
    let mut head = format!("-# {} · reply", escape(who, 100));
    match &f.end {
        End::Interrupted => head.push_str(" · **interrupted**"),
        End::Failed(why) => head.push_str(&format!(" · **turn failed: {}**", escape(why, 60))),
        End::Done | End::Earlier => {}
    }
    let file = cut.then(|| {
        let at = f.at / 1000;
        (format!("reply-{at}.md"), f.text.clone())
    });
    if let Some((_, whole)) = &file {
        head.push_str(&format!(
            " · {} characters: the rest is in the file",
            whole.chars().count()
        ));
    }
    let mut parts = vec![text(if body.is_empty() {
        head
    } else {
        format!("{head}\n{body}")
    })];
    if let Some((name, _)) = &file {
        parts.push(file_display(name));
    }
    parts.push(separator());
    let foot = footer(&f.tools, f.duration_ms, f.cost_usd);
    if !foot.is_empty() {
        parts.push(text(format!("-# {foot}")));
    }
    parts.push(row(vec![button(
        marker_id(&f.last),
        "Open at desk",
        ButtonStyle::Secondary,
    )]));
    Message {
        components: vec![container(REPLY, parts)],
        file,
        silent: false,
    }
}

/// The working line, edited in place while a turn runs.
pub fn working(tools: &[(String, u32)], now: &str, since: i64, at: i64) -> Message {
    let mut line = format!("⏳ Working · {}", footer(tools, Some(at - since), None));
    if !now.is_empty() {
        line.push_str(&format!(" · now: **{}**", escape(now, 60)));
    }
    Message {
        components: vec![text(format!("-# {line}"))],
        file: None,
        silent: true,
    }
}

/// One quiet line: a divider, a catch-up's summary, a note.
pub fn line(words: &str) -> Message {
    Message {
        components: vec![text(format!("-# {words}"))],
        file: None,
        silent: true,
    }
}

/// The intake's proposal card, as the `intake` part has it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub title: String,
    pub branch: String,
    pub brief: String,
    #[serde(default)]
    pub model: Option<String>,
    /// `plan`: the session designs first, in plan mode.
    #[serde(default)]
    pub mode: Option<String>,
    pub proposed_at: i64,
}

/// What a proposal card offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// The card shows the whole brief: **Start session**.
    Shown,
    /// Too long, with `allow-oversized` on: the brief is in the file, and
    /// the card offers **Start (see file)**.
    InFile,
    /// No Start, and why: **Open at desk**.
    Withheld(&'static str),
}

/// A character that draws as nothing or out of order.
pub fn hidden(c: char) -> bool {
    matches!(c,
        '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
        || (c.is_control() && c != '\n' && c != '\t')
}

/// When Start is offered from the phone: as Allow is, for what the card
/// shows whole (docs/proposals/phone-approvals.md, "Start session").
pub fn start_policy(p: &Proposal, allow_oversized: bool) -> Start {
    let all = [&p.title, &p.branch, &p.brief];
    if all.iter().any(|t| t.chars().any(hidden)) {
        return Start::Withheld("It has characters that don't show. Start it at your desk.");
    }
    if p.brief.chars().count() <= BRIEF_CHARS && p.brief.lines().count() <= BRIEF_LINES {
        return Start::Shown;
    }
    if allow_oversized {
        Start::InFile
    } else {
        Start::Withheld("The brief is too long to show here. Start it at your desk.")
    }
}

/// The custom id of a proposal's Start button.
pub fn start_id(project: i64, p: &Proposal) -> String {
    format!("st:{project}:{}", p.proposed_at)
}

/// `(project, proposedAt)` from a Start button's custom id.
pub fn start_of(custom_id: &str) -> Option<(i64, i64)> {
    let mut parts = custom_id.strip_prefix("st:")?.split(':');
    let project = parts.next()?.parse().ok()?;
    let at = parts.next()?.parse().ok()?;
    parts.next().is_none().then_some((project, at))
}

/// The proposal card, and whether it offers Start.
pub fn proposal(project: i64, p: &Proposal, start: &Start) -> (Message, bool) {
    let mut sub = vec![format!("branch `{}`", p.branch.replace('`', "'"))];
    sub.push(format!(
        "model {}",
        escape(p.model.as_deref().unwrap_or("default"), 40)
    ));
    if p.mode.as_deref() == Some("plan") {
        sub.push("plan mode: designs first".to_owned());
    }
    sub.push(format!("proposed <t:{}:t>", p.proposed_at / 1000));
    let mut parts = vec![text(format!(
        "### Proposed session: {}\n-# {}",
        escape(&p.title, 120),
        sub.join(" · ")
    ))];
    let quoted = |t: &str| {
        t.lines()
            .map(|l| format!("> {}", escape(l, 400)))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let mut file = None;
    match start {
        Start::Shown => {
            parts.push(text(quoted(&p.brief)));
            parts.push(text(format!(
                "-# The whole brief: {} characters.",
                p.brief.chars().count()
            )));
        }
        Start::InFile | Start::Withheld(_) => {
            parts.push(text(quoted(&crate::card::preview(&p.brief))));
            let name = format!("brief-{}.md", p.branch.replace(['/', '\\'], "-"));
            parts.push(text(format!(
                "-# Too long to show here: {} characters, {} lines.{}",
                p.brief.chars().count(),
                p.brief.lines().count(),
                if matches!(start, Start::InFile) {
                    " The whole brief is in the file."
                } else {
                    ""
                }
            )));
            if matches!(start, Start::InFile) {
                parts.push(file_display(&name));
                file = Some((name, p.brief.clone()));
            }
        }
    }
    if let Start::Withheld(why) = start {
        parts.push(text(format!("⚠ {why}")));
    }
    parts.push(separator());
    let mut buttons = Vec::new();
    let starts = !matches!(start, Start::Withheld(_));
    match start {
        Start::Shown => buttons.push(button(
            start_id(project, p),
            "Start session",
            ButtonStyle::Success,
        )),
        Start::InFile => buttons.push(button(
            start_id(project, p),
            "Start (see file)",
            ButtonStyle::Success,
        )),
        Start::Withheld(_) => {}
    }
    buttons.push(button(
        format!("oi:{project}"),
        "Open at desk",
        ButtonStyle::Secondary,
    ));
    parts.push(row(buttons));
    (
        Message {
            components: vec![container(PROPOSAL, parts)],
            file,
            silent: false,
        },
        starts,
    )
}

/// A settled card's grey line.
pub fn settled(words: &str) -> Vec<Component> {
    vec![container(GREY, vec![text(words.to_owned())])]
}

/// A GitHub write the orchestrator proposed: approved at the desk only.
pub fn github(project: i64, write: &serde_json::Value) -> Message {
    let what = match write["kind"].as_str() {
        Some("create") => format!(
            "file an issue: \"{}\"",
            escape(write["title"].as_str().unwrap_or(""), 120)
        ),
        Some("update") => format!(
            "edit issue #{}",
            write["issue"]["number"].as_u64().unwrap_or(0)
        ),
        Some("close_duplicate") => format!(
            "close #{} as a duplicate",
            write["target"]["number"].as_u64().unwrap_or(0)
        ),
        _ => "write to GitHub".to_owned(),
    };
    let repo = escape(write["repo"].as_str().unwrap_or(""), 100);
    Message {
        components: vec![container(
            GREY,
            vec![
                text(format!(
                    "### Wants to {what}\n-# on {repo} · GitHub writes are approved at the desk only."
                )),
                row(vec![button(
                    format!("oi:{project}"),
                    "Open at desk",
                    ButtonStyle::Secondary,
                )]),
            ],
        )],
        file: None,
        silent: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::item;
    use crate::render::Block;

    fn texts(m: &Message) -> String {
        format!("{:?}", m.components)
    }

    fn proposal_of(brief: &str) -> Proposal {
        Proposal {
            title: "Lock: show the date".into(),
            branch: "lock-footer-date".into(),
            brief: brief.into(),
            model: None,
            mode: None,
            proposed_at: 1_797_641_900_000,
        }
    }

    #[test]
    fn a_prompt_is_escaped_and_says_where_it_came_from() {
        let mut p = Item {
            text: Some("@everyone look".into()),
            ..item("p", "prompt")
        };
        let m = prompt(&p);
        assert!(m.silent);
        assert!(texts(&m).contains("You · at the desk"));
        assert!(texts(&m).contains("\\\\@everyone"));
        p.via = Some("phone".into());
        assert!(texts(&prompt(&p)).contains("from phone"));
    }

    #[test]
    fn a_long_reply_carries_the_rest_in_a_file_and_marks_its_last_item() {
        let long = "x".repeat(REPLY_CHARS + 10);
        let f = Final {
            last: "uuid:3".into(),
            blocks: vec![
                Block {
                    kind: "paragraph".into(),
                    markup: Some("short".into()),
                    ..Block::default()
                },
                Block {
                    kind: "paragraph".into(),
                    markup: Some(long.clone()),
                    ..Block::default()
                },
            ],
            text: format!("short\n\n{long}"),
            tools: vec![("Read".into(), 2)],
            duration_ms: Some(130_000),
            cost_usd: Some(1.0),
            end: End::Done,
            at: 1_797_641_900_000,
        };
        let m = reply("flaky-test", &f);
        let (name, whole) = m.file.clone().unwrap();
        assert_eq!(name, "reply-1797641900.md");
        assert_eq!(whole, f.text);
        let t = texts(&m);
        assert!(t.contains("the rest is in the file"));
        assert!(t.contains("Read ×2 · 2 min · $1.00 so far"));
        assert!(t.contains("od:uuid:3"));
        assert_eq!(marker_of("od:uuid:3"), Some("uuid:3"));
        assert_eq!(marker_of("o:3"), None);
        assert!(!m.silent);
    }

    #[test]
    fn start_is_offered_as_allow_is() {
        let p = proposal_of("Goal: the date.");
        assert_eq!(start_policy(&p, false), Start::Shown);
        let (m, starts) = proposal(1, &p, &Start::Shown);
        assert!(starts);
        assert!(texts(&m).contains("st:1:1797641900000"));
        assert_eq!(start_of("st:1:1797641900000"), Some((1, 1_797_641_900_000)));
        assert_eq!(start_of("st:1"), None);

        let long = proposal_of(&"line\n".repeat(BRIEF_LINES + 1));
        assert!(matches!(start_policy(&long, false), Start::Withheld(_)));
        assert_eq!(start_policy(&long, true), Start::InFile);
        let (m, starts) = proposal(1, &long, &Start::InFile);
        assert!(starts);
        assert!(m.file.is_some());
        assert!(texts(&m).contains("Start (see file)"));
        let (m, starts) = proposal(1, &long, &start_policy(&long, false));
        assert!(!starts);
        assert!(!texts(&m).contains("st:1"));

        let sneaky = proposal_of("rm -rf\u{200B} nothing");
        assert!(matches!(start_policy(&sneaky, true), Start::Withheld(_)));
    }
}
