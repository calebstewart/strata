.pragma library
// The palette's Permissions mode (#317): what apps were allowed or refused
// through the portals, as pure functions, so nix/tests/palette-permissions.nix
// can check them without Quickshell. The grants come from strata-core's
// `permissions.list` (docs/protocol.md): each is one app's entry under one
// id of one table of the frontend's permission store, with `settable`
// (yes/no/ask values, so it can be denied) and `ask` (the portal asks
// again on "ask"). `app` "" is every host app the portal cannot identify.
// `sandbox` is "yes" for an app in a sandbox, whose denial holds, "no" for a
// host app, which can go round it, and "unknown" (docs/permissions.md). A restore token
// (#340: a share made with "don't ask again") is an id of its own in
// `screencast`, `remote-desktop` or `input-capture`, with `detail`
// `{kind, name}` when strata-core could read what it shares. An external
// overlay tile (#367) is an id of its own in `strata-tiles`,
// `<app-id>/<tile-id>`, with the `label` it had when it was answered; one
// set in Nix (#521: `programs.strata.permissions`, or `overlay.tiles`) is
// `nix`: `yes` or `no`, fixed, and for a portal's table in the store as
// strata-core wrote it. An app's palette commands (#523) are an id of their
// own in `strata-commands`, the app id, with the app's name as `label`; one
// set in Nix (#524) is `nix`. An app's urgent badge pulse (#561) is an
// entry under `strata-attention/urgent`, named from its desktop entry: the
// id is every app's, so its label is no app's name. An app's Projects1
// grant (#554) is the same, an entry under `strata-projects/projects`, and so
// is its Share1 grant (#574), under `strata-share/share`.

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
    "usb/usb": "USB",
    "strata-attention/urgent": "Asking for your attention",
    "strata-projects/projects": "Projects",
    "strata-share/share": "Share targets"
};

// What a denied host app could still do without asking.
const direct = {
    "devices/camera": "use the camera directly",
    "screenshot/screenshot": "take screenshots directly",
    "background/background": "run in the background",
    "notifications/notification": "send notifications directly",
    "strata-projects/projects": "find your projects itself"
};

// The restore tokens' tables, and what a screen-cast token shares.
const tokens = {
    "screencast": "Screen share",
    "remote-desktop": "Remote desktop",
    "input-capture": "Input capture"
};
const shares = {
    "screen": "Screen share",
    "window": "Window share",
    "workspace": "Workspace share",
    "region": "Region share"
};

function token(g) {
    return tokens[g.table] !== undefined;
}

function tile(g) {
    return g.table === "strata-tiles";
}

function command(g) {
    return g.table === "strata-commands";
}

// An app's urgent badge pulse (#561).
function attention(g) {
    return g.table === "strata-attention";
}

// An app's Projects1 grant (#554).
function projects(g) {
    return g.table === "strata-projects";
}

// An app's Share1 grant (#574).
function share(g) {
    return g.table === "strata-share";
}

function what(g) {
    if (command(g))
        return "Palette commands";
    if (tile(g))
        return "Overlay tile “" + (g.label || String(g.id).split("/").pop()) + "”";
    if (token(g)) {
        const k = g.table === "screencast" && g.detail ? shares[g.detail.kind] : undefined;
        return (k ?? tokens[g.table]) + ", without asking";
    }
    const n = names[g.table + "/" + g.id];
    if (n)
        return n;
    if (g.table === "usb")
        return "USB device";
    return g.table + "/" + g.id;
}

// Whether the grant lets the app do it now: what Tab or revoking takes
// away from an app that may already be using it. A location entry is an
// accuracy, "NONE" for none; an inhibit entry the kinds allowed; a
// restore token, held at all, lets the app share again unasked.
function allows(g) {
    const v = g.values ?? [];
    if (token(g))
        return true;
    if (g.table === "location")
        return v.length > 0 && v[0] !== "NONE";
    if (!g.settable && !g.nix)
        return v.length > 0;
    return v[0] === "yes" || (v[0] === "ask" && !g.ask);
}

// Whether a denial holds only while the app asks: a host app can open the
// camera or read the projects itself. A tile, a palette command, a pulse or
// a share target is strata's own to withhold, whoever asked. An app that is
// not installed as either ("unknown") is not promised to be held.
function advisory(g) {
    return (g.sandbox === "no" || g.sandbox === "unknown") && !tile(g) && !command(g) && !attention(g) && !share(g);
}

