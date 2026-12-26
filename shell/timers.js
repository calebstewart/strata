.pragma library
// Timers and alarms (#436), as pure functions for the palette and the
// overlay's Timers tile, so nix/tests/timers.nix can check them without
// Quickshell. strata-core keeps the timers (the `timers` part) and rings
// them; this only reads what is typed and says what is running.
//
// The palette reads two prefixes:
//
//   timer <duration> [label]   10m, 90s, 1h30m, 45 (minutes): from now
//   alarm <time> [label]       7:30, 07:30, 19:30, 7:30pm, 7 pm, 7am: the
//                              next time the clock reads that
//
// and sends `timer.start` with `seconds` or `at`; strata-core checks the
// bounds again.

// A week, as strata-core's timers::MAX_SECONDS.
const maxSeconds = 7 * 24 * 60 * 60;

// A duration: "45" (minutes), or numbers each followed by `h`, `m` or `s`,
// in any order and any case ("1h30m", "90s", "2H"). Seconds, or null for
// anything else (and for nothing, or more than a week).
function parseDuration(text) {
    const t = String(text ?? "").trim().toLowerCase();
    let total = 0;
    if (/^[0-9]+$/.test(t)) {
        total = parseInt(t, 10) * 60;
    } else {
        const units = { h: 3600, m: 60, s: 1 };
        let number = "";
        for (const c of t) {
            if (c >= "0" && c <= "9") {
                number += c;
            } else if (units[c] !== undefined) {
                if (number === "")
                    return null;
                total += parseInt(number, 10) * units[c];
                number = "";
            } else {
                return null;
            }
        }
        if (number !== "")
            return null;
    }
    return total > 0 && total <= maxSeconds ? total : null;
}

// A time of day: "7:30", "07:30", "19:30", "7:30pm", "7pm", "12am". A bare
// hour needs am or pm ("7" could be a duration). `{hour, minute}` (24 h),
// or null.
function parseTime(text) {
    const t = String(text ?? "").trim().toLowerCase().replace(/\s+/g, "");
    const m = /^([0-9]{1,2})(?::([0-9]{2}))?(am|pm)?$/.exec(t);
    if (!m || (m[2] === undefined && m[3] === undefined))
        return null;
    let hour = parseInt(m[1], 10);
    const minute = m[2] === undefined ? 0 : parseInt(m[2], 10);
    if (minute > 59)
        return null;
    if (m[3] !== undefined) {
        if (hour < 1 || hour > 12)
            return null;
        hour = hour % 12 + (m[3] === "pm" ? 12 : 0);
    } else if (hour > 23) {
        return null;
    }
    return { hour: hour, minute: minute };
}

// The next time (unix ms) the local clock reads `time` after `now`: today,
// else tomorrow.
function nextAt(time, now) {
    const d = new Date(now);
    d.setHours(time.hour, time.minute, 0, 0);
    if (d.getTime() <= now)
        d.setDate(d.getDate() + 1);
    return d.getTime();
}

// "today" or "tomorrow" for a time `at` after `now`.
function dayWord(at, now) {
    return new Date(at).toDateString() === new Date(now).toDateString() ? "today" : "tomorrow";
}

// What a query asks for, if it starts with `timer` or `alarm`: null for
// anything else, else `{kind, ...}` with `seconds` (a timer) or `at` (an
// alarm, with the `time` of day it was read from), and `label` (or null); or `{kind, error}` when what follows
// does not read, and `{kind, empty: true}` for the bare word.
function parse(query, now) {
    const words = String(query ?? "").trim().split(/\s+/);
    const kind = (words[0] ?? "").toLowerCase();
    if (kind !== "timer" && kind !== "alarm")
        return null;
    const rest = words.slice(1).filter(w => w !== "");
    if (rest.length === 0)
        return { kind: kind, empty: true };
    if (kind === "timer") {
        const seconds = parseDuration(rest[0]);
        if (seconds === null)
            return { kind: kind, error: "Not a duration: try timer 10m tea, timer 1h30m or timer 90s (a week at most)" };
        return { kind: kind, seconds: seconds, label: rest.slice(1).join(" ") || null };
    }
    // "7:30 pm": am or pm may come as a word of its own.
    let taken = 1;
    let time = parseTime(rest[0]);
    if (rest.length > 1 && /^(am|pm)$/i.test(rest[1])) {
        const both = parseTime(rest[0] + rest[1]);
        if (both !== null) {
            time = both;
            taken = 2;
        }
    }
    if (time === null)
        return { kind: kind, error: "Not a time: try alarm 7:30, alarm 19:30 or alarm 7pm" };
    return { kind: kind, time: time, at: nextAt(time, now), label: rest.slice(taken).join(" ") || null };
}

