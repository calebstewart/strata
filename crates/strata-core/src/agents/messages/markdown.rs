//! Agent replies as markdown, made safe to draw.
//!
//! A reply is untrusted text that is usually markdown. Qt's own markdown
//! renderer (`Text.MarkdownText`) passes HTML through and can load images,
//! so the shell never gets the raw text to render. [`render_plain`] parses
//! it here (CommonMark with tables, strikethrough and task lists) and turns
//! it into a flat list of [`Block`]s that only hold:
//!
//! - **markup** (paragraphs, headings, table cells): a well-formed string in
//!   a fixed subset of Qt's `StyledText`, written by this module and never
//!   copied from the input. The text is escaped (`&`, `<`, `>`), and the
//!   only tags are `<b>`, `<i>`, `<s>`, `<code>` (inline code; the shell
//!   swaps it for a colour), `<br>` and `<a href="...">` with an http, https
//!   or mailto URL ([`safe_href`]), properly nested and all closed;
//! - **text** (code blocks): plain text, with [`Span`]s colouring it by
//!   syntax when the fence names a language ([`highlight`](super::highlight)).
//!
//! What the subset does not have is shown as text, never interpreted:
//!
//! - HTML, inline or as a block, is text (a block as a code block);
//! - an image is its description and its address, as text: nothing is
//!   loaded;
//! - a link shows where it goes. `[docs](https://e.com)` is `docs
//!   (https://e.com)`, and only the address is the link: the text you click
//!   is the target it opens. A link to anything but http, https or mailto
//!   (`javascript:`, `file:`, a relative path) is its text and its target
//!   as plain text.
//!
//! Every piece of text is cleaned as tool inputs are
//! ([`clean_input`](super::text::clean_input)): markdown entities
//! (`&#x202E;`) could otherwise bring back the control and bidi characters
//! that cleaning the reply removed.
//!
//! **Bounded.** The reply is already cut to [`TEXT_MAX`](super::TEXT_MAX)
//! characters. At most [`MAX_BLOCKS`] blocks (a table row counts as one),
//! holding at most [`MAX_BYTES`] of markup and text, are made; the rest of
//! the reply follows as one paragraph of plain text.
//! Lists and quotes deeper than [`MAX_INDENT`] and [`MAX_QUOTE`] are drawn
//! at that depth, inline styles deeper than [`MAX_INLINE`] are dropped
//! (their text stays), and a code block's language is one short word.
//!
//! **Highlighted.** A fenced code block with a language gets spans; an
//! indented one, an HTML block, or a fence without a language never does,
//! and the language is never guessed. Spans count toward [`MAX_BYTES`]
//! ([`SPAN_BYTES`] a run) and are left off a block they would not fit
//! beside. At most [`MAX_HIGHLIGHT`] bytes of a reply's code are
//! highlighted; the blocks past that stay plain. Highlighting can take a
//! second or more on hostile code, so replies are rendered off the async
//! runtime (the transcript is read in `spawn_blocking`). A history
//! highlights only the items it sends, newest first, within
//! [`HISTORY_HIGHLIGHT`](super::HISTORY_HIGHLIGHT) bytes of code.

use pulldown_cmark::{
    Alignment, CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd,
};
use serde::Serialize;

use super::highlight::{self, Span};
use super::text::clean_input;
use crate::notifications::markup::{escape, safe_href};

/// Blocks made from one reply, at most; table rows count.
pub const MAX_BLOCKS: usize = 400;
/// Bytes of markup and text in those blocks, at most. A link writes its
/// percent-encoded address twice, so without this a 32 Ki-character reply
/// of links could make blocks several times its size, past what one history
/// may hold.
pub const MAX_BYTES: usize = 128 * 1024;
/// The deepest list nesting and quote nesting drawn.
pub const MAX_INDENT: usize = 6;
pub const MAX_QUOTE: usize = 4;
/// Nested inline styles kept, at most.
pub const MAX_INLINE: usize = 8;
/// A code block's language label, in characters.
const LANG_MAX: usize = 24;
/// Bytes of code highlighted in one reply, at most: two blocks at the
/// highlighter's own limit ([`highlight::MAX_BYTES`]). Ordinary code takes
/// milliseconds; this bounds what one reply of hostile code can cost (a
/// few seconds, off the runtime).
pub const MAX_HIGHLIGHT: usize = 32 * 1024;
/// What one span costs against [`MAX_BYTES`], about its size as JSON.
pub const SPAN_BYTES: usize = 8;

