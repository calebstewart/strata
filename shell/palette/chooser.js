.pragma library
// What the palette lists while it asks which app opens a file or link
// (Palette.qml, `choosing`; the `appChooser` portal dialog,
// crates/strata-core/src/portal/chooser.rs), as pure functions, so
// nix/tests/app-chooser.nix can check them without Quickshell.

// The oldest app chooser in the `portalDialogs` part not in `skip` (an
// object keyed by id: those answered already), or null.
function pending(dialogs, skip) {
    return (dialogs ?? []).find(d => d.kind === "appChooser" && !(skip ?? {})[String(d.id)]) ?? null;
}

// What is being opened: the file's name, else the link (a `file://` URI
// by its last part).
function target(body) {
    if (body?.filename)
        return body.filename;
    const uri = body?.uri ?? "";
    if (uri.startsWith("file://")) {
        const last = uri.replace(/\/+$/, "").split("/").pop();
        try {
            return decodeURIComponent(last);
        } catch (e) {
            return last;
        }
    }
    return uri.length > 48 ? uri.slice(0, 47) + "…" : uri;
}

// The input's placeholder.
function prompt(body) {
    const t = target(body);
    return t ? "Open " + t + " with…" : "Open with…";
}

// The "Always use this" row's label, or "" when the type is unknown (the
// row is then not shown: there is nothing to keep it for).
function alwaysLabel(body) {
    if (!body?.contentType)
        return "";
    return "Always use this for every " + (body.typeLabel || body.contentType);
}

// The entries, before ranking: the suggested apps (the frontend's choices,
// the last choice first), then every other app the palette lists.
// `apps` is the desktop entries as plain objects: {id, name, genericName,
// comment, keywords, icon, noDisplay}. A suggested app is listed even when
// hidden (handlers often are), by its id when it has no entry. Each entry
// carries `chooseApp` (the id to answer) and `suggested`.
function entries(body, apps) {
    const byId = {};
    for (const a of apps ?? [])
        byId[a.id] = a;
    const ids = [];
    const last = body?.lastChoice ?? "";
    if (last && (byId[last] || (body?.choices ?? []).indexOf(last) >= 0))
        ids.push(last);
    for (const id of body?.choices ?? [])
        if (id && ids.indexOf(id) < 0)
            ids.push(id);
    function entry(id, app, suggested) {
        return {
            kind: "app",
            key: id,
            label: app?.name || id,
            extra: app ? [app.genericName ?? "", app.comment ?? "", (app.keywords ?? []).join(" ")].join(" ") : "",
            iconName: app?.icon ?? "",
            suggested: suggested,
            chooseApp: id
        };
    }
    const out = ids.map(id => entry(id, byId[id], true));
    for (const a of apps ?? [])
        if (!a.noDisplay && ids.indexOf(a.id) < 0)
            out.push(entry(a.id, a, false));
    return out;
}

// The rows ({entry, positions}), from `all` (entries()) and strata-core's
// ranking of them (palette.rank: [{index, score, positions}], or null
// when it could not rank).
//
// With no query: "Suggested" in the frontend's order, then "Other apps"
// by frecency (the ranking's order), each under its header. With a
// query: the matches best first, a suggested app ahead of another at the
// same score, each saying which it is.
function rows(all, ranked, query) {
    const q = (query ?? "").trim();
    const list = ranked ? ranked.map(r => ({ entry: all[r.index], score: r.score ?? 0, positions: r.positions ?? [] })).filter(r => r.entry) : all.filter(e => q === "" || e.label.toLowerCase().includes(q.toLowerCase())).map(e => ({ entry: e, score: 0, positions: [] }));
    if (q !== "") {
        const order = list.map((r, i) => ({ r: r, i: i }));
        order.sort((a, b) => (b.r.score - a.r.score) || (b.r.entry.suggested - a.r.entry.suggested) || (a.i - b.i));
        return order.map(o => ({
            entry: Object.assign({}, o.r.entry, { hint: o.r.entry.suggested ? "suggested" : "other app" }),
            positions: o.r.positions
        }));
    }
    const out = [];
    const suggested = all.filter(e => e.suggested);
    if (suggested.length > 0) {
        out.push({ entry: { header: true, key: "header:suggested", label: "Suggested" }, positions: [] });
        for (const e of suggested)
            out.push({ entry: e, positions: [] });
    }
    const others = list.filter(r => !r.entry.suggested);
    if (others.length > 0) {
        out.push({ entry: { header: true, key: "header:other", label: "Other apps" }, positions: [] });
        for (const r of others)
            out.push({ entry: r.entry, positions: [] });
    }
    return out;
}

// The row to start on: the first that is not a header (the last choice,
// with no query). 0 for no rows.
function preselected(rows) {
    const i = (rows ?? []).findIndex(r => !r.entry.header);
    return Math.max(i, 0);
}

// What portal.dialog.answer takes for choosing `entry`.
function answer(id, entry, always) {
    return { id: id, response: 0, results: { choice: entry.chooseApp, always: !!always } };
}
