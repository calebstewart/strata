//! Code coloured by syntax, as role names and run lengths.
//!
//! The shell never parses agent text, so code is tokenised here and sent
//! beside the text as [`Span`]s: contiguous runs that cover the text
//! exactly, each with a [`Role`] from a small closed set. They carry no
//! markup and no colours; the shell escapes every character itself and
//! picks each role's colour from the user's palette. A span can only change
//! a colour, never the text.
//!
//! The grammars are Sublime Text's, through [`syntect`], with bat's newer
//! ones from [`two_face`] (TOML, TypeScript, Nix, Dockerfile...). They are
//! loaded once, the first time code is highlighted. Scopes are mapped to
//! roles by prefix ([`role`]); syntect's themes are not used.
//!
//! **Wire format.** A span is `[len, "role"]`, `len` in UTF-16 code units
//! (what a QML string's `slice()` counts), and plain text is role `""`.
//! Adjacent runs of one role are merged.
//!
//! **Bounded.** No spans ([`None`]) for a language syntect does not know,
//! a text over [`MAX_BYTES`], a line over [`MAX_LINE`] characters, more than
//! [`MAX_RUNS`] runs, or a grammar that fails to parse. The text is then
//! drawn plain, as it would be without spans.
//!
//! **Blocking.** Ordinary code takes milliseconds, but hostile text within
//! the bounds can take a second or more in some grammars (Makefile, YAML),
//! so call it off the async runtime, as transcripts are read.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;

use serde::Serialize;
use syntect::easy::ScopeRangeIterator;
use syntect::parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet};

/// The longest text highlighted, in bytes.
pub const MAX_BYTES: usize = 16 * 1024;
/// The longest line highlighted, in characters.
pub const MAX_LINE: usize = 1000;
/// The most runs one text may make.
pub const MAX_RUNS: usize = 2000;

/// What a run of code is, for the shell to colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Plain text.
    #[serde(rename = "")]
    Plain,
    Keyword,
    Type,
    Function,
    String,
    Constant,
    /// Annotations, macros and escapes.
    Meta,
    Comment,
    /// A diff's added and removed lines, and its `@@` hunk headers.
    Added,
    Removed,
    Hunk,
    /// Line numbers beside code; never made from a grammar's scopes.
    // Made by the diff review (#123).
    #[cfg_attr(not(test), allow(dead_code))]
    Gutter,
}

/// A run of `.0` UTF-16 code units in one role: `[len, "role"]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Span(pub usize, pub Role);

/// Operators' scope prefix, which [`role`] treats on its own.
const OPERATOR: &str = "keyword.operator";

/// Scope prefixes and the role each gives.
const PREFIXES: &[(&str, Role)] = &[
    ("constant.character.escape", Role::Meta),
    ("meta.annotation", Role::Meta),
    ("support.macro", Role::Meta),
    // Symbol operators (`=`, `+`, `&&`, `|`) are plain text, as base16 draws
    // them; word operators (`and`, `in`, `typeof`) are keywords ([`role`]).
    (OPERATOR, Role::Plain),
    ("keyword", Role::Keyword),
    ("storage", Role::Keyword),
    ("entity.name.type", Role::Type),
    ("support.type", Role::Type),
    ("entity.name.function", Role::Function),
    ("support.function", Role::Function),
    ("string", Role::String),
    ("constant.numeric", Role::Constant),
    ("constant.language", Role::Constant),
    ("comment", Role::Comment),
    ("markup.inserted", Role::Added),
    ("markup.deleted", Role::Removed),
    ("meta.diff.range", Role::Hunk),
];

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(two_face::syntax::extra_newlines)
}

fn operator() -> Option<Scope> {
    static SCOPE: OnceLock<Option<Scope>> = OnceLock::new();
    *SCOPE.get_or_init(|| Scope::new(OPERATOR).ok())
}

fn prefixes() -> &'static [(Scope, Role)] {
    static SCOPES: OnceLock<Vec<(Scope, Role)>> = OnceLock::new();
    SCOPES.get_or_init(|| {
        PREFIXES
            .iter()
            .filter_map(|&(s, role)| Some((Scope::new(s).ok()?, role)))
            .collect()
    })
}

/// The role of `text` under `stack`: the innermost scope that has one. An
/// operator is plain unless it is a word.
fn role(stack: &ScopeStack, text: &str) -> Role {
    let prefixes = prefixes();
    let role = stack.as_slice().iter().rev().find_map(|&scope| {
        prefixes
            .iter()
            .find(|(prefix, _)| prefix.is_prefix_of(scope))
            .map(|&(prefix, role)| (prefix, role))
    });
    match role {
        Some((prefix, Role::Plain))
            if Some(prefix) == operator() && text.chars().any(char::is_alphabetic) =>
        {
            Role::Keyword
        }
        Some((_, role)) => role,
        None => Role::Plain,
    }
}

/// The grammar for a fence's language or a file's extension (`rust`, `rs`,
/// `sh`); `None` when there is none.
fn syntax(lang: &str) -> Option<&'static SyntaxReference> {
    if lang.is_empty() {
        return None;
    }
    syntaxes().find_syntax_by_token(lang)
}

/// There is a grammar for `lang` (a name or an extension): [`spans`] may
/// colour its code. Cheap after the first call.
pub fn knows(lang: &str) -> bool {
    syntax(lang).is_some()
}

/// `text` as runs of roles in the language `lang` (a name or an extension),
/// covering it exactly; `None` when it cannot be (see the module's bounds).
pub fn spans(lang: &str, text: &str) -> Option<Vec<Span>> {
    if text.len() > MAX_BYTES {
        return None;
    }
    if text
        .split('\n')
        .any(|l| l.len() > MAX_LINE && l.chars().count() > MAX_LINE)
    {
        return None;
    }
    let syntax = syntax(lang)?;
    // A grammar that trips syntect up costs the colours, never the daemon.
    catch_unwind(AssertUnwindSafe(|| parse(syntax, text))).ok()?
}

fn parse(syntax: &SyntaxReference, text: &str) -> Option<Vec<Span>> {
    let set = syntaxes();
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut runs: Vec<Span> = Vec::new();
    for line in text.split_inclusive('\n') {
        let ops = state.parse_line(line, set).ok()?;
        for (range, op) in ScopeRangeIterator::new(&ops, line) {
            stack.apply(op).ok()?;
            let text = line.get(range)?;
            let len: usize = text.chars().map(char::len_utf16).sum();
            if len == 0 {
                continue;
            }
            let role = role(&stack, text);
            match runs.last_mut() {
                Some(Span(n, r)) if *r == role => *n += len,
                _ => {
                    if runs.len() == MAX_RUNS {
                        return None;
                    }
                    runs.push(Span(len, role));
                }
            }
        }
    }
    Some(runs)
}

#[cfg(test)]
mod tests;
