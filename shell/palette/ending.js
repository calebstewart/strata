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

// How many hold: "2 apps", "1 session" (agent sessions working, `source`
// "agent"), or "3 holders" for both. (SystemTiles.qml's holderCount is the
// same.)
function count(holders) {
    const n = holders.length;
    const agents = holders.filter(h => h.source === "agent").length;
    const noun = agents === n ? "session" : agents === 0 ? "app" : "holder";
    return n + " " + noun + (n === 1 ? "" : "s");
}

// "Files asked to finish first: copying 3 files", or "2 apps asked to
// finish first" (they are listed under the row).
// Agent sessions say they are working instead: "fix-lid-switch is working",
// "2 sessions are working".
function label(askers) {
    const agents = askers.length > 0 && askers.every(a => a.source === "agent");
    if (askers.length === 1) {
        const a = askers[0];
        return a.app + (agents ? " is working" : " asked to finish first") + (a.reason ? ": " + a.reason : "");
    }
    return count(askers) + (agents ? " are working" : " asked to finish first");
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

// Whether strata holds this holder itself: an app's through the portal, or
// a window's. One logind names for anything else (`source` "logind": a
// script under systemd-inhibit) or strata-idled holds for a ScreenSaver
// caller ("screensaver") is not strata-core's to let go before the action.
function foreign(h) {
    return h.source === "logind" || h.source === "screensaver";
}

// The holders strata-core does not own that hold off logging out, reboot
// and power off (logind `shutdown`), from the awake part. The portal's own
// come through query-end.
function shutdownHolders(awake) {
    return (awake?.holders ?? []).filter(h => h.held && foreign(h) && (h.what ?? []).includes("shutdown"));
}

// The query-end askers, then the logind shutdown holders no asker already
// names (by app, ignoring case).
function mergeAskers(askers, holders) {
    const seen = new Set((askers ?? []).map(a => (a.app ?? "").toLowerCase()));
    const out = (askers ?? []).slice();
    for (const h of holders ?? []) {
        const name = (h.app ?? "").toLowerCase();
        if (seen.has(name))
            continue;
        seen.add(name);
        out.push(h);
    }
    return out;
}

// The command "anyway" runs: with a holder strata-core cannot let go among
// the askers, logind would refuse a plain systemctl, so it asks logind to
// ignore inhibitors (`--check-inhibitors=no`; polkit may still say no).
// Only a plain `systemctl <verb>`, as an argv or through `sh -c`; any other
// command is left as it is.
function anywayCommand(command, askers) {
    if (!(askers ?? []).some(foreign))
        return command;
    const flag = "--check-inhibitors=no";
    if (command.length >= 2 && command[0] === "systemctl" && !command.includes(flag))
        return command.concat([flag]);
    if (command.length === 3 && command[0] === "sh" && command[1] === "-c") {
        const line = command[2].trim();
        if (/^systemctl [a-z-]+$/.test(line))
            return ["sh", "-c", line + " " + flag];
    }
    return command;
}

// The "anyway" command, told to say so if logind still refuses it (polkit
// may not let the user ignore another's inhibitor): a failed run posts a
// notification ("Reboot refused", "logind refused: held by restic")
// through busctl, which systemd always has. Unchanged when "anyway" did not
// rewrite it, since then nothing strata cannot release is in the way.
function reportingRefusal(command, rewritten, key, askers) {
    if (rewritten === command || JSON.stringify(rewritten) === JSON.stringify(command))
        return rewritten;
    const names = (askers ?? []).filter(foreign).map(h => h.app);
    const v = verb(key);
    const title = v.charAt(0).toUpperCase() + v.slice(1) + " refused";
    const body = "logind refused: held by " + (names.length > 0 ? names.join(", ") : "an app");
    const script = '"$@" || busctl --user call org.freedesktop.Notifications /org/freedesktop/Notifications ' + 'org.freedesktop.Notifications Notify susssasa{sv}i strata 0 "" "$STRATA_TITLE" "$STRATA_BODY" 0 0 -1';
    return ["env", "STRATA_TITLE=" + title, "STRATA_BODY=" + body, "sh", "-c", script, "sh"].concat(rewritten);
}
