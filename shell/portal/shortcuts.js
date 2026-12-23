.pragma library
// App shortcuts (#293): the approval card's rows (AccessCard.qml, for a
// `shortcuts` dialog), a key captured from a Qt key event, and the
// palette's Keys list, as pure functions, so nix/tests/portal-dialogs.nix
// can check them without Quickshell.
//
// A `shortcuts` dialog's body (docs/protocol.md): persistent (false for an
// app with no id: allowed until it quits) and shortcuts, each {id,
// description, preferred, key (a Hyprland combo, "" for none), display,
// problem ("taken", "bare", "modifier", "unreadable"; absent when free),
// takenBy}. App text is plain text: shown, never parsed.

// The card's rows as first shown: a free key starts ticked; a row whose
// key cannot be had starts unticked and cannot be ticked until its key
// changes; a row with no key starts unticked, and may be allowed keyless.
function initialRows(body) {
    return (body?.shortcuts ?? []).map(s => ({
        id: String(s.id ?? ""),
        description: String(s.description || s.id || ""),
        key: s.problem ? "" : String(s.key ?? ""),
        display: String(s.display ?? ""),
        problem: String(s.problem ?? ""),
        takenBy: String(s.takenBy ?? ""),
        on: !s.problem && !!s.key
    }));
}

function replaced(rows, i, row) {
    return rows.map((r, j) => j === i ? row : r);
}

// Space on a row.
function toggled(rows, i) {
    const r = rows[i];
    if (!r || r.problem)
        return rows;
    return replaced(rows, i, Object.assign({}, r, { on: !r.on }));
}

// A captured key, as `shortcuts.check` answered for it: free, it is the
// row's and ticks it; taken, the row shows who has it and is unticked.
function withKey(rows, i, checked) {
    const r = rows[i];
    if (!r)
        return rows;
    const problem = String(checked?.problem ?? "");
    return replaced(rows, i, Object.assign({}, r, {
        key: problem ? "" : String(checked?.key ?? ""),
        display: String(checked?.display ?? r.display),
        problem: problem,
        takenBy: String(checked?.takenBy ?? ""),
        on: !problem
    }));
}

function allowed(rows) {
    return rows.filter(r => r.on).length;
}

// The answer: a grant carries the ticked rows, id to combo ("" for none).
function answer(id, granted, rows) {
    if (!granted)
        return { id: id, response: 1 };
    const shortcuts = {};
    for (const r of rows)
        if (r.on)
            shortcuts[r.id] = r.problem ? "" : r.key;
    return { id: id, response: 0, results: { shortcuts: shortcuts } };
}

// What a row says under its description.
function note(r) {
    switch (r.problem) {
    case "taken":
        return (r.display || "This key") + " is taken by " + (r.takenBy || "another bind");
    case "bare":
        return (r.display || "This key") + " needs Ctrl, Alt or Super";
    case "modifier":
        return "A modifier on its own can't be a shortcut";
    case "unreadable":
        return "The key it asked for can't be read";
    }
    if (!r.key)
        return r.on ? "no key: give it one in Keys" : "no key suggested";
    return "";
}

// --- capture -------------------------------------------------------------

// Hyprland's modifier names, in its own order, from Qt's modifiers.
function modNames(modifiers) {
    const out = [];
    if (modifiers & Qt.MetaModifier)
        out.push("SUPER");
    if (modifiers & Qt.ControlModifier)
        out.push("CTRL");
    if (modifiers & Qt.AltModifier)
        out.push("ALT");
    if (modifiers & Qt.ShiftModifier)
        out.push("SHIFT");
    return out;
}

// What is held so far: "Ctrl+Alt+…".
function held(modifiers) {
    const names = { SUPER: "Super", CTRL: "Ctrl", ALT: "Alt", SHIFT: "Shift" };
    return modNames(modifiers).map(m => names[m]).concat(["…"]).join("+");
}

