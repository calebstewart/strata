// The slot badge's plain logic (#442), for SlotBadge.qml and its test
// (nix/tests/slot-badge.qml): how many side windows strata's layout keeps
// off-screen on a monitor's workspace, and whether the pointer is over the
// badge.
.pragma library

// `clients`: Hyprland's client objects (`hyprctl -j clients`, a toplevel's
// lastIpcObject), `monitor` {y, height} and the workspace name it shows.
// Counts the tiled, mapped windows on that workspace placed wholly above or
// below it: where nix/hm/layout.lua keeps the side windows it hides, just
// past the screen's edges (or far below). A tiled window of the workspace
// is otherwise always on its monitor.
function hiddenCount(clients, monitor, workspace) {
    if (!clients || !monitor || !workspace)
        return 0;
    let n = 0;
    for (const c of clients) {
        if (!c || c.floating || c.mapped === false || c.hidden)
            continue;
        if ((c.workspace?.name ?? "") !== workspace)
            continue;
        const y = c.at?.[1];
        const h = c.size?.[1];
        const above = typeof h === "number" && h > 0 && y + h <= monitor.y;
        if (typeof y === "number" && (y >= monitor.y + monitor.height || above))
            n++;
    }
    return n;
}

// The special workspace (comms, research) shown over monitor `name` after
// Hyprland's `activespecial` event, whose arguments are [workspace, monitor]:
// its name as `j/clients` has it ("special:comms"), or "" once it closes;
// `current` for another monitor's event.
function special(args, name, current) {
    if (!args || args.length < 2 || args[1] !== name)
        return current;
    return String(args[0] ?? "");
}

// The workspace a monitor shows: the special workspace over it, if any,
// else its own.
function shown(special, active) {
    return special || active || "";
}

// Whether a window of `workspace` is fullscreen (or maximized), in
// Hyprland's clients: its `fullscreen` is a mode (0 for none), or a bool
// in older versions.
function fullscreen(clients, workspace) {
    if (!clients || !workspace)
        return false;
    return clients.some(c => c && (c.workspace?.name ?? "") === workspace && (c.fullscreen === true || c.fullscreen > 0));
}

// Whether `cursor` ({x, y}, Hyprland's `j/cursorpos`, global layout
// coordinates) is over `box` ({x, y, width, height}, the same).
function over(cursor, box) {
    if (!cursor || !box)
        return false;
    return cursor.x >= box.x && cursor.x < box.x + box.width && cursor.y >= box.y && cursor.y < box.y + box.height;
}

// The badge's text: "+2".
function label(count) {
    return count > 0 ? "+" + count : "";
}

// Hyprland's request socket answers one request and closes the connection;
// closed from this side once the answer is whole, so Quickshell logs no
// "peer closed" for every poll. The answer to `cursorpos`, "1144, 735", as
// {x, y}, or null while it is not whole.
function parseCursor(text) {
    const m = /^\s*(-?\d+(?:\.\d+)?), (-?\d+(?:\.\d+)?)\s*$/.exec(text ?? "");
    return m ? { "x": Number(m[1]), "y": Number(m[2]) } : null;
}

// The answer to `j/clients`, a list, or null while it is not whole.
function parseClients(text) {
    try {
        const v = JSON.parse(text);
        return Array.isArray(v) ? v : null;
    } catch (e) {
        return null;
    }
}
