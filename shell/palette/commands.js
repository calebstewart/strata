.pragma library
// The palette's rows for the commands apps add over D-Bus (#523, #524), from
// strata-core's `commands` part (docs/protocol.md): only the commands of apps
// the user allowed are in it. Pure functions, so nix/tests/palette-commands.nix
// can check them without Quickshell. Every string is the app's, so it is
// plain text: a row's label stays raw, and markup() escapes it once, where
// the palette shows it.
//
// App views (#527): a command or an item that `opens` keeps the palette open
// until the app answers with a view. The palette's part of that is a session
// state, a plain object (start() lists its fields) that these functions take
// and return as a copy: nothing here changes its arguments, because the QML
// binds to them. Every string a view holds is the app's, so it stays plain
// text here too. The app bar's name is the one strata-core verified (`app`,
// `appName`), never a view's own property.
//
// App filtering (#528): a view with `filter: "app"` is filtered by its app.
// What is typed goes to strata-core (queryCall), which sends it on spaced;
// the rows stay the app's answer, in its order and never ranked. While
// `pending` the bar's spinner turns and Enter waits; `late` says the app did
// not answer; typedTo() is the footer that says who reads what is typed.
//
// Item actions (#529): Tab on an item that has `actions` lists them under its
// row, 'Enter: default' first. The list is a plain object
// `{ view, item, row, index }` (the view's id, the item's id, the row in
// `results`, the selected line) that these functions take and return as
// copies. A line's text is the app's and stays plain.

// One row for each command of the part, in its order. `themeIcon(name)` and
// `appIcon(appId)` give an image source, or "" when there is none.
function rows(part, themeIcon, appIcon) {
    const byTheme = themeIcon || (() => "");
    const byApp = appIcon || (() => "");
    return ((part && part.commands) || []).map(c => ({
        kind: "command",
        key: c.key,
        label: (c.appName || c.app) + ": " + c.label + (c.opens ? "…" : ""),
        extra: c.keywords || "",
        hint: c.hint || "",
        // A Glyph.qml name or path, not `glyph`: that is one character the
        // row prints as text.
        glyphName: c.glyph || "",
        glyphPath: c.glyphPath || "",
        icon: (c.icon ? byTheme(c.icon) : "") || byApp(c.app) || "",
        disabled: c.enabled === false,
        command: c
    }));
}

// Whether Enter runs the row's command.
function available(entry) {
    return !entry.disabled;
}

// `text` as the rich text the palette shows: escaped, with the characters
// at `positions` (code points, as palette.rank gives them) bold in `accent`.
function markup(text, positions, accent) {
    const s = String(text ?? "");
    const esc = t => t.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    if (!positions || positions.length === 0)
        return esc(s);
    const chars = Array.from(s);
    const hit = new Set(positions);
    let out = "";
    chars.forEach((c, i) => {
        out += hit.has(i) ? "<font color=\"" + accent + "\"><b>" + esc(c) + "</b></font>" : esc(c);
    });
    return out;
}

// How long the palette waits for an app's view (ms): strata-core's token is
// good for 3 s, and the part is published every 100 ms.
var WAIT_MS = 3250;

// The part's views (bottom first), [] for none.
function views(part) {
    return (part && part.views) || [];
}

// Their ids.
function viewIds(part) {
    return views(part).map(v => v.id);
}

// A session for the user's pick of `command` (a part command). `known` is
// viewIds(part) before the pick: those views are never adopted as its view.
function start(command, known) {
    return {
        app: command.app,
        appName: command.appName || command.app,
        ids: [],
        labels: [],
        waiting: true,
        waitLabel: command.label,
        seen: false,
        known: (known || []).slice(),
        dropped: [],
        failed: false,
        ended: false
    };
}

// The session after choosing `item` (a view item) answered {opens: true}.
// `known` is viewIds(part) before the choose call.
function picked(state, item, known) {
    return Object.assign({}, state, { waiting: true, waitLabel: item.label, seen: false, known: (known || []).slice(), failed: false });
}

