//! A request as a Discord card (Components V2): one container with the
//! request, its input in a code block, and its buttons. Also the card it
//! becomes once answered, and the card's fingerprint.
//!
//! Everything an agent wrote is escaped for Discord's markdown, so it
//! cannot style, link or hide text. The input goes in a code block, where
//! markdown does not apply; `policy::fits` keeps out the backticks that
//! could close it. Mentions never ping: every message is sent with no
//! allowed mentions.
//!
//! The fingerprint covers what the user sees and clicks: every text
//! display, every button (its id, label and state) and the accent, in
//! order. A click is applied only if the message it came from still has
//! the fingerprint strata posted (click.rs): an edit by anyone holding the
//! bot's token changes it.

use sha2::{Digest, Sha256};
use twilight_model::channel::message::component::{
    ActionRow, Button, ButtonStyle, Container, FileDisplay, Section, Separator, TextDisplay,
    UnfurledMediaItem,
};
use twilight_model::channel::message::Component;

use crate::policy::Allow;
use crate::request::Request;

const PENDING: u32 = 0xF0B232;
const QUESTION: u32 = 0x5865F2;
const SETTLED: u32 = 0x4E5058;
/// How much of an input a card previews when it does not show it whole.
const PREVIEW_LINES: usize = 8;
const PREVIEW_CHARS: usize = 600;
/// The most characters of any other text an agent wrote.
const TEXT_CHARS: usize = 300;
/// A question's options shown as buttons; more go to the desk.
const MAX_PICKS: usize = 5;

/// A card to post: its components, and the file it carries, if any.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub components: Vec<Component>,
    /// `(name, contents)`: the whole input, when it is too long for the
    /// card.
    pub file: Option<(String, String)>,
    /// The card offers Allow.
    pub allows: bool,
}

/// What a card offers besides the policy's choice.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Free text from the phone (`free-text`): Deny with a reason, and
    /// "Other…" on questions.
    pub free_text: bool,
}

