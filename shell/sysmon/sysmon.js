// The system monitor's logic (#397), apart from the view so a test can run
// it: history, sorting and filtering the process list, what the numbers
// read as, and what the kill bar says. SystemMonitor.qml shows it.
.pragma library

// Samples of history kept per series: a minute at one a second.
var HISTORY = 60;
// How much of a process's previous smoothed CPU share its next one keeps.
var SMOOTHING = 0.6;
// CPU shares closer than this (of the whole machine) sort as equal.
var CPU_STEP = 0.01;
// Memory sorts as equal within this ratio.
var MEMORY_STEP = 1.1;

// `list` with `value` appended, at most `max` long. A new array, so a
// binding on it sees the change.
function pushed(list, value, max) {
    const out = (list ?? []).concat([value]);
    return out.length > max ? out.slice(out.length - max) : out;
}

// The histories after `sample`: { total: [..], net: { name: { rx: [..],
// tx: [..] } } }. A share or rate still unknown (the baseline) adds
// nothing.
function history(prev, sample) {
    const cpu = sample?.cpu ?? {};
    const h = {
        total: prev?.total ?? [],
        net: {}
    };
    if (typeof cpu.total === "number")
        h.total = pushed(h.total, cpu.total, HISTORY);
    // Interfaces that went away are dropped.
    for (const n of sample?.net ?? []) {
        const before = prev?.net?.[n.name] ?? { rx: [], tx: [] };
        h.net[n.name] = typeof n.rx === "number" && typeof n.tx === "number" ? {
            rx: pushed(before.rx, n.rx, HISTORY),
            tx: pushed(before.tx, n.tx, HISTORY)
        } : before;
    }
    return h;
}

// A process's key: its PID and start time name it across samples.
function key(p) {
    return p.pid + ":" + p.start;
}

// Whether `p` matches the filter `query`: every word in its name,
// arguments, PID or user, ignoring case.
function matches(p, query) {
    const words = (query ?? "").toLowerCase().split(/\s+/).filter(w => w !== "");
    if (words.length === 0)
        return true;
    const hay = (p.name + " " + p.args + " " + p.pid + " " + p.user).toLowerCase();
    return words.every(w => hay.indexOf(w) >= 0);
}

// Each process's CPU share smoothed over the samples, by key, after the
// sample's `processes`: what the list sorts by, so a share that flickers
// between samples does not move its row. Processes gone are dropped.
function smoothed(prev, processes) {
    const out = {};
    for (const p of processes ?? []) {
        const k = key(p);
        const before = prev?.[k];
        if (typeof p.cpu !== "number")
            out[k] = before;
        else
            out[k] = typeof before === "number" ? SMOOTHING * before + (1 - SMOOTHING) * p.cpu : p.cpu;
    }
    return out;
}

// Each row's place in `list`, by key: what ties keep.
function ranks(list) {
    const out = {};
    (list ?? []).forEach((p, i) => out[key(p)] = i);
    return out;
}

// The list shown: filtered, then by CPU (unknown last) or memory, biggest
// first. Steadily: CPU by its smoothed share (`order.cpu`, else the
// sample's), in steps of CPU_STEP, memory in steps of MEMORY_STEP, and
// processes in one step keep the order they had (`order.rank`); at idle
// almost every process is in the lowest step and nothing moves. New ones
// go after them, by memory then PID.
function rows(processes, sortBy, query, order) {
    const cpu = p => {
        const s = order?.cpu?.[key(p)] ?? p.cpu;
        return typeof s === "number" ? Math.floor(s / CPU_STEP) : -1;
    };
    const mem = p => p.rss > 0 ? Math.floor(Math.log(p.rss) / Math.log(MEMORY_STEP)) : -1;
    const rank = p => order?.rank?.[key(p)] ?? Infinity;
    const out = (processes ?? []).filter(p => matches(p, query));
    out.sort((a, b) => {
        const d = sortBy === "memory" ? mem(b) - mem(a) : cpu(b) - cpu(a);
        if (d)
            return d;
        const ra = rank(a), rb = rank(b);
        if (ra !== rb)
            return ra === Infinity ? 1 : rb === Infinity ? -1 : ra - rb;
        return b.rss - a.rss || a.pid - b.pid;
    });
    return out;
}

// 0.234 → "23%"; under 10 % with a decimal: "4.4%". Unknown: "--".
function percent(share) {
    if (typeof share !== "number")
        return "--";
    const p = share * 100;
    return (p < 10 ? p.toFixed(1) : Math.round(p).toString()) + "%";
}

