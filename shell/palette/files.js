.pragma library
// The file chooser (#299): what the palette lists and answers for a
// `fileChooser` portal dialog (Palette.qml, `filing`;
// crates/strata-core/src/portal/files), as pure functions, so
// nix/tests/file-chooser.nix can check them without Quickshell.
//
// The dialog's body is what the app asked (docs/protocol.md): `method`
// ("open", "save", "saveFiles"), `title`, `acceptLabel`, `multiple`,
// `directory`, `filters` [{name, patterns}], `currentFilter`, `choices`,
// `currentFolder`, `currentName`, `currentFile`, `files` and `home`.
// strata-core lists the disk (`portal.files.list`, `.search`, `.recent`);
// paths here are absolute, `/`-separated, with no trailing `/` but for `/`.

// The most recent files shown, as strata-core caps them.
var MAX_CHOSEN = 5;
var MAX_CHANGED = 3;
// Images over this are not previewed.
var PREVIEW_MAX_BYTES = 32 * 1024 * 1024;

// The oldest dialog the palette shows (an app chooser or a file chooser)
// not in `skip` (ids answered already), or null.
function pending(dialogs, skip) {
    return (dialogs ?? []).find(d => (d.kind === "appChooser" || d.kind === "fileChooser") && !(skip ?? {})[String(d.id)]) ?? null;
}

function method(body) {
    return body?.method ?? "open";
}

function saving(body) {
    const m = method(body);
    return m === "save" || m === "saveFiles";
}

// --- paths -----------------------------------------------------------------

// `path` without `.`, `..`, doubled or trailing slashes.
function normalize(path) {
    const out = [];
    for (const part of String(path).split("/")) {
        if (part === "" || part === ".")
            continue;
        if (part === "..")
            out.pop();
        else
            out.push(part);
    }
    return "/" + out.join("/");
}

function join(folder, rel) {
    return normalize(folder + "/" + rel);
}

function parent(path) {
    return normalize(path + "/..");
}

function baseName(path) {
    const parts = normalize(path).split("/");
    return parts[parts.length - 1];
}

// Whether `path` is `folder` or inside it.
function within(path, folder) {
    const f = normalize(folder);
    const p = normalize(path);
    return p === f || f === "/" || p.startsWith(f + "/");
}

// Whether typed text is a path from the root or home (`/…`, `~/…`):
// read as one even from the places, which otherwise only search the
// places (#370).
function isPathText(text) {
    const t = text ?? "";
    return t.startsWith("/") || t.startsWith("~/");
}

// The places after the line changes to `text`: a path typed in them
// leaves them, the text kept, and once the line is no longer a path
// (deleted, or Ctrl+U) they are back. `s` is {inPlaces, pathFromPlaces};
// going anywhere (a folder, a place) ends `pathFromPlaces` (#370).
function placesFor(s, text) {
    if (s.inPlaces && isPathText(text))
        return { inPlaces: false, pathFromPlaces: true };
    if (s.pathFromPlaces && !isPathText(text))
        return { inPlaces: true, pathFromPlaces: false };
    return { inPlaces: !!s.inPlaces, pathFromPlaces: !!s.pathFromPlaces };
}

// Where Backspace on an empty line goes from `folder`: up a folder, past a
// place's root, as far as `/`; from `/`, null (the places, #370).
function up(folder) {
    const f = normalize(folder);
    return f === "/" ? null : parent(f);
}

// `~` and `~/…` as `home`; anything not absolute relative to `folder`.
function resolve(text, folder, home) {
    if (text === "~")
        return normalize(home);
    if (text.startsWith("~/"))
        return join(home, text.slice(2));
    if (text.startsWith("/"))
        return normalize(text);
    return join(folder, text);
}

// What is typed, read as a path: the folder (everything up to the last
// `/`, from `folder`) and the rest, which searches it (or, saving, is the
// name). `typedPath` is true when a folder part was typed.
function split(text, folder, home) {
    const t = text ?? "";
    if (t === "~")
        return { folder: normalize(home), search: "", typedPath: true };
    const slash = t.lastIndexOf("/");
    if (slash < 0)
        return { folder: normalize(folder), search: t, typedPath: false };
    const dir = t.slice(0, slash + 1);
    return { folder: resolve(dir, folder, home), search: t.slice(slash + 1), typedPath: true };
}

