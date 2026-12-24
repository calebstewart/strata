//! Notification images and icons, made safe to hand to the shell.
//!
//! A sender names an image (`image-path`, or `app_icon`) as a file path, a
//! `file://` URI or a themed icon name, or sends the pixels (`image-data`).
//! These are untrusted: the shell must not be pointed at a remote URL, a
//! device or a FIFO (an image decoder reading `/dev/zero` never stops). So
//!
//! - a path or `file://` URI becomes a `file://` URL ([`file_url`]) only if
//!   it names a regular, non-empty file of at most [`FILE_MAX`] bytes
//!   outside `/proc`, `/sys` and `/dev`; strata-core only looks at its
//!   metadata, the shell decodes it;
//! - a themed icon name passes if it is a plain name ([`icon_name`]); the
//!   shell looks it up in the icon theme;
//! - pixels are scaled down to at most [`DATA_SIDE`] on a side and become
//!   a `data:image/png;base64,` URL ([`data_url`]);
//! - anything else (`http:`, `data:`, relative paths) is dropped.

use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// Larger image files are not shown.
pub const FILE_MAX: u64 = 16 * 1024 * 1024;
/// `image-data` is scaled down to fit this square (the toast's icon is 32
/// logical pixels; this leaves room for a scaled UI).
pub const DATA_SIDE: u32 = 64;
/// `image-data` wider or taller than this is ignored.
const DATA_DIM_MAX: i32 = 4096;
const ICON_NAME_MAX: usize = 255;

/// What a sender's image or icon string names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    /// A `file://` URL to an existing image file.
    File(String),
    /// A themed icon name.
    Icon(String),
}

/// Classifies `image-path` or `app_icon`.
pub fn classify(raw: &str) -> Option<Named> {
    if raw.starts_with("file://") || raw.starts_with('/') {
        return file_url(&local_path(raw)?).map(Named::File);
    }
    icon_name(raw).map(Named::Icon)
}

/// The local path a sender's string names: an absolute path, or a
/// `file:///path` (or `file://localhost/path`) URI, percent-decoded. Not
/// checked any further: anything else (a remote URL, a relative path) is
/// `None`.
pub fn local_path(raw: &str) -> Option<std::path::PathBuf> {
    if let Some(rest) = raw.strip_prefix("file://") {
        let path = rest.strip_prefix("localhost").unwrap_or(rest);
        if !path.starts_with('/') {
            return None;
        }
        return Some(std::ffi::OsStr::from_bytes(&percent_decode(path)?).into());
    }
    raw.starts_with('/').then(|| raw.into())
}

/// A plain icon name: letters, digits, `.`, `_`, `-` and `+`, not starting
/// with a dot.
pub fn icon_name(raw: &str) -> Option<String> {
    let ok = !raw.is_empty()
        && raw.len() <= ICON_NAME_MAX
        && !raw.starts_with('.')
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'+'));
    ok.then(|| raw.to_owned())
}

/// A `file://` URL for `path`, if it is an image file the shell may read
/// (see the module docs).
pub fn file_url(path: &Path) -> Option<String> {
    if !path.is_absolute() {
        return None;
    }
    let path = std::fs::canonicalize(path).ok()?;
    if ["/proc", "/sys", "/dev"]
        .iter()
        .any(|dir| path.starts_with(dir))
    {
        return None;
    }
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > FILE_MAX {
        return None;
    }
    let mut url = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'.' | b'_' | b'~') {
            url.push(b as char);
        } else {
            url.push_str(&format!("%{b:02X}"));
        }
    }
    Some(url)
}

fn percent_decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

/// The `image-data` hint, `(iiibiiay)`.
#[derive(Debug, Clone)]
pub struct Pixels<'a> {
    pub width: i32,
    pub height: i32,
    pub rowstride: i32,
    pub has_alpha: bool,
    pub bits_per_sample: i32,
    pub channels: i32,
    pub data: &'a [u8],
}

