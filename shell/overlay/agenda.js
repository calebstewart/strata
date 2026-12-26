// The agenda under the overlay's clock (#261): which rows the `calendar`
// part (strata-core's calendar/) makes, in the room there is. Pure, for
// Agenda.qml and nix/tests/agenda.qml.
//
// A row is one of:
//   { kind: "head", label }                       Today / Tomorrow
//   { kind: "event", time, title, color, now, left, ... }
//   { kind: "note", text }                        a text3 line
// An event row also carries what a click shows or opens (#376): `day`
// ("Today"), `range` ("13:00 – 13:45", "all day"), `calendar`, `location`,
// `description`, `meeting` and `url` (each "" when absent; links only when
// `safeLink` takes them), and `soon`: under way, or starting within
// SOON, when its Join chip shows without a hover.
// The agenda never asks for more room: past `maxRows`, the last row says
// how many more there are.
.pragma library

const HOUR = 3600 * 1000;
const SOON = 15 * 60 * 1000;
const MAX_LINK = 1024;

// Whether `url` may be opened: https, a plain host (no user or port), and
// nothing a feed could smuggle past a browser. strata-core checked it
// already (calendar/links.rs); this is the shell's own check.
function safeLink(url) {
    return typeof url === "string" && url.length <= MAX_LINK && /^https:\/\/[A-Za-z0-9.-]+([/?#]|$)/.test(url) && !/[\s"<>\\`]/.test(url);
}

// Whether an event still matters at `now`: all-day ones all day, timed
// ones until they end (one with no length, until it starts).
function upcoming(e, now) {
    if (e.allDay)
        return true;
    return e.end > e.start ? e.end > now : e.start >= now;
}

// How long an ongoing event has left: "18m", "1h 5m", "2h".
function left(ms) {
    const mins = Math.max(1, Math.ceil(ms / 60000));
    if (mins < 60)
        return mins + "m";
    const h = Math.floor(mins / 60), m = mins % 60;
    return m === 0 ? h + "h" : h + "h " + m + "m";
}

function eventRow(e, now, formatTime, day) {
    const ongoing = !e.allDay && e.start <= now && now < e.end;
    let time;
    if (e.allDay)
        time = "all day";
    else if (e.continues)
        time = "→" + formatTime(e.end);
    else
        time = formatTime(e.start);
    const range = e.allDay ? "all day" : e.end > e.start ? formatTime(e.start) + " – " + formatTime(e.end) : formatTime(e.start);
    return {
        kind: "event",
        time: time,
        title: e.title,
        color: e.color,
        now: ongoing,
        left: ongoing ? left(e.end - now) : "",
        day: day,
        range: range,
        calendar: e.calendar ?? "",
        location: e.location ?? "",
        description: e.description ?? "",
        meeting: safeLink(e.meeting) ? e.meeting : "",
        url: safeLink(e.url) ? e.url : "",
        soon: ongoing || (!e.allDay && e.start > now && e.start - now <= SOON)
    };
}

// The one status line worth showing, most important first, or "".
function status(part, now) {
    if (part.keyringLocked)
        return "Calendar: keyring locked";
    const failing = (part.calendars ?? []).find(c => c.error);
    if (failing)
        return failing.name + ": " + failing.error;
    const fetched = (part.calendars ?? []).map(c => c.fetched).filter(f => typeof f === "number");
    if (fetched.length > 0) {
        const oldest = Math.min(...fetched);
        if (now - oldest > HOUR)
            return "updated " + Math.floor((now - oldest) / HOUR) + " h ago";
    }
    if (part.skipped > 0)
        return part.skipped === 1 ? "1 repeating event not shown" : part.skipped + " repeating events not shown";
    return "";
}

function plural(n, what) {
    return n + " " + what;
}

// The rows for `part` at `now` (ms), in at most `maxRows` rows.
// `formatTime(ms)` writes a time as the clock does.
function rows(part, now, maxRows, formatTime) {
    if (!part || !part.configured || maxRows < 1)
        return [];
    const days = part.days ?? [];
    const all = days.length > 0 ? days[0].events ?? [] : [];
    const today = all.filter(e => upcoming(e, now));
    const tomorrow = days.length > 1 ? days[1].events ?? [] : [];
    const note = status(part, now);
    const out = [];
    let room = maxRows - (note !== "" ? 1 : 0);

    // Today: its events, or a line saying there are none left.
    if (today.length === 0) {
        if (room > 0) {
            out.push({ kind: "note", text: all.length > 0 ? "Nothing else today" : "Nothing today" });
            room -= 1;
        }
    } else if (1 + today.length <= room) {
        out.push({ kind: "head", label: "Today" });
        for (const e of today)
            out.push(eventRow(e, now, formatTime, "Today"));
        room -= 1 + today.length;
    } else {
        // Not all of today fits: as many as do, then the count of the rest.
        const shown = Math.max(0, room - 2);
        if (shown > 0) {
            out.push({ kind: "head", label: "Today" });
            for (const e of today.slice(0, shown))
                out.push(eventRow(e, now, formatTime, "Today"));
        }
        if (room > 0) {
            const more = "+" + (today.length - shown) + " more today";
            out.push({ kind: "note", text: tomorrow.length > 0 ? more + " · " + plural(tomorrow.length, "tomorrow") : more });
        }
        room = 0;
    }

    // Tomorrow, in what is left.
    if (tomorrow.length > 0 && room > 0) {
        if (1 + tomorrow.length <= room) {
            out.push({ kind: "head", label: "Tomorrow" });
            for (const e of tomorrow)
                out.push(eventRow(e, now, formatTime, "Tomorrow"));
        } else if (room >= 3) {
            const shown = room - 2;
            out.push({ kind: "head", label: "Tomorrow" });
            for (const e of tomorrow.slice(0, shown))
                out.push(eventRow(e, now, formatTime, "Tomorrow"));
            out.push({ kind: "note", text: "+" + (tomorrow.length - shown) + " more tomorrow" });
        } else {
            out.push({ kind: "note", text: plural(tomorrow.length, "tomorrow") });
        }
    }

    if (note !== "")
        out.push({ kind: "note", text: note });
    return out;
}
