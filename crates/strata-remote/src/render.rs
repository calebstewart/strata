//! An agent's reply as Discord markdown, from the `blocks` strata-core
//! made of it (docs/protocol.md, "Agent messages"), not from its raw text.
//!
//! strata-core already parsed the markdown and made it safe: its inline
//! markup is a fixed set of tags, and a link's text is always its address.
//! Here every piece of text the agent wrote goes through [`escape`], so it
//! cannot style, mention or link anything itself; links are written bare,
//! in angle brackets, so no text can stand for another address. Code goes
//! in fenced blocks, with any run of three backticks broken.

use serde::Deserialize;

use crate::card::escape;

/// One block of a reply, as strata-core parsed it. Kinds this build does
/// not know are skipped.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Block {
    #[serde(rename = "type")]
    pub kind: String,
    pub markup: Option<String>,
    pub level: Option<u8>,
    pub lang: Option<String>,
    pub text: Option<String>,
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub indent: Option<u8>,
    pub marker: Option<String>,
    pub quote: Option<u8>,
}

/// A text the agent wrote, with no length limit here (the caller cuts).
fn plain(text: &str) -> String {
    escape(text, usize::MAX)
}

/// strata-core's markup (`<b>`, `<i>`, `<s>`, `<code>`, `<br>`, `<a>`,
/// with `&amp;`, `&lt;`, `&gt;`) as Discord markdown.
pub fn markup(markup: &str) -> String {
    let mut out = String::new();
    let mut rest = markup;
    let mut in_code = false;
    let mut code = String::new();
    let mut in_link = false;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('<') {
            let Some(end) = after.find('>') else {
                out.push_str(&plain(&unentity(rest)));
                break;
            };
            let tag = &after[..end];
            rest = &after[end + 1..];
            match tag {
                "b" | "/b" => out.push_str("**"),
                "i" | "/i" => out.push('*'),
                "s" | "/s" => out.push_str("~~"),
                "br" | "br/" | "br /" => out.push('\n'),
                "code" => {
                    in_code = true;
                    code.clear();
                }
                "/code" => {
                    in_code = false;
                    out.push_str(&inline_code(&code));
                }
                "/a" => in_link = false,
                t if t.starts_with("a href=\"") => {
                    let href = t["a href=\"".len()..].trim_end_matches('"');
                    // The link's own text is the same address: written once.
                    out.push('<');
                    out.push_str(&link_address(&unentity(href)));
                    out.push('>');
                    in_link = true;
                }
                _ => {}
            }
            continue;
        }
        let end = rest.find('<').unwrap_or(rest.len());
        let text = unentity(&rest[..end]);
        rest = &rest[end..];
        if in_link {
            continue;
        }
        if in_code {
            code.push_str(&text);
        } else {
            out.push_str(&plain(&text));
        }
    }
    out
}

/// Inline code: in backticks when it holds none, else escaped text.
fn inline_code(text: &str) -> String {
    if text.is_empty() {
        String::new()
    } else if text.contains('`') {
        plain(text)
    } else {
        format!("`{text}`")
    }
}