// The folder to go into when what is typed ends in `/` (`assets/`,
// `src/lib/`, `../`, `/`, `~/`): once it is listed (`listed` is the folder
// `listing` is of, `failed` whether listing it failed), the chooser goes
// into it and the line empties: {folder, clearName}. Saving, `clearName`,
// so the app's name comes back, as with Enter on "Go into …/". null while
// it is not listed yet, and when it is not a folder (the text stays as
// typed, with the error).
function typedFolder(body, text, folder, listed, listing, failed) {
    const t = text ?? "";
    if (!t.endsWith("/"))
        return null;
    const sp = split(t, folder, body?.home || "/");
    if (sp.folder !== listed || listing === null || listing === undefined || failed)
        return null;
    return { folder: sp.folder, clearName: saving(body) };
}

// A path as a URL for an Image: each part percent-encoded, so `#` and `?`
// in a name are part of it.
function fileUrl(path) {
    return "file://" + normalize(path).split("/").map(encodeURIComponent).join("/");
}

// --- places ----------------------------------------------------------------

// Every place, in order: the projects (open first, as the palette lists
// them) each followed by its hosted agents' worktrees and the folders apps
// added to it (Projects1's SetPlaces, #554), then Home, Downloads, the
// app's folder when it is none of those, and `/`. `projects` is the
// projects part, `agents` the agents part, `appPlaces` the projectPlaces
// part, `colors` maps a project's colour index to a colour (or null).
function places(projects, agents, body, colors, appPlaces) {
    const home = normalize(body?.home || "/");
    const out = [];
    const seen = {};
    function add(p) {
        if (!p.path || seen[p.path])
            return;
        seen[p.path] = true;
        out.push(p);
    }
    const sorted = (projects ?? []).filter(p => !p.home && p.path).slice();
    sorted.sort((a, b) => (b.open === true) - (a.open === true));
    for (const p of sorted) {
        add({
            kind: "project",
            path: normalize(p.path),
            name: p.name || baseName(p.path),
            swatch: colors && typeof p.color === "number" ? colors(p.color) : null,
            hint: p.active ? "active" : p.open ? "open" : "closed",
            project: p.id
        });
        for (const a of agents ?? [])
            if (a.worktree && a.projectId === p.id)
                add({
                    kind: "worktree",
                    path: normalize(a.worktree),
                    name: (p.name || baseName(p.path)) + " · " + (a.branch || baseName(a.worktree)),
                    hint: "agent",
                    glyph: "⑂",
                    project: p.id
                });
        // The app's verified name is the hint: the label is the app's.
        for (const a of appPlaces ?? [])
            if (a.path && a.project === p.id)
                add({
                    kind: "app",
                    path: normalize(a.path),
                    name: (p.name || baseName(p.path)) + " · " + (a.label || baseName(a.path)),
                    hint: a.appName || a.app,
                    glyph: "◆",
                    project: p.id
                });
    }
    add({ kind: "folder", path: home, name: "Home", hint: "~", glyph: "⌂" });
    add({ kind: "folder", path: join(home, "Downloads"), name: "Downloads", hint: "~/Downloads", glyph: "↓" });
    if (body?.currentFolder)
        add({ kind: "folder", path: normalize(body.currentFolder), name: baseName(body.currentFolder) || "/", hint: "the app's folder", glyph: "★" });
    add({ kind: "folder", path: "/", name: "Root", hint: "/", glyph: "/" });
    return out;
}

// The place `path` is in: the deepest of `list` holding it, else `/`.
function placeFor(path, list) {
    let best = null;
    for (const p of list ?? [])
        if (within(path, p.path) && (!best || p.path.length > best.path.length))
            best = p;
    return best ?? { kind: "folder", path: "/", name: "/", glyph: "/" };
}

