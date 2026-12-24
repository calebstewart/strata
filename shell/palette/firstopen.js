.pragma library
// What the palette lists while it sets what a project opens with when it
// opens with nothing in it (Palette.qml, `opensFor`; project.firstOpen,
// #365), as pure functions, so nix/tests/first-open.nix can check them
// without Quickshell.
//
// An opener is "agents", "terminal" or {app: "<desktop id>"} (a project's
// own list takes no {command}: that is the daemon's config, nix). A
// project's `firstOpen` is a list of them, or null for the default (the
// `core` part's `firstOpen`).
//
// Enter on a row saves that row alone; Tab ticks rows, and once any is
// ticked Enter saves the ticked ones, in the order they were ticked.
// "Default" and "Nothing" are never ticked. Ctrl+H lists hidden apps
// (NoDisplay) too.

// A key per opener, for rows and for telling openers apart.
function key(opener) {
    if (opener === "agents" || opener === "terminal" || opener === "default" || opener === "nothing")
        return opener;
    if (opener && typeof opener.app === "string")
        return "app:" + opener.app;
    if (opener && Array.isArray(opener.command))
        return "command:" + JSON.stringify(opener.command);
    return "";
}

// What an opener is called. `byId`: the desktop entries by id.
function label(opener, byId) {
    if (opener === "agents")
        return "Agent window";
    if (opener === "terminal")
        return "Terminal";
    if (opener && typeof opener.app === "string")
        return byId?.[opener.app]?.name || opener.app;
    if (opener && Array.isArray(opener.command))
        return opener.command.join(" ");
    return "";
}

// A list of openers, said: "Agent window, Firefox", or "nothing".
function describe(list, byId) {
    if (!list || list.length === 0)
        return "nothing";
    return list.map(o => label(o, byId)).join(", ");
}

// The footer's first part: the project's setting now.
function nowText(project, defaults, byId) {
    const own = project?.firstOpen;
    if (own === null || own === undefined)
        return "Now: default (" + describe(defaults, byId) + ")";
    return "Now: " + describe(own, byId);
}

// The footer's keys.
function keysText(ticked, showHidden) {
    const n = (ticked ?? []).length;
    return (n > 0 ? "Enter save " + n + " ticked" : "Enter open with this") + "  -  Tab tick  -  Ctrl+H " + (showHidden ? "hide hidden apps" : "hidden apps") + "  -  Esc back";
}

// The entries, before ranking: Default, Agent window, Terminal, Nothing,
// then the apps. `apps` is the desktop entries as plain objects: {id, name,
// genericName, comment, keywords, icon, noDisplay}. Hidden apps are left
// out unless `showHidden`; an app the project's own list names is listed
// anyway (hidden, or "not installed" when it has no entry). Each entry
// carries `opener` ("default", "nothing" or an opener) and `fixed` (not
// an app: listed first, never ranked away).
function entries(project, apps, defaults, showHidden) {
    const byId = {};
    for (const a of apps ?? [])
        byId[a.id] = a;
    const out = [
        {
            kind: "action",
            key: "default",
            glyph: "↺",
            label: "Default: " + describe(defaults, byId),
            extra: "default reset programs.strata.projects.firstOpen",
            hint: "programs.strata.projects.firstOpen",
            opener: "default",
            fixed: true
        },
        {
            kind: "action",
            key: "agents",
            glyph: "✦",
            label: "Agent window",
            extra: "agents agent window claude sessions",
            hint: "",
            opener: "agents",
            fixed: true
        },
        {
            kind: "action",
            key: "terminal",
            glyph: "›",
            label: "Terminal",
            extra: "terminal shell",
            hint: "at the project root",
            opener: "terminal",
            fixed: true
        },
        {
            kind: "action",
            key: "nothing",
            glyph: "∅",
            label: "Nothing",
            extra: "nothing empty none",
            hint: "an empty workspace",
            opener: "nothing",
            fixed: true
        }
    ];
    const named = {};
    for (const o of project?.firstOpen ?? [])
        if (o && typeof o.app === "string")
            named[o.app] = true;
    function app(id, a, hint) {
        return {
            kind: "app",
            key: "app:" + id,
            label: a?.name || id,
            extra: a ? [id, a.genericName ?? "", a.comment ?? "", (a.keywords ?? []).join(" ")].join(" ") : id,
            iconName: a?.icon ?? "",
            hint: hint,
            opener: { app: id },
            fixed: false
        };
    }
    for (const a of apps ?? []) {
        if (a.noDisplay && !showHidden && !named[a.id])
            continue;
        out.push(app(a.id, a, a.noDisplay ? "hidden" : ""));
    }
    for (const id of Object.keys(named))
        if (!byId[id])
            out.push(app(id, null, "not installed"));
    return out;
}