/// `image-data` as a small PNG `data:` URL, or `None` if it is malformed.
pub fn data_url(p: &Pixels) -> Option<String> {
    if p.bits_per_sample != 8
        || p.channels != if p.has_alpha { 4 } else { 3 }
        || !(1..=DATA_DIM_MAX).contains(&p.width)
        || !(1..=DATA_DIM_MAX).contains(&p.height)
        || p.rowstride < p.width * p.channels
    {
        return None;
    }
    let (w, h, stride, channels) = (
        p.width as usize,
        p.height as usize,
        p.rowstride as usize,
        p.channels as usize,
    );
    if p.data.len() < stride * (h - 1) + w * channels {
        return None;
    }
    // Nearest-neighbour down to DATA_SIDE, keeping the aspect ratio.
    let side = DATA_SIDE as usize;
    let (ow, oh) = if w <= side && h <= side {
        (w, h)
    } else if w >= h {
        (side, (h * side / w).max(1))
    } else {
        ((w * side / h).max(1), side)
    };
    let mut rgba = Vec::with_capacity(ow * oh * 4);
    for y in 0..oh {
        let sy = y * h / oh;
        for x in 0..ow {
            let sx = x * w / ow;
            let at = sy * stride + sx * channels;
            let px = &p.data[at..at + channels];
            rgba.extend_from_slice(&px[..3]);
            rgba.push(if channels == 4 { px[3] } else { 255 });
        }
    }
    Some(format!(
        "data:image/png;base64,{}",
        base64(&png(ow as u32, oh as u32, &rgba))
    ))
}

/// An encoded PNG or JPEG (a portal notification's icon) as a small PNG
/// `data:` URL, as [`data_url`] makes one from pixels. Anything else (SVG
/// included: nothing here renders it), or anything malformed or larger than
/// `image-data` may be, is `None`.
pub fn encoded_data_url(bytes: &[u8]) -> Option<String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(DATA_DIM_MAX as u32);
    limits.max_image_height = Some(DATA_DIM_MAX as u32);
    limits.max_alloc = Some(4 * (DATA_DIM_MAX as u64).pow(2));
    reader.limits(limits);
    let rgba = reader.decode().ok()?.into_rgba8();
    let (width, height) = rgba.dimensions();
    data_url(&Pixels {
        width: width as i32,
        height: height as i32,
        rowstride: width as i32 * 4,
        has_alpha: true,
        bits_per_sample: 8,
        channels: 4,
        data: rgba.as_raw(),
    })
}