/// One block of a reply, with where it sits: in how many lists (`indent`),
/// with the list item's marker (`•`, `3.`) on its first block, and in how
/// many quotes (`quote`). Zero and empty are left out of the JSON.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Block {
    #[serde(flatten)]
    pub kind: Kind,
    #[serde(skip_serializing_if = "is_zero")]
    pub indent: usize,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub marker: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub quote: usize,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Kind {
    Paragraph {
        markup: String,
    },
    /// `level` 1 to 6.
    Heading {
        level: u8,
        markup: String,
    },
    /// Plain text; `lang` is the fence's first word, if any, and `spans`
    /// colour the text by syntax when that language is known.
    Code {
        lang: Option<String>,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        spans: Option<Vec<Span>>,
    },
    /// Cells are markup; `align` is `left`, `center`, `right` or `""` per
    /// column.
    Table {
        align: Vec<&'static str>,
        header: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Rule {},
}

/// `text` (a reply) as blocks, its code highlighted; see the module docs.
/// Transcripts render a reply plain, then highlight it within their
/// budgets ([`code::highlight`](super::code::highlight)).
#[cfg(test)]
pub fn render(text: &str) -> Vec<Block> {
    let mut blocks = render_plain(text);
    highlight_within(&mut blocks, MAX_HIGHLIGHT);
    blocks
}

/// `text` as blocks, without highlighting its code: [`highlight_within`]
/// adds it.
pub fn render_plain(text: &str) -> Vec<Block> {
    render_with(text, false)
}

/// A prompt (the user's own text) as blocks, as [`render_plain`] makes
/// them but with each line break kept: a soft break is a `<br>`, as in a
/// GitHub comment, since prompts are typed a line per thought.
pub fn render_prompt(text: &str) -> Vec<Block> {
    render_with(text, true)
}

fn render_with(text: &str, hard_breaks: bool) -> Vec<Block> {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    let mut r = Renderer {
        hard_breaks,
        ..Renderer::default()
    };
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        if let Some(from) = r.overflow_at {
            // The rest as text, from where the block that did not fit
            // starts.
            r.rest(&text[from..]);
            return r.blocks;
        }
        r.start = range.start;
        r.event(event);
    }
    r.flush();
    if let Some(from) = r.overflow_at {
        r.rest(&text[from..]);
    }
    r.blocks
}

/// Inline content being written: a paragraph, heading or table cell.
#[derive(Default)]
struct Inline {
    markup: String,
    /// Open styles: the closing tag, or `None` when past [`MAX_INLINE`]
    /// (nothing was opened, so nothing closes).
    open: Vec<Option<&'static str>>,
    /// Open links and images, innermost last.
    links: Vec<Link>,
}

struct Link {
    href: String,
    image: bool,
    autolink: bool,
    /// The link's text, as text, to compare with its target.
    label: String,
    /// Where its text starts in the markup.
    from: usize,
}

#[derive(Default)]
struct Table {
    align: Vec<&'static str>,
    header: Vec<String>,
    rows: Vec<Vec<String>>,
    row: Vec<String>,
}

#[derive(Default)]
struct Renderer {
    blocks: Vec<Block>,
    /// Open lists: the next number of an ordered one.
    lists: Vec<Option<u64>>,
    quote: usize,
    /// The marker for the next block (the list item just started).
    marker: Option<String>,
    inline: Option<Inline>,
    /// A heading's level while one is open.
    heading: Option<u8>,
    code: Option<(Option<String>, String)>,
    table: Option<Table>,
    /// Blocks and table rows made so far.
    used: usize,
    /// Bytes of markup and text in the blocks made so far.
    bytes: usize,
    /// Where the block that did not fit starts.
    overflow_at: Option<usize>,
    /// The current event's offset.
    start: usize,
    /// Where the open block (code, HTML, table) started.
    block_start: usize,
    /// Where the open inline block (paragraph, heading, tight item) started.
    inline_start: usize,
    /// A soft line break is a `<br>` ([`render_prompt`]), not a space.
    hard_breaks: bool,
}

impl Renderer {
    fn full(&self) -> bool {
        self.overflow_at.is_some()
    }

