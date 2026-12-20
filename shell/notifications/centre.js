.pragma library
// What the notification centre's drawer lists (Drawer.qml), as pure
// functions, so nix/tests/notification-centre.nix can check them without
// Quickshell.

// The history (newest first) by app: [{app, items, critical, newest}],
// groups holding a critical notification first, then by their newest
// notification; items stay newest first.
function groups(history) {
    const byApp = new Map();
    for (const n of history) {
        const app = n.app ?? "";
        if (!byApp.has(app))
            byApp.set(app, []);
        byApp.get(app).push(n);
    }
    const out = [];
    for (const [app, items] of byApp) {
        out.push({
            app: app,
            items: items,
            critical: items.some(n => n.urgency === "critical"),
            newest: items.reduce((t, n) => Math.max(t, n.time ?? 0), 0)
        });
    }
    out.sort((a, b) => (b.critical - a.critical) || (b.newest - a.newest) || a.app.localeCompare(b.app));
    return out;
}

// Headers, notifications and "+N older" lines, in display order. Each row
// has a `key` that stays the same across updates: "h:<app>", "n:<id>",
// "f:<app>"; "l" and "t:<id>" for the transient toasts (`live`), listed
// first under "Now". A group shows its newest `perGroup` unless
// `expanded[app]`, and nothing below its header if `collapsed[app]`.
function rows(groups, live, expanded, collapsed, perGroup) {
    const out = [];
    if (live.length > 0) {
        out.push({
            kind: "header",
            key: "l",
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
        const folded = collapsed[g.app] === true;
        out.push({
            kind: "header",
            key: "h:" + g.app,
            app: g.app,
            live: false,
            count: g.items.length,
            critical: g.critical,
            folded: folded,
            sample: g.items[0]
        });
        if (folded)
            continue;
        const shown = expanded[g.app] === true ? g.items : g.items.slice(0, perGroup);
        for (const n of shown)
            out.push({
                kind: "note",
                key: "n:" + n.id,
                app: g.app,
                n: n
            });
        if (shown.length < g.items.length)
            out.push({
                kind: "fold",
                key: "f:" + g.app,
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
