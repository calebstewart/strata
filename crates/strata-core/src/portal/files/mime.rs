//! What type a file is, by its name, from shared-mime-info: for filters
//! given as MIME types (`image/png`, `image/*`).
//!
//! Only names are looked at (`mime/globs2`), never contents: a filter
//! decides what is listed, and reading every file in a folder to list it
//! would be slow on a network mount and could hang on a FIFO. As GLib
//! does, the best glob wins (the highest weight, then the longest pattern,
//! then a case-sensitive one),
//! globs are case-insensitive unless marked `cs`, and a type matches its
//! ancestors too (`mime/subclasses`, every `text/*` is `text/plain`, and
//! everything is `application/octet-stream`), with aliases (`mime/aliases`)
//! resolved on both sides.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::glob;

#[derive(Debug, Clone)]
struct Glob {
    weight: u32,
    pattern: String,
    case_sensitive: bool,
    mime: String,
}

/// The types and how they relate, from every data directory.
#[derive(Debug, Default)]
pub struct MimeDb {
    /// `*.ext` globs by lowercased extension, for the common case.
    by_ext: HashMap<String, Vec<Glob>>,
    /// Every other glob.
    other: Vec<Glob>,
    parents: HashMap<String, Vec<String>>,
    aliases: HashMap<String, String>,
}

impl MimeDb {
    /// Reads `mime/` in each of `dirs` (as [`super::super::chooser::data_dirs`]
    /// orders them). Missing files are fine: nothing matches by type then.
    pub fn load(dirs: &[std::path::PathBuf]) -> Self {
        let mut db = Self::default();
        for dir in dirs {
            let mime = dir.join("mime");
            if let Ok(text) = std::fs::read_to_string(mime.join("globs2")) {
                db.add_globs(&text);
            }
            if let Ok(text) = std::fs::read_to_string(mime.join("subclasses")) {
                db.add_subclasses(&text);
            }
            if let Ok(text) = std::fs::read_to_string(mime.join("aliases")) {
                db.add_aliases(&text);
            }
        }
        db
    }

    /// From the three files' text, for tests.
    #[cfg(test)]
    pub fn from_text(globs2: &str, subclasses: &str, aliases: &str) -> Self {
        let mut db = Self::default();
        db.add_globs(globs2);
        db.add_subclasses(subclasses);
        db.add_aliases(aliases);
        db
    }

    fn add_globs(&mut self, text: &str) {
        for line in text.lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            // weight:type:glob[:flags[:…]]
            let mut parts = line.splitn(4, ':');
            let (Some(weight), Some(mime), Some(pattern)) =
                (parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let Ok(weight) = weight.parse::<u32>() else {
                continue;
            };
            let case_sensitive = parts
                .next()
                .is_some_and(|flags| flags.split(',').any(|f| f == "cs"));
            let g = Glob {
                weight,
                pattern: pattern.to_owned(),
                case_sensitive,
                mime: mime.to_owned(),
            };
            match simple_ext(pattern) {
                Some(ext) if !case_sensitive => {
                    self.by_ext.entry(ext.to_lowercase()).or_default().push(g)
                }
                _ => self.other.push(g),
            }
        }
    }

    fn add_subclasses(&mut self, text: &str) {
        for line in text.lines() {
            if let Some((child, parent)) = line.trim().split_once(' ') {
                self.parents
                    .entry(child.to_owned())
                    .or_default()
                    .push(parent.trim().to_owned());
            }
        }
    }

    fn add_aliases(&mut self, text: &str) {
        for line in text.lines() {
            if let Some((alias, canonical)) = line.trim().split_once(' ') {
                self.aliases
                    .entry(alias.to_owned())
                    .or_insert_with(|| canonical.trim().to_owned());
            }
        }
    }

    fn canonical<'a>(&'a self, mime: &'a str) -> &'a str {
        self.aliases.get(mime).map_or(mime, String::as_str)
    }

    /// The types `name` has by its globs: the best match's, all of them
    /// when several tie. Empty when no glob matches.
    pub fn types(&self, name: &str) -> Vec<String> {
        let lower = name.to_lowercase();
        let mut best: Option<(u32, usize, bool)> = None;
        let mut out: Vec<String> = Vec::new();
        let mut consider = |g: &Glob| {
            let hit = if g.case_sensitive {
                glob::matches(&g.pattern, name)
            } else {
                glob::matches(&g.pattern.to_lowercase(), &lower)
            };
            if !hit {
                return;
            }
            // A case-sensitive glob wins a tie: it is the more particular.
            let rank = (g.weight, g.pattern.chars().count(), g.case_sensitive);
            match best {
                Some(b) if rank < b => {}
                Some(b) if rank == b => {
                    if !out.contains(&g.mime) {
                        out.push(g.mime.clone());
                    }
                }
                _ => {
                    best = Some(rank);
                    out = vec![g.mime.clone()];
                }
            }
        };
        // Every dotted suffix: `a.tar.gz` is `*.tar.gz` and `*.gz`.
        for (i, _) in lower.match_indices('.') {
            if let Some(globs) = self.by_ext.get(&lower[i + 1..]) {
                globs.iter().for_each(&mut consider);
            }
        }
        self.other.iter().for_each(&mut consider);
        out
    }