    /// Whether `n` more blocks fit, keeping one for the rest as text.
    fn room(&self, n: usize) -> bool {
        self.used + n < MAX_BLOCKS
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.open(tag),
            Event::End(tag) => self.close(tag),
            Event::Text(t) => {
                if let Some((_, code)) = &mut self.code {
                    code.push_str(&clean_input(&t));
                } else {
                    self.text(&t);
                }
            }
            Event::Code(t) => {
                let inline = self.inline();
                inline.markup.push_str("<code>");
                inline.markup.push_str(&escape(&clean_input(&t)));
                inline.markup.push_str("</code>");
                if let Some(link) = inline.links.last_mut() {
                    link.label.push_str(&clean_input(&t));
                }
            }
            // HTML is text. A block's lines go into its code block.
            Event::Html(t) => {
                if let Some((_, code)) = &mut self.code {
                    code.push_str(&clean_input(&t));
                } else {
                    self.text(&t);
                }
            }
            Event::InlineHtml(t)
            | Event::InlineMath(t)
            | Event::DisplayMath(t)
            | Event::FootnoteReference(t) => self.text(&t),
            Event::SoftBreak if !self.hard_breaks => self.text(" "),
            Event::SoftBreak | Event::HardBreak => self.inline().markup.push_str("<br>"),
            Event::Rule => {
                self.flush();
                self.push(Kind::Rule {});
            }
            Event::TaskListMarker(done) => self.text(if done { "☑ " } else { "☐ " }),
        }
    }

    fn open(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                self.flush();
                self.inline_start = self.start;
            }
            Tag::Heading { level, .. } => {
                self.flush();
                self.inline_start = self.start;
                self.heading = Some(heading_level(level));
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                self.block_start = self.start;
                let lang = match kind {
                    CodeBlockKind::Fenced(info) => lang(&info),
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((lang, String::new()));
            }
            Tag::HtmlBlock => {
                self.flush();
                self.block_start = self.start;
                self.code = Some((None, String::new()));
            }
            Tag::List(first) => {
                self.flush();
                self.lists.push(first);
            }
            Tag::Item => {
                self.flush();
                self.inline_start = self.start;
                let depth = self.lists.len();
                let marker = match self.lists.last_mut() {
                    Some(Some(n)) => {
                        let m = format!("{n}.");
                        *n = n.saturating_add(1);
                        m
                    }
                    _ if depth.is_multiple_of(2) => "◦".to_owned(),
                    _ => "•".to_owned(),
                };
                self.marker = Some(marker);
            }
            Tag::Table(align) => {
                self.flush();
                self.block_start = self.start;
                self.table = Some(Table {
                    align: align.iter().map(alignment).collect(),
                    ..Table::default()
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(t) = &mut self.table {
                    t.row.clear();
                }
            }
            Tag::TableCell => self.inline = Some(Inline::default()),
            Tag::Emphasis => self.style("i"),
            Tag::Strong => self.style("b"),
            Tag::Strikethrough => self.style("s"),
            Tag::Link {
                link_type,
                dest_url,
                ..
            } => {
                let href = match link_type {
                    LinkType::Email if !dest_url.starts_with("mailto:") => {
                        format!("mailto:{dest_url}")
                    }
                    _ => dest_url.to_string(),
                };
                let inline = self.inline();
                let from = inline.markup.len();
                inline.links.push(Link {
                    href,
                    image: false,
                    autolink: matches!(link_type, LinkType::Autolink | LinkType::Email),
                    label: String::new(),
                    from,
                });
            }
            Tag::Image { dest_url, .. } => {
                let inline = self.inline();
                inline.markup.push_str("[image: ");
                let from = inline.markup.len();
                inline.links.push(Link {
                    href: dest_url.to_string(),
                    image: true,
                    autolink: false,
                    label: String::new(),
                    from,
                });
            }
            // Not enabled; their text is kept as it comes.
            Tag::Superscript
            | Tag::Subscript
            | Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::MetadataBlock(_) => {}
        }
    }

    fn close(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) => self.flush(),
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock | TagEnd::HtmlBlock => {
                if let Some((lang, mut text)) = self.code.take() {
                    if text.ends_with('\n') {
                        text.pop();
                    }
                    let at = self.block_start;
                    self.push_at(
                        Kind::Code {
                            lang,
                            text,
                            spans: None,
                        },
                        at,
                    );
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.flush();
                // An empty item still shows its marker.
                if self.marker.is_some() {
                    let at = self.inline_start;
                    self.push_at(
                        Kind::Paragraph {
                            markup: String::new(),
                        },
                        at,
                    );
                }
            }
            TagEnd::TableCell => {
                let cell = self.take_inline();
                if let Some(t) = &mut self.table {
                    t.row.push(cell);
                }
            }
            TagEnd::TableHead => {
                if let Some(t) = &mut self.table {
                    t.header = std::mem::take(&mut t.row);
                }
            }
            TagEnd::TableRow => {
                if !self.room(2) {
                    // Spent: the whole table follows as text.
                    self.table = None;
                    self.overflow_at = Some(self.block_start);
                    return;
                }
                if let Some(t) = &mut self.table {
                    let row = std::mem::take(&mut t.row);
                    t.rows.push(row);
                    self.used += 1;
                }
            }
            TagEnd::Table => {
                if let Some(t) = self.table.take() {
                    let at = self.block_start;
                    self.push_at(
                        Kind::Table {
                            align: t.align,
                            header: t.header,
                            rows: t.rows,
                        },
                        at,
                    );
                }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                let inline = self.inline();
                if let Some(Some(name)) = inline.open.pop() {
                    inline.markup.push_str("</");
                    inline.markup.push_str(name);
                    inline.markup.push('>');
                }
            }
            TagEnd::Link | TagEnd::Image => self.end_link(),
            TagEnd::Superscript
            | TagEnd::Subscript
            | TagEnd::FootnoteDefinition
            | TagEnd::DefinitionList
            | TagEnd::DefinitionListTitle
            | TagEnd::DefinitionListDefinition
            | TagEnd::MetadataBlock(_) => {}
        }
    }

    /// The open inline block, opening a paragraph if there is none (a tight
    /// list item's text comes without one).
    fn inline(&mut self) -> &mut Inline {
        if self.inline.is_none() {
            self.inline = Some(Inline::default());
        }
        self.inline.as_mut().expect("just opened")
    }

    fn text(&mut self, t: &str) {
        let clean = clean_input(t);
        let inline = self.inline();
        inline.markup.push_str(&escape(&clean));
        if let Some(link) = inline.links.last_mut() {
            link.label.push_str(&clean);
        }
    }

    fn style(&mut self, name: &'static str) {
        let inline = self.inline();
        if inline.open.iter().flatten().count() >= MAX_INLINE {
            inline.open.push(None);
            return;
        }
        inline.markup.push('<');
        inline.markup.push_str(name);
        inline.markup.push('>');
        inline.open.push(Some(name));
    }

    /// Ends a link or image: the target shown after its text, as a link if
    /// it is a safe one. An autolink, whose text is its target, shows once.
    fn end_link(&mut self) {
        let inline = self.inline();
        let Some(link) = inline.links.pop() else {
            return;
        };
        if let Some(outer) = inline.links.last_mut() {
            outer.label.push_str(&link.label);
        }
        let target = clean_input(&link.href);
        if link.image {
            inline.markup.push(']');
        }
        if target.is_empty() {
            return;
        }
        let href = if link.image { None } else { safe_href(&target) };
        // Its text is its target (an autolink's always is). Shown once,
        // and only when that text is plain: then it becomes the link.
        let same = link.autolink || link.label == target;
        let plain = inline.markup[link.from..] == escape(&link.label);
        match href {
            Some(href) if same && plain => {
                inline.markup.truncate(link.from);
                anchor(&mut inline.markup, &href);
            }
            Some(href) => {
                inline.markup.push_str(" (");
                anchor(&mut inline.markup, &href);
                inline.markup.push(')');
            }
            None if same && plain => {}
            None => {
                inline.markup.push_str(" (");
                inline.markup.push_str(&escape(&target));
                inline.markup.push(')');
            }
        }
    }

    /// The open inline block's markup, every style and link closed.
    fn take_inline(&mut self) -> String {
        let Some(mut inline) = self.inline.take() else {
            return String::new();
        };
        while let Some(open) = inline.open.pop() {
            if let Some(name) = open {
                inline.markup.push_str("</");
                inline.markup.push_str(name);
                inline.markup.push('>');
            }
        }
        inline.markup
    }

    /// Ends the open paragraph or heading, if any.
    fn flush(&mut self) {
        if self.table.is_some() {
            // Cells are taken by TableCell.
            return;
        }
        let heading = self.heading.take();
        if self.inline.is_none() {
            return;
        }
        let markup = self.take_inline();
        let at = self.inline_start;
        let kind = match heading {
            Some(level) => Kind::Heading { level, markup },
            None => Kind::Paragraph { markup },
        };
        self.push_at(kind, at);
    }

    fn push(&mut self, kind: Kind) {
        let at = self.start;
        self.push_at(kind, at);
    }

    /// Adds a block that started at byte `at`, unless the budget is spent:
    /// then the reply from `at` on is shown as text instead.
    fn push_at(&mut self, kind: Kind, at: usize) {
        if self.full() {
            return;
        }
        let size = kind.size();
        if !self.room(1) || self.bytes + size > MAX_BYTES {
            self.overflow_at = Some(at);
            return;
        }
        self.used += 1;
        self.bytes += size;
        self.blocks.push(Block {
            kind,
            indent: self.lists.len().min(MAX_INDENT),
            marker: self.marker.take().unwrap_or_default(),
            quote: self.quote.min(MAX_QUOTE),
        });
    }

    /// `rest` of the reply as one paragraph of plain text.
    fn rest(&mut self, rest: &str) {
        let text = clean_input(rest.trim());
        if text.is_empty() {
            return;
        }
        let markup = escape(&text).replace('\n', "<br>");
        self.blocks.push(Block {
            kind: Kind::Paragraph { markup },
            indent: 0,
            marker: String::new(),
            quote: 0,
        });
    }
}

