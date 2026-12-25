//! The conversation, relayed: what to post from an agent's message stream
//! (`agent.messages.subscribe`, docs/protocol.md "Agent messages"). Pure,
//! so it is tested without Discord or strata-core.
//!
//! - **Prompts** go as they come (the bridge leaves out the ones typed in
//!   the channel itself: those are there already).
//! - **Each turn's final reply**: the replies after the turn's last tool
//!   call, posted together when the turn ends (`result` or
//!   `interrupted`). Text written between tool calls stays at the desk.
//! - **Tool calls** by name only: counted for the reply's footer, and the
//!   current one for the working line.
//! - **Catching up** ([`catch_up`]) after a restart, or when the desk is
//!   left: the final replies after the last one posted, from the history.

use serde::Deserialize;

use crate::render::Block;

/// One item of an agent's stream, as far as the relay reads it.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Item {
    pub id: String,
    pub at: i64,
    pub kind: String,
    pub text: Option<String>,
    pub truncated: bool,
    pub blocks: Vec<Block>,
    pub tool: Option<String>,
    pub via: Option<String>,
    pub uuid: Option<String>,
    pub subtype: Option<String>,
    pub is_error: bool,
    pub duration_ms: Option<i64>,
    pub cost_usd: Option<f64>,
    /// A prompt's design notes, whose count the relayed prompt mentions.
    pub design_notes: Option<serde_json::Value>,
    pub attachments: Vec<serde_json::Value>,
}

impl Item {
    pub fn via_phone(&self) -> bool {
        self.via.as_deref() == Some("phone")
    }
}

/// How a turn ended.
#[derive(Debug, Clone, PartialEq)]
pub enum End {
    Done,
    Interrupted,
    /// Failed, with the SDK's subtype.
    Failed(String),
    /// Read back from the history, where turns carry no result.
    Earlier,
}

/// A turn's final reply, to post.
#[derive(Debug, Clone, PartialEq)]
pub struct Final {
    /// The last item it covers: the marker the posted reply carries, so a
    /// catch-up knows where it stopped.
    pub last: String,
    pub blocks: Vec<Block>,
    /// The replies' raw markdown, for the file when it is too long.
    pub text: String,
    /// Tool calls by name, in the order first used.
    pub tools: Vec<(String, u32)>,
    pub duration_ms: Option<i64>,
    pub cost_usd: Option<f64>,
    pub end: End,
    pub at: i64,
}

/// What the relay posts for one item.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Prompt(Item),
    /// A tool call: the working line, with the counts so far and the tool
    /// now running.
    Working {
        tools: Vec<(String, u32)>,
        now: String,
        since: i64,
    },
    Final(Final),
}

/// The turn under way, as the stream goes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Turn {
    active: bool,
    started: i64,
    replies: Vec<Item>,
    tools: Vec<(String, u32)>,
    last: Option<String>,
}

/// A tool's name as shown: `mcp__strata__design_open` reads as
/// `design_open`.
fn short(tool: &str) -> &str {
    tool.rsplit("__").next().unwrap_or(tool)
}

fn count(tools: &mut Vec<(String, u32)>, tool: &str) {
    let name = short(tool).to_owned();
    match tools.iter_mut().find(|(t, _)| *t == name) {
        Some((_, n)) => *n += 1,
        None => tools.push((name, 1)),
    }
}

impl Turn {
    /// The turn the history ends in, when the agent is still at it.
    pub fn resume(items: &[Item], busy: bool) -> Self {
        let mut turn = Turn::default();
        if !busy {
            return turn;
        }
        // The history keeps no results: the turn under way is the one the
        // last prompt began.
        let start = items.iter().rposition(|i| i.kind == "prompt").unwrap_or(0);
        for item in &items[start..] {
            turn.take(item);
        }
        turn
    }

    /// One more item.
    pub fn push(&mut self, item: &Item) -> Vec<Out> {
        self.take(item)
    }

