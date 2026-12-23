// Night light (#252) in words, for the shade's tile, the palette and the
// pill (osd/NightLightState.qml): what happens next and when.
//
// `part` is strata-core's `nightLight` part: { available, on, temperature,
// schedule: { from, to } | null, scheduled, held, next (unix ms) | null,
// nextIfToggled | null, error }.
.pragma library

// `theme` is Theme (or anything with its clockFormat and weekdayFormat).

// "at 06:48", "tomorrow at 06:48", or "Thu at 06:48" further out, from
// `now` (ms).
function when(at, now, theme) {
    const d = new Date(at);
    const time = Qt.formatTime(d, theme.clockFormat);
    const day = x => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
    const days = Math.round((day(d) - day(new Date(now))) / 86400000);
    if (days <= 0)
        return "at " + time;
    if (days === 1)
        return "tomorrow at " + time;
    return Qt.formatDate(d, theme.weekdayFormat) + " at " + time;
}

// What happens next: "off at 06:48" while on, "on tomorrow at 16:32"
// while off; "" without a schedule (or with its end out of sight).
function next(part, now, theme) {
    if (!part || typeof part.next !== "number")
        return "";
    return (part.on ? "off " : "on ") + when(part.next, now, theme);
}

// What turning it the other way does, for the palette: "back on tomorrow
// at 16:32" after turning it off, "off tomorrow at 06:48" after turning it
// on; "" without a schedule.
function afterToggle(part, now, theme) {
    if (!part || typeof part.nextIfToggled !== "number")
        return "";
    return (part.on ? "back on " : "off ") + when(part.nextIfToggled, now, theme);
}

// The pill's word.
function word(on) {
    return on ? "Night light on" : "Night light off";
}