impl Kind {
    /// Bytes of markup and text it holds.
    fn size(&self) -> usize {
        match self {
            Kind::Paragraph { markup } | Kind::Heading { markup, .. } => markup.len(),
            Kind::Code { lang, text, spans } => {
                text.len()
                    + lang.as_ref().map_or(0, String::len)
                    + spans.as_ref().map_or(0, |s| s.len() * SPAN_BYTES)
            }
            Kind::Table { header, rows, .. } => header
                .iter()
                .chain(rows.iter().flatten())
                .map(String::len)
                .sum(),
            Kind::Rule {} => 0,
        }
    }
}

/// Colours the code blocks of one reply's `blocks` ([`render_plain`]) that
/// name a language, with at most `budget` bytes of code (and never more than
/// [`MAX_HIGHLIGHT`]) and within [`MAX_BYTES`]; returns the bytes of code it
/// spent. Only a fence has a language: indented code and HTML blocks have
/// none.
pub fn highlight_within(blocks: &mut [Block], budget: usize) -> usize {
    let mut bytes: usize = blocks.iter().map(|b| b.kind.size()).sum();
    let budget = budget.min(MAX_HIGHLIGHT);
    let mut left = budget;
    for block in blocks {
        let Kind::Code {
            lang: Some(lang),
            text,
            spans: spans @ None,
        } = &mut block.kind
        else {
            continue;
        };
        // Past the highlighter's own limit it would refuse at once.
        if text.len() > highlight::MAX_BYTES || text.len() > left {
            continue;
        }
        left -= text.len();
        let Some(runs) = highlight::spans(lang, text) else {
            continue;
        };
        let size = runs.len() * SPAN_BYTES;
        if bytes + size <= MAX_BYTES {
            bytes += size;
            *spans = Some(runs);
        }
    }
    budget - left
}

fn anchor(markup: &mut String, href: &str) {
    // `safe_href` percent-encodes everything but URL punctuation, so the
    // href cannot leave its quotes or open a tag; `&` stays as it is, since
    // StyledText reads attribute values without decoding entities.
    markup.push_str("<a href=\"");
    markup.push_str(href);
    markup.push_str("\">");
    markup.push_str(&escape(href));
    markup.push_str("</a>");
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

fn alignment(a: &Alignment) -> &'static str {
    match a {
        Alignment::None => "",
        Alignment::Left => "left",
        Alignment::Center => "center",
        Alignment::Right => "right",
    }
}

/// A fence's language: its first word, cleaned and short.
fn lang(info: &str) -> Option<String> {
    let word = clean_input(info.split_whitespace().next()?);
    let word: String = word
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(LANG_MAX)
        .collect();
    (!word.is_empty()).then_some(word)
}

#[cfg(test)]
mod tests;
