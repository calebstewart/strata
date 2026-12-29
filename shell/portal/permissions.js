.pragma library
// An app's permissions on one card (Permissions1; AccessCard.qml, kind
// `permissions`), as pure functions, so nix/tests/portal-dialogs.nix can
// check them without Quickshell.
//
// A `permissions` dialog's body (docs/protocol.md): title, subtitle, items
// (each {id, name, lines, advisory}: a grant to ask about, with its own card's
// lines, and whether a denial does not bind the app; access.js words that)
// and granted (each {id, name, by}: one the app has already, "stored" or
// "nix", shown locked). App text is plain text: shown, never parsed.
//
// Every row starts ticked. The buttons are Allow N (the ticked rows; none
// ticked, it does nothing), Deny all, and Not now. Not now stores nothing,
// so Esc is Not now: one key must not deny several things for good.

var allow = "allow";
var deny = "deny";
var dismiss = "dismiss";

function initialRows(body) {
    return (body?.items ?? []).map(i => ({
        id: String(i.id ?? ""),
        name: String(i.name || i.id || ""),
        lines: (i.lines ?? []).map(l => String(l)),
        advisory: i.advisory === true,
        on: true
    }));
}

// The grants the app has already, as the card lists them.
function lockedRows(body) {
    return (body?.granted ?? []).map(g => ({
        id: String(g.id ?? ""),
        name: String(g.name || g.id || ""),
        state: g.by === "nix" ? "Set in Nix" : "Allowed"
    }));
}

function toggled(rows, i) {
    if (i < 0 || i >= rows.length)
        return rows;
    return rows.map((r, j) => j === i ? Object.assign({}, r, { on: !r.on }) : r);
}

function allowed(rows) {
    return rows.filter(r => r.on).length;
}

// The buttons, left to right.
function buttons(rows) {
    const n = allowed(rows);
    return [
        { result: allow, label: n > 0 ? "Allow " + n : "Allow none", primary: true, available: n > 0 },
        { result: deny, label: "Deny all", primary: false, available: true },
        { result: dismiss, label: "Not now", primary: false, available: true }
    ];
}

// The call for `result` (`allow`, `deny` or `dismiss`).
function answer(id, result, rows) {
    if (result === allow)
        return { id: id, response: 0, results: { answer: "allow", allowed: rows.filter(r => r.on).map(r => r.id) } };
    if (result === deny)
        return { id: id, response: 0, results: { answer: "deny" } };
    return { id: id, response: 1 };
}

// A key on the card: `name` is "enter", "escape", "tab", "backtab",
// "space", "up" or "down"; `focus` is a row's index, then the buttons'
// (rows.length + 0, 1, 2), or -1 for none. Space ticks a row or presses a
// button; Enter presses the focused button, else allows, and only once
// the card is armed and not on auto-repeat. Returns {focus, rows, result},
// `result` null when nothing is answered.
function key(name, focus, rows, armed, autoRepeat) {
    const n = rows.length + 3;
    const bs = buttons(rows);
    const button = focus >= rows.length && focus < n ? bs[focus - rows.length] : null;
    const press = b => b && b.available ? b.result : null;
    switch (name) {
    case "escape":
        return { focus: focus, rows: rows, result: dismiss };
    case "tab":
        return { focus: focus < 0 ? 0 : (focus + 1) % n, rows: rows, result: null };
    case "backtab":
        return { focus: focus < 0 ? n - 1 : (focus - 1 + n) % n, rows: rows, result: null };
    case "up":
        return { focus: focus > 0 && focus < rows.length ? focus - 1 : focus, rows: rows, result: null };
    case "down":
        return { focus: focus < 0 && rows.length > 0 ? 0 : focus >= 0 && focus < rows.length - 1 ? focus + 1 : focus, rows: rows, result: null };
    case "space":
        if (autoRepeat)
            return { focus: focus, rows: rows, result: null };
        if (focus >= 0 && focus < rows.length)
            return { focus: focus, rows: toggled(rows, focus), result: null };
        return { focus: focus, rows: rows, result: press(button) };
    case "enter":
        if (!armed || autoRepeat)
            return { focus: focus, rows: rows, result: null };
        return { focus: focus, rows: rows, result: press(button ?? bs[0]) };
    }
    return { focus: focus, rows: rows, result: null };
}

function hint(focus, rows) {
    if (focus >= 0 && focus < rows.length)
        return "Space ticks · Esc: not now";
    return "Enter allows · Esc: not now";
}