    fn take(&mut self, item: &Item) -> Vec<Out> {
        let mut out = Vec::new();
        match item.kind.as_str() {
            "prompt" => {
                if !self.active {
                    *self = Turn {
                        active: true,
                        started: item.at,
                        ..Turn::default()
                    };
                }
                out.push(Out::Prompt(item.clone()));
            }
            "reply" => {
                self.active = true;
                self.replies.push(item.clone());
                self.last = Some(item.id.clone());
            }
            "toolCall" => {
                self.active = true;
                self.replies.clear();
                let tool = item.tool.as_deref().unwrap_or("tool");
                count(&mut self.tools, tool);
                self.last = Some(item.id.clone());
                out.push(Out::Working {
                    tools: self.tools.clone(),
                    now: short(tool).to_owned(),
                    since: self.started,
                });
            }
            "interrupted" | "result" if self.active => {
                let end = match item.kind.as_str() {
                    "interrupted" => End::Interrupted,
                    _ if item.is_error => {
                        End::Failed(item.subtype.clone().unwrap_or_else(|| "error".into()))
                    }
                    _ => End::Done,
                };
                let f = self.finish(end, item);
                *self = Turn::default();
                if let Some(f) = f {
                    out.push(Out::Final(f));
                }
            }
            _ => {}
        }
        out
    }

    fn finish(&self, end: End, item: &Item) -> Option<Final> {
        if self.replies.is_empty() && end == End::Done {
            return None;
        }
        Some(Final {
            last: self
                .replies
                .last()
                .map(|r| r.id.clone())
                .or_else(|| self.last.clone())
                .unwrap_or_else(|| item.id.clone()),
            blocks: self.replies.iter().flat_map(|r| r.blocks.clone()).collect(),
            text: self
                .replies
                .iter()
                .filter_map(|r| r.text.clone())
                .collect::<Vec<_>>()
                .join("\n\n"),
            tools: self.tools.clone(),
            duration_ms: item
                .duration_ms
                .or_else(|| (self.started > 0).then(|| item.at - self.started)),
            cost_usd: item.cost_usd,
            end,
            at: item.at,
        })
    }

    #[cfg(test)]
    pub fn active(&self) -> bool {
        self.active
    }
}

/// The final replies of the turns in `items` (the history), oldest first.
/// The last turn counts only when the agent is no longer at it (`busy`
/// false). A turn is a prompt and what follows it up to the next.
pub fn finals(items: &[Item], busy: bool) -> Vec<Final> {
    let mut turns: Vec<&[Item]> = Vec::new();
    let mut start = 0;
    for (i, item) in items.iter().enumerate() {
        if item.kind == "prompt" && i > start {
            turns.push(&items[start..i]);
            start = i;
        }
    }
    if start < items.len() && !busy {
        turns.push(&items[start..]);
    }
    turns
        .into_iter()
        .filter_map(|turn| {
            let mut t = Turn::default();
            for item in turn {
                t.take(item);
            }
            let last = turn.last()?;
            t.active.then(|| t.finish(End::Earlier, last)).flatten()
        })
        .filter(|f| !f.blocks.is_empty())
        .collect()
}

/// What to post to catch up: the final replies after `marker` (the last
/// item a posted reply covered), at most `cap` of them, and how many
/// earlier ones are left out. Without a marker, or with one the history no
/// longer has, only the last final reply.
pub fn catch_up(
    items: &[Item],
    marker: Option<&str>,
    busy: bool,
    cap: usize,
) -> (Vec<Final>, usize) {
    let all = finals(items, busy);
    let after = marker.and_then(|m| items.iter().position(|i| i.id == m));
    let Some(after) = after else {
        let mut all = all;
        return (all.pop().into_iter().collect(), 0);
    };
    let marker_at = &items[after].id;
    let newer: Vec<Final> = all
        .into_iter()
        .filter(|f| {
            items
                .iter()
                .position(|i| i.id == f.last)
                .is_some_and(|p| p > after && f.last != *marker_at)
        })
        .collect();
    let skipped = newer.len().saturating_sub(cap);
    (newer.into_iter().skip(skipped).collect(), skipped)
}