// Where the dialog starts (decision 2 of the design): opening, in the
// focused project's agent window's worktree, else the focused project
// (not Home), else the app's folder, else home; saving, the folder of the
// file being saved over, else the app's folder, else the worktree or
// project, else home. `ctx` is {worktree, project} (paths or "").
function startFolder(body, ctx) {
    const home = normalize(body?.home || "/");
    const mine = ctx?.worktree || ctx?.project || "";
    const app = body?.currentFolder ?? "";
    if (saving(body)) {
        if (body?.currentFile)
            return parent(body.currentFile);
        return normalize(app || mine || home);
    }
    return normalize(mine || app || home);
}

// The crumb before the input: the place's name and the folders under it,
// or the path from `~` or `/` outside it.
function crumb(folder, place, home) {
    const f = normalize(folder);
    if (place && place.path !== "/" && within(f, place.path)) {
        const rest = f.slice(place.path.length).split("/").filter(s => s !== "");
        return [place.name].concat(rest).join(" / ") + " /";
    }
    const h = normalize(home || "/");
    if (h !== "/" && within(f, h)) {
        const rest = f.slice(h.length).split("/").filter(s => s !== "");
        return ["~"].concat(rest).join(" / ") + " /";
    }
    return f === "/" ? "/" : f.split("/").filter(s => s !== "").join(" / ").replace(/^/, "/ ") + " /";
}

// --- what is shown -----------------------------------------------------------

// The accept button's word for the footer, lower case.
function acceptWord(body) {
    const label = (body?.acceptLabel ?? "").trim();
    if (label)
        return label.toLowerCase();
    if (method(body) !== "open")
        return "save";
    return body?.directory ? "choose" : "open";
}

// The chip where the › would be.
function chip(body, inPlaces) {
    if (inPlaces)
        return "PLACES";
    if (saving(body))
        return "SAVE";
    return body?.directory ? "FOLDER" : "FILES";
}

// The line above the input: "Chromium · Upload file".
function heading(appName, body) {
    const title = (body?.title ?? "").trim();
    return [appName || "An app", title].filter(s => s !== "").join(" · ");
}

// The kind column: "folder", the extension (short ones), or "file".
function kindOf(name, dir) {
    if (dir)
        return "folder";
    const dot = name.lastIndexOf(".");
    const ext = dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
    return ext && ext.length <= 5 ? ext : "file";
}

function sizeText(bytes) {
    if (typeof bytes !== "number")
        return "";
    if (bytes < 1024)
        return bytes + " B";
    const units = ["KB", "MB", "GB", "TB"];
    let v = bytes / 1024;
    let i = 0;
    while (v >= 1024 && i < units.length - 1) {
        v /= 1024;
        i++;
    }
    return (v >= 10 ? Math.round(v) : Math.round(v * 10) / 10) + " " + units[i];
}

// "14:02" today, "yesterday", else "3 Dec". `clock` formats a time.
function whenText(ms, now, clock) {
    if (!ms)
        return "";
    const d = new Date(ms);
    const n = new Date(now);
    const day = x => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
    const days = Math.round((day(n) - day(d)) / 86400000);
    if (days <= 0)
        return clock ? clock(ms) : d.toTimeString().slice(0, 5);
    if (days === 1)
        return "yesterday";
    const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    return d.getDate() + " " + months[d.getMonth()] + (d.getFullYear() !== n.getFullYear() ? " " + d.getFullYear() : "");
}

function glyphFor(name, dir) {
    if (dir)
        return "▸";
    return isImage(name) ? "▣" : "≡";
}

function isImage(name) {
    return /\.(png|jpe?g|gif|webp|bmp|svg)$/i.test(name ?? "");
}

// A listed entry ({name, dir, size, modified, image}) in `folder` as a row.
function entryFor(e, folder, now, clock) {
    const path = join(folder, e.name);
    return {
        kind: kindOf(e.name, e.dir),
        key: path,
        label: e.name,
        hint: e.dir ? "" : [sizeText(e.size), whenText(e.modified, now, clock)].filter(s => s).join(" · "),
        glyph: glyphFor(e.name, e.dir),
        path: path,
        dir: !!e.dir,
        size: e.size,
        modified: e.modified,
        image: !!e.image
    };
}