/// An RGBA PNG, stored (uncompressed): the images are tiny.
fn png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgba.len() + height as usize);
    for row in rgba.chunks(width as usize * 4) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(0xffff).collect();
    for (i, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    // 8-bit RGBA, deflate, adaptive filtering, no interlace.
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [
        (b"IHDR", &ihdr[..]),
        (b"IDAT", &zlib[..]),
        (b"IEND", &[][..]),
    ] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }
    out
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_paths_and_urls() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a b%.png");
        std::fs::write(&file, b"not really a png").unwrap();
        let canonical = std::fs::canonicalize(&file).unwrap();
        let expected = format!(
            "file://{}",
            canonical
                .to_str()
                .unwrap()
                .replace('%', "%25")
                .replace(' ', "%20")
        );

        assert_eq!(
            classify(file.to_str().unwrap()),
            Some(Named::File(expected.clone()))
        );
        let uri = format!(
            "file://{}",
            file.to_str()
                .unwrap()
                .replace('%', "%25")
                .replace(' ', "%20")
        );
        assert_eq!(classify(&uri), Some(Named::File(expected)));

        assert_eq!(
            classify("signal-desktop"),
            Some(Named::Icon("signal-desktop".into()))
        );
        assert_eq!(
            classify("org.gnome.Nautilus"),
            Some(Named::Icon("org.gnome.Nautilus".into()))
        );
        for bad in [
            "",
            "http://example.com/a.png",
            "https://example.com/a.png",
            "data:image/png;base64,AAAA",
            "image://icon/x",
            "../a.png",
            "a/b",
            ".hidden",
            "file:///dev/zero",
            "/dev/zero",
            "/proc/self/environ",
            "/sys/kernel/notes",
            "/nonexistent/a.png",
            "file://example.com/a.png",
            "file:///bad%zz",
        ] {
            assert_eq!(classify(bad), None, "{bad}");
        }
        // A directory, an empty file, a FIFO.
        assert_eq!(classify(dir.path().to_str().unwrap()), None);
        let empty = dir.path().join("empty.png");
        std::fs::write(&empty, b"").unwrap();
        assert_eq!(classify(empty.to_str().unwrap()), None);

        // Symlinks are followed before the checks: a link to a device, or
        // a FIFO, is refused; a link to an image names the image.
        let zero = dir.path().join("zero.png");
        std::os::unix::fs::symlink("/dev/zero", &zero).unwrap();
        assert_eq!(classify(zero.to_str().unwrap()), None);
        let environ = dir.path().join("environ.png");
        std::os::unix::fs::symlink("/proc/self/environ", &environ).unwrap();
        assert_eq!(classify(environ.to_str().unwrap()), None);
        let fifo = dir.path().join("fifo.png");
        assert!(std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .is_ok_and(|s| s.success()));
        assert_eq!(classify(fifo.to_str().unwrap()), None);
        let link = dir.path().join("link.png");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(
            matches!(classify(link.to_str().unwrap()), Some(Named::File(u)) if !u.contains("link"))
        );
        for bad in [
            "file:///dev%2Fzero",
            "file:///a%00b",
            "file://%2Fdev/zero",
            "/a\nb",
        ] {
            assert_eq!(classify(bad), None, "{bad}");
        }
    }

    #[test]
    fn pixels_become_a_small_png() {
        // 2x1 RGB, rowstride padded to 8.
        let data = [255, 0, 0, 0, 255, 0, 9, 9];
        let p = Pixels {
            width: 2,
            height: 1,
            rowstride: 8,
            has_alpha: false,
            bits_per_sample: 8,
            channels: 3,
            data: &data,
        };
        let url = data_url(&p).unwrap();
        let b64 = url.strip_prefix("data:image/png;base64,").unwrap();
        assert!(b64.starts_with("iVBORw0KGgo"), "{b64}");

        let png = png(2, 1, &[255, 0, 0, 255, 0, 255, 0, 255]);
        // IHDR's CRC, as any PNG encoder writes it for a 2x1 RGBA image.
        assert_eq!(&png[29..33], &crc32(&png[12..29]).to_be_bytes());
        assert_eq!(crc32(b"IEND"), 0xae42_6082);
        assert_eq!(adler32(b"Wikipedia"), 0x11e6_0398);
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");

        // Large images are scaled down; malformed ones are refused.
        let big = vec![7u8; 1000 * 500 * 4];
        let p = Pixels {
            width: 1000,
            height: 500,
            rowstride: 4000,
            has_alpha: true,
            bits_per_sample: 8,
            channels: 4,
            data: &big,
        };
        let url = data_url(&p).unwrap();
        assert!(url.len() < 4 * (DATA_SIDE * DATA_SIDE * 4 + 1024) as usize);
        for bad in [
            Pixels {
                width: 0,
                ..p.clone()
            },
            Pixels {
                height: 5000,
                ..p.clone()
            },
            Pixels {
                rowstride: 100,
                ..p.clone()
            },
            Pixels {
                channels: 3,
                ..p.clone()
            },
            Pixels {
                bits_per_sample: 16,
                ..p.clone()
            },
            Pixels {
                data: &big[..1000],
                ..p.clone()
            },
        ] {
            assert_eq!(data_url(&bad), None, "{bad:?}");
        }
    }

    #[test]
    fn hostile_pixels_are_refused_without_panicking() {
        let small = [0u8; 64];
        let base = Pixels {
            width: 4,
            height: 4,
            rowstride: 16,
            has_alpha: true,
            bits_per_sample: 8,
            channels: 4,
            data: &small,
        };
        for bad in [
            Pixels {
                width: i32::MAX,
                rowstride: i32::MAX,
                ..base.clone()
            },
            Pixels {
                height: i32::MAX,
                ..base.clone()
            },
            Pixels {
                width: -1,
                ..base.clone()
            },
            Pixels {
                height: -4,
                ..base.clone()
            },
            Pixels {
                rowstride: -16,
                ..base.clone()
            },
            Pixels {
                rowstride: i32::MAX,
                ..base.clone()
            },
            Pixels {
                rowstride: 17,
                ..base.clone()
            },
            Pixels {
                channels: 0,
                ..base.clone()
            },
            Pixels {
                channels: i32::MAX,
                ..base.clone()
            },
            Pixels {
                has_alpha: false,
                ..base.clone()
            },
            Pixels {
                bits_per_sample: 0,
                ..base.clone()
            },
            Pixels {
                width: 4096,
                height: 4096,
                rowstride: 4096 * 4,
                ..base.clone()
            },
            Pixels {
                data: &small[..63],
                ..base.clone()
            },
            Pixels {
                data: &[],
                ..base.clone()
            },
        ] {
            assert_eq!(data_url(&bad), None, "{bad:?}");
        }
        // The last row may be short of the rowstride, but no shorter.
        let padded = [0u8; 3 * 20 + 16];
        assert!(data_url(&Pixels {
            rowstride: 20,
            data: &padded[..75],
            ..base.clone()
        })
        .is_none());
        assert!(data_url(&Pixels {
            rowstride: 20,
            data: &padded,
            ..base.clone()
        })
        .is_some());
        // Tall and thin: scaled to 64 high, at least 1 wide.
        let thin = vec![0u8; 4096 * 4];
        let url = data_url(&Pixels {
            width: 1,
            height: 4096,
            rowstride: 4,
            data: &thin,
            ..base.clone()
        })
        .unwrap();
        let png = url.len();
        assert!(png < 1024, "{png}");
    }
}
