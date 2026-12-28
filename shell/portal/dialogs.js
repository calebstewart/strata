.pragma library
// What the shell does with the `portalDialogs` part (docs/protocol.md;
// crates/strata-core/src/portal/dialog.rs), as pure functions, so
// nix/tests/portal-dialogs.nix can check them without Quickshell.
//
// A dialog of a kind no part of this shell shows is answered 2 at once
// (`step`, PortalDialogs.qml), so the app is not left waiting for the
// timeout. A dialog of a kind it shows is taken by what draws it (`acks`:
// the portal card, AccessCard.qml, and the palette, Palette.qml), not
// here, so a card that failed to load takes nothing and the timeout
// answers 2.

// `dialogs` is the part (a list), `kinds` the kinds shown, `handled` an
// object keyed by id: the dialogs answered already. Returns {calls:
// [{method, params}], handled}, with the ids no longer listed dropped.
function step(dialogs, kinds, handled) {
    const calls = [];
    const next = {};
    for (const d of dialogs ?? []) {
        if (kinds.indexOf(d.kind) >= 0)
            continue;
        const key = String(d.id);
        next[key] = true;
        if (!handled[key])
            calls.push({ method: "portal.dialog.answer", params: { id: d.id, response: 2 } });
    }
    return { calls: calls, handled: next };
}

// The ids of the dialogs of `kinds` in the part, oldest first.
function idsOf(dialogs, kinds) {
    return (dialogs ?? []).filter(d => kinds.indexOf(d.kind) >= 0).map(d => d.id);
}

// What a component that draws dialogs tells strata-core. `ids` are the
// dialogs it has, on screen or waiting their turn (behind its own card or
// another, under the lock, behind the palette in use): each is taken once
// (`portal.dialog.shown`), so it does not time out for waiting.
// `visibleId` is the one on screen now (-1 for none): it is said to be
// (`portal.dialog.visible`), and one that was is said to be no longer.
// `acked` is what was said already, {id: {visible}}, and comes back with
// the ids no longer had dropped. Returns {calls, acked}.
function acks(ids, visibleId, acked) {
    const calls = [];
    const next = {};
    for (const id of ids ?? []) {
        const key = String(id);
        const was = acked[key];
        if (!was)
            calls.push({ method: "portal.dialog.shown", params: { id: id } });
        const visible = id === visibleId;
        if (visible !== (was?.visible ?? false))
            calls.push({ method: "portal.dialog.visible", params: { id: id, visible: visible } });
        next[key] = { visible: visible };
    }
    return { calls: calls, acked: next };
}