// The items palette.rank ranks a folder's entries by: frecency under the
// path, as the chooser records its picks.
function rankItems(entries) {
    return entries.map(e => ({ kind: "file", key: e.path, label: e.label }));
}

function header(key, label, swatch) {
    return { entry: { header: true, key: "header:" + key, label: label, swatch: swatch ?? null }, positions: [] };
}

// Whether `name` can be saved as: not empty, no `/`, not `.` or `..`.
function validName(name) {
    return (name ?? "").trim() !== "" && name !== "." && name !== ".." && name.indexOf("/") < 0;
}

// The paths a save must look at (portal.files.stat) before it may go
// ahead: the file it would write, or each of SaveFiles' names in the
// folder. Not the listing: it leaves out what the filter, hidden files
// and its cap leave out, so a file it does not show may still be there.
function saveTargets(body, query, folder) {
    const sp = split(query ?? "", folder, body?.home || "/");
    if (method(body) === "save")
        return validName(sp.search) ? [join(sp.folder, sp.search)] : [];
    if (method(body) === "saveFiles")
        return (body.files ?? []).map(n => join(sp.folder, n));
    return [];
}

// The rows. `s` is the mode's state:
//   body, folder (listed), place, start (the start folder), query (typed),
//   listing [{name, dir, size, modified, image}] or null (loading),
//   ranked (palette.rank of `listing` for the search, or null),
//   recent {chosen, changed} or null, hits [search hits], ticked {path:
//   true}, now, clock (formats a time), inPlaces, placeList, placeRanked,
//   stats {path: {exists, dir, size}} (portal.files.stat of saveTargets;
//   `unknown` when it failed, taken as there).
function rows(s) {
    const body = s.body ?? {};
    const m = method(body);
    const home = body.home || "/";
    const sp = split(s.query ?? "", s.folder, home);
    const folder = sp.folder;
    const crumbText = crumb(folder, s.place, home);
    const out = [];
    const ticked = s.ticked ?? {};
    const stats = s.stats ?? {};
    // Ticking folders: a folder chooser that takes several.
    const tickDirs = !!body.directory && !!body.multiple;
    if (s.inPlaces) {
        const list = s.placeList ?? [];
        const order = s.placeRanked ? s.placeRanked.map(r => ({ p: list[r.index], positions: r.positions ?? [] })).filter(r => r.p) : list.map(p => ({ p: p, positions: [] }));
        for (const r of order)
            out.push({
                entry: {
                    kind: r.p.kind,
                    key: "place:" + r.p.path,
                    label: r.p.name,
                    hint: r.p.hint ?? "",
                    selectedHint: r.p.path,
                    glyph: r.p.glyph,
                    swatch: r.p.swatch ?? undefined,
                    place: r.p
                },
                positions: r.positions
            });
        return out;
    }
    const entries = (s.listing ?? []).map(e => entryFor(e, folder, s.now, s.clock));
    const files = entries.filter(e => !e.dir);
    const folders = entries.filter(e => e.dir);
    const listed = {};
    for (const e of entries)
        listed[e.path] = e;
    const search = sp.search.trim();

    if (m === "save") {
        const name = sp.search;
        const target = join(folder, name || "_");
        const valid = validName(name);
        const st = valid ? stats[target] ?? null : null;
        const isCurrent = !!body.currentFile && normalize(body.currentFile) === target;
        if (st && st.dir) {
            // A folder by that name: Enter goes into it.
            out.push({ entry: { kind: "folder", key: "save:" + target, label: "Go into " + name + "/", hint: "a folder, not a name to save as", glyph: "▸", goTo: target, clearName: true }, positions: [] });
        } else {
            const existing = !!st && (st.exists || st.unknown);
            out.push({
                entry: {
                    kind: existing ? "replace" : "save",
                    key: "save:" + target,
                    label: valid ? (existing ? "Replace " + name : "Save as " + name) : "Type a name to save as",
                    hint: valid ? (st ? (existing ? (st.unknown ? "may exist" : ["exists", sizeText(st.size)].filter(x => x).join(" · ")) : "in " + crumbText) : "checking…") : "",
                    glyph: "↓",
                    saveTo: valid && st ? target : "",
                    // Not looked at yet: nothing to save until it is.
                    checking: valid && !st,
                    // Over a file the app did not name: a second Enter.
                    confirm: existing && !isCurrent,
                    confirmHint: existing ? "Enter again to replace it" : ""
                },
                positions: []
            });
        }
        if (folders.length || files.length)
            out.push(header("folder", crumbText));
        for (const e of folders)
            out.push({ entry: Object.assign({}, e, { goTo: e.path }), positions: [] });
        for (const e of files)
            out.push({ entry: Object.assign({}, e, { nameFrom: e.label }), positions: [] });
        return out;
    }

    if (m === "saveFiles") {
        const names = body.files ?? [];
        const statOf = n => stats[join(folder, n)] ?? null;
        const checking = names.some(n => !statOf(n));
        const folderNamed = names.filter(n => statOf(n)?.dir);
        const clashes = names.filter(n => {
            const st = statOf(n);
            return !!st && !st.dir && (st.exists || st.unknown);
        });
        const label = "Save " + (names.length === 1 ? names[0] : names.length + " files") + " in " + crumbText;
        out.push({
            entry: {
                kind: "save",
                key: "saveFiles:" + folder,
                label: folderNamed.length ? "Cannot save here: " + folderNamed[0] + " is a folder" : label,
                hint: checking ? "checking…" : clashes.length ? clashes.length + (clashes.length === 1 ? " exists" : " exist") : "",
                glyph: "↓",
                saveFolder: checking || folderNamed.length ? "" : folder,
                checking: checking,
                confirm: clashes.length > 0,
                confirmHint: clashes.length ? "Enter again to replace " + (clashes.length === 1 ? clashes[0] : clashes.length + " files") : ""
            },
            positions: []
        });
        out.push(header("files", "the files"));
        for (const n of names) {
            const st = statOf(n);
            const hint = !st ? "" : st.dir ? "a folder there" : st.unknown ? "may exist" : st.exists ? ["replaces", sizeText(st.size)].filter(x => x).join(" ") : "new";
            out.push({ entry: { kind: kindOf(n, false), key: "name:" + n, label: n, hint: hint, glyph: glyphFor(n, false), inert: true }, positions: [] });
        }
        // Ranked with the files (the palette ranks the whole listing),
        // then only the folders kept.
        const shown = rankedOf(entries, s.ranked, search).filter(r => r.entry.dir);
        if (shown.length)
            out.push(header("folder", crumbText));
        for (const r of shown)
            out.push({ entry: Object.assign({}, r.entry, { goTo: r.entry.path }), positions: r.positions });
        return out;
    }

    // Opening.
    if (body.directory)
        out.push({ entry: Object.assign({ kind: "this", key: "this:" + folder, label: "Open " + crumbText, hint: "this folder", glyph: "✓", choose: folder }, tickDirs ? { tick: folder, ticked: !!ticked[folder] } : {}), positions: [] });
    const recentShown = {};
    if (!body.directory && search === "" && !sp.typedPath && s.recent && (folder === normalize(s.start ?? "") || (s.place && folder === s.place.path))) {
        const chosen = (s.recent.chosen ?? []).slice(0, MAX_CHOSEN);
        const changed = (s.recent.changed ?? []).slice(0, MAX_CHANGED);
        if (chosen.length || changed.length)
            out.push(header("recent", "Recent in " + (s.place?.name ?? "this folder"), s.place?.swatch));
        for (const r of chosen) {
            recentShown[r.path] = true;
            out.push({ entry: recentEntry(r, ticked, [r.folder ? r.folder + "/" : "", whenText(r.modified, s.now, s.clock)].filter(x => x).join(" · ")), positions: [] });
        }
        for (const r of changed) {
            recentShown[r.path] = true;
            out.push({ entry: recentEntry(r, ticked, [r.folder ? r.folder + "/" : "", "changed " + whenText(r.modified, s.now, s.clock)].filter(x => x).join(" · ")), positions: [] });
        }
    }
    const listedRows = rankedOf(entries, s.ranked, search);
    if (listedRows.length)
        out.push(header("folder", crumbText));
    for (const r of listedRows) {
        const e = r.entry;
        out.push({
            entry: Object.assign({}, e, e.dir ? dirFields(e, body, ticked) : openFields(e, ticked)),
            positions: r.positions
        });
    }
    // Matches anywhere in the project, not already listed above.
    const hits = (s.hits ?? []).filter(h => !listed[h.path] && !recentShown[h.path]);
    if (search.length >= 2 && hits.length) {
        out.push(header("project", "in " + (s.place?.name ?? "this project"), s.place?.swatch));
        for (const h of hits) {
            const e = {
                kind: kindOf(h.name, h.dir),
                key: h.path,
                label: h.name,
                hint: h.folder ? h.folder + "/" : "",
                glyph: glyphFor(h.name, h.dir),
                path: h.path,
                dir: !!h.dir,
                image: !!h.image
            };
            out.push({ entry: Object.assign(e, h.dir ? dirFields(e, body, ticked) : openFields(e, ticked)), positions: h.positions ?? [] });
        }
    }
    return out;
}

