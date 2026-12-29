//! Replies as markdown: what renders, and that hostile replies cannot run
//! HTML, load anything, or hide where a link goes.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::*;

fn blocks(text: &str) -> Value {
    let out = render(text);
    for b in &out {
        check_block(b);
    }
    serde_json::to_value(out).unwrap()
}

/// The markup of a one-paragraph reply.
fn para(text: &str) -> String {
    let out = blocks(text);
    assert_eq!(out.as_array().unwrap().len(), 1, "{out}");
    assert_eq!(out[0]["type"], "paragraph", "{out}");
    out[0]["markup"].as_str().unwrap().to_owned()
}

/// Every string a block holds is safe: markup only has the subset's tags,
/// balanced, with safe hrefs; nothing has control or bidi characters.
fn check_block(b: &Block) {
    match &b.kind {
        Kind::Paragraph { markup } | Kind::Heading { markup, .. } => check_markup(markup),
        Kind::Code { lang, text, spans } => {
            check_text(text);
            if let Some(spans) = spans {
                assert!(lang.is_some(), "spans without a language");
                let total: usize = spans.iter().map(|s| s.0).sum();
                assert_eq!(total, text.encode_utf16().count(), "spans miss the text");
            }
            if let Some(lang) = lang {
                check_text(lang);
                assert!(!lang.contains(char::is_whitespace));
            }
        }
        Kind::Table { header, rows, .. } => {
            for cell in header.iter().chain(rows.iter().flatten()) {
                check_markup(cell);
            }
        }
        Kind::Rule {} => {}
    }
    check_text(&b.marker);
    assert!(b.indent <= MAX_INDENT && b.quote <= MAX_QUOTE);
}

fn check_text(text: &str) {
    for c in text.chars() {
        assert!(
            !(c.is_control() && c != '\n' && c != '\t'),
            "control character {c:?} in {text:?}"
        );
        assert!(
            !matches!(c, '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'),
            "bidi character {c:?} in {text:?}"
        );
    }
}

fn check_markup(markup: &str) {
    check_text(markup);
    let mut open: Vec<&str> = Vec::new();
    let mut rest = markup;
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let end = rest
            .find('>')
            .unwrap_or_else(|| panic!("unclosed tag in {markup:?}"));
        let tag = &rest[..=end];
        rest = &rest[end + 1..];
        match tag {
            "<b>" | "<i>" | "<s>" | "<code>" => open.push(&tag[1..tag.len() - 1]),
            "</b>" | "</i>" | "</s>" | "</code>" | "</a>" => {
                assert_eq!(
                    open.pop(),
                    Some(&tag[2..tag.len() - 1]),
                    "unbalanced {markup:?}"
                );
            }
            "<br>" => {}
            _ => {
                let href = tag
                    .strip_prefix("<a href=\"")
                    .and_then(|t| t.strip_suffix("\">"))
                    .unwrap_or_else(|| panic!("tag {tag:?} not in the subset: {markup:?}"));
                assert!(
                    href.starts_with("https://")
                        || href.starts_with("http://")
                        || href.starts_with("mailto:"),
                    "href {href:?}"
                );
                assert!(
                    !href.contains(['"', '\'', '<', '>', ' ', '\\']),
                    "href {href:?} could leave its quotes"
                );
                assert!(!open.contains(&"a"), "link in a link: {markup:?}");
                open.push("a");
            }
        }
    }
    assert!(open.is_empty(), "left open: {open:?} in {markup:?}");
    // Every `&` in the text (not in an href) starts one of the entities
    // the escaper writes.
    let mut in_tag = false;
    for (i, c) in markup.char_indices() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ => {}
        }
        if c != '&' || in_tag {
            continue;
        }
        let tail = &markup[i..];
        assert!(
            tail.starts_with("&amp;") || tail.starts_with("&lt;") || tail.starts_with("&gt;"),
            "bare & in {markup:?}"
        );
    }
}

#[test]
fn paragraphs_and_inline_styles() {
    assert_eq!(
        blocks("Then the toast's **Allow** button *works*.\n\nNext ~~not~~ this."),
        json!([
            {"type": "paragraph", "markup": "Then the toast's <b>Allow</b> button <i>works</i>."},
            {"type": "paragraph", "markup": "Next <s>not</s> this."}
        ])
    );
    assert_eq!(para("one\ntwo  \nthree"), "one two<br>three");
    assert_eq!(
        para("run `cargo test` & <wait>"),
        "run <code>cargo test</code> &amp; &lt;wait&gt;"
    );
    assert_eq!(para("`a <b> & c`"), "<code>a &lt;b&gt; &amp; c</code>");
}

