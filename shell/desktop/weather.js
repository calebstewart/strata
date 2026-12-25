// The weather card's rules (#406), as plain functions so
// nix/tests/desktop.qml can check them without a compositor: a WMO weather
// code in words and as a glyph, whether a reading is out of date, the
// hours to show and the rain line. The `weather` part is strata-core's
// (docs/protocol.md); times are unix milliseconds.
.pragma library

// A reading this old (ms) is shown with its age: "as of 07:10 · offline".
var staleAfter = 2 * 60 * 60 * 1000;
var hourMs = 60 * 60 * 1000;

// The code in words, as `strata weather` says them (capitalised here).
function condition(code) {
    switch (code) {
    case 0: return "Clear";
    case 1: return "Mainly clear";
    case 2: return "Partly cloudy";
    case 3: return "Overcast";
    case 45: case 48: return "Fog";
    case 51: case 53: case 55: return "Drizzle";
    case 56: case 57: return "Freezing drizzle";
    case 61: return "Light rain";
    case 63: return "Rain";
    case 65: return "Heavy rain";
    case 66: case 67: return "Freezing rain";
    case 71: return "Light snow";
    case 73: return "Snow";
    case 75: return "Heavy snow";
    case 77: return "Snow grains";
    case 80: case 81: case 82: return "Showers";
    case 85: case 86: return "Snow showers";
    case 95: return "Thunderstorm";
    case 96: case 99: return "Thunderstorm with hail";
    default: return "";
    }
}

// The Glyph name for a code, by day or night.
function glyph(code, isDay) {
    if (code === 0 || code === 1)
        return isDay ? "sun" : "moon";
    if (code === 2)
        return isDay ? "partly" : "partly-night";
    if (code === 3)
        return "cloud";
    if (code === 45 || code === 48)
        return "fog";
    if ((code >= 71 && code <= 77) || code === 85 || code === 86)
        return "snow";
    if (code >= 95)
        return "storm";
    if (code >= 51 && code <= 82)
        return "rain";
    return "cloud";
}

// Whether a code is snow, for the rain line's word.
function snowy(code) {
    return (code >= 71 && code <= 77) || code === 85 || code === 86;
}

// Whether the part's reading is over `staleAfter` old at `now`.
function stale(part, now) {
    return typeof part?.at === "number" && now - part.at > staleAfter;
}

// The next `count` hours, from the one `now` is in (strata-core drops the
// past ones each minute; this drops them between).
function hours(part, now, count) {
    return (part?.hours ?? []).filter(h => h.at + hourMs > now).slice(0, count);
}

// The rain line, or "" with no rain in the next 12 hours: "Raining now",
// "Rain from 14:00", "Snow from 06:00 tomorrow". `time(ms)` formats a time
// of day; `sameDay(a, b)` says whether two times fall on one local day.
function rainLine(part, now, time, sameDay) {
    const from = part?.rainFrom;
    if (typeof from !== "number")
        return "";
    const hour = (part.hours ?? []).find(h => h.at === from);
    const word = hour && snowy(hour.code) ? "Snow" : "Rain";
    if (from <= now)
        return word === "Snow" ? "Snowing now" : "Raining now";
    return word + " from " + time(from) + (sameDay(from, now) ? "" : " tomorrow");
}

// A temperature as shown: whole degrees.
function degrees(t) {
    return typeof t === "number" ? Math.round(t) + "°" : "--";
}