function recentEntry(r, ticked, hint) {
    const e = {
        kind: kindOf(r.name, false),
        key: r.path,
        label: r.name,
        hint: hint,
        glyph: glyphFor(r.name, false),
        path: r.path,
        dir: false,
        size: r.size,
        modified: r.modified,
        image: !!r.image
    };
    return Object.assign(e, openFields(e, ticked));
}

// A file that can be opened: Enter opens it, Tab ticks it (`multiple`).
function openFields(e, ticked) {
    return { open: e.path, tick: e.path, ticked: !!ticked[e.path] };
}

// A folder: Enter goes in; for a folder chooser, Shift+Enter chooses it,
// and Tab ticks it when the app takes several.
function dirFields(e, body, ticked) {
    const f = { goTo: e.path };
    if (body.directory) {
        f.choose = e.path;
        if (body.multiple) {
            f.tick = e.path;
            f.ticked = !!ticked[e.path];
        }
    }
    return f;
}

// `entries` in the ranking's order for `search`, or as listed with none.
function rankedOf(entries, ranked, search) {
    if (!search || !ranked)
        return entries.map(e => ({ entry: e, positions: [] }));
    return ranked.map(r => ({ entry: entries[r.index], positions: r.positions ?? [] })).filter(r => r.entry);
}

