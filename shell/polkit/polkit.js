.pragma library
// The polkit card's logic (#359; PolkitCard.qml), as pure functions, so
// nix/tests/polkit-card.nix can check it without Quickshell.
//
// A request is the `polkit` part's (docs/protocol.md): id, actionId,
// message, iconName, program, pid, commandLine, details [[key, value]],
// unit {name, verb, description, transient} or null, identities [{uid, name, realName}], uid, prompt {text, echo} or null,
// checking, info, error, failures, maxFailures, since. Never anything typed.

// The requests the card shows, oldest first (the part's order).
function queue(part) {
    return part?.requests ?? [];
}

// The identity being authenticated, or null.
function identity(request) {
    return (request?.identities ?? []).find(i => i.uid === request.uid) ?? null;
}

// How an identity is named on the card: the real name, else the login.
function identityLabel(i) {
    return i ? (i.realName || i.name || String(i.uid)) : "";
}

// The field's label: PAM's plain "Password:" becomes "Password for <login>";
// any other prompt is PAM's own text, without its trailing colon.
function promptLabel(request) {
    const text = (request?.prompt?.text ?? "").trim();
    const who = identity(request);
    if (/^password:?$/i.test(text) && who)
        return "Password for " + who.name;
    return text.replace(/:$/, "");
}

// Who asks: "pkexec · pid 48213", or what is known of it.
function who(request) {
    const name = request?.program ?? "";
    const pid = request?.pid ?? null;
    if (name && pid !== null)
        return name + " · pid " + pid;
    if (pid !== null)
        return "pid " + pid;
    return name;
}

// An info message about a fingerprint reader gets the reader's panel.
function isFingerprint(text) {
    return /finger/i.test(text ?? "");
}

// The error line: PAM's own message, else, after a failed attempt, ours.
function errorText(request) {
    if (request?.error)
        return request.error;
    if ((request?.failures ?? 0) > 0)
        return "That didn't work. Try again.";
    return "";
}

// "attempt 2 of 3" once one has failed, else "".
function attempt(request) {
    const failures = request?.failures ?? 0;
    if (failures === 0)
        return "";
    return "attempt " + (failures + 1) + " of " + (request?.maxFailures ?? failures + 1);
}

// The details shown as hint lines: "key: value".
function detailLines(request) {
    return (request?.details ?? []).map(d => d[0] + ": " + d[1]);
}

// The unit box's first line: systemd's description of the unit, a note
// for a transient one (systemd has nothing to say about it yet), else "".
function unitTitle(request) {
    const unit = request?.unit;
    if (!unit)
        return "";
    if (unit.transient)
        return "A new transient unit. strata can't see what it will run.";
    return unit.description ?? "";
}

// The unit box's second line: "tailscaled.service · restart".
function unitLine(request) {
    const unit = request?.unit;
    if (!unit)
        return "";
    return unit.verb ? unit.name + " · " + unit.verb : unit.name;
}

// A screen is being shared: a command line collapses behind "Show command".
function sharing(capture) {
    return (capture?.uses ?? []).some(u => u.kind === "screen");
}

// One exclusive card at a time; the one already up stays. The polkit card
// waits while an older (or as old) portal card is in `portalQueue`.
function polkitWaits(request, portalQueue) {
    const first = (portalQueue ?? [])[0];
    return !!request && !!first && (first.since ?? 0) <= (request.since ?? 0);
}

// The portal card waits while an older polkit request shows (not while the
// screen is locked: polkit's card is hidden then).
function portalWaits(dialog, requests, locked) {
    const first = (requests ?? [])[0];
    return !!dialog && !!first && !locked && (first.since ?? 0) < (dialog.since ?? 0);
}

// Where the keyboard ring is: 0 the field, 1 Authenticate, 2 Cancel, 4
// the command's Show/Hide (while sharing, with a command), 3 the
// identities (only with more than one), in that order. Tab and Shift+Tab
// move it; from a stop that has gone, a step lands on the field.
function nextFocus(focus, step, identities, commandToggle) {
    const ring = [0, 1, 2];
    if (commandToggle)
        ring.push(4);
    if (identities > 1)
        ring.push(3);
    const i = ring.indexOf(focus);
    if (i < 0)
        return 0;
    const n = ring.length;
    return ring[((i + step) % n + n) % n];
}

// The uid ← or → picks from the identity picker.
function steppedUid(request, step) {
    const ids = request?.identities ?? [];
    if (ids.length < 2)
        return request?.uid ?? null;
    const i = Math.max(0, ids.findIndex(x => x.uid === request.uid));
    return ids[((i + step) % ids.length + ids.length) % ids.length].uid;
}

// The hint under the buttons.
function hint(request, focus) {
    if (!request)
        return "";
    if (request.checking)
        return "Checking · Esc cancels";
    if (focus === 3)
        return "← → picks who · Esc cancels";
    if (focus === 4)
        return "Space shows or hides the command · Esc cancels";
    if (!request.prompt)
        return "Esc cancels";
    return "Enter authenticates · Esc cancels";
}
