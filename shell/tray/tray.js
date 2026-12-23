.pragma library
// The system tray (#343), as pure functions, so nix/tests/tray.nix can
// check them without Quickshell.
//
// strata-core is the StatusNotifierItem watcher and host: the `tray` part
// lists the items apps registered (docs/protocol.md). The overlay's "In the
// background" box (overlay/BackgroundSection.qml) shows them beside the
// Background portal's apps (#297, the `background` part) as chips, one per
// app: a tray item and a background app with the same app id are one chip
// (`chips`). The palette lists every item (`paletteEntries`) and shows an
// item's menu as a mode of its own (`menuRows`).
//
// Names come from the caller: `names` maps an app id to its desktop
// entry's name (Palette.qml and BackgroundSection.qml look them up). An
// item's own title is the app's text: shown as plain text.

// Whether `item` is one of programs.strata.tray.hidden: its app id or its
// own Id, case-insensitive.
function hidden(item, list) {
    const keys = [item.appId, item.itemId].filter(k => k).map(k => String(k).toLowerCase());
    return (list ?? []).some(h => keys.includes(String(h).toLowerCase()));
}

// An item's name: its desktop entry's, else its title, else its Id.
function itemName(item, names) {
    return (item.appId && names?.[item.appId]) || item.title || item.itemId || "An app";
}

// A tray item's icon, "theme:<name>" resolved by `themed` (the shell's
// icon lookup); a file or data URL as it is.
function iconUrl(icon, themed) {
    if (!icon)
        return "";
    if (icon.startsWith("theme:"))
        return themed(icon.slice(6));
    return icon;
}

// The chips, attention first, then the tray's order, then the apps that
// are only in the background. While strata-core is away, none. `hiddenList`
// leaves tray items out (a background app is never hidden: it can only be
// stopped from here).
//
// A chip: { key, name, tray (the item, or null), background (the app, or
// null), attention, text }.
function chips(trayPart, backgroundPart, connected, hiddenList, names) {
    if (!connected)
        return [];
    const items = (trayPart?.items ?? []).filter(i => i.status !== "passive" && !hidden(i, hiddenList));
    const apps = backgroundPart?.apps ?? [];
    const out = [];
    const byApp = {};
    for (const item of items) {
        const chip = {
            key: "tray:" + item.id,
            name: itemName(item, names),
            tray: item,
            background: null,
            attention: item.status === "needsAttention"
        };
        if (item.appId && !(item.appId in byApp))
            byApp[item.appId] = chip;
        out.push(chip);
    }
    for (const app of apps) {
        const merged = app.appId ? byApp[app.appId] : undefined;
        if (merged && !merged.background) {
            merged.background = app;
            continue;
        }
        out.push({
            key: "bg:" + app.instance,
            name: (app.appId && names?.[app.appId]) || app.appId || "An app",
            tray: null,
            background: app,
            attention: false
        });
    }
    for (const c of out)
        c.text = chipText(c);
    // Stable: the rest keep their order.
    return out.filter(c => c.attention).concat(out.filter(c => !c.attention));
}

// What a chip says after the name: a background app's status (or that it
// runs in the background), else the item's tooltip when it adds anything.
function chipText(chip) {
    const bg = chip.background;
    if (bg && bg.stopping)
        return "Stopping…";
    if (bg && !chip.tray)
        return bg.message ? "in the background · " + bg.message : "in the background";
    if (bg && bg.message)
        return bg.message;
    const tip = chip.tray?.tooltip ?? "";
    if (!tip || tip === chip.name || tip === chip.tray?.title)
        return "";
    // "Discord · 2 mentions": the title is said once.
    const title = chip.tray?.title ?? "";
    if (title && tip.startsWith(title + " · "))
        return tip.slice(title.length + 3);
    return tip;
}