#[test]
fn headings_rules_and_quotes() {
    assert_eq!(
        blocks("# Title\n\n### Small *one*\n\n---\n\n> quoted\n>\n> > deeper"),
        json!([
            {"type": "heading", "level": 1, "markup": "Title"},
            {"type": "heading", "level": 3, "markup": "Small <i>one</i>"},
            {"type": "rule"},
            {"type": "paragraph", "markup": "quoted", "quote": 1},
            {"type": "paragraph", "markup": "deeper", "quote": 2}
        ])
    );
}

#[test]
fn lists_carry_their_markers_and_depth() {
    assert_eq!(
        blocks("- **Inbox:** answered\n- nested:\n  1. one\n  2. two\n\n5. five\n6. six\n- [x] done\n- [ ] todo"),
        json!([
            {"type": "paragraph", "markup": "<b>Inbox:</b> answered", "indent": 1, "marker": "•"},
            {"type": "paragraph", "markup": "nested:", "indent": 1, "marker": "•"},
            {"type": "paragraph", "markup": "one", "indent": 2, "marker": "1."},
            {"type": "paragraph", "markup": "two", "indent": 2, "marker": "2."},
            {"type": "paragraph", "markup": "five", "indent": 1, "marker": "5."},
            {"type": "paragraph", "markup": "six", "indent": 1, "marker": "6."},
            {"type": "paragraph", "markup": "☑ done", "indent": 1, "marker": "•"},
            {"type": "paragraph", "markup": "☐ todo", "indent": 1, "marker": "•"}
        ])
    );
    // A loose item's paragraphs: the marker on the first only. An empty
    // item keeps its marker.
    assert_eq!(
        blocks("- first\n\n  more\n- \n- [nested]\n  - deep"),
        json!([
            {"type": "paragraph", "markup": "first", "indent": 1, "marker": "•"},
            {"type": "paragraph", "markup": "more", "indent": 1},
            {"type": "paragraph", "markup": "", "indent": 1, "marker": "•"},
            {"type": "paragraph", "markup": "[nested]", "indent": 1, "marker": "•"},
            {"type": "paragraph", "markup": "deep", "indent": 2, "marker": "◦"}
        ])
    );
}

#[test]
fn code_blocks_are_plain_text_with_a_language() {
    assert_eq!(
        blocks("Run:\n\n```sh title=\"x\"\ncargo test -p strata-core <x> &amp;\n```\n\n    indented\n    code\n"),
        json!([
            {"type": "paragraph", "markup": "Run:"},
            {"type": "code", "lang": "sh", "text": "cargo test -p strata-core <x> &amp;",
             "spans": [[35, ""]]},
            {"type": "code", "lang": null, "text": "indented\ncode"}
        ])
    );
    // Unterminated (a reply cut short): the rest is code.
    assert_eq!(
        blocks("```rust\nfn main() {}"),
        json!([{"type": "code", "lang": "rust", "text": "fn main() {}",
                "spans": [[2, "keyword"], [1, ""], [4, "function"], [5, ""]]}])
    );
    let long = format!("```{}\nx\n```", "a".repeat(100));
    assert_eq!(blocks(&long)[0]["lang"], "a".repeat(24));
}

#[test]
fn tables() {
    assert_eq!(
        blocks("| Tool | **Count** |\n|:-----|------:|\n| `Bash` | 6 |\n| Read | <b>2</b> |"),
        json!([{
            "type": "table",
            "align": ["left", "right"],
            "header": ["Tool", "<b>Count</b>"],
            "rows": [["<code>Bash</code>", "6"], ["Read", "&lt;b&gt;2&lt;/b&gt;"]]
        }])
    );
}

#[test]
fn html_is_text() {
    assert_eq!(
        para("a <b>bold</b> <span style=\"x\">y</span> <script>alert(1)</script>"),
        "a &lt;b&gt;bold&lt;/b&gt; &lt;span style=\"x\"&gt;y&lt;/span&gt; &lt;script&gt;alert(1)&lt;/script&gt;"
    );
    assert_eq!(
        para("x <img src=\"https://e.com/x.png\">"),
        "x &lt;img src=\"https://e.com/x.png\"&gt;"
    );
    // A block of HTML is shown as written, as a code block.
    assert_eq!(
        blocks("<div onclick=\"x()\">\n<img src=x onerror=alert(1)>\n</div>"),
        json!([{"type": "code", "lang": null, "text": "<div onclick=\"x()\">\n<img src=x onerror=alert(1)>\n</div>"}])
    );
    assert_eq!(para("a <!-- hidden --> b"), "a &lt;!-- hidden --&gt; b");
    assert_eq!(
        blocks("<!-- hidden -->"),
        json!([{"type": "code", "lang": null, "text": "<!-- hidden -->"}])
    );
    // Entities decode to text, which is escaped again.
    assert_eq!(
        para("&lt;b&gt;x&lt;/b&gt; &amp;amp;"),
        "&lt;b&gt;x&lt;/b&gt; &amp;amp;"
    );
}

