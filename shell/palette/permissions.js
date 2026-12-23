.pragma library
// The palette's Permissions mode (#317): what apps were allowed or refused
// through the portals, as pure functions, so nix/tests/palette-permissions.nix
// can check them without Quickshell. The grants come from strata-core's
// `permissions.list` (docs/protocol.md): each is one app's entry under one
// id of one table of the frontend's permission store, with `settable`
// (yes/no/ask values, so it can be denied) and `ask` (the portal asks
// again on "ask"). `app` "" is every unsandboxed app.

// What a table/id is, as people say it.
const names = {
    "devices/camera": "Camera",
    "screenshot/screenshot": "Screenshot",
    "background/background": "Background",
    "wallpaper/wallpaper": "Wallpaper",
    "notifications/notification": "Notifications",
    "location/location": "Location",
    "inhibit/inhibit": "Inhibit",
    "gamemode/gamemode": "Game mode",
    "realtime/realtime": "Realtime",
    "usb/usb": "USB"
};

function what(g) {
    const n = names[g.table + "/" + g.id];
    if (n)
        return n;
    if (g.table === "usb")
        return "USB device";
    return g.table + "/" + g.id;
}

// Whether the grant lets the app do it now: what Tab or revoking takes
// away from an app that may already be using it. A location entry is an
// accuracy, "NONE" for none; an inhibit entry the kinds allowed.
function allows(g) {
    const v = g.values ?? [];
    if (g.table === "location")
        return v.length > 0 && v[0] !== "NONE";
    if (!g.settable)
        return v.length > 0;
    return v[0] === "yes" || (v[0] === "ask" && !g.ask);
}

// The value, as the kind column says it: allowed, denied or ask. "ask"
// where the portal asks nobody again (notifications) is allowed.
function state(g) {
    if (g.settable && (g.values ?? []).length === 1) {
        switch (g.values[0]) {
        case "no":
            return "denied";
        case "ask":
            return g.ask ? "ask" : "allowed";
        case "yes":
            return "allowed";
        }
    }
    return allows(g) ? "allowed" : "denied";
}

// What more there is to say than allowed or denied: a location's accuracy
// ("exact", "city"), an inhibit's kinds, a value strata does not know.
function detail(g) {
    const v = g.values ?? [];
    if (g.table === "location")
        return v.length > 0 && v[0] !== "NONE" ? String(v[0]).toLowerCase() : "";
    if (g.settable && v.length === 1 && ["yes", "no", "ask"].includes(v[0]))
        return "";
    return v.join(", ");
}

// What Tab sets: allowed or ask goes to denied, denied to ask where the
// portal asks again. null when Tab does nothing for it.
function next(g) {
    if (!g.settable)
        return null;
    const v = (g.values ?? [])[0];
    if (v === "no")
        return g.ask ? "ask" : null;
    return "no";
}

function key(g) {
    return "permission:" + g.table + "/" + g.id + "/" + g.app;
}

function appName(g, appNames) {
    return g.app === "" ? "Unsandboxed apps" : (appNames && appNames[g.app]) || g.app;
}

// The rows: "Firefox · Camera", with allowed, denied or ask in the kind
// column. `appNames` maps an app id to its desktop entry's name ("" when
// none), `icons` to an image source. Sorted by app, unsandboxed apps last,
// then by what it is. Their keys are never recorded.
function entries(grants, appNames, icons) {
    const rows = (grants ?? []).map(g => {
        const app = appName(g, appNames);
        const d = detail(g);
        return {
            kind: state(g),
            key: key(g),
            glyph: g.app === "" ? "◇" : undefined,
            icon: g.app === "" ? "" : (icons && icons[g.app]) || "",
            label: app + " · " + what(g),
            extra: [g.app, state(g), d, "permission access portal"].filter(s => s).join(" "),
            hint: d,
            selectedHint: g.app === "" ? [d, "every app not in a sandbox"].filter(s => s).join(" · ") : "",
            grant: g,
            appName: app,
            sortApp: g.app === "" ? "" : app.toLowerCase(),
            sortWhat: what(g)
        };
    });
    rows.sort((a, b) => (a.grant.app === "") - (b.grant.app === "") || a.sortApp.localeCompare(b.sortApp) || a.grant.app.localeCompare(b.grant.app) || a.sortWhat.localeCompare(b.sortWhat));
    return rows;
}

// The mode's footer: its keys for the selected grant.
function footer(g) {
    const keys = ["↑↓ choose"];
    if (g) {
        const n = next(g);
        if (n)
            keys.push("Tab " + (n === "no" ? "deny" : "ask every time"));
        keys.push("Shift+Del revoke" + (g.app === "" ? " for every unsandboxed app" : ""));
    }
    keys.push("Esc back");
    return keys.join("  -  ");
}

// What the footer says once a change is made: only when it took something
// away from an app that may be using it now, since that app keeps it until
// it asks again.
function note(g, change, appNames) {
    if (!allows(g))
        return "";
    const who = g.app === "" ? "An unsandboxed app" : appName(g, appNames);
    const done = change === "remove" ? "Revoked" : change === "no" ? "Denied" : "Set to ask";
    return done + ". " + who + " keeps what it already has open until it asks again.";
}

function emptyText(s) {
    if (s.error)
        return "The permission store isn't answering";
    if (s.loading)
        return "";
    if (s.query)
        return "No matches";
    return "No app has been given or refused anything yet";
}
