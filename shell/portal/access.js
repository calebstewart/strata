.pragma library
// The Access card's logic (#291; AccessCard.qml), as pure functions, so
// nix/tests/portal-dialogs.nix can check it without Quickshell.
//
// A dialog's body is the `access` kind's (docs/protocol.md): title,
// subtitle, body, grantLabel, denyLabel, icon, modal, and choices, each
// {id, label, options: [{id, label}], initial}. A choice with no options
// is a checkbox ("true" / "false"); with up to `segmentsMax` options it is
// a segmented row, with more a list that opens in the card.

var segmentsMax = 4;

// The dialogs the card shows, oldest first (the part's order): Access
// dialogs, apps' global shortcuts (#293, shortcuts.js) and apps running in
// the background (#297, background.js), and Hyprland's own dialogs (#456,
// hyprdialog.js), and apps' permissions on one card (Permissions1,
// permissions.js).
function queue(dialogs) {
    return (dialogs ?? []).filter(d => d.kind === "access" || d.kind === "shortcuts" || d.kind === "background" || d.kind === "hyprland" || d.kind === "permissions");
}

function kindOf(choice) {
    const n = (choice.options ?? []).length;
    return n === 0 ? "checkbox" : n <= segmentsMax ? "segments" : "list";
}

// Every choice's value as first shown: {id: value}.
function initialValues(body) {
    const values = {};
    for (const c of body?.choices ?? [])
        values[c.id] = c.initial;
    return values;
}

function toggled(values, id) {
    const next = Object.assign({}, values);
    next[id] = values[id] === "true" ? "false" : "true";
    return next;
}

function picked(values, id, option) {
    const next = Object.assign({}, values);
    next[id] = option;
    return next;
}

// The option `step` (+1 or -1) from the chosen one, wrapping.
function stepped(values, choice, step) {
    const options = choice.options ?? [];
    if (options.length === 0)
        return toggled(values, choice.id);
    const at = options.findIndex(o => o.id === values[choice.id]);
    const next = ((at < 0 ? 0 : at) + step + options.length) % options.length;
    return picked(values, choice.id, options[next].id);
}

function optionLabel(choice, value) {
    return (choice.options ?? []).find(o => o.id === value)?.label ?? "";
}

// The answer: a grant carries the choices, a denial nothing.
function answer(id, granted, values) {
    return granted ? { id: id, response: 0, results: { choices: values } } : { id: id, response: 1 };
}

// Beside a question whose denial does not bind the app (`advisory` in an
// `access` body, or in a `permissions` item): it runs outside a sandbox, so
// it could do it without asking (#588; docs/permissions.md). The palette's
// Permissions mode says "not enforced" of the stored denial.
function advisoryNote(asked) {
    return asked?.advisory === true ? "Not enforced if denied" : "";
}

// The header: the desktop entry's name, else the app id, else "An app";
// the app id beneath only when it is not already the name.
function header(entryName, appId) {
    const name = entryName || appId || "";
    return {
        name: name || "An app",
        known: name !== "",
        appId: appId && appId !== name ? appId : ""
    };
}