#[cfg(test)]
pub fn item(id: &str, kind: &str) -> Item {
    Item {
        id: id.into(),
        at: 1_000,
        kind: kind.into(),
        ..Item::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(id: &str, text: &str) -> Item {
        Item {
            text: Some(text.into()),
            blocks: vec![Block {
                kind: "paragraph".into(),
                markup: Some(text.into()),
                ..Block::default()
            }],
            ..item(id, "reply")
        }
    }

    fn tool(id: &str, name: &str) -> Item {
        Item {
            tool: Some(name.into()),
            ..item(id, "toolCall")
        }
    }

    fn result() -> Item {
        Item {
            duration_ms: Some(6_000),
            cost_usd: Some(0.38),
            ..item("r", "result")
        }
    }

    #[test]
    fn a_turn_posts_its_prompt_and_its_final_reply() {
        let mut t = Turn::default();
        assert!(matches!(t.push(&item("p", "prompt"))[..], [Out::Prompt(_)]));
        assert!(t.push(&reply("a", "Let me look first.")).is_empty());
        let out = t.push(&tool("b", "Read"));
        assert_eq!(
            out,
            [Out::Working {
                tools: vec![("Read".into(), 1)],
                now: "Read".into(),
                since: 1_000,
            }]
        );
        t.push(&tool("c", "Bash"));
        t.push(&tool("d", "Read"));
        t.push(&reply("e", "Found it."));
        t.push(&reply("f", "Fixed."));
        let out = t.push(&result());
        let [Out::Final(f)] = &out[..] else {
            panic!("{out:?}")
        };
        assert_eq!(f.last, "f");
        assert_eq!(f.text, "Found it.\n\nFixed.");
        assert_eq!(f.blocks.len(), 2);
        assert_eq!(f.tools, [("Read".into(), 2), ("Bash".into(), 1)]);
        assert_eq!(f.end, End::Done);
        assert_eq!(f.cost_usd, Some(0.38));
        assert!(!t.active());
    }

    #[test]
    fn a_failed_or_interrupted_turn_says_so() {
        let mut t = Turn::default();
        t.push(&item("p", "prompt"));
        t.push(&tool("b", "Bash"));
        let failed = Item {
            is_error: true,
            subtype: Some("error_max_turns".into()),
            ..result()
        };
        let out = t.push(&failed);
        assert!(
            matches!(&out[..], [Out::Final(f)] if f.end == End::Failed("error_max_turns".into()))
        );
        t.push(&item("p2", "prompt"));
        t.push(&reply("x", "Half"));
        let out = t.push(&item("i", "interrupted"));
        assert!(matches!(&out[..], [Out::Final(f)] if f.end == End::Interrupted && f.last == "x"));
        // A turn with nothing to say posts nothing.
        t.push(&item("p3", "prompt"));
        t.push(&tool("t", "Read"));
        assert!(t.push(&result()).is_empty());
    }

    fn history() -> Vec<Item> {
        vec![
            item("p1", "prompt"),
            reply("a", "one"),
            item("p2", "prompt"),
            tool("t", "Read"),
            reply("b", "two"),
            item("p3", "prompt"),
            reply("c", "three"),
            item("p4", "prompt"),
            reply("d", "four"),
        ]
    }

    #[test]
    fn catching_up_starts_after_the_last_reply_posted() {
        let h = history();
        let lasts = |v: &[Final]| v.iter().map(|f| f.last.clone()).collect::<Vec<_>>();
        let (posts, skipped) = catch_up(&h, Some("a"), false, 3);
        assert_eq!(lasts(&posts), ["b", "c", "d"]);
        assert_eq!(skipped, 0);
        let (posts, skipped) = catch_up(&h, Some("a"), false, 2);
        assert_eq!(lasts(&posts), ["c", "d"]);
        assert_eq!(skipped, 1);
        // Still at the last turn: it is not final yet.
        let (posts, _) = catch_up(&h, Some("b"), true, 3);
        assert_eq!(lasts(&posts), ["c"]);
        // Up to date.
        assert!(catch_up(&h, Some("d"), false, 3).0.is_empty());
        // No marker, or one gone from the history: the last reply only.
        assert_eq!(lasts(&catch_up(&h, None, false, 3).0), ["d"]);
        assert_eq!(lasts(&catch_up(&h, Some("gone"), false, 3).0), ["d"]);
    }

    #[test]
    fn a_turn_under_way_is_resumed_from_the_history() {
        let h = [item("p", "prompt"), tool("t", "Bash"), reply("r", "so far")];
        let mut t = Turn::resume(&h, true);
        assert!(t.active());
        let out = t.push(&result());
        assert!(
            matches!(&out[..], [Out::Final(f)] if f.last == "r" && f.tools == [("Bash".into(), 1)])
        );
        assert!(!Turn::resume(&h, false).active());
    }
}