#[test]
fn images_load_nothing() {
    assert_eq!(
        para("see ![a diagram](https://e.com/d.png) and ![](file:///etc/passwd)"),
        "see [image: a diagram] (https://e.com/d.png) and [image: ] (file:///etc/passwd)"
    );
    assert_eq!(
        para("[![badge](https://e.com/b.svg)](https://e.com)"),
        "[image: badge] (https://e.com/b.svg) (<a href=\"https://e.com\">https://e.com</a>)"
    );
}

#[test]
fn links_show_their_target() {
    // The address is the link, never the text.
    assert_eq!(
        para("[the docs](https://e.com/docs?a=1&b=2)"),
        "the docs (<a href=\"https://e.com/docs?a=1&b=2\">https://e.com/docs?a=1&amp;b=2</a>)"
    );
    assert_eq!(
        para("[https://bank.example](https://evil.example)"),
        "https://bank.example (<a href=\"https://evil.example\">https://evil.example</a>)"
    );
    // Text that is the target shows once, as the link.
    assert_eq!(
        para("<https://e.com/a>"),
        "<a href=\"https://e.com/a\">https://e.com/a</a>"
    );
    assert_eq!(
        para("[https://e.com](https://e.com)"),
        "<a href=\"https://e.com\">https://e.com</a>"
    );
    assert_eq!(
        para("<me@e.com>"),
        "<a href=\"mailto:me@e.com\">mailto:me@e.com</a>"
    );
    // Styled text that matches still shows the address after it.
    assert_eq!(
        para("[**https://e.com**](https://e.com)"),
        "<b>https://e.com</b> (<a href=\"https://e.com\">https://e.com</a>)"
    );
    // Quotes and brackets cannot leave the href. (The first is no link
    // at all, as markdown reads it: an autolink to `https://e.com/"`.)
    assert_eq!(
        para("[x](<https://e.com/\"><img src=y>>)"),
        "[x](<a href=\"https://e.com/%22\">https://e.com/%22</a>&lt;img src=y&gt;&gt;)"
    );
    assert_eq!(
        para("[x](https://e.com/'\"onmouseover=a)"),
        "x (<a href=\"https://e.com/%27%22onmouseover=a\">https://e.com/%27%22onmouseover=a</a>)"
    );
    // A reference link resolves the same way.
    assert_eq!(
        para("[docs][d]\n\n[d]: https://e.com"),
        "docs (<a href=\"https://e.com\">https://e.com</a>)"
    );
    // Bare URLs are text.
    assert_eq!(para("go to https://e.com now"), "go to https://e.com now");
}

#[test]
fn unsafe_links_are_text() {
    for (input, want) in [
        (
            "[click](javascript:alert(1))",
            "click (javascript:alert(1))",
        ),
        (
            "[click](JaVaScRiPt:alert(1))",
            "click (JaVaScRiPt:alert(1))",
        ),
        (
            "[passwd](file:///etc/passwd)",
            "passwd (file:///etc/passwd)",
        ),
        (
            "[x](data:text/html,<script>a</script>)",
            "x (data:text/html,&lt;script&gt;a&lt;/script&gt;)",
        ),
        ("[main](src/main.rs)", "main (src/main.rs)"),
        ("[x](//e.com)", "x (//e.com)"),
        ("[x](vbscript:msgbox)", "x (vbscript:msgbox)"),
        ("<file:///etc/passwd>", "file:///etc/passwd"),
        ("<javascript:alert(1)>", "javascript:alert(1)"),
        (
            "[x](mailto:a@e.com?attach=/etc/passwd)",
            "x (<a href=\"mailto:a@e.com\">mailto:a@e.com</a>)",
        ),
    ] {
        assert_eq!(para(input), want, "{input}");
    }
}

