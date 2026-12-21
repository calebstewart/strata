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
