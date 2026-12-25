// The desktop widgets' rules (shell/desktop/desktop.js); run by
// nix/tests/desktop.nix.
import QtQuick
import QtTest
import "../desktop/desktop.js" as Desktop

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
        const all = { agenda: true, projects: true, media: true };
        compare(Desktop.shown(["clock", "agenda", "agents", "projects", "system", "media"], all), ["clock", "agenda", "agents", "projects", "system", "media"]);
        // Nothing to show drops out; the rest keep their order.
        compare(Desktop.shown(["media", "clock", "agenda", "projects"], { agenda: false, projects: false, media: true }), ["media", "clock"]);
        // Unknown names and repeats are skipped.
        compare(Desktop.shown(["weather", "clock", "clock"], all), ["clock"]);
        compare(Desktop.shown(null, all), []);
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
    }
}