// Seconds in words: "10 min", "1 h 30 min", "1 min 30 s", "45 s", "2 h".
// Seconds are left out from an hour up.
function spanWords(seconds) {
    const s = Math.max(0, Math.round(seconds));
    const h = Math.floor(s / 3600), m = Math.floor(s % 3600 / 60), r = s % 60;
    const parts = [];
    if (h > 0)
        parts.push(h + " h");
    if (m > 0)
        parts.push(m + " min");
    if (r > 0 && h === 0)
        parts.push(r + " s");
    return parts.length > 0 ? parts.join(" ") : "0 s";
}

// Time left, for the tile: "9:41" under an hour (and "0:00" once due),
// else "1 h 42 min".
function countdown(ms) {
    const s = Math.max(0, Math.ceil(ms / 1000));
    if (s < 3600)
        return Math.floor(s / 60) + ":" + String(s % 60).padStart(2, "0");
    return spanWords(Math.ceil(s / 60) * 60);
}

// Time left in words, for lists: "9 min left", "less than a minute left".
function leftWords(ms) {
    if (ms < 60000)
        return "less than a minute left";
    return spanWords(Math.ceil(ms / 60000) * 60) + " left";
}

// A running timer's name: its label, else "10 min timer", or "Alarm".
function name(t) {
    if (t.label)
        return t.label;
    if (t.kind === "alarm")
        return "Alarm";
    return spanWords(t.seconds ?? 0) + " timer";
}

// The palette's row for what the query asks (`parse`), first in the list:
// what Enter does, with a `timerCall` (method and params) for strata-core,
// or a `timerHint` to say when it does not read. `clock(ms)` says a time
// of day. [] for a query that is neither.
function head(query, now, clock) {
    const p = parse(query, now);
    if (p === null)
        return [];
    const glyph = p.kind === "alarm" ? "◶" : "◷";
    if (p.empty || p.error) {
        const hint = p.error ?? (p.kind === "timer" ? "Type a duration: timer 10m tea" : "Type a time: alarm 7:30");
        return [{
                kind: "action",
                key: "timer-hint",
                glyph: glyph,
                label: p.kind === "timer" ? "Start a timer…" : "Set an alarm…",
                hint: p.error ? "not understood" : "",
                timerHint: hint
            }];
    }
    if (p.kind === "timer") {
        const params = { seconds: p.seconds };
        if (p.label)
            params.label = p.label;
        return [{
                kind: "action",
                key: "timer-start",
                glyph: glyph,
                label: "Start a " + spanWords(p.seconds) + " timer" + (p.label ? ": " + p.label : ""),
                hint: "rings at " + clock(now + p.seconds * 1000),
                timerCall: { method: "timer.start", params: params }
            }];
    }
    const params = { at: p.at };
    if (p.label)
        params.label = p.label;
    // `at` again on Enter (callParams): typed at 07:29:50 and chosen after
    // 07:30, it is tomorrow's.
    return [{
            kind: "action",
            key: "timer-start",
            glyph: glyph,
            label: "Set an alarm for " + clock(p.at) + " " + dayWord(p.at, now) + (p.label ? ": " + p.label : ""),
            hint: "in " + spanWords(Math.ceil((p.at - now) / 60000) * 60),
            timerCall: { method: "timer.start", params: params, time: p.time }
        }];
}

// The params to send for a row's `timerCall` at `now`: an alarm's `at` is
// worked out again from its time of day, so it is never in the past.
function callParams(call, now) {
    if (!call.time)
        return call.params;
    return Object.assign({}, call.params, { at: nextAt(call.time, now) });
}

// A "Cancel" entry for each running timer (the `timers` part), soonest
// first, ranked with the rest: "timer" or "alarm" finds them.
function running(timers, now, clock) {
    return (timers ?? []).map(t => ({
                kind: "action",
                key: "timer-cancel:" + t.id,
                glyph: t.kind === "alarm" ? "◶" : "◷",
                label: "Cancel " + (t.kind === "alarm" ? "alarm" : "timer") + ": " + name(t),
                extra: "timer alarm countdown cancel stop " + (t.label ?? ""),
                hint: leftWords(t.until - now) + " · " + clock(t.until),
                timerCall: { method: "timer.cancel", params: { id: t.id } }
            }));
}

// The overlay's Timers tile: the soonest timer's countdown. Null with
// none running (the tile drops out).
function tile(timers, now, clock) {
    const list = timers ?? [];
    if (list.length === 0)
        return null;
    const t = list[0];
    return {
        eyebrow: list.length === 1 ? (t.kind === "alarm" ? "Alarm" : "Timer") : "Timers · " + list.length,
        value: countdown(t.until - now),
        detail: name(t) + " · rings at " + clock(t.until)
    };
}

// The tile's list: every running timer, soonest first; a click cancels.
function listRows(timers, now, clock) {
    return (timers ?? []).map(t => ({
                key: String(t.id),
                id: t.id,
                glyph: "clock",
                name: name(t),
                meta: leftWords(t.until - now) + " · " + clock(t.until),
                hoverMeta: "cancel"
            }));
}
