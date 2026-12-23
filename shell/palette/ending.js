.pragma library
// The palette's power actions asking apps first (#290), as pure functions,
// so nix/tests/palette-ending.nix can check them without Quickshell.
// Palette.qml calls session.queryEnd / session.end and shows these.

// The strata-core action for a power entry's key, or "" for none (Lock).
function action(key) {
    return { logout: "logout", reboot: "reboot", poweroff: "poweroff", suspend: "suspend" }[key] ?? "";
}

// Whether the first Enter asks apps through the portal (query-end).
function queries(key) {
    return key === "logout" || key === "reboot" || key === "poweroff";
}

// The apps keeping the machine awake now, from the awake part: holding an
// idle or a sleep inhibitor. One holding off only logging out is not.
function awakeHolders(awake) {
    return (awake?.holders ?? []).filter(h => h.held && (h.what ?? []).some(k => k === "idle" || k === "sleep"));
}

// The apps holding a sleep inhibitor now, from the awake part.
function sleepHolders(awake) {
    return (awake?.holders ?? []).filter(h => h.held && (h.what ?? []).includes("sleep"));
}

// "Files asked to finish first: copying 3 files", or "2 apps asked to
// finish first" (they are listed under the row).
function label(askers) {
    if (askers.length === 1) {
        const a = askers[0];
        return a.app + " asked to finish first" + (a.reason ? ": " + a.reason : "");
    }
    return askers.length + " apps asked to finish first";
}

// The verb for "Enter again: <verb> anyway".
function verb(key) {
    return { logout: "log out", reboot: "reboot", poweroff: "power off", suspend: "suspend" }[key] ?? "go ahead";
}

// The confirming row's hint: waiting on the apps, "anyway" when one asked,
// else the plain second Enter.
function hint(key, asking, askers) {
    if (asking)
        return "asking apps…";
    if (askers.length > 0)
        return "Enter again: " + verb(key) + " anyway";
    return "Enter again to confirm";
}
