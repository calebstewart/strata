.pragma library
// Hyprland's dialogs on the portal card (#456; AccessCard.qml, kind
// `hyprland`), as pure functions, so nix/tests/portal-dialogs.nix can
// check them without Quickshell.
//
// Hyprland runs hyprland-dialog with a title, a text and buttons, and reads
// the chosen button's label; strata's stand-in passes them to strata-core
// (crates/strata-core/src/hyprdialog.rs), which lists the dialog with its
// body: {title, appTitle, text, buttons, window}. `window` is set when the
// dialog is about a window that stopped responding: {address, class,
// title, pid}.
//
// The answer is a button's index: {button: i} with response 0, or
// response 1 for "closed without a button".
//
// A not-responding dialog came unasked, and one of its two buttons
// (Hyprland's Terminate, then Wait) kills the app. So it is worded as
// strata words things, Wait has the keyboard when it appears, and Esc
// picks Wait: an empty answer would only make Hyprland ask again. Any other
// dialog shows Hyprland's words and buttons as given; no button has the
// keyboard until Tab gives it one, and Esc closes it with no button.

// Hyprland's order for a not-responding dialog.
var terminate = 0;
var wait = 1;

function isFrozen(body) {
    return !!body?.window && (body?.buttons ?? []).length === 2;
}

// The card's buttons, left to right: {index, label, primary, danger},
// `index` being Hyprland's.
function buttons(body) {
    if (isFrozen(body))
        return [
            { index: terminate, label: "Force quit", primary: false, danger: true },
            { index: wait, label: "Wait", primary: true, danger: false }
        ];
    return (body?.buttons ?? []).map((label, i) => ({ index: i, label: label, primary: false, danger: false }));
}

// The button (its position in `buttons`) with the keyboard when the card
// appears; -1 for none.
function firstFocus(body) {
    return isFrozen(body) ? 1 : -1;
}

// The header: the app's name (from its desktop entry when there is one)
// for a frozen window, else Hyprland's.
function header(body, entryName) {
    if (isFrozen(body)) {
        const cls = body.window.class ?? "";
        const name = entryName || cls;
        return { name: name, known: true, appId: cls !== name ? cls : "" };
    }
    return { name: "Hyprland", known: true, appId: "" };
}

function title(body, name) {
    if (isFrozen(body))
        return name + " isn't responding";
    return body?.appTitle || body?.title || "";
}

function subtitle(body) {
    if (isFrozen(body))
        return "\u201c" + (body.window.title ?? "") + "\u201d stopped answering. It may still recover.";
    // The title is the heading when there is no big title.
    return body?.appTitle ? body?.title ?? "" : "";
}

// Hyprland's text as StyledText: everything escaped, then only <b>, <i>
// and line breaks (<br/>, <br>, newlines) let through.
function markup(text) {
    let s = String(text ?? "").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
    s = s.replace(/&lt;(\/?)(b|i)&gt;/g, "<$1$2>");
    s = s.replace(/&lt;br\s*\/?&gt;/g, "<br>");
    s = s.replace(/\n/g, "<br>");
    return s;
}

// The text under the title: none for a frozen window, whose title and
// subtitle say it all.
function bodyText(body) {
    return isFrozen(body) ? "" : markup(body?.text ?? "");
}

function hint(body) {
    return isFrozen(body) ? "Enter picks · Esc waits" : "Tab picks · Enter presses · Esc closes";
}

function answer(id, index) {
    return { id: id, response: 0, results: { button: index } };
}

function closed(id) {
    return { id: id, response: 1 };
}

// A key on the card: `name` is "enter", "escape", "tab", "backtab" or
// "space"; `focus` the focused button's position (-1 for none). Enter
// presses the focused button only once the card is armed and not on
// auto-repeat; Space any time but auto-repeat. Returns {focus, result}:
// `result` is a Hyprland button index, "close", or null for nothing.
function key(body, name, focus, armed, autoRepeat) {
    const list = buttons(body);
    const n = list.length;
    const at = focus >= 0 && focus < n ? focus : -1;
    switch (name) {
    case "escape":
        return { focus: at, result: isFrozen(body) ? wait : "close" };
    case "tab":
        return { focus: n === 0 ? -1 : (at + 1) % n, result: null };
    case "backtab":
        return { focus: n === 0 ? -1 : (at < 0 ? n - 1 : (at - 1 + n) % n), result: null };
    case "enter":
        return { focus: at, result: at >= 0 && armed && !autoRepeat ? list[at].index : null };
    case "space":
        return { focus: at, result: at >= 0 && !autoRepeat ? list[at].index : null };
    }
    return { focus: at, result: null };
}
