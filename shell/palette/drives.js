.pragma library
// Removable drives (#435) in the palette and the shade, as pure functions,
// so nix/tests/palette-drives.nix can check them without Quickshell.
// Palette.qml ranks the rows with the rest and makes the calls; the
// shade's Drives box (shell/overlay/DrivesSection.qml) draws the chips.
//
// `part` is strata-core's `drives` part (crates/strata-core/src/drives):
// { status, drives: [{ id, label, size, sizeText, contents, encrypted,
// locked, mountable, mounted, mounts, free, freeText, canEject, busy }],
// requests: [...] }, or null without strata-core or with drives off.
//
// A request is the palette's passphrase prompt for an encrypted drive,
// shaped like the `secrets` part's (wifi.js) with `kind` "drive": the
// palette shows both the same way and answers each to its own part.

const words = "drive usb disk stick removable storage";

function busyText(busy) {
    switch (busy) {
    case "mounting":
        return "Mounting…";
    case "unlocking":
        return "Unlocking…";
    case "ejecting":
        return "Ejecting…";
    default:
        return "";
    }
}

// What the hint says about a drive that is not mounted: "1 TB · exFAT".
function about(d) {
    return [d.sizeText, d.contents].filter(s => s).join(" · ");
}

function call(method, d) {
    return { method: method, params: { id: d.id } };
}

// The rows: Eject and Open in terminal for a mounted drive; Mount (or
// Unlock… for one that is only a locked container) otherwise, with Eject
// while there is something to eject. A busy drive says so on each row.
// `driveCall` is the call Palette.qml makes; `unlock` closes the palette
// first, since the request opens it again on the prompt.
function entries(part) {
    const out = [];
    for (const d of part?.drives ?? []) {
        if (!d || !d.id)
            continue;
        const busy = busyText(d.busy);
        const where = (d.mounts ?? [])[0] ?? "";
        const row = (key, glyph, label, extra, hint, driveCall) => out.push({
            kind: "action",
            key: key + ":" + d.id,
            glyph: glyph,
            label: label,
            extra: [words, extra, d.contents].filter(s => s).join(" "),
            hint: busy || hint,
            driveCall: driveCall
        });
        if (d.mounted) {
            row("drive-eject", "⏏", "Eject " + d.label, "eject unmount remove safely", where, call("drives.eject", d));
            row("drive-open", "›", "Open " + d.label + " in terminal", "open terminal files browse mount point", where, call("drives.open", d));
            continue;
        }
        if (d.locked && !d.mountable)
            row("drive-unlock", "⚿", "Unlock " + d.label + "…", "unlock decrypt encrypted luks passphrase mount", about(d), Object.assign(call("drives.unlock", d), { unlock: true }));
        else if (d.mountable)
            row("drive-mount", "▭", "Mount " + d.label, "mount open", about(d), call("drives.mount", d));
        if (d.canEject)
            row("drive-eject", "⏏", "Eject " + d.label, "eject power off remove safely", about(d), call("drives.eject", d));
    }
    return out;
}

// The shade's chips, one per drive: mounted first, then by label. `state`
// is "mounted", "unmounted", "locked" or "busy"; `text` what follows the
// name ("412 GB free"); `click` the call a click makes (null while busy),
// `eject` the ⏏'s (null when there is nothing to eject).
function chips(part) {
    const list = (part?.drives ?? []).filter(d => d && d.id);
    const order = (a, b) => {
        if (!!a.mounted !== !!b.mounted)
            return a.mounted ? -1 : 1;
        const x = String(a.label ?? "").toLowerCase();
        const y = String(b.label ?? "").toLowerCase();
        return x < y ? -1 : x > y ? 1 : 0;
    };
    return list.slice().sort(order).map(d => {
        const busy = busyText(d.busy);
        let state = "unmounted";
        let text = "not mounted";
        let click = d.mountable ? call("drives.mount", d) : null;
        if (busy) {
            state = "busy";
            text = busy;
            click = null;
        } else if (d.mounted) {
            state = "mounted";
            text = d.freeText ? d.freeText + " free" : "mounted";
            click = call("drives.open", d);
        } else if (d.locked && !d.mountable) {
            state = "locked";
            text = "locked";
            click = call("drives.unlock", d);
        }
        return {
            key: d.id,
            name: d.label,
            text: text,
            state: state,
            click: click,
            eject: !busy && d.canEject ? call("drives.eject", d) : null
        };
    });
}

// The method that answers a passphrase or secrets request: `verb` is
// "shown", "respond" or "cancel".
function requestMethod(r, verb) {
    return (r?.kind === "drive" ? "drives." : "secrets.") + verb;
}

// Every request the palette's secret prompt takes, NetworkManager's first.
function requests(secretsPart, drivesPart) {
    return (secretsPart?.requests ?? []).concat(drivesPart?.requests ?? []);
}