// The view shown: the part's view whose id is the last of `ids`, else null.
function top(state, part) {
    if (!state || state.ids.length === 0)
        return null;
    const id = state.ids[state.ids.length - 1];
    return views(part).find(v => v.id === id) || null;
}

// The session against the part: drops what the app closed, adopts the view
// a wait is for, and names a view the palette no longer wants (a late child
// of a cancelled wait). Returns { state, back, ended, entered }.
function sync(state, part) {
    const s = Object.assign({}, state, { ids: state.ids.slice(), labels: state.labels.slice(), known: state.known.slice(), dropped: state.dropped.slice() });
    const vs = views(part).filter(v => !s.dropped.includes(v.id));
    const had = s.ids.length;
    let n = 0;
    while (n < s.ids.length && vs[n] && vs[n].id === s.ids[n])
        n++;
    s.ids.length = n;
    s.labels.length = n;
    const out = { state: s, back: "", ended: false, entered: false };
    if (had > 0 && n === 0) {
        out.ended = true;
        return out;
    }
    if (s.waiting) {
        const waits = !!(part && part.waiting);
        if (waits)
            s.seen = true;
        const next = vs[s.ids.length];
        if (next && !s.known.includes(next.id) && next.app === s.app) {
            s.ids.push(next.id);
            s.labels.push(s.waitLabel);
            s.waiting = false;
            s.failed = false;
            out.entered = true;
        } else if (s.seen && !waits) {
            s.waiting = false;
            s.failed = true;
        }
    }
    if (!s.waiting && vs.length > s.ids.length) {
        out.back = vs[vs.length - 1].id;
        s.dropped.push(out.back);
    }
    return out;
}

// The wait ran out (the timer): failed, if still waiting.
function expired(state) {
    if (!state.waiting)
        return state;
    return Object.assign({}, state, { waiting: false, failed: true });
}

// Esc, or Backspace on an empty line. Returns { state, call, toSearch }:
// `call` is null or { method, params } for strata-core. From the first view
// the call is commands.back alone (not also dismiss: two calls could be
// handled out of order and tell the app "closed" instead of "back").
function back(state, part) {
    const depth = state.ids.length;
    const dismiss = { method: "commands.dismiss", params: {} };
    if (state.waiting && depth === 0)
        return { state, call: dismiss, toSearch: true };
    if (state.waiting)
        return { state: Object.assign({}, state, { waiting: false, failed: false }), call: null, toSearch: false };
    if (depth === 0)
        return { state, call: dismiss, toSearch: true };
    const id = state.ids[depth - 1];
    const next = Object.assign({}, state, { ids: state.ids.slice(0, depth - 1), labels: state.labels.slice(0, depth - 1), dropped: state.dropped.concat([id]) });
    return { state: next, call: { method: "commands.back", params: { view: id } }, toSearch: depth === 1 };
}

// Whether Enter may choose `entry` (a viewEntries entry): "" when it may,
// else "waiting" (waiting, or no view shown), "gone" (the top view's app
// left), "pending" (the app filters the view and has not answered what was
// typed, so the rows are of older text) or "disabled". `typing` is true from
// a key until the part has heard of it: the part says `pending` a moment
// after the key, and Enter in between must not pick a row of the old text.
function canChoose(state, part, entry, typing) {
    const view = top(state, part);
    if (state.waiting || !view)
        return "waiting";
    if (view.gone === true)
        return "gone";
    if (view.filter === "app" && (view.pending === true || typing === true))
        return "pending";
    return entry.disabled ? "disabled" : "";
}

// The app bar: { app, appName, busy }. The app is the one strata-core
// verified, from the top view, else from the session.
function bar(state, part) {
    const view = top(state, part);
    return {
        app: view ? view.app : state.app,
        appName: view ? (view.appName || view.app) : state.appName,
        busy: state.waiting || !!(view && (view.busy || view.pending === true))
    };
}

// What the line under the rows says, whatever the rows: { text, alert }.
function notice(state, part) {
    const name = bar(state, part).appName;
    if (state.waiting)
        return { text: "Waiting for " + name + "…", alert: false };
    if (state.failed)
        return { text: name + " did not answer", alert: true };
    const view = top(state, part);
    if (view && view.gone === true)
        return { text: name + " closed", alert: true };
    if (view && view.late === true)
        return { text: name + " did not answer", alert: true };
    return { text: "", alert: false };
}

