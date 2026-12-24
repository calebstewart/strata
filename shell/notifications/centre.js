.pragma library
// What the notification centre's drawer lists (Drawer.qml), as pure
// functions, so nix/tests/notification-centre.nix can check them without
// Quickshell.

// A notification's group: the daemon's `group` ("agent:<project id>" for an
// agent's, so one project is one group whatever it is called; "app:<app>"
// for the rest), and the group's name (`groupName`: an agent project's name
// as it is now).
function groupOf(n) {
    return n.group ?? ("app:" + (n.app ?? ""));
}

function nameOf(n) {
    return n.groupName ?? n.app ?? "";
}

// The history (newest first) by group: [{group, name, app, items,
// critical, newest}], groups holding a critical notification first, then
// by their newest notification; items stay newest first. `name` and `app`
// are the newest notification's.
function groups(history) {
    const byGroup = new Map();
    for (const n of history) {
        const group = groupOf(n);
        if (!byGroup.has(group))
            byGroup.set(group, []);
        byGroup.get(group).push(n);
    }
    const out = [];
    for (const [group, items] of byGroup) {
        out.push({
            group: group,
            name: nameOf(items[0]),
            app: items[0].app ?? "",
            items: items,
            critical: items.some(n => n.urgency === "critical"),
            newest: items.reduce((t, n) => Math.max(t, n.time ?? 0), 0)
        });
    }
    out.sort((a, b) => (b.critical - a.critical) || (b.newest - a.newest) || a.name.localeCompare(b.name));
    return out;
}

// Headers, notifications and "+N older" lines, in display order. Each row
// has a `key` that stays the same across updates: "h:<group>", "n:<id>",
// "f:<group>"; "l" and "t:<id>" for the transient toasts (`live`), listed
// first under "Now". A group shows its newest `perGroup` unless
// `expanded[group]`, and nothing below its header if `collapsed[group]`.
function rows(groups, live, expanded, collapsed, perGroup) {
    const out = [];
    if (live.length > 0) {
        out.push({
            kind: "header",
            key: "l",
            group: "",
            name: "",
            app: "",
            live: true,
            count: live.length,
            critical: false,
            folded: false,
            sample: live[0]
        });
        for (const t of live)
            out.push({
                kind: "note",
                key: "t:" + t.id,
                group: "",
                app: "",
                // A toast up is open; in the drawer it does not time out.
                n: Object.assign({}, t, {
                    open: true,
                    read: true,
                    timeoutMs: undefined
                })
            });
    }
    for (const g of groups) {
        const folded = collapsed[g.group] === true;
        out.push({
            kind: "header",
            key: "h:" + g.group,
            group: g.group,
            name: g.name,
            app: g.app,
            live: false,
            count: g.items.length,
            critical: g.critical,
            folded: folded,
            sample: g.items[0]
        });
        if (folded)
            continue;
        const shown = expanded[g.group] === true ? g.items : g.items.slice(0, perGroup);
        for (const n of shown)
            out.push({
                kind: "note",
                key: "n:" + n.id,
                group: g.group,
                app: g.app,
                n: n
            });
        if (shown.length < g.items.length)
            out.push({
                kind: "fold",
                key: "f:" + g.group,
                group: g.group,
                app: g.app,
                hidden: g.items.length - shown.length
            });
    }
    return out;
}

// Rows the keyboard can select.
function selectable(row) {
    return row.kind === "note" || row.kind === "fold";
}

// --- focus mode and app rules (#248) -------------------------------------

// Minutes as "1 h 42 min", "2 h", "5 min" (the overlay's keep awake tile
// says its time left the same way).
function minutesSpan(minutes) {
    const h = Math.floor(minutes / 60), m = minutes % 60;
    return h === 0 ? m + " min" : m === 0 ? h + " h" : h + " h " + m + " min";
}

// The time left on a timed focus mode, from its end and now (unix ms):
// "42 min", "1 h 5 min", "<1 min".
function focusLeft(until, now) {
    const ms = until - now;
    return ms < 60000 ? "<1 min" : minutesSpan(Math.ceil(ms / 60000));
}

// When a project's focus mode ends (unix ms), from the notifications part,
// or null when it is off or on until turned off.
function focusUntil(notes, project) {
    const until = (notes?.focusUntil ?? {})[String(project)];
    return typeof until === "number" ? until : null;
}

// How long a project's focus mode lasts, from its end (unix ms, or null for
// none) and the clock format: "until 15:30", "until turned off". The OSD's
// focus pill and the overlay's Notifications box say it the same way.
function focusWhen(until, clockFormat) {
    return until === null || until === undefined ? "until turned off" : "until " + Qt.formatTime(new Date(until), clockFormat);
}

// An app's rule from the part's `rules` ([{app, rule, config}]), matched
// case-insensitively as strata-core matches it, or null.
function ruleOf(rules, app) {
    const name = String(app ?? "").toLowerCase();
    return (rules ?? []).find(r => String(r.app).toLowerCase() === name) ?? null;
}

// The rule `m` moves an app to: none, then silent (no sound), then no
// toasts, then muted, then none.
function nextRule(rule) {
    if (rule === null || rule === undefined)
        return "silent";
    return rule === "silent" ? "noToasts" : rule === "noToasts" ? "mute" : null;
}

// A rule as the group header's chip says it, or "" for none.
function ruleLabel(rule) {
    return rule === "mute" ? "muted" : rule === "noToasts" ? "no toasts" : rule === "silent" ? "silent" : "";
}

// What the centre says after `m` (or a click on the chip) set a rule.
function ruleNotice(app, rule) {
    if (rule === "mute")
        return app + " muted: history only, marked read · m again: normal";
    if (rule === "noToasts")
        return app + ": no toasts, still unread · m again: muted";
    if (rule === "silent")
        return app + ": toasts, no sound · m again: no toasts";
    return app + ": toasts as usual · m again: silent";
}
