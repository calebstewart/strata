//! The clips themselves, newest first, within a count and a byte budget.
//! No I/O: an image's file is the caller's to delete, for every entry this
//! hands back as evicted or removed.

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// Copied files, as their URIs. `gnome`: they were also offered as
    /// `x-special/gnome-copied-files`, which GTK file managers paste from.
    Files {
        uris: Vec<String>,
        gnome: bool,
    },
    /// An image, kept in a file on tmpfs.
    Image {
        mime: String,
        path: PathBuf,
        width: Option<u32>,
        height: Option<u32>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    /// When it was (last) copied, in Unix milliseconds.
    pub at: i64,
    /// What it counts against the budget: the text, URI list or image bytes.
    pub bytes: u64,
    /// Identifies the content: the same copy again is the same entry.
    pub same: Fingerprint,
    pub content: Content,
}

/// The kind and a hash of the bytes, with their length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fingerprint {
    kind: u8,
    len: u64,
    hash: u64,
}

impl Fingerprint {
    pub fn text(text: &str) -> Self {
        Self::of(0, text.as_bytes())
    }

    pub fn files(uris: &[String]) -> Self {
        Self::of(1, uris.join("\n").as_bytes())
    }

    pub fn image(bytes: &[u8]) -> Self {
        Self::of(2, bytes)
    }

    fn of(kind: u8, bytes: &[u8]) -> Self {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut h);
        Self {
            kind,
            len: bytes.len() as u64,
            hash: h.finish(),
        }
    }
}

pub struct History {
    entries: VecDeque<Entry>,
    total: u64,
    max_entries: usize,
    max_total: u64,
    next_id: u64,
}

impl History {
    pub fn new(max_entries: usize, max_total: u64) -> Self {
        Self {
            entries: VecDeque::new(),
            total: 0,
            max_entries: max_entries.max(1),
            max_total,
            next_id: 1,
        }
    }

    /// Newest first.
    pub fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// An id for the next entry, so an image's file can be named before it
    /// goes in.
    pub fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// Copied again: the entry with this content moves to the top, stamped
    /// `at`. Its id, if there was one.
    pub fn touch(&mut self, same: &Fingerprint, at: i64) -> Option<u64> {
        let i = self.entries.iter().position(|e| &e.same == same)?;
        let mut entry = self.entries.remove(i)?;
        entry.at = at;
        let id = entry.id;
        self.entries.push_front(entry);
        Some(id)
    }

    /// Adds `entry` at the top, dropping the oldest until both caps hold.
    /// What was dropped (with `entry` itself, if it is over the budget on
    /// its own), for the caller to clean up.
    pub fn push(&mut self, entry: Entry) -> Vec<Entry> {
        if entry.bytes > self.max_total {
            return vec![entry];
        }
        let mut dropped = Vec::new();
        while self.entries.len() >= self.max_entries
            || (!self.entries.is_empty() && self.total + entry.bytes > self.max_total)
        {
            if let Some(old) = self.entries.pop_back() {
                self.total -= old.bytes;
                dropped.push(old);
            }
        }
        self.total += entry.bytes;
        self.entries.push_front(entry);
        dropped
    }

    pub fn remove(&mut self, id: u64) -> Option<Entry> {
        let i = self.entries.iter().position(|e| e.id == id)?;
        let entry = self.entries.remove(i)?;
        self.total -= entry.bytes;
        Some(entry)
    }

    pub fn clear(&mut self) -> Vec<Entry> {
        self.total = 0;
        self.entries.drain(..).collect()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub fn total_bytes(&self) -> u64 {
        self.total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(history: &mut History, s: &str, at: i64) -> Vec<Entry> {
        let id = history.next_id();
        history.push(Entry {
            id,
            at,
            bytes: s.len() as u64,
            same: Fingerprint::text(s),
            content: Content::Text(s.into()),
        })
    }

    fn texts(history: &History) -> Vec<String> {
        history
            .iter()
            .map(|e| match &e.content {
                Content::Text(t) => t.clone(),
                other => panic!("not text: {other:?}"),
            })
            .collect()
    }

    #[test]
    fn newest_first_and_the_oldest_falls_off() {
        let mut h = History::new(3, 1000);
        for (i, s) in ["a", "b", "c"].iter().enumerate() {
            assert!(text(&mut h, s, i as i64).is_empty());
        }
        let dropped = text(&mut h, "d", 3);
        assert_eq!(dropped.len(), 1);
        assert_eq!(dropped[0].content, Content::Text("a".into()));
        assert_eq!(texts(&h), ["d", "c", "b"]);
        assert_eq!(h.total_bytes(), 3);
    }

    #[test]
    fn the_budget_drops_as_many_old_clips_as_it_takes() {
        let mut h = History::new(100, 10);
        text(&mut h, "aaaa", 0);
        text(&mut h, "bbbb", 1);
        let dropped = text(&mut h, "cccccc", 2);
        assert_eq!(dropped.len(), 1);
        assert_eq!(texts(&h), ["cccccc", "bbbb"]);
        assert_eq!(h.total_bytes(), 10);
        // Over the budget on its own: refused, the rest kept.
        let refused = text(&mut h, &"x".repeat(11), 3);
        assert_eq!(refused.len(), 1);
        assert_eq!(texts(&h), ["cccccc", "bbbb"]);
    }

    #[test]
    fn copying_again_moves_it_to_the_top() {
        let mut h = History::new(10, 1000);
        text(&mut h, "a", 0);
        text(&mut h, "b", 1);
        let id = h.touch(&Fingerprint::text("a"), 5).unwrap();
        assert_eq!(texts(&h), ["a", "b"]);
        assert_eq!(h.get(id).unwrap().at, 5);
        assert_eq!(h.touch(&Fingerprint::text("c"), 6), None);
        // Same bytes, another kind: not the same clip.
        assert_eq!(h.touch(&Fingerprint::image(b"a"), 7), None);
    }

    #[test]
    fn forget_and_clear() {
        let mut h = History::new(10, 1000);
        text(&mut h, "a", 0);
        text(&mut h, "bb", 1);
        let id = h.iter().next().unwrap().id;
        assert_eq!(h.remove(id).unwrap().content, Content::Text("bb".into()));
        assert_eq!(h.remove(id), None);
        assert_eq!(h.total_bytes(), 1);
        assert_eq!(h.clear().len(), 1);
        assert_eq!(h.len(), 0);
        assert_eq!(h.total_bytes(), 0);
    }
}