// The line when there are no rows: "" while waiting, with no view, or while
// `pending` (ranking); "No matches" with a query; else the view's `empty`.
// In a view the app filters: "" while the app's answer is pending, else the
// view's `empty`, else "No matches" with a query or "Nothing here".
function emptyText(state, part, query, pending) {
    const view = top(state, part);
    if (state.waiting || !view || pending)
        return "";
    if (view.filter === "app") {
        if (view.pending === true)
            return "";
        return view.empty || ((query ?? "").trim() !== "" ? "No matches" : "Nothing here");
    }
    if ((query ?? "").trim() !== "")
        return "No matches";
    return view.empty || "Nothing here";
}

// Whether what is typed goes to the shown view's app: the top view is one
// the app filters, and its app is there.
function filtersInApp(state, part) {
    const v = top(state, part);
    return !!v && !state.waiting && v.filter === "app" && v.gone !== true;
}

// The strata-core call for `text` typed in the shown view, or null when the
// app does not filter it.
function queryCall(state, part, text) {
    if (!filtersInApp(state, part))
        return null;
    return { method: "commands.query", params: { view: top(state, part).id, text: String(text ?? "") } };
}

// The footer of a view the app filters, "" for any other: who reads what is
// typed. Plain text; the name is the one strata-core verified.
function typedTo(state, part) {
    const v = top(state, part);
    return v && !state.waiting && v.filter === "app" ? "What you type goes to " + bar(state, part).appName : "";
}

// The input's hint: "" while waiting or with no view; else the view's
// `placeholder`, or "Search <App>…".
function placeholder(state, part) {
    const view = top(state, part);
    if (state.waiting || !view)
        return "";
    return view.placeholder || "Search " + bar(state, part).appName + "…";
}

// The crumbs: for each shown view, its `title`, else the label that opened
// it; then the label of the pick being waited for. Empty ones are skipped.
function crumbs(state, part) {
    const vs = views(part);
    const out = state.ids.map((id, i) => {
        const v = vs.find(x => x.id === id);
        return (v && v.title) || state.labels[i] || "";
    });
    if (state.waiting)
        out.push(state.waitLabel || "");
    return out.filter(c => c !== "");
}

// The crumbs as one line: "› a › b", "" for none.
function crumbText(state, part) {
    return crumbs(state, part).map(c => "› " + c).join(" ");
}

// Whether the part no longer holds what the palette shows (strata-core
// restarted): a shown id missing from its views, or a wait for a pick the
// part knows nothing of and that has no view to adopt.
function restarted(state, part) {
    const vs = views(part).filter(v => !state.dropped.includes(v.id));
    if (state.ids.some(id => !vs.some(v => v.id === id)))
        return true;
    if (state.waiting && !(part && part.waiting)) {
        const next = vs[state.ids.length];
        return !(next && !state.known.includes(next.id) && next.app === state.app);
    }
    return false;
}

// The entries of `view`'s items, in its order, as the palette's rows take
// them. `themeIcon(name)` gives an image source, or "" when there is none.
// An entry never carries `power`, `glyph` or `command`: those make the
// palette treat a row as one of strata's own.
function viewEntries(view, themeIcon) {
    if (!view)
        return [];
    const byTheme = themeIcon || (() => "");
    return (view.items || []).map(i => ({
        kind: i.tag || "",
        key: i.id,
        label: i.label + (i.opens ? "…" : ""),
        extra: [i.keywords || "", i.meta || ""].filter(s => s !== "").join(" "),
        hint: i.meta || "",
        ticked: i.current === true,
        disabled: i.enabled === false || view.gone === true,
        confirm: i.confirm === true,
        confirmHint: "Enter again",
        section: i.section || "",
        glyphName: i.glyph === "power" ? "" : (i.glyph || ""),
        glyphPath: i.glyphPath || "",
        icon: i.icon ? (byTheme(i.icon) || "") : "",
        selectedHint: (i.actions && i.actions.length > 0 && i.enabled !== false && view.gone !== true) ? [i.meta || "", "Tab actions"].filter(s => s !== "").join("  -  ") : "",
        appItem: i
    }));
}