// The row to start on: the first that is not a header.
function preselected(list) {
    const i = (list ?? []).findIndex(r => !r.entry.header && !r.entry.inert);
    return Math.max(i, 0);
}

// Whether the listed rows have an image: the preview strip is shown for
// the whole folder then, so moving never resizes the box.
function hasImages(list) {
    return (list ?? []).some(r => !!r.entry.image);
}

// What the preview shows for `entry`: {image: url or "", lines: [..]}.
function preview(entry) {
    if (!entry || entry.header || entry.dir)
        return { image: "", lines: entry && entry.dir ? [entry.label, "folder"] : [] };
    const big = typeof entry.size === "number" && entry.size > PREVIEW_MAX_BYTES;
    const lines = [entry.label, [entry.kind === "file" ? "file" : entry.kind.toUpperCase(), sizeText(entry.size)].filter(x => x).join(" · ")];
    if (entry.image && big)
        lines.push("too large to preview");
    return { image: entry.image && !big ? fileUrl(entry.path) : "", lines: lines };
}

// --- the strip: filters and choices -------------------------------------------

// Its chips, in order: the filters (when there are some, and not for a
// folder chooser), then the choices, numbered Alt+1…. `values` maps a
// choice's id to its value.
function strip(body, filter, values) {
    const out = [];
    const filters = body?.directory || method(body) === "saveFiles" ? [] : body?.filters ?? [];
    for (let i = 0; i < filters.length; i++)
        out.push({ key: "filter:" + i, label: filters[i].name || filters[i].patterns.join(", "), on: i === filter, hint: i === 0 ? (filters.length > 1 ? "Ctrl+F" : "") : "" });
    const choices = body?.choices ?? [];
    for (let i = 0; i < choices.length && i < 9; i++) {
        const c = choices[i];
        const v = values?.[c.id] ?? c.initial;
        if ((c.options ?? []).length === 0)
            out.push({ key: "choice:" + c.id, label: (v === "true" ? "☑ " : "☐ ") + c.label, on: v === "true", hint: "Alt+" + (i + 1) });
        else {
            const o = c.options.find(o => o.id === v) ?? c.options[0];
            out.push({ key: "choice:" + c.id, label: c.label + ": " + o.label, on: true, hint: "Alt+" + (i + 1) });
        }
    }
    return out;
}

