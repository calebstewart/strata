.pragma library
// The palette's clipboard history mode (#242), as pure functions, so
// nix/tests/palette-clips.nix can check them without Quickshell. The clips
// come from strata-core's `clipboard.list`, newest first: a text clip
// carries only its preview (the first lines) and the start the palette
// searches, never the whole text.

// How many lines of text (or files) the preview pane shows (offer.rs
// PREVIEW_LINES).
var previewLines = 8;

// "41 B", "1.2 KiB", "1.4 MiB".
function size(bytes) {
    if (bytes < 1024)
        return bytes + " B";
    if (bytes < 1024 * 1024)
        return (bytes / 1024).toFixed(1) + " KiB";
    return (bytes / (1024 * 1024)).toFixed(1) + " MiB";
}

// How long ago `at` (Unix ms) was, at `now`: "just now", "8 min", "2 h",
// "3 d".
function age(at, now) {
    const secs = Math.max(0, Math.floor((now - at) / 1000));
    if (secs < 60)
        return "just now";
    if (secs < 3600)
        return Math.floor(secs / 60) + " min";
    if (secs < 86400)
        return Math.floor(secs / 3600) + " h";
    return Math.floor(secs / 86400) + " d";
}

function plural(n, one, many) {
    return n + " " + (n === 1 ? one : many);
}

// A row's one line: a text's first two non-blank lines joined by ↵ (runs
// of whitespace in them collapsed), an image's size and type, or the
// files' names.
function label(clip) {
    switch (clip.kind) {
    case "image": {
        const type = String(clip.mime ?? "").replace(/^image\//, "").toUpperCase();
        const dims = clip.width && clip.height ? clip.width + "×" + clip.height + " " : "";
        return "Image · " + dims + type;
    }
    case "files":
        return (clip.files ?? []).map(f => f.name).join(", ");
    default: {
        const lines = String(clip.preview ?? "").split("\n").map(l => l.trim().replace(/\s+/g, " ")).filter(l => l !== "");
        return lines.slice(0, 2).join(" ↵ ");
    }
    }
}

// A row's hint: its age, then what else tells it apart.
function hint(clip, now) {
    const when = age(clip.at, now);
    switch (clip.kind) {
    case "image":
        return when + " · " + size(clip.bytes);
    case "files":
        return when + " · " + plural((clip.files ?? []).length, "file", "files");
    default:
        return clip.lines > 1 ? when + " · " + plural(clip.lines, "line", "lines") : when;
    }
}

// The palette entries for `clips`, in their order (newest first). Their
// keys are never recorded: an empty query keeps this order.
function entries(clips, now) {
    return (clips ?? []).map(c => {
        const entry = {
            kind: c.kind === "text" ? "clip" : c.kind,
            key: "clip:" + c.id,
            glyph: c.kind === "files" ? "▤" : "⎘",
            label: label(c),
            hint: hint(c, now),
            clip: c
        };
        if (c.kind === "image") {
            entry.icon = "file://" + c.path;
            entry.extra = "image picture screenshot " + (c.mime ?? "");
        } else if (c.kind === "files") {
            entry.extra = (c.files ?? []).map(f => f.dir + f.name).join(" ");
        } else {
            entry.extra = c.search ?? "";
        }
        return entry;
    });
}

// The preview pane's footer: `more` (left, empty when the whole clip
// shows) and `info` (right).
function footer(clip) {
    switch (clip.kind) {
    case "image":
        return {
            more: "",
            info: (clip.width && clip.height ? clip.width + "×" + clip.height + " · " : "") + size(clip.bytes)
        };
    case "files": {
        const count = (clip.files ?? []).length;
        return {
            more: count > previewLines ? "▾ " + plural(count - previewLines, "more file", "more files") : "",
            info: plural(count, "file", "files")
        };
    }
    default: {
        const hidden = clip.lines - previewLines;
        return {
            more: hidden > 0 ? "▾ " + plural(hidden, "more line", "more lines") : "",
            info: plural(clip.lines, "line", "lines") + " · " + size(clip.bytes)
        };
    }
    }
}

// The status line under an empty list.
function emptyText(state) {
    if (state.error)
        return "Clipboard history needs strata-core";
    if (!state.enabled)
        return "Clipboard history is off";
    if (state.loading)
        return "";
    return state.query ? "No matches" : "Nothing copied since the screen was unlocked";
}