// The rows ({entry, positions}), from `all` (entries()) and strata-core's
// ranking of them (palette.rank: [{index, score, positions}], or null when
// it could not rank). With no query: the fixed rows, then "Apps" by
// frecency (the ranking's order). With a query: the matches best first.
// Each row's entry says whether it is `ticked`.
function rows(all, ranked, query, ticked) {
    const q = (query ?? "").trim();
    const on = {};
    for (const o of ticked ?? [])
        on[key(o)] = true;
    const mark = (e, positions) => ({ entry: Object.assign({}, e, { ticked: !!on[e.key] }), positions: positions ?? [] });
    const list = ranked ? ranked.map(r => ({ e: all[r.index], positions: r.positions })).filter(r => r.e) : all.filter(e => q === "" || e.label.toLowerCase().includes(q.toLowerCase())).map(e => ({ e: e, positions: [] }));
    if (q !== "")
        return list.map(r => mark(r.e, r.positions));
    const out = all.filter(e => e.fixed).map(e => mark(e, []));
    const apps = list.filter(r => !r.e.fixed);
    if (apps.length > 0) {
        out.push({ entry: { header: true, key: "header:apps", label: "Apps" }, positions: [] });
        for (const r of apps)
            out.push(mark(r.e, []));
    }
    return out;
}

// What Tab on `opener` makes of `ticked`: added at the end, or taken out.
// Default and Nothing are never ticked.
function toggle(ticked, opener) {
    if (opener === "default" || opener === "nothing" || !key(opener))
        return ticked ?? [];
    const k = key(opener);
    const list = ticked ?? [];
    if (list.some(o => key(o) === k))
        return list.filter(o => key(o) !== k);
    return list.concat([opener]);
}

// What is ticked as the mode opens: a project's own list of more than one
// (so Enter keeps it), else nothing.
function initialTicked(project) {
    const own = project?.firstOpen;
    return Array.isArray(own) && own.length > 1 ? own.slice() : [];
}

// The row to start on: the project's single opener, Nothing for an empty
// list, else Default.
function preselected(rows, project) {
    const own = project?.firstOpen;
    let want = "default";
    if (Array.isArray(own))
        want = own.length === 0 ? "nothing" : key(own[0]);
    const i = (rows ?? []).findIndex(r => !r.entry.header && r.entry.key === want);
    return Math.max(i, 0);
}

// project.firstOpen's params for Enter on `opener` with `ticked` ticked.
function params(projectId, opener, ticked) {
    let firstOpen;
    if ((ticked ?? []).length > 0)
        firstOpen = ticked;
    else if (opener === "default")
        firstOpen = null;
    else if (opener === "nothing")
        firstOpen = [];
    else
        firstOpen = [opener];
    return { project: projectId, firstOpen: firstOpen };
}

// What the palette says once it is saved.
function savedText(name, firstOpen, defaults, byId) {
    if (firstOpen === null)
        return name + " opens with the default (" + describe(defaults, byId) + ")";
    return name + " opens with " + describe(firstOpen, byId);
}
