.pragma library
// What the shell does with the `portalDialogs` part (docs/protocol.md;
// crates/strata-core/src/portal/dialog.rs), as a pure function, so
// nix/tests/portal-dialogs.nix can check it without Quickshell.
//
// A dialog of a kind this shell shows is taken (`portal.dialog.shown`);
// any other is answered 2 at once, so the app is not left waiting for the
// timeout. Each dialog is acted on once: `handled` is the ids acted on
// already, and comes back with the ids no longer listed dropped.

// `dialogs` is the part (a list), `kinds` the kinds shown, `handled` an
// object keyed by id. Returns {calls: [{method, params}], handled}.
function step(dialogs, kinds, handled) {
    const calls = [];
    const next = {};
    for (const d of dialogs ?? []) {
        const key = String(d.id);
        next[key] = true;
        if (handled[key])
            continue;
        if (kinds.indexOf(d.kind) >= 0)
            calls.push({ method: "portal.dialog.shown", params: { id: d.id } });
        else
            calls.push({ method: "portal.dialog.answer", params: { id: d.id, response: 2 } });
    }
    return { calls: calls, handled: next };
}