// The next filter (Ctrl+F), or null when there are none.
function nextFilter(body, filter) {
    const n = (body?.filters ?? []).length;
    if (n === 0)
        return null;
    return typeof filter === "number" ? (filter + 1) % n : 0;
}

// Choice `index` flipped (a checkbox) or stepped (options): new values.
function stepChoice(body, values, index) {
    const c = (body?.choices ?? [])[index];
    if (!c)
        return values;
    const v = values?.[c.id] ?? c.initial;
    const next = Object.assign({}, values);
    if ((c.options ?? []).length === 0)
        next[c.id] = v === "true" ? "false" : "true";
    else {
        const i = c.options.findIndex(o => o.id === v);
        next[c.id] = c.options[(i + 1) % c.options.length].id;
    }
    return next;
}

// --- answers --------------------------------------------------------------------

function results(extra, values, filter) {
    const r = Object.assign({}, extra);
    if (values && Object.keys(values).length)
        r.choices = values;
    if (typeof filter === "number")
        r.filter = filter;
    return r;
}

function answerOpen(id, paths, values, filter) {
    return { id: id, response: 0, results: results({ paths: paths }, values, filter) };
}

function answerSave(id, path, values, filter) {
    return { id: id, response: 0, results: results({ path: path }, values, filter) };
}

function answerSaveFiles(id, folder, values) {
    return { id: id, response: 0, results: results({ folder: folder }, values, null) };
}

function cancel(id) {
    return { id: id, response: 1 };
}

// The ticked paths, in the order ticked.
function tickedPaths(ticked) {
    return Object.keys(ticked ?? {}).filter(k => ticked[k]);
}

// --- the footer -------------------------------------------------------------------

// The keys, for the mode's state: {body, inPlaces, ticked (count),
// selected (entry or null), back (crumb Esc goes back to)}.
function footer(s) {
    const body = s.body ?? {};
    const word = acceptWord(body);
    if (s.inPlaces)
        return "↑↓ choose  -  Enter go there  -  Esc back to " + (s.back || "the folder");
    const keys = [];
    const sel = s.selected;
    const m = method(body);
    if (m === "save" || m === "saveFiles") {
        keys.push(sel && sel.goTo && !sel.clearName ? "Enter go in  -  Shift+Enter " + word + " in it" : sel && sel.goTo ? "Enter go in" : "Enter " + word);
    } else if (body.directory) {
        if (body.multiple)
            keys.push("Tab tick");
        keys.push(sel && sel.goTo ? "Enter go in  -  Shift+Enter " + word + (s.ticked > 0 ? " " + s.ticked : " it") : "Enter " + word + (s.ticked > 0 ? " " + s.ticked : ""));
    } else {
        if (body.multiple)
            keys.push("Tab tick");
        keys.push(sel && sel.goTo ? "Enter go in" : "Enter " + word + (s.ticked > 0 ? " " + s.ticked : ""));
    }
    keys.push("Backspace up");
    keys.push("Ctrl+G places");
    if ((body.filters ?? []).length > 1 && m !== "saveFiles" && !body.directory)
        keys.push("Ctrl+F filter");
    keys.push("Ctrl+H hidden");
    keys.push("Esc cancel");
    return keys.join("  -  ");
}