/// A link's address, safe between `<` and `>`: whatever could close the
/// brackets or start markdown is percent-encoded, so no text after it can
/// become a link of its own.
fn link_address(href: &str) -> String {
    let mut out = String::with_capacity(href.len());
    for c in href.chars() {
        if c.is_whitespace()
            || c.is_control()
            || matches!(c, '<' | '>' | '"' | '`' | '[' | ']' | '(' | ')' | '\\')
        {
            let mut buf = [0; 4];
            for b in c.encode_utf8(&mut buf).bytes() {
                out.push_str(&format!("%{b:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn unentity(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

/// Markup as plain text, for a table's cells.
fn untag(markup: &str) -> String {
    let mut out = String::new();
    let mut rest = markup;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        match rest[start..].find('>') {
            Some(end) => rest = &rest[start + end + 1..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    unentity(&out)
}

/// A code block, with nothing in it that could close it.
pub fn fence(lang: Option<&str>, text: &str) -> String {
    let lang = lang
        .filter(|l| l.len() <= 20 && l.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("");
    format!(
        "```{lang}\n{}\n```",
        text.trim_end_matches('\n').replace("```", "`\u{200B}``")
    )
}

/// One block as Discord markdown, or `None` for a kind not known here.
pub fn block(b: &Block) -> Option<String> {
    let body = match b.kind.as_str() {
        "paragraph" => markup(b.markup.as_deref().unwrap_or("")),
        "heading" => format!("### {}", markup(b.markup.as_deref().unwrap_or(""))),
        "code" => fence(b.lang.as_deref(), b.text.as_deref().unwrap_or("")),
        "table" => {
            let rows: Vec<Vec<String>> = std::iter::once(&b.header)
                .chain(b.rows.iter())
                .map(|r| r.iter().map(|c| untag(c)).collect())
                .collect();
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            let widths: Vec<usize> = (0..columns)
                .map(|i| {
                    rows.iter()
                        .filter_map(|r| r.get(i))
                        .map(|c| c.chars().count().min(40))
                        .max()
                        .unwrap_or(0)
                })
                .collect();
            let line = |r: &Vec<String>| {
                (0..columns)
                    .map(|i| {
                        let c = r.get(i).map(String::as_str).unwrap_or("");
                        format!("{c:<w$}", w = widths[i])
                    })
                    .collect::<Vec<_>>()
                    .join("  ")
                    .trim_end()
                    .to_owned()
            };
            let mut lines = Vec::new();
            for (i, r) in rows.iter().enumerate() {
                lines.push(line(r));
                if i == 0 {
                    lines.push(
                        widths
                            .iter()
                            .map(|w| "─".repeat(*w))
                            .collect::<Vec<_>>()
                            .join("  "),
                    );
                }
            }
            fence(None, &lines.join("\n"))
        }
        "rule" => "───".to_owned(),
        _ => return None,
    };
    let indent = "  ".repeat(usize::from(b.indent.unwrap_or(0).min(6)));
    let marker = match b.marker.as_deref() {
        Some(m) if m.ends_with('.') && m[..m.len() - 1].chars().all(|c| c.is_ascii_digit()) => {
            format!("{m} ")
        }
        Some(_) => "- ".to_owned(),
        None if b.indent.unwrap_or(0) > 0 => "  ".to_owned(),
        None => String::new(),
    };
    let mut text = if marker.is_empty() && indent.is_empty() {
        body
    } else {
        body.lines()
            .enumerate()
            .map(|(i, l)| {
                if i == 0 {
                    format!("{indent}{marker}{l}")
                } else {
                    format!("{indent}{}{l}", " ".repeat(marker.chars().count()))
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    if b.quote.unwrap_or(0) > 0 {
        text = text
            .lines()
            .map(|l| format!("> {l}"))
            .collect::<Vec<_>>()
            .join("\n");
    }
    Some(text)
}

/// A reply's blocks as Discord markdown, cut at the last whole block
/// within `max` characters. Returns the text and whether anything was
/// left out. A first block longer than `max` on its own is cut mid-text.
pub fn reply(blocks: &[Block], max: usize) -> (String, bool) {
    let mut out = String::new();
    let mut count = 0;
    for text in blocks.iter().filter_map(block) {
        let len = text.chars().count() + if out.is_empty() { 0 } else { 2 };
        if count + len > max {
            if out.is_empty() {
                out = text.chars().take(max.saturating_sub(1)).collect();
                out.push('…');
            }
            return (out, true);
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&text);
        count += len;
    }
    (out, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_address_cannot_close_its_brackets() {
        let hostile = "x <a href=\"https://a.example/&gt;[Click](https://evil.example)\">x</a>";
        let out = markup(hostile);
        assert_eq!(
            out,
            "x <https://a.example/%3E%5BClick%5D%28https://evil.example%29>"
        );
        assert_eq!(out.matches('>').count(), 1);
    }

    fn para(m: &str) -> Block {
        Block {
            kind: "paragraph".into(),
            markup: Some(m.into()),
            ..Block::default()
        }
    }

    #[test]
    fn markup_becomes_markdown_and_text_is_escaped() {
        assert_eq!(
            markup("<b>200 runs</b>, no <i>failures</i> &amp; <code>cargo test</code>"),
            "**200 runs**, no *failures* & `cargo test`"
        );
        // What the agent wrote cannot ping, mention or style.
        assert_eq!(
            markup("@everyone &lt;@123&gt; *x*"),
            "\\@everyone \\<\\@123\\> \\*x\\*"
        );
        // Links are bare: one address, no text standing for another.
        assert_eq!(
            markup("see <a href=\"https://example.com/a_b\">https://example.com/a_b</a>"),
            "see <https://example.com/a_b>"
        );
        // Inline code with a backtick in it is escaped text instead.
        assert_eq!(markup("<code>a`b</code>"), "a\\`b");
    }

    #[test]
    fn blocks() {
        let code = Block {
            kind: "code".into(),
            lang: Some("rust".into()),
            text: Some("let x = \"```\";\n".into()),
            ..Block::default()
        };
        assert_eq!(
            block(&code).unwrap(),
            "```rust\nlet x = \"`\u{200B}``\";\n```"
        );
        let item = Block {
            marker: Some("•".into()),
            indent: Some(1),
            ..para("one")
        };
        assert_eq!(block(&item).unwrap(), "  - one");
        let numbered = Block {
            marker: Some("3.".into()),
            ..para("three")
        };
        assert_eq!(block(&numbered).unwrap(), "3. three");
        let quoted = Block {
            quote: Some(2),
            ..para("said")
        };
        assert_eq!(block(&quoted).unwrap(), "> said");
        let table = Block {
            kind: "table".into(),
            header: vec!["path".into(), "<b>s</b>".into()],
            rows: vec![vec!["reader::append".into(), "41.2".into()]],
            ..Block::default()
        };
        assert_eq!(
            block(&table).unwrap(),
            "```\npath            s\n──────────────  ────\nreader::append  41.2\n```"
        );
        let unknown = Block {
            kind: "image".into(),
            ..Block::default()
        };
        assert_eq!(block(&unknown), None);
    }

    #[test]
    fn a_long_reply_is_cut_at_a_block() {
        let blocks = vec![para(&"a".repeat(10)), para(&"b".repeat(10))];
        assert_eq!(
            reply(&blocks, 100),
            (format!("{}\n\n{}", "a".repeat(10), "b".repeat(10)), false)
        );
        assert_eq!(reply(&blocks, 15), ("a".repeat(10), true));
        let (one, cut) = reply(&[para(&"c".repeat(50))], 10);
        assert!(cut);
        assert_eq!(one.chars().count(), 10);
    }
}
