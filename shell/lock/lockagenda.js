// The lock screen's agenda (#377): what strata-core's `calendar.lock` sent,
// checked, and the rows LockAgenda.qml draws from it. Pure, for Agenda.qml,
// LockAgenda.qml and nix/tests/lock-agenda.qml.
//
// strata-core has already cut the events down to the level
// (`programs.strata.lock.agenda.show`): at "busy" there is no title to drop.
// clean() drops one all the same, so a daemon configured otherwise cannot
// put a title on a lock set to "busy".
.pragma library

// The most events shown (strata-core's calendar::LOCK_EVENTS).
const MAX_EVENTS = 3;
// The longest string kept (strata-core's titles are capped there too).
const MAX_TEXT = 200;

// `calendar.lock`'s result, checked: a list of
//   { day: "today" | "tomorrow", allDay, start, end, color, text }
// where `text` is the title at "titles" and the calendar's name at "busy".
// null for a reply of the wrong shape: show nothing rather than something
// wrong.
function clean(result, level) {
    if (level !== "busy" && level !== "titles")
        return null;
    if (typeof result !== "object" || result === null || !Array.isArray(result.events))
        return null;
    const out = [];
    for (const e of result.events.slice(0, MAX_EVENTS)) {
        if (typeof e !== "object" || e === null)
            return null;
        if (e.day !== "today" && e.day !== "tomorrow")
            return null;
        const allDay = e.allDay === true;
        if (!allDay && !(Number.isSafeInteger(e.start) && Number.isSafeInteger(e.end)))
            return null;
        const raw = level === "titles" ? e.title : e.calendar;
        if (typeof raw !== "string")
            return null;
        // Busy shows no all-day events (strata-core leaves them out).
        if (allDay && level !== "titles")
            continue;
        out.push({
            day: e.day,
            allDay: allDay,
            start: allDay ? 0 : e.start,
            end: allDay ? 0 : e.end,
            color: Number.isInteger(e.color) && e.color >= 0 && e.color < 1000 ? e.color : 0,
            // One line: a title from a feed can hold line breaks.
            text: raw.replace(/\s+/g, " ").trim().slice(0, MAX_TEXT)
        });
    }
    return out;
}

// How long an ongoing event has left: "18m", "1h 5m", "2h" (as the
// shade's agenda.js).
function left(ms) {
    const mins = Math.max(1, Math.ceil(ms / 60000));
    if (mins < 60)
        return mins + "m";
    const h = Math.floor(mins / 60), m = mins % 60;
    return m === 0 ? h + "h" : h + "h " + m + "m";
}

// The rows for clean()'s events at `now`:
//   { kind: "head", label }                        Tomorrow
//   { kind: "event", time, text, color, now, left }
// Events that ended since strata-core sent them are dropped.
function rows(events, now, level, formatTime) {
    const out = [];
    let head = false;
    for (const e of events ?? []) {
        if (!e.allDay && (e.end > e.start ? e.end <= now : e.start < now))
            continue;
        if (e.day === "tomorrow" && !head) {
            out.push({ kind: "head", label: "Tomorrow" });
            head = true;
        }
        const ongoing = !e.allDay && e.start <= now && now < e.end;
        let time;
        if (e.allDay)
            time = "all day";
        else if (ongoing)
            time = "→" + formatTime(e.end);
        else if (level === "busy")
            time = formatTime(e.start) + "–" + formatTime(e.end);
        else
            time = formatTime(e.start);
        out.push({
            kind: "event",
            time: time,
            text: level === "busy" ? "busy · " + e.text : e.text,
            color: e.color,
            now: ongoing,
            left: ongoing ? left(e.end - now) : ""
        });
    }
    return out;
}