// Qt keys to keysym names. Shifted punctuation maps to its unshifted key,
// as Hyprland matches it (on a US layout).
function named() {
    const k = {};
    const add = (key, name) => {
        if (key !== undefined)
            k[key] = name;
    };
    add(Qt.Key_Return, "Return");
    add(Qt.Key_Enter, "KP_Enter");
    add(Qt.Key_Tab, "Tab");
    add(Qt.Key_Backtab, "Tab");
    add(Qt.Key_Space, "space");
    add(Qt.Key_Backspace, "BackSpace");
    add(Qt.Key_Delete, "Delete");
    add(Qt.Key_Insert, "Insert");
    add(Qt.Key_Home, "Home");
    add(Qt.Key_End, "End");
    add(Qt.Key_PageUp, "Prior");
    add(Qt.Key_PageDown, "Next");
    add(Qt.Key_Left, "Left");
    add(Qt.Key_Right, "Right");
    add(Qt.Key_Up, "Up");
    add(Qt.Key_Down, "Down");
    add(Qt.Key_Print, "Print");
    add(Qt.Key_Pause, "Pause");
    add(Qt.Key_Menu, "Menu");
    const punct = [
        [Qt.Key_Minus, "minus"], [Qt.Key_Underscore, "minus"],
        [Qt.Key_Equal, "equal"], [Qt.Key_Plus, "equal"],
        [Qt.Key_Comma, "comma"], [Qt.Key_Less, "comma"],
        [Qt.Key_Period, "period"], [Qt.Key_Greater, "period"],
        [Qt.Key_Slash, "slash"], [Qt.Key_Question, "slash"],
        [Qt.Key_Backslash, "backslash"], [Qt.Key_Bar, "backslash"],
        [Qt.Key_Semicolon, "semicolon"], [Qt.Key_Colon, "semicolon"],
        [Qt.Key_Apostrophe, "apostrophe"], [Qt.Key_QuoteDbl, "apostrophe"],
        [Qt.Key_QuoteLeft, "grave"], [Qt.Key_AsciiTilde, "grave"],
        [Qt.Key_BracketLeft, "bracketleft"], [Qt.Key_BraceLeft, "bracketleft"],
        [Qt.Key_BracketRight, "bracketright"], [Qt.Key_BraceRight, "bracketright"],
        [Qt.Key_Exclam, "1"], [Qt.Key_At, "2"], [Qt.Key_NumberSign, "3"],
        [Qt.Key_Dollar, "4"], [Qt.Key_Percent, "5"], [Qt.Key_AsciiCircum, "6"],
        [Qt.Key_Ampersand, "7"], [Qt.Key_Asterisk, "8"], [Qt.Key_ParenLeft, "9"],
        [Qt.Key_ParenRight, "0"]
    ];
    for (const [key, name] of punct)
        add(key, name);
    const media = [
        [Qt.Key_VolumeUp, "XF86AudioRaiseVolume"], [Qt.Key_VolumeDown, "XF86AudioLowerVolume"],
        [Qt.Key_VolumeMute, "XF86AudioMute"], [Qt.Key_MicMute, "XF86AudioMicMute"],
        [Qt.Key_MediaPlay, "XF86AudioPlay"], [Qt.Key_MediaTogglePlayPause, "XF86AudioPlay"],
        [Qt.Key_MediaPause, "XF86AudioPause"], [Qt.Key_MediaStop, "XF86AudioStop"],
        [Qt.Key_MediaNext, "XF86AudioNext"], [Qt.Key_MediaPrevious, "XF86AudioPrev"],
        [Qt.Key_Calculator, "XF86Calculator"]
    ];
    for (const [key, name] of media)
        add(key, name);
    return k;
}

var keyNames = named();

function isModifierKey(key) {
    return [Qt.Key_Shift, Qt.Key_Control, Qt.Key_Alt, Qt.Key_Meta, Qt.Key_Super_L, Qt.Key_Super_R, Qt.Key_AltGr, Qt.Key_CapsLock, Qt.Key_NumLock, Qt.Key_Hyper_L, Qt.Key_Hyper_R].indexOf(key) >= 0;
}

// A keysym name for a Qt key, or "" for none this can bind.
function keyName(key) {
    if (key >= Qt.Key_A && key <= Qt.Key_Z)
        return String.fromCharCode(key);
    if (key >= Qt.Key_0 && key <= Qt.Key_9)
        return String.fromCharCode(key);
    if (key >= Qt.Key_F1 && key <= Qt.Key_F35)
        return "F" + (key - Qt.Key_F1 + 1);
    return keyNames[key] ?? "";
}

// A key press while capturing: {done: false} while only modifiers are
// held, {cancel: true} on Esc, {done: true, key} with a Hyprland combo,
// or {done: true, key: ""} for a key this cannot bind.
function captured(key, modifiers) {
    if (key === Qt.Key_Escape)
        return { cancel: true };
    if (isModifierKey(key))
        return { done: false };
    const name = keyName(key);
    if (!name)
        return { done: true, key: "" };
    return { done: true, key: modNames(modifiers).concat([name]).join(" + ") };
}

// --- the palette's Keys list --------------------------------------------

// A Keys row's hint: its app (the desktop entry's name if known), "this
// session only" for an app with no id, then its key or where it stands.
function hint(s, appName) {
    const parts = [appName || s.appId || "an app with no id"];
    if (!s.stored)
        parts.push("this session only");
    if (s.state === "taken")
        parts.push((s.display || "") + " taken by " + (s.takenBy || "another bind"));
    else if (s.state === "failed")
        parts.push((s.display || "") + " not bound");
    else if (s.state === "unregistered")
        parts.push((s.display || "") + " not working: not registered with Hyprland");
    else
        parts.push(s.display || "no key");
    return parts.join(" · ");
}

// The Keys list: shortcuts with no key first, then by app and description.
// `names` maps an app id to its desktop entry's name.
function entries(list, names) {
    const rows = (list ?? []).slice();
    const noKey = s => !s.display ? 0 : 1;
    rows.sort((a, b) => noKey(a) - noKey(b) || String(a.appId).localeCompare(String(b.appId)) || String(a.description).localeCompare(String(b.description)));
    return rows.map(s => {
        const app = (names && names[s.appId]) || "";
        return {
            kind: "shortcut",
            key: "app-shortcut:" + s.name,
            glyph: "⌨",
            label: s.description || s.id,
            extra: [app, s.appId, s.id, s.display, "shortcut key global"].filter(x => x).join(" "),
            hint: hint(s, app),
            shortcut: s
        };
    });
}

// The rows ConfigureShortcuts opens on: one app's.
function forApp(list, appId) {
    return (list ?? []).filter(s => s.appId === appId);
}
