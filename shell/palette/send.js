.pragma library
// What the palette lists while it picks an agent for a screenshot
// (Palette.qml, `sending`), as pure functions, so
// nix/tests/send-picker.nix can check them without Quickshell.

// Waiting for the user: a permission request, a question, or held work.
function waiting(a) {
    return a.state === "needs_permission" || a.state === "waiting_input" || (a.live?.held?.length ?? 0) > 0;
}

// Where `q` (lower case) is in `label`, for the highlight: [] for no
// query, null when it is not there.
function matchAt(label, q) {
    if (!q)
        return [];
    const at = label.toLowerCase().indexOf(q);
    if (at < 0)
        return null;
    return Array.from({ length: q.length }, (_, i) => at + i);
}

// The rows, as the palette's results ({entry, positions}). Per project (the
// focused one first, then the active one, then the most recently opened): a
// header, the project's agent window, and its hosted agents, those waiting
// first. Only projects that are open, focused or have hosted agents are
// listed. Terminal agents are left out (their reply box is not strata's),
// and so are agents in no project and intake conversations (the window row
// stands for the project tab). A project whose name matches `query` keeps
// all its rows; otherwise a row stays if its label matches.
//
// `shown` maps a project id (as a string) to the agent its open window
// shows. Headers carry `project` (for its colour); agent rows `agent` (for
// its dot).
function rows(agents, projects, focused, shown, query) {
    const q = (query ?? "").trim().toLowerCase();
    const hosted = (agents ?? []).filter(a => a.hosted && a.intake !== true && typeof a.projectId === "number");
    const listed = (projects ?? []).filter(p => p.open || p.id === focused || hosted.some(a => a.projectId === p.id));
    const rank = p => (p.id === focused ? 2 : 0) + (p.active ? 1 : 0);
    listed.sort((a, b) => rank(b) - rank(a) || (b.lastOpenedAt ?? 0) - (a.lastOpenedAt ?? 0));
    const out = [];
    for (const p of listed) {
        const whole = q !== "" && (p.name ?? "").toLowerCase().includes(q);
        const own = [];
        const windowAt = whole ? [] : matchAt("Agent window", q);
        if (windowAt)
            own.push({
                entry: { kind: "window", key: "project:" + p.id, glyph: "▣", label: "Agent window", hint: "tab it shows", sendTo: { project: p.id } },
                positions: windowAt
            });
        const mine = hosted.filter(a => a.projectId === p.id);
        for (const a of mine.filter(waiting).concat(mine.filter(a => !waiting(a)))) {
            const label = a.title || a.name || "agent";
            const at = whole ? [] : matchAt(label, q);
            if (!at)
                continue;
            const state = waiting(a) ? "needs you" : String(a.state ?? "").replace("_", " ");
            own.push({
                entry: { kind: "agent", key: a.id, label: label, hint: state + (a.id === shown[String(p.id)] ? " · shown" : ""), sendTo: { agent: a.id }, agent: a },
                positions: at
            });
        }
        if (own.length === 0)
            continue;
        out.push({
            entry: { header: true, key: "header:" + p.id, label: (p.name ?? "") + (p.id === focused ? " · focused" : ""), project: p },
            positions: []
        });
        out.push(...own);
    }
    return out;
}

// The row to start on: with no query, the session the focused project's
// window shows, else that project's window; otherwise the first row that is
// not a header. 0 for no rows.
function preselected(list, focused, shown, query) {
    if (typeof focused === "number" && (query ?? "").trim() === "") {
        const agent = shown[String(focused)];
        let at = agent ? list.findIndex(r => r.entry.sendTo?.agent === agent) : -1;
        if (at < 0)
            at = list.findIndex(r => r.entry.sendTo?.project === focused);
        if (at >= 0)
            return at;
    }
    return Math.max(list.findIndex(r => !r.entry.header), 0);
}

// `current` moved by `delta` rows, wrapping, passing over headers. Unmoved
// when every row is a header.
function step(list, current, delta) {
    const n = list.length;
    if (!list.some(r => !r.entry.header))
        return current;
    let at = ((current + delta) % n + n) % n;
    const dir = delta < 0 ? -1 : 1;
    while (list[at].entry.header)
        at = (at + dir + n) % n;
    return at;
}

// --- apps' share targets (#574) ---------------------------------------------
//
// strata-core's `sendto` part lists the targets of apps the user allowed
// (Share1, docs/external-share.md). Every string is the app's: plain text.

// Whether a target's `accepts` (lower-case `type/subtype` or `type/*`)
// takes an item of type `mime`; parameters (`;charset=…`) are ignored.
function accepts(list, mime) {
    const m = String(mime ?? "").split(";")[0].trim().toLowerCase();
    const slash = m.indexOf("/");
    if (slash <= 0)
        return false;
    const kind = m.slice(0, slash);
    return (list ?? []).some(a => a === m || a === kind + "/*");
}

// Whether `target` takes every one of `mimes`: more than one only if it is
// `multiple`.
function takes(target, mimes) {
    const ms = mimes ?? [];
    return ms.length > 0 && (ms.length === 1 || target.multiple === true) && ms.every(m => accepts(target.accepts, m));
}

// The rows for the targets that take `mimes`, after strata's own: per app (by
// its name), a header and its targets, in the part's order. A disabled
// target is listed, dimmed. An app whose name matches `query` keeps all its
// rows; otherwise a row stays if its label matches. `themeIcon(name)` and
// `appIcon(appId)` give an image source, or "".
function targets(part, mimes, query, themeIcon, appIcon) {
    const q = (query ?? "").trim().toLowerCase();
    const byTheme = themeIcon || (() => "");
    const byApp = appIcon || (() => "");
    const list = ((part && part.targets) || []).filter(t => takes(t, mimes));
    const apps = [];
    for (const t of list)
        if (!apps.includes(t.app))
            apps.push(t.app);
    const out = [];
    for (const app of apps) {
        const mine = list.filter(t => t.app === app);
        const name = mine[0].appName || app;
        const whole = q !== "" && name.toLowerCase().includes(q);
        const own = [];
        for (const t of mine) {
            const label = t.label + (t.opens ? "…" : "");
            const at = whole ? [] : matchAt(label, q);
            if (!at)
                continue;
            own.push({
                entry: {
                    kind: "target",
                    key: "target:" + t.key,
                    label: label,
                    hint: t.hint || "",
                    glyphName: t.glyph || "",
                    glyphPath: t.glyphPath || "",
                    icon: (t.icon ? byTheme(t.icon) : "") || byApp(app) || "",
                    disabled: t.enabled === false,
                    shareTo: { app: app, target: t.id, appName: name, label: t.label, opens: t.opens === true }
                },
                positions: at
            });
        }
        if (own.length === 0)
            continue;
        out.push({ entry: { header: true, key: "header:app:" + app, label: name }, positions: [] });
        out.push(...own);
    }
    return out;
}