#[test]
fn bidi_and_control_characters_go() {
    // As raw characters (already cleaned upstream, but not relied on) and
    // as entities, which markdown decodes.
    let input = "safe \u{202E}txt.exe &#x202E;cod &#8238;x &#x2066;y &#0;z \u{7}\u{1b}[31m";
    let out = para(input);
    assert_eq!(out, "safe txt.exe cod x y \u{FFFD}z [31m");
    let out = blocks("```sh&#x202E;\nls &#x202E; \u{202E}x\n```");
    assert_eq!(out[0]["text"], "ls &#x202E; x");
    assert_eq!(out[0]["lang"], "sh");
    assert_eq!(
        para("[a](https://e.com/&#x202E;x)"),
        "a (<a href=\"https://e.com/x\">https://e.com/x</a>)"
    );
}

/// Runs `f`, failing if it takes too long (pathological inputs stay linear).
fn quick<T>(f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = f();
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "took {:?}",
        start.elapsed()
    );
    out
}

#[test]
fn huge_and_deep_inputs_stay_bounded() {
    let n = super::super::TEXT_MAX;
    let cases = [
        "a\n\n".repeat(n / 3),
        "> ".repeat(n / 2),
        "- ".repeat(n / 2),
        "*a".repeat(n / 2),
        "**".repeat(n / 2),
        "[".repeat(n),
        "[a](".repeat(n / 4),
        "<a ".repeat(n / 3),
        "`".repeat(n),
        "| a ".repeat(n / 4) + "|\n" + &"|---".repeat(n / 4) + "|\n",
        "|a|\n|-|\n".to_owned() + &"|x|\n".repeat(n / 4),
        "&#x202E;".repeat(n / 8),
        "***a ".repeat(n / 5),
    ];
    for case in &cases {
        let out = quick(|| render(case));
        assert!(out.len() <= MAX_BLOCKS, "{} blocks", out.len());
        for b in &out {
            check_block(b);
        }
    }
}

#[test]
fn past_the_budget_the_rest_is_text() {
    let input: String = (0..MAX_BLOCKS + 50)
        .map(|i| format!("para **{i}**\n\n"))
        .collect();
    let out = render(&input);
    assert_eq!(out.len(), MAX_BLOCKS);
    for b in &out {
        check_block(b);
    }
    assert_eq!(
        out[MAX_BLOCKS - 2].kind,
        Kind::Paragraph {
            markup: format!("para <b>{}</b>", MAX_BLOCKS - 2)
        }
    );
    // Nothing is lost: the rest, as written.
    let Kind::Paragraph { markup } = &out[MAX_BLOCKS - 1].kind else {
        panic!("{:?}", out[MAX_BLOCKS - 1]);
    };
    assert!(
        markup.starts_with(&format!("para **{}**<br><br>para", MAX_BLOCKS - 1)),
        "{markup}"
    );
    assert!(markup.ends_with(&format!("para **{}**", MAX_BLOCKS + 49)));

    // A table that does not fit is text too, whole.
    let mut input: String = (0..MAX_BLOCKS - 3).map(|i| format!("p{i}\n\n")).collect();
    input.push_str("|a|\n|-|\n|1|\n|2|\n|3|\n");
    let out = render(&input);
    let Kind::Paragraph { markup } = &out.last().unwrap().kind else {
        panic!();
    };
    assert_eq!(markup, "|a|<br>|-|<br>|1|<br>|2|<br>|3|");
}

#[test]
fn links_cannot_blow_up_the_size() {
    // Each link writes its percent-encoded address twice: 12 bytes a
    // character for each emoji, against 4 in the reply.
    let link = format!("<https://a/{}> ", "\u{1F600}".repeat(500));
    let input = link.repeat(super::super::TEXT_MAX / 501);
    let out = quick(|| render(&input));
    for b in &out {
        check_block(b);
    }
    let size = serde_json::to_string(&out).unwrap().len();
    // Well inside a history (512 KiB) next to the reply's text.
    assert!(size < 256 * 1024, "{size} bytes");
    // Past the budget, the rest is text.
    let Kind::Paragraph { markup } = &out.last().unwrap().kind else {
        panic!();
    };
    assert!(markup.starts_with("&lt;https://a/"), "{}", &markup[..40]);
}

#[test]
fn deep_nesting_is_drawn_at_a_bounded_depth() {
    let out = render(&format!("{}x", "> ".repeat(50)));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].quote, MAX_QUOTE);
    let list: String = (0..20)
        .map(|i| format!("{}- l{i}\n", "  ".repeat(i)))
        .collect();
    let out = render(&list);
    assert_eq!(out.len(), 20);
    assert_eq!(out[19].indent, MAX_INDENT);
    let styles = format!("{}x{}", "<".repeat(0) + &"*_".repeat(20), "_*".repeat(20));
    for b in render(&styles) {
        check_block(&b);
    }
}

