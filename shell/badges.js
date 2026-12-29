.pragma library
// App badges (#561), as pure functions, so nix/tests/badges.nix can check
// them without Quickshell. The part is strata-core's `badges`
// (docs/protocol.md): {server, badges: [{app, name, count, progress,
// urgent, urgentApproval, pulse, since, urgentSince}]}, the shown badges
// only, those that pulse first. `name` is the verified app's desktop-file
// name: nothing the app sent is drawn as text.
//
// Where they show: the status line's attention segment pulses for a badge
// that `pulse`s (urgent, and approved), as for an agent waiting; the tab
// strip names who (needsText); the overlay's Apps box has a chip per badge
// (AppsSection.qml, `grid`); the palette's app rows carry the count
// (`byApp`).

// The badges shown, [] without the part.
function list(part) {
    return Array.isArray(part?.badges) ? part.badges : [];
}

// Those whose urgent pulse is approved, the oldest urgent first.
function pulsing(part) {
    return list(part).filter(b => b.pulse === true);
}

// A count as drawn: "999+" past 999, "" for none.
function countText(n) {
    if (typeof n !== "number" || !(n > 0))
        return "";
    return n > 999 ? "999+" : String(Math.floor(n));
}

// A progress as drawn: "64%", "" for none.
function progressText(p) {
    if (typeof p !== "number" || !isFinite(p))
        return "";
    return Math.round(Math.max(0, Math.min(1, p)) * 100) + "%";
}

// What the tab strip says under the attention segment: who needs you, as
// {lead, tail}: the strip cuts `lead` short before `tail`. `pulsing` are
// the badges that pulse, `agents` the waiting agents (each with a title or
// a name). With agents only, as before badges: "<agent> needs you", "3
// agents need you". Otherwise the first two names and "+N": "Telegram
// needs you", "Telegram, Signal need you", "Telegram, 2 agents +1 need
// you". Empty when nobody does.
function needsParts(pulsing, agents) {
    const badges = pulsing ?? [];
    const waiting = agents ?? [];
    const agentName = a => a.title || a.name || "an agent";
    const names = badges.map(b => b.name || b.app);
    if (waiting.length === 1)
        names.push(agentName(waiting[0]));
    else if (waiting.length > 1)
        names.push(waiting.length + " agents");
    if (names.length === 0)
        return { lead: "", tail: "" };
    const lead = names.slice(0, 2).join(", ");
    const rest = names.length - 2;
    const one = names.length === 1 && waiting.length <= 1;
    return { lead: lead + (rest > 0 ? " +" + rest : ""), tail: one ? " needs you" : " need you" };
}

function needsText(pulsing, agents) {
    const p = needsParts(pulsing, agents);
    return p.lead + p.tail;
}

// The Apps box's chips in lines of `perLine`, at most `maxLines` lines:
// past that, the last place is a "+N more" chip ({more: N}). Each line is
// {key, chips}, as Tray.lines makes them.
function grid(badges, perLine, maxLines) {
    const n = Math.max(1, perLine | 0);
    const room = n * Math.max(1, maxLines | 0);
    const all = badges ?? [];
    let chips = all.map(b => ({ key: b.app, badge: b }));
    if (all.length > room) {
        chips = chips.slice(0, room - 1);
        chips.push({ key: "+more", more: all.length - (room - 1) });
    }
    const out = [];
    for (let i = 0; i < chips.length; i += n)
        out.push({ key: chips[i].key, chips: chips.slice(i, i + n) });
    return out;
}

// App id → badge, for the palette's app rows. A desktop id is matched
// with or without ".desktop".
function byApp(part) {
    const out = {};
    for (const b of list(part))
        out[b.app] = b;
    return out;
}

function forEntry(map, desktopId) {
    // As given first: an id may end in ".desktop" itself
    // (org.telegram.desktop).
    const id = String(desktopId ?? "");
    const m = map ?? {};
    return m[id] ?? m[id.replace(/\.desktop$/, "")] ?? null;
}

// The window a chip's click focuses: the first of `windows` (window.list's
// order) whose class is the app's, by its desktop
// entry (`entryOf(class)` gives the entry's id) or by name, ignoring case.
// null when the app has no window: the click launches it instead.
function windowFor(windows, app, entryOf) {
    const want = String(app ?? "").toLowerCase();
    if (!want)
        return null;
    // An id may end in ".desktop" itself (org.telegram.desktop): as given,
    // or without the suffix.
    const same = id => {
        const s = String(id ?? "").toLowerCase();
        return s !== "" && (s === want || s.replace(/\.desktop$/, "") === want);
    };
    for (const w of windows ?? []) {
        if (same(w.class) || (entryOf && same(entryOf(w.class))))
            return w;
    }
    return null;
}

// What a chip's click, or Enter on the palette's badge row, does: focus
// the app's window (windowFor, from `window.list`), else start the app
// from its desktop entry. `call` is StrataState.call, `entryOf(id)` the
// desktop entry for an app id or window class (DesktopEntries). `done(true)`
// once it focused or launched, `done(false)` when there was nothing to do
// (no window, and no entry to start).
function activate(badge, call, entryOf, done) {
    const finish = done ?? (() => {});
    const warn = what => err => {
        if (err)
            console.warn("strata: " + what + " failed:", JSON.stringify(err));
    };
    if (!badge?.app) {
        finish(false);
        return;
    }
    call("window.list", {}, (err, windows) => {
        const w = err ? null : windowFor(windows, badge.app, cls => entryOf(cls)?.id);
        if (w) {
            call("window.focus", { address: w.address }, warn("window.focus"));
            finish(true);
            return;
        }
        const entry = entryOf(badge.app);
        if (!entry?.execString) {
            finish(false);
            return;
        }
        call("app.launch", {
            exec: entry.execString,
            name: entry.id,
            cwd: entry.workingDirectory || undefined,
            terminal: entry.runInTerminal || undefined
        }, warn("app.launch"));
        finish(true);
    });
}