// A host app's location: GeoClue lets it through unasked, and the portal
// records a use of it as an answer nobody gave.
function unasked(g) {
    return g.table === "location" && g.sandbox === "no" && allows(g);
}

// The value, as the kind column says it: allowed, denied, ask or used. "ask"
// where the portal asks nobody again (notifications) is allowed.
function state(g) {
    if (unasked(g))
        return "used";
    if ((g.settable || g.nix) && (g.values ?? []).length === 1) {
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

// What more there is to say than allowed or denied: that a denial is not
// enforced, or as `about`.
function detail(g) {
    if (unasked(g))
        return "never asked";
    return [about(g), state(g) === "denied" && advisory(g) ? "not enforced" : ""].filter(s => s).join(" · ");
}

// A location's accuracy ("exact", "city"), an inhibit's kinds, what a
// restore token shares (the output, window class or workspace), a value
// strata does not know, or that it is set in Nix.
function about(g) {
    const v = g.values ?? [];
    if (g.nix)
        return "set in Nix";
    if (tile(g))
        return "";
    if (token(g))
        return g.detail && g.detail.name ? String(g.detail.name) : "";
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

// "" is every unidentified app, but a restore token is one app's: the one
// it was given to.
function appName(g, appNames) {
    if (g.app === "")
        return token(g) ? "Unidentified app" : "Unidentified apps";
    return (appNames && appNames[g.app]) || (command(g) && g.label) || g.app;
}

// Whether the grant is every unidentified app's.
function everyUnidentified(g) {
    return g.app === "" && !token(g);
}

// The rows: "Firefox · Camera", with allowed, denied, ask or used in the kind
// column. `appNames` maps an app id to its desktop entry's name ("" when
// none), `icons` to an image source. Sorted by app, unidentified apps last,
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
            extra: [g.app, state(g), d, token(g) ? g.table + " restore token" : "", tile(g) ? "overlay tile" : "", command(g) ? "palette commands" : "", "permission access portal"].filter(s => s).join(" "),
            hint: d,
            selectedHint: everyUnidentified(g) ? [d, "shared by apps with no id"].filter(s => s).join(" · ") : "",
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
    if (g && !g.nix) {
        const n = next(g);
        if (n)
            keys.push("Tab " + (n === "no" ? "deny" : "ask every time"));
        keys.push((tile(g) || command(g) || attention(g) || projects(g) || share(g) ? "Shift+Del forget" : "Shift+Del revoke") + (everyUnidentified(g) ? " for every unidentified app" : ""));
    }
    keys.push("Esc back");
    return keys.join("  -  ");
}

// What the footer says once a change is made: only when it took something
// away from an app that may be using it now, since that app keeps it until
// it asks again.
function note(g, change, appNames) {
    // Revoking it stops nothing: the app is never asked.
    if (unasked(g))
        return "Forgotten. Apps outside a sandbox aren’t asked for the location. The overlay’s Location tile turns it off for all.";
    if (!allows(g))
        return "";
    // A tile leaves the overlay at once.
    if (tile(g))
        return change === "remove" ? "Forgotten. The tile asks again when its app next offers it." : "Denied. The tile leaves the overlay.";
    if (command(g))
        return change === "remove" ? "Forgotten. " + appName(g, appNames) + " asks again the next time it adds commands." : "Denied. " + appName(g, appNames) + "’s commands leave the palette.";
    if (attention(g))
        return change === "remove" ? "Forgotten. " + appName(g, appNames) + " asks again the next time it is urgent." : "Denied. " + appName(g, appNames) + "’s badge stops pulsing.";
    if (change === "no" && g.sandbox === "no" && advisory(g))
        return "Denied when it asks. " + (g.app === "" ? "Unidentified apps aren’t" : appName(g, appNames) + " isn’t") + " sandboxed, so " + (g.app === "" ? "they" : "it") + " could still " + (direct[g.table + "/" + g.id] ?? "go around this") + ".";
    if (projects(g))
        return change === "remove" ? "Forgotten. " + appName(g, appNames) + " asks again the next time it looks." : "Denied. " + appName(g, appNames) + " no longer sees your projects.";
    if (share(g))
        return change === "remove" ? "Forgotten. " + appName(g, appNames) + " asks again the next time it offers targets." : "Denied. " + appName(g, appNames) + " leaves Send to….";
    const who = g.app === "" ? "An unidentified app" : appName(g, appNames);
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
