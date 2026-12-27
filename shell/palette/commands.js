.pragma library
// The palette's rows for the commands apps add over D-Bus (#523, #524), from
// strata-core's `commands` part (docs/protocol.md): only the commands of apps
// the user allowed are in it. Pure functions, so nix/tests/palette-commands.nix
// can check them without Quickshell. Every string is the app's, so it is
// plain text: a row's label stays raw, and markup() escapes it once, where
// the palette shows it.

// One row for each command of the part, in its order. `themeIcon(name)` and
// `appIcon(appId)` give an image source, or "" when there is none.
function rows(part, themeIcon, appIcon) {
    const byTheme = themeIcon || (() => "");
    const byApp = appIcon || (() => "");
    return ((part && part.commands) || []).map(c => ({
        kind: "command",
        key: c.key,
        label: (c.appName || c.app) + ": " + c.label + (c.opens ? "…" : ""),
        extra: c.keywords || "",
        hint: c.hint || "",
        // A Glyph.qml name or path, not `glyph`: that is one character the
        // row prints as text.
        glyphName: c.glyph || "",
        glyphPath: c.glyphPath || "",
        icon: (c.icon ? byTheme(c.icon) : "") || byApp(c.app) || "",
        disabled: c.enabled === false,
        command: c
    }));
}

// Whether Enter runs the row's command.
function available(entry) {
    return !entry.disabled;
}

// `text` as the rich text the palette shows: escaped, with the characters
// at `positions` (code points, as palette.rank gives them) bold in `accent`.
function markup(text, positions, accent) {
    const s = String(text ?? "");
    const esc = t => t.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    if (!positions || positions.length === 0)
        return esc(s);
    const chars = Array.from(s);
    const hit = new Set(positions);
    let out = "";
    chars.forEach((c, i) => {
        out += hit.has(i) ? "<font color=\"" + accent + "\"><b>" + esc(c) + "</b></font>" : esc(c);
    });
    return out;
}
