// The desktop widgets' rules (#403), as plain functions so
// nix/tests/desktop.qml can check them without a compositor: when a screen
// counts as empty, which widgets show, and how they split into the two
// columns at the screen's edges.
.pragma library

// The widget names programs.strata.desktop.widgets takes.
var catalogue = ["clock", "agenda", "agents", "projects", "system", "media"];

// The address Hyprland's IPC gives a window, without its "0x": Quickshell
// and strata-core do not agree on the prefix.
function bareAddress(address) {
    const a = String(address ?? "");
    return a.startsWith("0x") ? a.slice(2) : a;
}

// Whether a workspace with these windows (their addresses) is empty: the
// scratch terminal (`scratch`, the part) floats over a workspace without
// belonging to it, so it does not count.
function empty(addresses, scratch) {
    const skip = scratch?.shown ? bareAddress(scratch.address) : null;
    return (addresses ?? []).every(a => skip !== null && bareAddress(a) === skip);
}

// The special workspace shown on monitor `name` after Hyprland's
// `activespecial` event, whose arguments are [workspace, monitor]: its
// name, or "" once it closes; `current` for another monitor's event.
// (The scratch terminal's special workspace never shows.)
function special(args, name, current) {
    if (!args || args.length < 2 || args[1] !== name)
        return current;
    return String(args[0] ?? "");
}

// The widgets to show, in order: `names` (the option) less unknown names,
// repeats, and those with nothing to show. `has` says which can show here:
// {agenda, projects, media}, each a bool; the others always can.
function shown(names, has) {
    const out = [];
    for (const name of names ?? []) {
        if (!catalogue.includes(name) || out.includes(name))
            continue;
        if (name in has && !has[name])
            continue;
        out.push(name);
    }
    return out;
}

// Splits widgets of these heights, in order, into a left and a right
// column, each a run of the list, so that the taller column is as short as
// it can be (ties: the left one taller). Widgets that do not fit in
// `available` height are dropped from the end of the list. `gap` is the
// space between two widgets in a column. Returns [left, right], each a list
// of indices.
function columns(heights, available, gap) {
    const h = (heights ?? []).map(x => Math.max(0, x ?? 0));
    const height = (from, to) => {
        let sum = 0;
        for (let i = from; i < to; i++)
            sum += h[i];
        return sum + Math.max(0, to - from - 1) * gap;
    };
    for (let n = h.length; n > 0; n--) {
        let best = -1;
        let bestTallest = Infinity;
        for (let split = n; split >= 0; split--) {
            const tallest = Math.max(height(0, split), height(split, n));
            if (tallest < bestTallest) {
                best = split;
                bestTallest = tallest;
            }
        }
        if (bestTallest <= available) {
            const left = [];
            const right = [];
            for (let i = 0; i < n; i++)
                (i < best ? left : right).push(i);
            return [left, right];
        }
    }
    return [[], []];
}

// The milliseconds from `ms` to the next minute, so the clock ticks as the
// minute turns and not once a second.
function untilNextMinute(ms) {
    return 60000 - (ms % 60000);
}

// The Projects rows: every project but Home, open ones first, then the most
// recently opened, at most `limit`. `seconds` is projectTime's, by id.
function projectRows(projects, agents, seconds, limit) {
    const rows = (projects ?? []).filter(p => p.home !== true).slice();
    rows.sort((a, b) => {
        if (a.open !== b.open)
            return a.open ? -1 : 1;
        return (b.lastOpenedAt ?? 0) - (a.lastOpenedAt ?? 0);
    });
    return rows.slice(0, limit).map(p => {
        const count = (agents ?? []).filter(a => a.projectId === p.id && a.intake !== true && a.ended !== true).length;
        const parts = [];
        if (count > 0)
            parts.push(count === 1 ? "1 agent" : count + " agents");
        const s = seconds?.[String(p.id)] ?? 0;
        if (s >= 60)
            parts.push(duration(s));
        else if (!p.open)
            parts.push("closed");
        return { id: p.id, name: p.name, color: p.open ? p.color : null, detail: parts.join(" · ") };
    });
}

// `25m`, `1h 12m`.
function duration(seconds) {
    const m = Math.floor(seconds / 60);
    if (m < 60)
        return m + "m";
    return Math.floor(m / 60) + "h " + (m % 60) + "m";
}
