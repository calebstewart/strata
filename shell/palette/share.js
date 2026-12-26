.pragma library
.import "send.js" as Send
// What the palette lists while it picks what to share (Palette.qml,
// `sharing`; the `share.pick` event, crates/strata-core/src/share.rs), as
// pure functions, so nix/tests/share-picker.nix can check them without
// Quickshell.

// The name of a project by id, or "".
function projectName(projects, id) {
    return (projects ?? []).find(p => p.id === id)?.name ?? "";
}

// The rows, as the palette's results ({entry, positions}).
//
// With no query: the screens, then each project's whole workspace, then
// the windows under a header per project (in the order strata-core sent
// them, most recently focused first, so the project used last comes
// first), those in no project under "Other", then "A region…".
//
// With a query: the rows whose label matches, without headers; a window
// then names its project in its hint, and matching a project's name keeps
// all its windows.
//
// `offer` is the event's params; `projects` the `projects` part (names and
// colours); `monitors` Hyprland's monitors (their descriptions). Headers
// carry `project` (for its colour); project rows `project` too; window
// rows `windowClass` (for the icon). `share` is what share.choose takes.
function rows(offer, projects, monitors, query) {
    const q = (query ?? "").trim().toLowerCase();
    const out = [];
    const projectOf = id => (projects ?? []).find(p => p.id === id) ?? null;
    const windows = offer?.windows ?? [];

    function add(header, list) {
        if (list.length === 0)
            return;
        if (q === "")
            out.push({ entry: header, positions: [] });
        out.push(...list);
    }

    // A row if `label` matches (or the group does), else null.
    function row(entry, alsoMatches) {
        const at = alsoMatches ? [] : Send.matchAt(entry.label, q);
        return at ? { entry: entry, positions: at } : null;
    }

    const screens = (offer?.screens ?? []).map(s => {
        const description = (monitors ?? []).find(m => m.name === s.name)?.description ?? "";
        return row({
            kind: "screen",
            key: "screen:" + s.name,
            glyph: "▭",
            label: s.name + (description ? " · " + description : ""),
            hint: s.width + "×" + s.height,
            share: { screen: s.name }
        });
    }).filter(r => r);
    add({ header: true, key: "header:screens", label: "Screens" }, screens);

    const shared = (offer?.projects ?? []).map(w => {
        const p = projectOf(w.project);
        const count = windows.filter(x => x.project === w.project).length;
        return row({
            kind: "project",
            key: "project:" + w.workspace,
            label: p?.name ?? w.name,
            hint: (count === 1 ? "1 window" : count + " windows") + " · follows the project",
            project: p,
            share: { workspace: w.workspace }
        });
    }).filter(r => r);
    add({ header: true, key: "header:projects", label: "Projects" }, shared);

    // Projects in the order their first window comes; "Other" last.
    const groups = [];
    for (const w of windows) {
        const id = typeof w.project === "number" ? w.project : null;
        let g = groups.find(g => g.id === id);
        if (!g) {
            g = { id: id, windows: [] };
            groups.push(g);
        }
        g.windows.push(w);
    }
    groups.sort((a, b) => (a.id === null) - (b.id === null));
    for (const g of groups) {
        const p = g.id === null ? null : projectOf(g.id);
        const name = g.id === null ? "Other" : (p?.name ?? "Project " + g.id);
        const whole = q !== "" && g.id !== null && name.toLowerCase().includes(q);
        const list = g.windows.map(w => row({
            kind: "window",
            // Its place in strata-core's focus order, for preselection.
            order: windows.indexOf(w),
            key: "window:" + w.handle,
            label: w.title || w.class || "Window",
            hint: w.requester ? "asking" : (q !== "" && g.id !== null ? name : ""),
            windowClass: w.class ?? "",
            requester: !!w.requester,
            share: { window: w.handle }
        }, whole)).filter(r => r);
        add({ header: true, key: "header:" + (g.id ?? "other"), label: name, project: p ?? { color: null } }, list);
    }

    const region = row({
        kind: "region",
        key: "region",
        glyph: "⬚",
        label: "A region…",
        hint: "draw it next",
        share: { region: true }
    });
    if (region)
        out.push(region);
    return out;
}

// The row to start on: with no query, the most recently focused window
// that is not the app asking (what you were looking at before you clicked
// Share); otherwise the first row that is not a header. 0 for no rows.
function preselected(list, query) {
    if ((query ?? "").trim() === "") {
        // By focus order, not by where its project's group is listed.
        let at = -1;
        list.forEach((r, i) => {
            if (r.entry.kind === "window" && !r.entry.requester && (at < 0 || r.entry.order < list[at].entry.order))
                at = i;
        });
        if (at >= 0)
            return at;
    }
    return Math.max(list.findIndex(r => !r.entry.header), 0);
}

// "Let <app> share this again without asking", naming the app when it is
// known.
function rememberLabel(app) {
    return "Let " + (app || "this app") + " share this again without asking";
}

// The Keys chip (#495): whether this pick offers it (strata-core sends
// `keys`, where it starts, only with the keys service), and its words.
function keysOffered(offer) {
    return typeof offer?.keys === "boolean";
}

function keysLabel(on) {
    return on ? "Keys shown" : "Keys hidden";
}

// The footer's keys. A recording's pick has nothing to remember, so Tab
// is the Keys chip's there; an app's keeps Tab for "don't ask again" and
// gives the chip Ctrl+S (which works in both).
function footerKeys(recording, keys) {
    if (recording)
        return (keys ? "Tab keys  -  " : "") + "Enter record  -  Esc cancel";
    return "Tab toggle  -  " + (keys ? "Ctrl+S keys  -  " : "") + "Enter share  -  Esc cancel";
}