// The items palette.rank takes for `entries`. The kind is "item", never the
// app's tag, so nothing is ranked or recorded under it.
function rankItems(entries) {
    return entries.map(e => ({ kind: "item", key: e.key, label: e.label, extra: e.extra }));
}

// The rows ({entry, positions}) for `entries`. With no query: the app's
// order, with a header row over each run of a section. With one: `ranked`
// (palette.rank's [{index, score, positions}]) best first and no headers,
// since ranked results scatter the sections; a substring match on the label
// when `ranked` is null (the ranking failed). When the app filters
// (`filter` is "app"), always the app's order and headers, never ranked or
// highlighted: the rows are the app's answer to what was typed.
function viewRows(entries, ranked, query, filter) {
    const q = (query ?? "").trim();
    if (q === "" || filter === "app") {
        const out = [];
        entries.forEach((entry, index) => {
            const prev = index > 0 ? entries[index - 1].section : "";
            if (entry.section !== "" && (index === 0 || entry.section !== prev))
                out.push({ entry: { header: true, key: "section:" + index + ":" + entry.section, label: entry.section }, positions: [] });
            out.push({ entry, positions: [] });
        });
        return out;
    }
    if (Array.isArray(ranked))
        return ranked.map(r => ({ entry: entries[r.index], positions: r.positions ?? [] })).filter(r => r.entry);
    const low = q.toLowerCase();
    return entries.filter(e => e.label.toLowerCase().includes(low)).map(entry => ({ entry, positions: [] }));
}

// The first row that is not a header; 0 for none.
function firstRow(rows) {
    const i = rows.findIndex(r => !r.entry.header);
    return i < 0 ? 0 : i;
}

// An entry's actions ([{id, label}]), [] for none or for a non-item entry.
function actionsOf(entry) {
    const a = entry && entry.appItem && entry.appItem.actions;
    return Array.isArray(a) ? a : [];
}

// The lines Tab lists under `entry`: "Enter: default" (id "") first, then each
// action. [] when the item has none.
function actionLines(entry) {
    const acts = actionsOf(entry);
    if (acts.length === 0)
        return [];
    return [{ id: "", label: "Enter: default" }].concat(acts.map(a => ({ id: a.id, label: a.label })));
}

// What Tab on `entry` does: "" lists its actions; else why not: canChoose's
// "waiting", "gone", "pending" or "disabled", or "none" (no actions).
function canListActions(state, part, entry, typing) {
    const why = canChoose(state, part, entry, typing);
    if (why !== "")
        return why;
    return actionsOf(entry).length > 0 ? "" : "none";
}

// The list opened on row `row` of the top view.
function openActions(state, part, entry, row) {
    return { view: top(state, part).id, item: entry.key, row: row, index: 0 };
}

// The list with its selection moved by `delta`, clamped to its lines.
function moveAction(list, entry, delta) {
    const n = actionLines(entry).length;
    return Object.assign({}, list, { index: Math.max(0, Math.min(n - 1, list.index + delta)) });
}

// The list after the rows changed: kept on the same item's new row, its
// index clamped, while that item is still shown in the same top view with
// actions; else null.
function keepActions(list, view, rows) {
    if (!list || !view || view.id !== list.view)
        return null;
    const row = rows.findIndex(r => !r.entry.header && r.entry.key === list.item);
    if (row < 0)
        return null;
    const n = actionLines(rows[row].entry).length;
    if (n === 0)
        return null;
    return Object.assign({}, list, { row: row, index: Math.min(list.index, n - 1) });
}

// The commands.choose call for the selected line, or null for "Enter:
// default" (the row's own Enter does that).
function actionCall(list, entry) {
    const line = actionLines(entry)[list.index];
    if (!line || line.id === "")
        return null;
    return { method: "commands.choose", params: { view: list.view, item: list.item, action: line.id } };
}
