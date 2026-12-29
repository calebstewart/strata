//! A prompt typed on the phone (strata-remote, `agent.prompt` with
//! `via: "phone"`): strata adds one marker after the user's text, as it
//! adds design notes. The agent reads that the user is away from the
//! desk; [`split`] takes it out of the prompt read back from the
//! transcript, which then shows the prompt with `via: "phone"`. Kept in
//! the transcript, the mark outlasts a restart, so the bridge never
//! relays a prompt it already showed.
//!
//! As with design notes (#173), the marker typed by the user reads back
//! too: it is what the agent received.

/// Where a prompt came from, when not the desk: one byte in an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    Phone,
}

/// The marker, a paragraph of its own after the text.
pub const MARK: &str = "<strata-via-phone>The user sent this from their phone, through strata's \
                        Discord bridge: they are away from the desk.</strata-via-phone>";

/// `text` with the marker after it.
pub fn mark(text: &str) -> String {
    format!("{}\n\n{MARK}", text.trim_end())
}

/// Why `text` can't come from the phone, if it can't: a command (`/compact`,
/// `!ls`) would take the marker as its arguments and read back without it,
/// so commands stay at the desk.
pub fn refused(text: &str) -> Option<&'static str> {
    match text.trim_start().chars().next() {
        Some('/') => Some("commands can't be sent from the phone"),
        Some('!') => Some("shell commands can't be sent from the phone"),
        _ => None,
    }
}

/// `text` without a marker at its end, and whether it had one.
pub fn split(text: &str) -> (String, bool) {
    let trimmed = text.trim_end();
    match trimmed.strip_suffix(MARK) {
        Some(rest) => (rest.trim_end().to_owned(), true),
        None => (text.to_owned(), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_reads_back() {
        let marked = mark("Do the reader fix first.\n");
        assert_eq!(split(&marked), ("Do the reader fix first.".into(), true));
        assert_eq!(split("plain"), ("plain".into(), false));
        // Only at the end: quoted mid-text, it is the user's words.
        let quoted = format!("{MARK}\n\nwhat is this?");
        assert_eq!(split(&quoted), (quoted.clone(), false));
    }

    #[test]
    fn commands_stay_at_the_desk() {
        assert!(refused("/compact").is_some());
        assert!(refused("  /model opus").is_some());
        assert!(refused("!ls").is_some());
        assert!(refused("look at /etc/hosts").is_none());
    }
}