// Bytes in binary units: "412 MiB", "1.3 GiB".
function bytes(n) {
    if (typeof n !== "number")
        return "--";
    const units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let i = 0;
    while (n >= 1024 && i < units.length - 1) {
        n /= 1024;
        i++;
    }
    return (i === 0 || n >= 100 ? Math.round(n).toString() : n.toFixed(1)) + " " + units[i];
}

// GiB with one decimal, for the memory card: "11.2".
function gib(n) {
    return ((n ?? 0) / 1073741824).toFixed(1);
}

// A rate in decimal units, as network rates are usually read: "4.81 MB/s".
function rate(n) {
    if (typeof n !== "number")
        return "--";
    const units = ["B/s", "kB/s", "MB/s", "GB/s"];
    let i = 0;
    while (n >= 1000 && i < units.length - 1) {
        n /= 1000;
        i++;
    }
    const digits = i === 0 ? 0 : n >= 100 ? 0 : n >= 10 ? 1 : 2;
    return n.toFixed(digits) + " " + units[i];
}

// "3 d 4 h", "4 h 12 min", "12 min".
function uptime(secs) {
    if (typeof secs !== "number")
        return "";
    const d = Math.floor(secs / 86400);
    const h = Math.floor(secs % 86400 / 3600);
    const m = Math.floor(secs % 3600 / 60);
    if (d > 0)
        return "up " + d + " d " + h + " h";
    if (h > 0)
        return "up " + h + " h " + m + " min";
    return "up " + m + " min";
}

// The tag on a guarded process's row.
function tag(guard) {
    switch (guard) {
    case "core":
    case "shell":
    case "strata":
        return "strata";
    case "compositor":
    case "manager":
        return "session";
    }
    return "";
}

// What killing a guarded process takes down: { warning, detail }.
function consequence(guard) {
    switch (guard) {
    case "core":
        return { warning: "This is strata-core.", detail: "Agents and notifications stop until it restarts." };
    case "shell":
        return { warning: "This is strata's shell.", detail: "The bar, palette and this popup go away until it restarts." };
    case "strata":
        return { warning: "This is part of strata.", detail: "What it does stops until it restarts." };
    case "compositor":
        return { warning: "This ends your session.", detail: "Every window closes without saving." };
    case "manager":
        return { warning: "This ends your session's services.", detail: "Your user services stop, and the session with them." };
    }
    return null;
}

// The bar's question for killing `p`: { title, warning, detail, action,
// guarded }.
function confirmation(p, force) {
    const c = consequence(p.guard);
    return {
        title: (force ? "Force kill " : "Terminate ") + p.name + " " + p.pid + "?",
        warning: c ? c.warning : "",
        detail: (c ? c.detail + " " : "") + (force ? "Sends SIGKILL: it stops at once, without saving." : "Sends SIGTERM: it can save and exit."),
        action: force ? "Force kill" : "Terminate",
        guarded: !!c
    };
}

// What a kill came to, in the bar: { text, error }.
function outcome(result, p, force) {
    const who = p.name + " " + p.pid;
    switch (result) {
    case "sent":
        return { text: "Sent " + (force ? "SIGKILL" : "SIGTERM") + " to " + who + ".", error: false };
    case "gone":
        return { text: who + " had already exited.", error: true };
    case "notYours":
        return { text: notYours(), error: true };
    case "guarded":
        return { text: "Not sent: " + who + " needs Shift+Enter to confirm.", error: true };
    case "notPermitted":
        return { text: "Not permitted: the kernel refused to signal " + who + ".", error: true };
    }
    return { text: "Not sent: " + (result ?? "unknown error"), error: true };
}

function notYours() {
    return "Not yours: strata does not kill other users' processes.";
}

// --- views -------------------------------------------------------------------

// The monitor's views, in the order of their tabs and digit keys.
var VIEWS = ["live", "about"];

// The view `step` places from `view`, wrapping.
function nextView(view, step) {
    const n = VIEWS.length;
    const i = Math.max(0, VIEWS.indexOf(view));
    return VIEWS[((i + step) % n + n) % n];
}

// The view a key switches to, or "": 1 and 2 pick one, Ctrl+Tab and
// Ctrl+Shift+Tab cycle. `event` is { key, modifiers }.
function viewForKey(event, view) {
    const mods = event.modifiers;
    if (mods & (Qt.AltModifier | Qt.MetaModifier))
        return "";
    const ctrl = mods & Qt.ControlModifier;
    if (ctrl && (event.key === Qt.Key_Tab || event.key === Qt.Key_Backtab))
        return nextView(view, event.key === Qt.Key_Backtab || mods & Qt.ShiftModifier ? -1 : 1);
    if (ctrl || mods & Qt.ShiftModifier)
        return "";
    const i = event.key - Qt.Key_1;
    return i >= 0 && i < VIEWS.length ? VIEWS[i] : "";
}