/// `text` with Discord's markdown escaped, cut to `max` characters.
pub fn escape(text: &str, max: usize) -> String {
    let mut out = String::new();
    for (i, c) in text.chars().enumerate() {
        if i == max {
            out.push('…');
            break;
        }
        if matches!(
            c,
            '\\' | '*'
                | '_'
                | '~'
                | '`'
                | '|'
                | '>'
                | '#'
                | '-'
                | '['
                | ']'
                | '('
                | ')'
                | '<'
                | '@'
        ) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `text` in a code block. The caller makes sure it holds no "```" when it
/// is meant to be read as written; a preview breaks any such run.
fn code(text: &str) -> String {
    format!("```\n{}\n```", text.replace("```", "`\u{200B}``"))
}

/// The first lines of `text`, for a card that does not show it whole.
pub(crate) fn preview(text: &str) -> String {
    let mut out: String = text
        .lines()
        .take(PREVIEW_LINES)
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(PREVIEW_CHARS)
        .collect();
    if out.len() < text.len() {
        out.push('…');
    }
    out
}

pub(crate) fn text(content: impl Into<String>) -> Component {
    Component::TextDisplay(TextDisplay {
        content: content.into(),
        id: None,
    })
}

pub(crate) fn button(custom_id: String, label: &str, style: ButtonStyle) -> Component {
    Component::Button(Button {
        custom_id: Some(custom_id),
        disabled: false,
        emoji: None,
        id: None,
        label: Some(label.into()),
        sku_id: None,
        style,
        url: None,
    })
}

pub(crate) fn row(buttons: Vec<Component>) -> Component {
    Component::ActionRow(ActionRow {
        components: buttons,
        id: None,
    })
}

pub(crate) fn separator() -> Component {
    Component::Separator(Separator {
        divider: Some(true),
        id: None,
        spacing: None,
    })
}

pub(crate) fn container(accent: u32, components: Vec<Component>) -> Component {
    Component::Container(Container {
        accent_color: Some(Some(accent)),
        components,
        id: None,
        spoiler: None,
    })
}

/// "flaky-test wants to run Bash", and under it the project, the request
/// and when it was asked (Discord shows the time in the phone's own zone).
fn heading(r: &Request, what: &str) -> Component {
    let mut sub = Vec::new();
    if let Some(project) = &r.project_name {
        sub.push(escape(project, TEXT_CHARS));
    }
    sub.push(format!("request {}", r.id));
    sub.push(format!("<t:{}:t>", r.asked_at / 1000));
    text(format!(
        "### {} {what}\n-# {}",
        escape(&r.agent_name, TEXT_CHARS),
        sub.join(" · ")
    ))
}

/// The card for a waiting permission request. `allow` is the policy's
/// choice for it.
pub fn permission(r: &Request, allow: &Allow, opts: Options) -> Card {
    let what = if r.tool == "Bash" {
        "wants to run Bash".to_owned()
    } else {
        format!("wants to use {}", escape(&r.tool, 128))
    };
    let target = r.target.clone().unwrap_or_else(|| r.summary.clone());
    let mut parts = vec![heading(r, &what)];
    let mut file = None;
    match allow {
        Allow::Shown => parts.push(text(code(&target))),
        Allow::InFile(whole) => {
            parts.push(text(code(&preview(whole))));
            parts.push(text(format!(
                "⚠ Too long to show here: {} characters, {} lines. The whole input is in the file.",
                whole.chars().count(),
                whole.lines().count()
            )));
            let name = format!("request-{}.txt", r.id);
            parts.push(Component::File(FileDisplay {
                file: UnfurledMediaItem {
                    content_type: None,
                    height: None,
                    proxy_url: None,
                    url: format!("attachment://{name}"),
                    width: None,
                },
                id: None,
                spoiler: None,
            }));
            file = Some((name, whole.clone()));
        }
        Allow::Withheld(why) => {
            parts.push(text(code(&preview(&target))));
            parts.push(text(format!("⚠ {why}")));
        }
    }
    let notes: Vec<String> = [
        r.description
            .as_deref()
            .map(|d| format!("> {}", escape(d, TEXT_CHARS))),
        r.blocked_path
            .as_deref()
            .map(|p| format!("Outside the allowed directories: {}", escape(p, TEXT_CHARS))),
        r.decision_reason.as_deref().map(|d| escape(d, TEXT_CHARS)),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !notes.is_empty() {
        parts.push(text(notes.join("\n")));
    }
    parts.push(separator());

    let id = r.id;
    let mut buttons = Vec::new();
    let allows = !matches!(allow, Allow::Withheld(_));
    match allow {
        Allow::Shown => buttons.push(button(format!("a:{id}"), "Allow", ButtonStyle::Success)),
        Allow::InFile(_) => buttons.push(button(
            format!("a:{id}"),
            "Allow (see file)",
            ButtonStyle::Success,
        )),
        Allow::Withheld(_) => {}
    }
    buttons.push(button(format!("d:{id}"), "Deny", ButtonStyle::Danger));
    if opts.free_text {
        buttons.push(button(
            format!("r:{id}"),
            "Deny with reason…",
            ButtonStyle::Secondary,
        ));
    }
    if !matches!(allow, Allow::Shown) {
        buttons.push(button(
            format!("o:{id}"),
            "Open at desk",
            ButtonStyle::Secondary,
        ));
    }
    parts.push(row(buttons));
    Card {
        components: vec![container(PENDING, parts)],
        file,
        allows,
    }
}

/// The card for a waiting question. One question with one choice and up
/// to five options is answered here; anything else at the desk.
pub fn question(r: &Request, opts: Options) -> Card {
    let id = r.id;
    let one = match r.questions.as_slice() {
        [q] if !q.multi_select && (1..=MAX_PICKS).contains(&q.options.len()) => Some(q),
        _ => None,
    };
    let first = r
        .questions
        .first()
        .map(|q| q.question.as_str())
        .unwrap_or(&r.summary);
    let mut parts = vec![heading(r, "has a question"), text(escape(first, 1000))];
    match one {
        Some(q) => {
            parts.push(separator());
            for (i, option) in q.options.iter().enumerate() {
                let mut line = format!("**{}**", escape(&option.label, 100));
                if let Some(d) = option.description.as_deref().filter(|d| !d.is_empty()) {
                    line.push_str(&format!("\n-# {}", escape(d, TEXT_CHARS)));
                }
                parts.push(Component::Section(Section {
                    accessory: Box::new(button(
                        format!("q:{id}:{i}"),
                        "Pick",
                        ButtonStyle::Primary,
                    )),
                    components: vec![text(line)],
                    id: None,
                }));
            }
        }
        None => parts.push(text("⚠ Answer this one at your desk.")),
    }
    parts.push(separator());
    let mut buttons = Vec::new();
    if one.is_some() && opts.free_text {
        buttons.push(button(format!("x:{id}"), "Other…", ButtonStyle::Secondary));
    }
    buttons.push(button(format!("d:{id}"), "Decline", ButtonStyle::Secondary));
    if one.is_none() {
        buttons.push(button(
            format!("o:{id}"),
            "Open at desk",
            ButtonStyle::Secondary,
        ));
    }
    parts.push(row(buttons));
    Card {
        components: vec![container(QUESTION, parts)],
        file: None,
        allows: false,
    }
}

/// The one grey line a card becomes once its request is gone: "Bash ·
/// allowed from the phone · 14:02". Without the input.
pub fn settled(r: &Request, outcome: &str, at_ms: i64) -> Vec<Component> {
    let what = if r.is_question() {
        "Question".to_owned()
    } else {
        escape(&r.tool, 128)
    };
    vec![container(
        SETTLED,
        vec![text(format!(
            "{what} · {outcome} · <t:{}:t>\n-# {} · request {}",
            at_ms / 1000,
            escape(&r.agent_name, TEXT_CHARS),
            r.id
        ))],
    )]
}

/// The fingerprint of what a message shows and offers: its text, buttons
/// and accents in order, and its attachments' ids. Ids Discord adds to
/// components, and media URLs it rewrites, are left out.
pub fn fingerprint(components: &[Component], attachments: &[u64]) -> String {
    fn walk(c: &Component, out: &mut Vec<String>) {
        match c {
            Component::TextDisplay(t) => out.push(format!("t:{}", t.content)),
            Component::Button(b) => out.push(format!(
                "b:{}:{}:{}",
                b.custom_id.as_deref().unwrap_or(""),
                b.label.as_deref().unwrap_or(""),
                b.disabled
            )),
            Component::Container(k) => {
                out.push(format!("c:{:?}", k.accent_color.flatten()));
                k.components.iter().for_each(|c| walk(c, out));
            }
            Component::ActionRow(r) => {
                out.push("r".into());
                r.components.iter().for_each(|c| walk(c, out));
            }
            Component::Section(s) => {
                out.push("s".into());
                s.components.iter().for_each(|c| walk(c, out));
                walk(&s.accessory, out);
            }
            Component::File(_) => out.push("f".into()),
            Component::Separator(_) => out.push("-".into()),
            other => out.push(format!("?{:?}", other.kind())),
        }
    }
    let mut parts = Vec::new();
    components.iter().for_each(|c| walk(c, &mut parts));
    parts.extend(attachments.iter().map(|a| format!("a:{a}")));
    let digest = Sha256::digest(serde_json::to_vec(&parts).unwrap_or_default());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::policy;
    use crate::request::{bash, Question, QuestionOption};

    fn texts(components: &[Component]) -> Vec<String> {
        let mut out = Vec::new();
        fn walk(c: &Component, out: &mut Vec<String>) {
            match c {
                Component::TextDisplay(t) => out.push(t.content.clone()),
                Component::Container(k) => k.components.iter().for_each(|c| walk(c, out)),
                Component::Section(s) => s.components.iter().for_each(|c| walk(c, out)),
                _ => {}
            }
        }
        components.iter().for_each(|c| walk(c, &mut out));
        out
    }

    fn buttons(components: &[Component]) -> Vec<(String, String)> {
        let mut out = Vec::new();
        fn walk(c: &Component, out: &mut Vec<(String, String)>) {
            match c {
                Component::Button(b) => out.push((
                    b.custom_id.clone().unwrap_or_default(),
                    b.label.clone().unwrap_or_default(),
                )),
                Component::Container(k) => k.components.iter().for_each(|c| walk(c, out)),
                Component::ActionRow(r) => r.components.iter().for_each(|c| walk(c, out)),
                Component::Section(s) => walk(&s.accessory, out),
                _ => {}
            }
        }
        components.iter().for_each(|c| walk(c, &mut out));
        out
    }

    fn ids(card: &Card) -> Vec<String> {
        buttons(&card.components).into_iter().map(|b| b.0).collect()
    }

    #[test]
    fn a_command_shown_whole_offers_allow_and_deny() {
        let r = bash(7, "cargo test -p strata-core");
        let card = permission(&r, &policy::allow(&r, false, None), Options::default());
        assert!(card.allows);
        assert_eq!(ids(&card), ["a:7", "d:7"]);
        let t = texts(&card.components);
        assert!(t[0].starts_with(
            "### flaky\\-test wants to run Bash\n-# strata · request 7 · <t:1797641854:t>"
        ));
        assert_eq!(t[1], "```\ncargo test -p strata-core\n```");
        assert!(card.file.is_none());
    }

    #[test]
    fn a_withheld_command_offers_deny_and_the_desk() {
        let r = bash(8, &"echo x\n".repeat(60));
        let card = permission(
            &r,
            &policy::allow(&r, false, None),
            Options { free_text: true },
        );
        assert!(!card.allows);
        assert_eq!(ids(&card), ["d:8", "r:8", "o:8"]);
        assert!(texts(&card.components)
            .iter()
            .any(|t| t.starts_with("⚠ Too long")));
    }

    #[test]
    fn an_oversized_command_goes_whole_in_a_file() {
        let long = format!("echo {}", "x".repeat(3000));
        let r = bash(9, &long);
        let card = permission(&r, &policy::allow(&r, true, None), Options::default());
        assert!(card.allows);
        assert_eq!(card.file, Some(("request-9.txt".into(), long)));
        assert_eq!(
            buttons(&card.components)[0],
            ("a:9".into(), "Allow (see file)".into())
        );
        assert_eq!(ids(&card), ["a:9", "d:9", "o:9"]);
    }

    #[test]
    fn what_an_agent_wrote_cannot_style_or_escape_its_block() {
        assert_eq!(
            escape("**bold** [x](http://a) @everyone", 100),
            "\\*\\*bold\\*\\* \\[x\\]\\(http://a\\) \\@everyone"
        );
        assert_eq!(escape("abcdef", 3), "abc…");
        // A preview of a withheld input breaks any run of backticks.
        let r = bash(1, "echo ```\nrm -rf ~");
        let card = permission(&r, &policy::allow(&r, false, None), Options::default());
        assert!(!card.allows);
        let block = &texts(&card.components)[1];
        assert_eq!(block.matches("```").count(), 2, "{block}");
    }

    #[test]
    fn a_question_with_a_few_options_is_picked_here() {
        let mut r = bash(5, "x");
        r.kind = "question".into();
        r.tool = "AskUserQuestion".into();
        r.questions = vec![Question {
            question: "Which fix?".into(),
            header: None,
            options: vec![
                QuestionOption {
                    label: "Retry".into(),
                    description: Some("Smallest".into()),
                },
                QuestionOption {
                    label: "Lock".into(),
                    description: None,
                },
            ],
            multi_select: false,
        }];
        let card = question(&r, Options::default());
        assert_eq!(ids(&card), ["q:5:0", "q:5:1", "d:5"]);
        assert_eq!(
            ids(&question(&r, Options { free_text: true })),
            ["q:5:0", "q:5:1", "x:5", "d:5"]
        );
        r.questions[0].multi_select = true;
        assert_eq!(ids(&question(&r, Options::default())), ["d:5", "o:5"]);
    }

    #[test]
    fn the_fingerprint_follows_what_is_shown() {
        let r = bash(7, "cargo test");
        let card = permission(&r, &policy::allow(&r, false, None), Options::default());
        let fp = fingerprint(&card.components, &[]);
        assert_eq!(fp, fingerprint(&card.components, &[]));
        let other = permission(
            &bash(7, "rm -rf ~"),
            &policy::Allow::Shown,
            Options::default(),
        );
        assert_ne!(fp, fingerprint(&other.components, &[]));
        assert_ne!(fp, fingerprint(&card.components, &[42]));
        // Ids Discord adds do not count.
        let mut with_ids = card.components.clone();
        if let Component::Container(k) = &mut with_ids[0] {
            k.id = Some(1);
        }
        assert_eq!(fp, fingerprint(&with_ids, &[]));
        assert_ne!(settled(&r, "allowed from the phone", 0), card.components);
    }
}
