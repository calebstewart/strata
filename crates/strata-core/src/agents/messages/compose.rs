//! `code.highlight`: syntax colours for code the user is typing.
//!
//! The reply box (shell/agents/Composer.qml) colours a fenced code block's
//! code as it is typed, in the roles a sent prompt's code block will have
//! ([`highlight`]): it asks here, a moment after typing stops, rather than
//! keep a second grammar of its own. Only spans come back, never markup, as
//! for a reply.
//!
//! **Bounded.** At most [`MAX_BLOCKS`] blocks a call, each at most
//! [`highlight::MAX_BYTES`] and [`markdown::MAX_HIGHLIGHT`] in all; past
//! that the call is refused (-32602). Highlighting runs off the async
//! runtime, and at most [`AT_ONCE`] calls highlight at a time, so a burst of
//! hostile code costs a core or two for a few seconds, never the daemon.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use strata_ipc::RpcError;
use tokio::sync::Semaphore;

use super::highlight::{self, Span};
use super::markdown;
use crate::rpc::Registry;

/// Blocks one call may ask about.
pub const MAX_BLOCKS: usize = 16;
/// Calls highlighting at one time.
const AT_ONCE: usize = 2;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub blocks: Vec<Wanted>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wanted {
    pub lang: String,
    pub text: String,
}

#[derive(Debug, Serialize)]
pub struct Colours {
    /// Per block, in order: its spans, or `null` when its language is not
    /// known or the code is past the highlighter's bounds.
    pub spans: Vec<Option<Vec<Span>>>,
}

/// Refuses a call past the bounds.
pub fn check(p: &Params) -> Result<(), RpcError> {
    if p.blocks.len() > MAX_BLOCKS {
        return Err(RpcError::invalid_params(format!(
            "at most {MAX_BLOCKS} blocks"
        )));
    }
    let total: usize = p.blocks.iter().map(|b| b.text.len()).sum();
    if p.blocks.iter().any(|b| b.text.len() > highlight::MAX_BYTES)
        || total > markdown::MAX_HIGHLIGHT
    {
        return Err(RpcError::invalid_params("code too long to highlight"));
    }
    if p.blocks.iter().any(|b| b.lang.chars().count() > 24) {
        return Err(RpcError::invalid_params("language too long"));
    }
    Ok(())
}

/// The spans for each block. Blocking: call it off the runtime.
pub fn colours(p: &Params) -> Colours {
    Colours {
        spans: p
            .blocks
            .iter()
            .map(|b| highlight::spans(b.lang.trim(), &b.text))
            .collect(),
    }
}

fn gate() -> &'static Semaphore {
    static GATE: OnceLock<Semaphore> = OnceLock::new();
    GATE.get_or_init(|| Semaphore::new(AT_ONCE))
}

pub fn register(registry: &mut Registry) {
    registry.register("code.highlight", |p: Params| async move {
        check(&p)?;
        let _permit = gate()
            .acquire()
            .await
            .map_err(|e| RpcError::internal(format!("code.highlight failed: {e}")))?;
        tokio::task::spawn_blocking(move || colours(&p))
            .await
            .map_err(|e| RpcError::internal(format!("code.highlight failed: {e}")))
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::messages::highlight::Role;

    fn params(blocks: &[(&str, &str)]) -> Params {
        Params {
            blocks: blocks
                .iter()
                .map(|&(lang, text)| Wanted {
                    lang: lang.into(),
                    text: text.into(),
                })
                .collect(),
        }
    }

    #[test]
    fn known_languages_get_spans_and_others_none() {
        let p = params(&[("rust", "fn main() {}\n"), ("no-such-lang", "x")]);
        check(&p).unwrap();
        let c = colours(&p);
        let rust = c.spans[0].as_ref().unwrap();
        assert_eq!(rust[0], Span(2, Role::Keyword));
        let len: usize = rust.iter().map(|s| s.0).sum();
        assert_eq!(len, "fn main() {}\n".len());
        assert_eq!(c.spans[1], None);
    }

    #[test]
    fn calls_past_the_bounds_are_refused() {
        let many: Vec<(&str, &str)> = vec![("rust", "x"); MAX_BLOCKS + 1];
        assert!(check(&params(&many)).is_err());
        let long = "x".repeat(highlight::MAX_BYTES + 1);
        assert!(check(&params(&[("rust", &long)])).is_err());
        let half = "x".repeat(highlight::MAX_BYTES);
        let three = [("rust", half.as_str()); 3];
        assert!(check(&params(&three)).is_err());
        let lang = "l".repeat(25);
        assert!(check(&params(&[(&lang, "x")])).is_err());
        assert!(check(&params(&[("rust", &half), ("rust", &half)])).is_ok());
    }
}