#[test]
fn a_mix_of_everything_stays_in_the_subset() {
    // Every pair of hostile fragments, so states that only arise in
    // combination (a link inside emphasis inside a table) are covered.
    let fragments = [
        "**",
        "*",
        "_",
        "~~",
        "`",
        "[",
        "]",
        "(",
        ")",
        "<",
        ">",
        "&",
        "&amp;",
        "&#x202E;",
        "<b>",
        "</b>",
        "<img src=x>",
        "![i](https://e.com/i.png)",
        "[l](https://e.com)",
        "[j](javascript:a)",
        "<https://e.com>",
        "\n",
        "\n\n",
        "> ",
        "- ",
        "1. ",
        "```",
        "| a |",
        "|-|",
        "\\",
        "\"",
        "'",
        "#",
        "---",
        "    ",
    ];
    for a in fragments {
        for b in fragments {
            for c in ["x", "[y](https://e.com/\"q)", "**z**"] {
                let input = format!("{a}{c}{b}{c}{a}");
                for block in render(&input) {
                    check_block(&block);
                }
            }
        }
    }
}

#[test]
fn a_reply_item_carries_its_blocks() {
    let line = json!({
        "type": "assistant", "uuid": "a1", "timestamp": "2026-12-19T10:00:00Z",
        "message": {"content": [{"type": "text", "text": "**Done.** See <b>x</b>"}]}
    })
    .to_string();
    let items = super::super::transcript::items_at(&line, 0, 0, &mut Default::default());
    let item = serde_json::to_value(&items[0]).unwrap();
    assert_eq!(item["kind"], "reply");
    assert_eq!(item["text"], "**Done.** See <b>x</b>");
    assert_eq!(
        item["blocks"],
        json!([{"type": "paragraph", "markup": "<b>Done.</b> See &lt;b&gt;x&lt;/b&gt;"}])
    );
}

#[test]
fn history_highlights_the_replies_it_keeps() {
    let reply = |uuid: &str| {
        json!({
            "type": "assistant", "uuid": uuid, "timestamp": "2026-12-19T10:00:00Z",
            "message": {"content": [{"type": "text", "text": "```rust\nfn main() {}\n```"}]}
        })
        .to_string()
            + "\n"
    };
    let text = reply("a1") + &reply("a2");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    std::fs::write(&path, &text).unwrap();
    let (items, omitted) = super::super::transcript::history(
        &path,
        text.len() as u64,
        1,
        1,
        0,
        &mut Default::default(),
    );
    assert_eq!((items.len(), omitted), (1, 1));
    let item = serde_json::to_value(&items[0]).unwrap();
    assert_eq!(item["id"], "a2:0");
    assert_eq!(
        item["blocks"][0]["spans"][0],
        json!([2, "keyword"]),
        "{item}"
    );
    // As the live stream sends it.
    let live =
        super::super::transcript::items_at(reply("a2").trim_end(), 0, 0, &mut Default::default());
    assert_eq!(items[0], live[0]);
}

/// A transcript of `n` replies, `a0` to `a{n-1}`, each one fenced `code`.
fn replies(n: usize, code: &str) -> (tempfile::TempDir, std::path::PathBuf, u64) {
    let text: String = (0..n)
        .map(|i| {
            json!({
                "type": "assistant", "uuid": format!("a{i}"),
                "timestamp": "2026-12-19T10:00:00Z",
                "message": {"content": [{"type": "text", "text": format!("```rust\n{code}```")}]}
            })
            .to_string()
                + "\n"
        })
        .collect();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s.jsonl");
    std::fs::write(&path, &text).unwrap();
    (dir, path, text.len() as u64)
}

fn highlighted(items: &std::collections::VecDeque<super::super::Item>) -> Vec<bool> {
    items
        .iter()
        .map(|i| {
            let item = serde_json::to_value(i).unwrap();
            item["blocks"][0].get("spans").is_some()
        })
        .collect()
}

#[test]
fn history_highlights_only_the_items_shown() {
    // Kept for a later trim, but past what the subscriber asked for.
    let (_dir, path, len) = replies(10, "fn main() {}\n");
    let (items, omitted) =
        super::super::transcript::history(&path, len, 8, 3, 0, &mut Default::default());
    assert_eq!((items.len(), omitted), (8, 2));
    assert_eq!(
        highlighted(&items),
        [false, false, false, false, false, true, true, true]
    );
}