// --- About ---------------------------------------------------------------------

// 5132 → "5.1 GHz".
function ghz(mhz) {
    return typeof mhz === "number" && mhz > 0 ? (mhz / 1000).toFixed(1) + " GHz" : "";
}

// A scale without trailing zeros: 1.5, 1.75, 2.
function scale(s) {
    return String(Math.round(s * 100) / 100);
}

// The parts that are there, joined with " · ".
function joined(parts) {
    return parts.filter(p => typeof p === "string" && p !== "").join(" · ");
}

// A line: { label, value, detail, bar } (bar 0..1, or -1 for none), or
// null when it has no value.
function line(label, value, detail, bar) {
    if (typeof value !== "string" || value === "")
        return null;
    return {
        label: label,
        value: value,
        detail: detail ?? "",
        bar: typeof bar === "number" ? Math.max(0, Math.min(1, bar)) : -1
    };
}

// What the About view shows for `about` (sysmon.about's answer) and the
// UI's `fonts` ({ sans, mono }): groups of { id, title, lines }, lines
// without a value left out and groups without lines too. Everything is
// plain text.
function aboutGroups(about, fonts) {
    const a = about ?? {};
    const groups = [];
    const group = (id, title, lines) => {
        const kept = lines.filter(l => l !== null);
        if (kept.length > 0)
            groups.push({ id: id, title: title, lines: kept });
    };

    group("software", "Software", [
        line("OS", a.os),
        line("Kernel", a.kernel),
        line("strata", a.strata?.version, a.strata?.rev ?? ""),
        line("Hyprland", a.hyprland),
        line("Shell", a.shell),
        line("Terminal", a.terminal),
        line("Fonts", fonts?.sans || fonts?.mono || "", fonts?.sans && fonts?.mono ? "· " + fonts.mono : ""),
        line("Locale", a.locale)
    ]);

    const cpu = a.cpu ?? {};
    // "8 cores, 16 threads"; the threads only when they differ.
    const counts = [
        typeof cpu.cores === "number" ? cpu.cores + (cpu.cores === 1 ? " core" : " cores") : "",
        typeof cpu.threads === "number" && cpu.threads !== cpu.cores ? cpu.threads + " threads" : ""
    ].filter(p => p !== "").join(", ");
    const cpuParts = [counts, ghz(cpu.maxMhz)];
    const cpuValue = cpu.model || joined(cpuParts);
    const cpuDetail = cpu.model ? joined(cpuParts) : "";
    const mem = a.memory ?? {};
    const swap = typeof mem.swapTotal === "number" ? "swap " + bytes(mem.swapTotal) + (mem.zram ? " (zram)" : "") : "";
    const bat = a.battery ?? {};
    const health = typeof bat.health === "number" ? Math.round(bat.health * 100) + "% health" : "";
    const batParts = [
        typeof bat.cycles === "number" ? bat.cycles + (bat.cycles === 1 ? " cycle" : " cycles") : "",
        typeof bat.designWh === "number" ? bat.designWh + " Wh" : ""
    ];
    const dot = s => s === "" ? "" : "· " + s;
    group("hardware", "Hardware", [
        line("Model", a.model),
        line("CPU", cpuValue, dot(cpuDetail)),
        ...(a.gpus ?? []).map(g => line("GPU", g.name || g.driver || "", g.name && g.driver ? "· " + g.driver : "")),
        line("Memory", typeof mem.total === "number" ? bytes(mem.total) : "", dot(swap)),
        line("Battery", health || joined(batParts), health ? dot(joined(batParts)) : "")
    ]);

    group("displays", "Displays", (a.displays ?? []).map(d => line(d.name || "Display", d.width > 0 && d.height > 0 ? d.width + "×" + d.height : "", joined([typeof d.hz === "number" ? "at " + Math.round(d.hz) + " Hz" : "", typeof d.scale === "number" ? "scale " + scale(d.scale) : "", d.model ?? ""]))));

    group("storage", "Storage", (a.disks ?? []).map(d => {
        const used = Math.max(0, d.size - d.free);
        return line(d.mount, d.size > 0 ? bytes(used) + " of " + bytes(d.size) : "", d.fs ? "· " + d.fs : "", d.size > 0 ? used / d.size : undefined);
    }));
    return groups;
}