    /// `mime` and every type it is a kind of.
    fn ancestors(&self, mime: &str) -> HashSet<String> {
        let mut seen = HashSet::new();
        let mut todo = vec![self.canonical(mime).to_owned()];
        while let Some(m) = todo.pop() {
            if !seen.insert(m.clone()) {
                continue;
            }
            if let Some(parents) = self.parents.get(&m) {
                todo.extend(parents.iter().map(|p| self.canonical(p).to_owned()));
            }
            if m.starts_with("text/") {
                todo.push("text/plain".into());
            }
        }
        seen.insert("application/octet-stream".into());
        seen
    }

    /// Whether a file called `name` is of type `wanted`, which may have a
    /// wildcard subtype (`image/*`) or be `*/*`.
    pub fn is(&self, name: &str, wanted: &str) -> bool {
        let wanted = self.canonical(wanted.trim());
        let Some((media, sub)) = wanted.split_once('/') else {
            return false;
        };
        if media == "*" && sub == "*" {
            return true;
        }
        self.types(name).iter().any(|t| {
            self.ancestors(t).iter().any(|a| {
                let Some((am, asub)) = a.split_once('/') else {
                    return false;
                };
                am == media && (sub == "*" || asub == sub)
            })
        })
    }
}

/// The extension of a `*.ext` glob with nothing else special in it.
fn simple_ext(pattern: &str) -> Option<&str> {
    let ext = pattern.strip_prefix("*.")?;
    (!ext.is_empty() && !ext.contains(['*', '?', '[', '\\'])).then_some(ext)
}

/// Whether `name` looks like an image Qt can draw, by its extension: what
/// the preview shows (decision 8 of the design), without asking the types.
pub fn is_image(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg"
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GLOBS: &str = "\
# comment
50:image/png:*.png
50:image/jpeg:*.jpg
50:image/jpeg:*.jpeg
50:text/rust:*.rs
50:application/x-compressed-tar:*.tar.gz
50:application/gzip:*.gz
50:text/x-csrc:*.c
50:text/x-c++src:*.C:cs
50:text/x-makefile:Makefile
10:text/x-readme:README*
50:application/pdf:*.pdf
";
    const SUBCLASSES: &str = "\
text/rust text/plain
application/x-compressed-tar application/gzip
";
    const ALIASES: &str = "image/jpg image/jpeg\n";

    fn db() -> MimeDb {
        MimeDb::from_text(GLOBS, SUBCLASSES, ALIASES)
    }

    #[test]
    fn a_name_has_its_best_globs_type() {
        let db = db();
        assert_eq!(db.types("shot.png"), vec!["image/png"]);
        assert_eq!(db.types("SHOT.PNG"), vec!["image/png"]);
        // The longer suffix wins at the same weight.
        assert_eq!(db.types("src.tar.gz"), vec!["application/x-compressed-tar"]);
        assert_eq!(db.types("Makefile"), vec!["text/x-makefile"]);
        assert_eq!(db.types("README.md"), vec!["text/x-readme"]);
        assert!(db.types("notes").is_empty());
        // `cs`: only that case.
        assert_eq!(db.types("a.C"), vec!["text/x-c++src"]);
        assert_eq!(db.types("a.c"), vec!["text/x-csrc"]);
    }

    #[test]
    fn a_type_matches_its_ancestors_and_wildcards() {
        let db = db();
        assert!(db.is("shot.png", "image/png"));
        assert!(db.is("shot.png", "image/*"));
        assert!(!db.is("shot.png", "image/jpeg"));
        assert!(!db.is("doc.pdf", "image/*"));
        // Aliases on the filter's side.
        assert!(db.is("photo.JPG", "image/jpg"));
        // Subclasses, and text/* as text/plain.
        assert!(db.is("main.rs", "text/plain"));
        assert!(db.is("main.c", "text/plain"));
        assert!(db.is("src.tar.gz", "application/gzip"));
        assert!(db.is("anything.pdf", "application/octet-stream"));
        assert!(db.is("no-type", "*/*"));
        assert!(!db.is("no-type", "text/plain"));
        assert!(!db.is("shot.png", "nonsense"));
    }

    #[test]
    fn images_by_extension() {
        assert!(is_image("a.PNG"));
        assert!(is_image("b.webp"));
        assert!(!is_image("c.pdf"));
        assert!(!is_image("png"));
    }
}
