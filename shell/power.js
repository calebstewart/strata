// Power (#244) in words: the battery's label in the status line's peek, and
// the charging pill's reading (osd/PowerState.qml).
//
// `b` is the battery as Battery.qml reads it: { percent, full, charging
// (UPower's charging or pending charge), chargingNow (charging alone),
// pluggedIn (the AC adapter online), timeToFull, timeToEmpty }. `power` is
// strata-core's `power` part, or null: { profiles: { active, ... } | null,
// charge: { enabled, end, once } | null }.
.pragma library

var PROFILE_NAMES = {
    "power-saver": "power saver",
    "balanced": "balanced",
    "performance": "performance"
};

// The profile as a title: "Power saver", "Balanced", "Performance".
function profileTitle(p) {
    const name = PROFILE_NAMES[p] || p;
    return name.charAt(0).toUpperCase() + name.slice(1);
}

// The profile's glyph, as the Power mode tile shows it.
function profileGlyph(p) {
    return p === "power-saver" ? "leaf" : p === "performance" ? "bolt" : "gauge";
}

function duration(secs) {
    const m = Math.round(secs / 60);
    return m < 60 ? m + " min" : Math.floor(m / 60) + "h " + (m % 60) + "m";
}

// Plugged in and not charging because the charge limit stopped it: the
// limit is on and the charge is at it or above it (a battery holds a point
// or two under its threshold; above it, as after turning the limit on at
// 97%, it may read as pending charge or even discharging).
function held(b, power) {
    const c = power && power.charge;
    return !!(c && c.enabled && !c.once && b.pluggedIn && !b.chargingNow && !b.full && b.percent >= c.end - 2);
}

// Held, and well above the limit (turned on with the battery fuller): it
// is not charging, but not at the limit either, until it runs down.
function aboveLimit(b, power) {
    return held(b, power) && b.percent > power.charge.end + 2;
}

// `78% · 5h 10m`, `8% · 14 min left`, `64% · full in 1h 5m`,
// `80% · held at limit`, `97% · above limit`,
// `91% · full in 25 min · to 100%`, and the profile
// at the end when it is not balanced: `78% · 5h 10m · power saver`.
function peekLabel(b, power) {
    const parts = [b.percent + "%"];
    const c = power && power.charge;
    if (b.full)
        parts.push("full");
    else if (held(b, power))
        parts.push(aboveLimit(b, power) ? "above limit" : "held at limit");
    else if (b.charging)
        parts.push(b.timeToFull > 0 ? "full in " + duration(b.timeToFull) : "charging");
    else if (b.timeToEmpty > 0)
        parts.push(duration(b.timeToEmpty) + (b.timeToEmpty < 3600 ? " left" : ""));
    if (c && c.once && b.charging && !b.full)
        parts.push("to 100%");
    const active = power && power.profiles ? power.profiles.active : "";
    if (active && active !== "balanced")
        parts.push(PROFILE_NAMES[active] || active);
    return parts.join(" · ");
}