#[test]
fn highlighting_one_history_is_bounded() {
    // Each reply within its own budget, together past the history's: the
    // newest are highlighted, the older stay plain.
    let code = "// a comment\n".repeat(1000);
    let fit = super::super::HISTORY_HIGHLIGHT / code.len();
    let n = fit + 4;
    let (_dir, path, len) = replies(n, &code);
    let (items, _) =
        super::super::transcript::history(&path, len, n, n, 0, &mut Default::default());
    let mut want = vec![false; n - fit];
    want.extend(vec![true; fit]);
    assert_eq!(highlighted(&items), want);
}

#[test]
fn only_fences_with_a_known_language_are_highlighted() {
    let code = "let x = 1;";
    let cases = [
        // No language: never guessed.
        format!("```\n{code}\n```"),
        format!("~~~\n{code}\n~~~"),
        format!("    {code}\n"),
        // A language nobody knows.
        format!("```nosuchlang\n{code}\n```"),
        // HTML is a code block of text, never coloured.
        "<div>\n<script>let x = 1;</script>\n</div>\n".to_owned(),
    ];
    for case in &cases {
        let out = blocks(case);
        assert_eq!(out[0]["type"], "code", "{case}");
        assert!(out[0].get("spans").is_none(), "{case}: {out}");
    }
    let out = blocks(&format!("~~~rust\n{code}\n~~~"));
    assert_eq!(out[0]["spans"][0], json!([3, "keyword"]), "{out}");
}

#[test]
fn highlighting_one_reply_is_bounded() {
    // Each block well under the highlighter's limit, together past the
    // reply's: the blocks past the budget stay plain.
    let block = format!("```rust\n{}```\n\n", "// a comment\n".repeat(800));
    let size = block.len() - "```rust\n```\n\n".len() - 1;
    let n = MAX_HIGHLIGHT / size + 3;
    let out = render(&block.repeat(n));
    let coloured = out
        .iter()
        .filter(|b| matches!(&b.kind, Kind::Code { spans: Some(_), .. }))
        .count();
    assert_eq!(out.len(), n);
    assert_eq!(coloured, MAX_HIGHLIGHT / size);
    for b in &out[..coloured] {
        assert!(matches!(&b.kind, Kind::Code { spans: Some(_), .. }));
    }

    // Spans are left off a block they would push past MAX_BYTES; the text
    // stays.
    let filler = "a".repeat(MAX_BYTES - 200);
    let code = "let x = 1;\n".repeat(10);
    let out = render(&format!("{filler}\n\n```rust\n{code}```\n"));
    assert_eq!(out.len(), 2);
    let Kind::Code { text, spans, .. } = &out[1].kind else {
        panic!("{:?}", out[1]);
    };
    assert_eq!(text, code.trim_end());
    assert_eq!(spans, &None);
    let used: usize = out.iter().map(|b| b.kind.size()).sum();
    assert!(used <= MAX_BYTES);
}

#[test]
fn a_prompt_keeps_its_line_breaks_and_a_reply_does_not() {
    let text = "Goal: tidy\nKnown: it is slow\n\nNext.";
    let prompt = serde_json::to_value(render_prompt(text)).unwrap();
    assert_eq!(
        prompt,
        json!([
            {"type": "paragraph", "markup": "Goal: tidy<br>Known: it is slow"},
            {"type": "paragraph", "markup": "Next."}
        ])
    );
    assert_eq!(
        para(text.split("\n\n").next().unwrap()),
        "Goal: tidy Known: it is slow"
    );
    for b in render_prompt("a\nb\n\n- one\n  two\n\n> q\n> r") {
        check_block(&b);
    }
}

#[test]
fn a_prompt_is_as_safe_as_a_reply() {
    let out = serde_json::to_value(render_prompt(
        "<img src=x onerror=alert(1)> 2 * 3 * 4 and snake_case_name #tag\n![p](https://e.com/p.png)",
    ))
    .unwrap();
    let markup = out[0]["markup"].as_str().unwrap();
    assert!(
        markup.starts_with(
            "&lt;img src=x onerror=alert(1)&gt; 2 * 3 * 4 and snake_case_name #tag<br>"
        ),
        "{markup}"
    );
    assert!(!markup.contains("<img"), "{markup}");
    for b in render_prompt("<script>x</script>\n\n[a](javascript:alert(1))") {
        check_block(&b);
    }
}
