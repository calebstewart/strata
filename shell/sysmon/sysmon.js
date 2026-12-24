// The system monitor's logic (#397), apart from the view so a test can run
// it: history, sorting and filtering the process list, what the numbers
// read as, and what the kill bar says. SystemMonitor.qml shows it.
.pragma library

// Samples of history kept per series: a minute at one a second.
var HISTORY = 60;
// Per core: the short history the core's bars show.
var CORE_HISTORY = 30;

// `list` with `value` appended, at most `max` long. A new array, so a
// binding on it sees the change.
function pushed(list, value, max) {
    const out = (list ?? []).concat([value]);
    return out.length > max ? out.slice(out.length - max) : out;
}

// The histories after `sample`: { total: [..], cores: [[..]], net: { name:
// { rx: [..], tx: [..] } } }. A share or rate still unknown (the baseline)
// adds nothing.
function history(prev, sample) {
    const cpu = sample?.cpu ?? {};
    const h = {
        total: prev?.total ?? [],
        cores: [],
        net: {}
    };
    if (typeof cpu.total === "number")
        h.total = pushed(h.total, cpu.total, HISTORY);
    const cores = cpu.cores ?? [];
    for (let i = 0; i < cores.length; i++) {
        const before = prev?.cores?.[i] ?? [];
        h.cores.push(typeof cores[i] === "number" ? pushed(before, cores[i], CORE_HISTORY) : before);
    }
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

// The list shown: filtered, then by CPU (unknown last) or memory, biggest
// first; by PID among equals so rows do not swap at random.
function rows(processes, sortBy, query) {
    const cpu = p => typeof p.cpu === "number" ? p.cpu : -1;
    const out = (processes ?? []).filter(p => matches(p, query));
    out.sort((a, b) => {
        const d = sortBy === "memory" ? b.rss - a.rss || cpu(b) - cpu(a) : cpu(b) - cpu(a) || b.rss - a.rss;
        return d || a.pid - b.pid;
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
