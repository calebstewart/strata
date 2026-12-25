// The desktop widgets' rules (shell/desktop/desktop.js); run by
// nix/tests/desktop.nix.
import QtQuick
import QtTest
import "../desktop/desktop.js" as Desktop
import "../desktop/weather.js" as Weather

TestCase {
    name: "Desktop"

    function test_empty() {
        compare(Desktop.empty([], null), true);
        compare(Desktop.empty(["0xabc"], null), false);
        // The shown scratch terminal does not count, whichever prefix.
        compare(Desktop.empty(["abc"], { shown: true, address: "0xabc" }), true);
        compare(Desktop.empty(["0xabc"], { shown: true, address: "abc" }), true);
        compare(Desktop.empty(["abc", "def"], { shown: true, address: "0xabc" }), false);
        // A hidden one is not on the workspace at all.
        compare(Desktop.empty(["abc"], { shown: false }), false);
    }

    function test_special() {
        // This monitor's event opens or closes its special workspace.
        compare(Desktop.special(["special:comms", "eDP-1"], "eDP-1", ""), "special:comms");
        compare(Desktop.special(["", "eDP-1"], "eDP-1", "special:comms"), "");
        // Another monitor's leaves this one's as it was.
        compare(Desktop.special(["special:research", "DP-2"], "eDP-1", "special:comms"), "special:comms");
        compare(Desktop.special(null, "eDP-1", "special:comms"), "special:comms");
    }

    function test_shown() {
        const all = { weather: true, agenda: true, projects: true, media: true };
        compare(Desktop.shown(["clock", "weather", "agenda", "agents", "projects", "system", "media"], all), ["clock", "weather", "agenda", "agents", "projects", "system", "media"]);
        // No location, no weather.
        compare(Desktop.shown(["clock", "weather"], { weather: false }), ["clock"]);
        // Nothing to show drops out; the rest keep their order.
        compare(Desktop.shown(["media", "clock", "agenda", "projects"], { agenda: false, projects: false, media: true }), ["media", "clock"]);
        // Unknown names and repeats are skipped.
        compare(Desktop.shown(["rain", "clock", "clock"], all), ["clock"]);
        compare(Desktop.shown(null, all), []);
        // Issues drop out where they have nothing (Home, no GitHub).
        compare(Desktop.shown(["clock", "issues"], { issues: false }), ["clock"]);
        compare(Desktop.shown(["clock", "issues"], { issues: true }), ["clock", "issues"]);
    }

    // compare() flattens nested lists, so columns are compared as JSON.
    function cols(heights, available, gap) {
        return JSON.stringify(Desktop.columns(heights, available, gap));
    }

    function test_columns() {
        // The taller column as short as can be; each a run of the list.
        compare(cols([100, 100, 100, 100], 1000, 10), JSON.stringify([[0, 1], [2, 3]]));
        compare(cols([300, 50, 50, 50, 50, 50], 1000, 10), JSON.stringify([[0], [1, 2, 3, 4, 5]]));
        // A tie leaves the left column the taller.
        compare(cols([100, 100, 100], 1000, 10), JSON.stringify([[0, 1], [2]]));
        compare(cols([100], 1000, 10), JSON.stringify([[0], []]));
        compare(cols([], 1000, 10), JSON.stringify([[], []]));
        // What does not fit drops from the end of the list.
        compare(cols([400, 400, 400, 400, 400], 900, 10), JSON.stringify([[0, 1], [2, 3]]));
        compare(cols([2000, 10], 900, 10), JSON.stringify([[], []]));
    }

    function test_tick() {
        compare(Desktop.untilNextMinute(120000), 60000);
        compare(Desktop.untilNextMinute(125500), 54500);
    }

    function test_projects() {
        const projects = [
            { id: 0, name: "Home", home: true, open: true, color: null, lastOpenedAt: 9 },
            { id: 1, name: "strata", open: true, color: 0, lastOpenedAt: 5 },
            { id: 2, name: "blog", open: false, color: null, lastOpenedAt: 8 },
            { id: 3, name: "stewos", open: true, color: 1, lastOpenedAt: 7 },
            { id: 4, name: "old", open: false, color: null, lastOpenedAt: null }
        ];
        const agents = [
            { projectId: 1 },
            { projectId: 1 },
            { projectId: 1, intake: true },
            { projectId: 3, ended: true }
        ];
        const rows = Desktop.projectRows(projects, agents, { "1": 4320, "3": 1500 }, 3);
        compare(rows.map(r => r.name), ["stewos", "strata", "blog"]);
        compare(rows.map(r => r.detail), ["25m", "2 agents · 1h 12m", "closed"]);
        // A closed project shows no colour.
        compare(rows.map(r => r.color), [1, 0, null]);
        // GitHub's counts follow, each left out at zero.
        const counted = Desktop.projectRows(projects, agents, { "1": 4320 }, 3, { "1": { issues: 24, pulls: 1 }, "3": { issues: 0, pulls: 2 }, "2": { issues: 1, pulls: 0 } });
        compare(counted.map(r => r.detail), ["2 PRs", "2 agents · 1h 12m · 24 issues · 1 PR", "closed · 1 issue"]);
        compare(Desktop.countedIds(counted), [3, 1, 2]);
    }

    function test_github() {
        compare(Desktop.checkWord("passing"), "checks passing");
        compare(Desktop.checkWord("failing"), "checks failing");
        compare(Desktop.checkWord("running"), "checks running");
        compare(Desktop.checkWord("none"), "no checks");
        compare(Desktop.checkRole("running"), "warn");
        compare(Desktop.checkRole("none"), "");
        // No GitHub here at all: the card drops out; else it says why.
        verify(Desktop.githubAbsent("no_origin"));
        verify(Desktop.githubAbsent("no_token"));
        verify(!Desktop.githubAbsent("unreachable"));
        compare(Desktop.githubError({ reason: "rate_limited", until: 0 }, ms => "15:04"), "GitHub's rate limit is used up until 15:04.");
        compare(Desktop.githubError({ reason: "unreachable" }, ms => ""), "Can't reach GitHub.");
        // The heading's note: the repository, or the list's age.
        compare(Desktop.freshness({ repo: "o/r", stale: null }, 0), "o/r");
        compare(Desktop.freshness({ repo: "o/r", fetchedAt: 0, stale: { reason: "unreachable" } }, 12 * 60000), "from 12m ago");
        compare(Desktop.freshness(null, 0), "");
        // Past strata-core's 5-minute cache, so every ask reads GitHub.
        verify(Desktop.refreshMs > 5 * 60 * 1000);
    }

    // ---- The weather card's rules (shell/desktop/weather.js, #406) ----

    readonly property double hour: 3600000

    function test_weather_glyphs() {
        compare(Weather.glyph(0, true), "sun");
        compare(Weather.glyph(1, false), "moon");
        compare(Weather.glyph(2, true), "partly");
        compare(Weather.glyph(2, false), "partly-night");
        compare(Weather.glyph(3, true), "cloud");
        compare(Weather.glyph(48, true), "fog");
        compare(Weather.glyph(53, true), "rain");
        compare(Weather.glyph(81, true), "rain");
        compare(Weather.glyph(73, true), "snow");
        compare(Weather.glyph(86, true), "snow");
        compare(Weather.glyph(95, true), "storm");
        compare(Weather.glyph(undefined, true), "cloud");
        compare(Weather.condition(2), "Partly cloudy");
        compare(Weather.condition(42), "");
    }

    function test_weather_stale() {
        compare(Weather.stale({ at: 0 }, 2 * hour), false);
        compare(Weather.stale({ at: 0 }, 2 * hour + 1), true);
        compare(Weather.stale({ at: null }, 10 * hour), false);
        compare(Weather.stale(null, 10 * hour), false);
    }

    function test_weather_hours() {
        const part = { hours: [0, 1, 2, 3, 4, 5, 6, 7].map(i => ({ at: i * hour, temp: i, code: 3 })) };
        // From the hour now is in.
        compare(Weather.hours(part, 1.5 * hour, 6).map(h => h.temp), [1, 2, 3, 4, 5, 6]);
        compare(Weather.hours(part, 6 * hour, 6).map(h => h.temp), [6, 7]);
        compare(Weather.hours(null, 0, 6), []);
    }

    function test_weather_rain_line() {
        const time = ms => "T" + ms / hour;
        const sameDay = (a, b) => Math.floor(a / (24 * hour)) === Math.floor(b / (24 * hour));
        const part = { rainFrom: 14 * hour, hours: [{ at: 14 * hour, code: 61 }] };
        compare(Weather.rainLine(part, 9 * hour, time, sameDay), "Rain from T14");
        compare(Weather.rainLine(part, 14.5 * hour, time, sameDay), "Raining now");
        compare(Weather.rainLine({ rainFrom: 27 * hour, hours: [{ at: 27 * hour, code: 73 }] }, 20 * hour, time, sameDay), "Snow from T27 tomorrow");
        compare(Weather.rainLine({ rainFrom: null, hours: [] }, 0, time, sameDay), "");
        compare(Weather.degrees(4.6), "5°");
        compare(Weather.degrees(-0.4), "0°");
        compare(Weather.degrees(null), "--");
    }
}
