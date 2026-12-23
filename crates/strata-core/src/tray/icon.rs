//! An item's icon, as one string the shell can show (docs/protocol.md,
//! the `tray` part):
//!
//! 1. `IconName` that is a path or `file://` URI: that file, when it is an
//!    image file ([`crate::notifications::image::classify`]).
//! 2. `IconName` found under the item's own `IconThemePath`: that file.
//! 3. `IconName` alone: `theme:<name>`, for the shell's icon theme.
//! 4. `IconPixmap`: a small PNG `data:` URL.
//!
//! When there is both a name and pixels, the pixels are the fallback, in
//! case the theme has no such icon. The shell falls back further to the
//! desktop entry's icon, then a dot. The same is worked out for the
//! attention icon (`AttentionIconName`, `AttentionIconPixmap`), used while
//! the item needs attention.

use std::path::{Path, PathBuf};

use super::{Pixmap, Props, PIXMAP_BYTES_MAX, PIXMAP_SIDE_MAX};
use crate::notifications::image::{self, Named, Pixels};

/// A pixmap of at least this side is preferred (the chip's icon is 18
/// logical pixels; this is room for a scaled UI).
const WANT_SIDE: i32 = 32;
/// How deep, and how many entries, an `IconThemePath` is searched.
const SEARCH_DEPTH: usize = 4;
const SEARCH_ENTRIES: usize = 4000;

/// The icon and its fallback, `""` for none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pick {
    pub primary: String,
    pub fallback: String,
}

impl Pick {
    pub fn is_empty(&self) -> bool {
        self.primary.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chosen {
    pub normal: Pick,
    /// Empty when the item has no attention icon of its own.
    pub attention: Pick,
}

/// The files an icon may come from: the disk in the daemon.
pub trait Files: Send + Sync {
    /// The best file for icon `name` under `dir`, as a `file://` URL.
    fn find(&self, dir: &Path, name: &str) -> Option<String>;
}

/// Whether two reads have the same icon properties: then the icon chosen
/// for one is the other's.
pub fn same_icon(a: &Props, b: &Props) -> bool {
    a.icon_name == b.icon_name
        && a.icon_theme_path == b.icon_theme_path
        && a.icon_pixmap == b.icon_pixmap
        && a.attention_icon_name == b.attention_icon_name
        && a.attention_icon_pixmap == b.attention_icon_pixmap
}

pub fn choose(props: &Props, files: &dyn Files) -> Chosen {
    Chosen {
        normal: pick(
            &props.icon_name,
            &props.icon_theme_path,
            &props.icon_pixmap,
            files,
        ),
        attention: pick(
            &props.attention_icon_name,
            &props.icon_theme_path,
            &props.attention_icon_pixmap,
            files,
        ),
    }
}

fn pick(name: &str, theme_path: &str, pixmaps: &[Pixmap], files: &dyn Files) -> Pick {
    let pixels = pixmap_url(pixmaps).unwrap_or_default();
    let name = name.trim();
    let named = if name.is_empty() {
        None
    } else if name.starts_with('/') || name.starts_with("file://") {
        match image::classify(name) {
            Some(Named::File(url)) => Some(url),
            _ => None,
        }
    } else {
        image::icon_name(name).map(|n| {
            let dir = Path::new(theme_path);
            let own = (dir.is_absolute() && !theme_path.is_empty())
                .then(|| files.find(dir, &n))
                .flatten();
            own.unwrap_or_else(|| format!("theme:{n}"))
        })
    };
    match named {
        Some(primary) => Pick {
            primary,
            fallback: pixels,
        },
        None => Pick {
            primary: pixels,
            fallback: String::new(),
        },
    }
}

/// The best pixmap (see [`best`]) as a PNG `data:` URL.
pub fn pixmap_url(pixmaps: &[Pixmap]) -> Option<String> {
    let total: usize = pixmaps.iter().map(|p| p.argb.len()).sum();
    if total > PIXMAP_BYTES_MAX {
        return None;
    }
    let p = best(pixmaps)?;
    // ARGB in network order to RGBA.
    let rgba: Vec<u8> = p
        .argb
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[a, r, g, b]| [r, g, b, a])
        .collect();
    image::data_url(&Pixels {
        width: p.width,
        height: p.height,
        rowstride: p.width * 4,
        has_alpha: true,
        bits_per_sample: 8,
        channels: 4,
        data: &rgba,
    })
}

/// The smallest well-formed pixmap at least [`WANT_SIDE`] on its longer
/// side, else the largest.
pub fn best(pixmaps: &[Pixmap]) -> Option<&Pixmap> {
    let ok = |p: &&Pixmap| {
        (1..=PIXMAP_SIDE_MAX).contains(&p.width)
            && (1..=PIXMAP_SIDE_MAX).contains(&p.height)
            && p.argb.len() == (p.width * p.height * 4) as usize
    };
    let side = |p: &Pixmap| p.width.max(p.height);
    let valid: Vec<&Pixmap> = pixmaps.iter().filter(ok).collect();
    valid
        .iter()
        .copied()
        .filter(|p| side(p) >= WANT_SIDE)
        .min_by_key(|p| side(p))
        .or_else(|| valid.iter().copied().max_by_key(|p| side(p)))
}

/// The disk.
pub struct Disk;

impl Files for Disk {
    fn find(&self, dir: &Path, name: &str) -> Option<String> {
        let mut found = Vec::new();
        let mut seen = 0;
        search(dir, name, 0, &mut seen, &mut found);
        best_file(&found).and_then(image::file_url)
    }
}

fn search(dir: &Path, name: &str, depth: usize, seen: &mut usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        *seen += 1;
        if *seen > SEARCH_ENTRIES {
            return;
        }
        let path = entry.path();
        // Not followed: a symlink loop or a link out of the directory.
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            if depth < SEARCH_DEPTH {
                search(&path, name, depth + 1, seen, found);
            }
        } else if path.file_stem().and_then(|s| s.to_str()) == Some(name)
            && matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("png" | "svg")
            )
        {
            found.push(path);
        }
    }
}

/// An SVG first; else the PNG in the smallest `NxN` directory of at least
/// [`WANT_SIDE`], else the largest; one of no known size last.
pub fn best_file(found: &[PathBuf]) -> Option<&Path> {
    if let Some(svg) = found
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "svg"))
        .min()
    {
        return Some(svg);
    }
    let size = |p: &PathBuf| -> Option<i32> {
        p.components().rev().skip(1).find_map(|c| {
            let s = c.as_os_str().to_str()?;
            let s = s.split_once('@').map_or(s, |(a, _)| a);
            let (w, h) = s.split_once('x')?;
            (w == h).then(|| w.parse().ok()).flatten()
        })
    };
    let mut sized: Vec<(i32, &PathBuf)> =
        found.iter().filter_map(|p| Some((size(p)?, p))).collect();
    sized.sort();
    sized
        .iter()
        .find(|(s, _)| *s >= WANT_SIDE)
        .or_else(|| sized.last())
        .map(|(_, p)| p.as_path())
        .or_else(|| found.iter().min().map(PathBuf::as_path))
}