// The chips in lines of `perLine`, for the box's rows.
function lines(list, perLine) {
    const n = Math.max(1, perLine | 0);
    const out = [];
    for (let i = 0; i < list.length; i += n)
        out.push({ key: list[i].key, chips: list.slice(i, i + n) });
    return out;
}

// The palette's entries: every item (passive and hidden ones too), and
// "<name> menu…" for one with a menu. `icon` gives an item's icon URL.
function paletteEntries(trayPart, connected, names, icon) {
    if (!connected)
        return [];
    const out = [];
    for (const item of trayPart?.items ?? []) {
        const name = itemName(item, names);
        const extra = [item.appId, item.itemId, item.title, item.tooltip, "tray status icon"].filter(s => s).join(" ");
        const hint = item.status === "needsAttention" ? "needs attention" : item.tooltip && item.tooltip !== name ? item.tooltip : "";
        out.push({
            kind: "tray",
            key: "tray:" + (item.appId || item.itemId || item.id),
            icon: icon(item),
            label: name,
            extra: extra,
            hint: hint,
            trayItem: item
        });
        if (item.hasMenu)
            out.push({
                kind: "tray",
                key: "tray-menu:" + (item.appId || item.itemId || item.id),
                glyph: "☰",
                label: name + " menu…",
                extra: extra + " menu",
                hint: "",
                trayMenu: { id: item.id, name: name }
            });
    }
    return out;
}

// The entries at `path` (entry ids, one per open submenu) of a menu; the
// root's when the path no longer leads anywhere (the app changed it).
// Returns { entries, path }: the path that was followed.
function level(entries, path) {
    let at = entries ?? [];
    const followed = [];
    for (const id of path ?? []) {
        const next = at.find(e => e.id === id && (e.children?.length ?? 0) > 0);
        if (!next)
            break;
        at = next.children;
        followed.push(id);
    }
    return { entries: at, path: followed };
}

// The labels of the open submenus: the input's placeholder says where it is.
function crumbs(name, entries, path) {
    const out = [name];
    let at = entries ?? [];
    for (const id of path ?? []) {
        const next = at.find(e => e.id === id);
        if (!next)
            break;
        out.push(next.label);
        at = next.children ?? [];
    }
    return out.join(" › ");
}

// The palette's rows for a menu level, filtered by `query` (a label
// containing it, case-insensitive). Separators go (the palette has no
// dividers); so does an entry with no label. `stop`, when set, adds "Stop"
// last: the Background portal's (#297), for an app in the background.
function menuRows(levelEntries, query, stop) {
    const q = String(query ?? "").trim().toLowerCase();
    const rows = [];
    for (const e of levelEntries ?? []) {
        if (e.separator || !e.label)
            continue;
        if (q && !e.label.toLowerCase().includes(q))
            continue;
        const submenu = (e.children?.length ?? 0) > 0;
        const glyph = e.toggle === "checkmark" ? (e.checked ? "✓" : " ") : e.toggle === "radio" ? (e.checked ? "●" : "○") : submenu ? "›" : "·";
        rows.push({
            entry: {
                kind: "menu",
                key: "menu:" + e.id,
                glyph: glyph,
                label: e.label,
                hint: !e.enabled ? "unavailable" : submenu ? "›" : "",
                menuEntry: e
            },
            positions: []
        });
    }
    if (stop && (!q || "stop".includes(q) || "stop it quit".includes(q)))
        rows.push({
            entry: {
                kind: "menu",
                key: "menu:stop",
                glyph: "■",
                label: "Stop",
                hint: stop.stopping ? "stopping…" : "background.stop",
                stopInstance: stop.instance
            },
            positions: []
        });
    return rows;
}

// What Enter does on a menu row: "open" a submenu, "choose" an entry,
// "stop" the app, or "" (disabled: nothing).
function choice(entry) {
    if (entry.stopInstance)
        return "stop";
    const e = entry.menuEntry;
    if (!e || !e.enabled)
        return "";
    return (e.children?.length ?? 0) > 0 ? "open" : "choose";
}
