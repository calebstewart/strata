.pragma library
// The keys pill's words (#495, KeysOsd.qml): a bind's combo as keycaps and
// its name as a title, as pure functions for nix/tests/keys-osd.qml.

// Hyprland's modifiers, as people name them.
const mods = {
    SUPER: "Super",
    MOD4: "Super",
    WIN: "Super",
    LOGO: "Super",
    ALT: "Alt",
    MOD1: "Alt",
    CTRL: "Ctrl",
    CONTROL: "Ctrl",
    SHIFT: "Shift"
};

// Hyprland's (xkb's) key names that read better as a glyph or a word.
const keys = {
    return: "Enter",
    space: "Space",
    tab: "Tab",
    escape: "Esc",
    backspace: "⌫",
    delete: "Del",
    left: "←",
    right: "→",
    up: "↑",
    down: "↓",
    grave: "`",
    minus: "-",
    equal: "=",
    plus: "+",
    comma: ",",
    period: ".",
    slash: "/",
    backslash: "\\",
    semicolon: ";",
    apostrophe: "'",
    bracketleft: "[",
    bracketright: "]",
    print: "Print"
};

// "ALT+SHIFT+H" as its keycaps: ["Alt", "Shift", "H"].
function caps(combo) {
    const parts = String(combo ?? "").split("+").filter(p => p !== "");
    if (parts.length === 0)
        return [];
    const key = parts.pop();
    const named = keys[key.toLowerCase()] ?? (key.length === 1 ? key.toUpperCase() : key.replace(/^XF86/, ""));
    return parts.map(m => mods[m.toUpperCase()] ?? m).concat([named]);
}

// A bind's name as a title: "move-column-left" is "Move column left".
function title(name) {
    const words = String(name ?? "").split(/[-_.]+/).filter(w => w !== "").join(" ");
    return words.charAt(0).toUpperCase() + words.slice(1);
}
