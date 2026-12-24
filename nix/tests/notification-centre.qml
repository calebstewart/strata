// The notification centre's list (shell/notifications/centre.js); run by
// nix/tests/notification-centre.nix. The notifications are synthetic.
import QtQuick
import QtTest
import "../notifications/centre.js" as Centre

TestCase {
    name: "NotificationCentre"

    // Newest first, as the history is.
    function note(id, app, time, urgency) {
        return { id: id, app: app, summary: "n" + id, time: time, urgency: urgency ?? "normal", read: false };
    }

    readonly property var history: [
        note(9, "Signal", 900),
        note(8, "strata", 800),
        note(7, "Signal", 700),
        note(6, "Firefox", 600),
        note(5, "Signal", 500),
        note(4, "Signal", 400),
        note(3, "Signal", 300),
        note(2, "battery", 200, "critical"),
        note(1, "strata", 100)
    ]

    function keys(rows) {
        return rows.map(r => r.key);
    }

    function test_groups_critical_first_then_by_newest() {
        const g = Centre.groups(history);
        compare(g.map(x => x.app), ["battery", "Signal", "strata", "Firefox"]);
        verify(g[0].critical);
        compare(g[1].items.map(n => n.id), [9, 7, 5, 4, 3]);
        compare(g[1].newest, 900);
    }

    function test_each_group_shows_its_newest_three() {
        const rows = Centre.rows(Centre.groups(history), [], {}, {}, 3);
        compare(keys(rows), ["h:app:battery", "n:2", "h:app:Signal", "n:9", "n:7", "n:5", "f:app:Signal", "h:app:strata", "n:8", "n:1", "h:app:Firefox", "n:6"]);
        const fold = rows.find(r => r.kind === "fold");
        compare(fold.hidden, 2);
        compare(rows.find(r => r.key === "h:app:Signal").count, 5);
    }

    function test_expanding_and_folding() {
        const g = Centre.groups(history);
        let rows = Centre.rows(g, [], { "app:Signal": true }, {}, 3);
        compare(rows.filter(r => r.app === "Signal").map(r => r.key), ["h:app:Signal", "n:9", "n:7", "n:5", "n:4", "n:3"]);
        rows = Centre.rows(g, [], {}, { "app:Signal": true }, 3);
        compare(rows.filter(r => r.app === "Signal").map(r => r.key), ["h:app:Signal"]);
        verify(rows.find(r => r.key === "h:app:Signal").folded);
    }

    // Agents are grouped by project (the daemon's `group`), whatever app
    // they were sent as, and named after the project as it is now.
    function test_agents_group_by_project() {
        const agent = (id, app, project, name, time) => ({
                    id: id,
                    app: app,
                    source: "agent",
                    project: project,
                    group: "agent:" + (project ?? ""),
                    groupName: name,
                    time: time,
                    urgency: "normal"
                });
        const g = Centre.groups([
            agent(4, "notes agents", "2", "notes", 400),
            agent(3, "strata agents", "1", "strata", 300),
            agent(2, "Agents", null, "Agents", 200),
            agent(1, "Claude Code", "1", "strata", 100),
            note(0, "notes agents", 50)
        ]);
        compare(g.map(x => x.group), ["agent:2", "agent:1", "agent:", "app:notes agents"]);
        compare(g.map(x => x.name), ["notes", "strata", "Agents", "notes agents"]);
        compare(g[1].items.map(n => n.id), [3, 1]);
        const rows = Centre.rows(g, [], {}, { "agent:1": true }, 3);
        verify(rows.find(r => r.key === "h:agent:1").folded);
        compare(rows.find(r => r.key === "h:agent:1").name, "strata");
    }

    function test_transient_toasts_come_first_and_stay_open() {
        const live = [{ id: 40, app: "volume", summary: "50%", timeoutMs: 1500, transient: true }];
        const rows = Centre.rows(Centre.groups(history.slice(0, 1)), live, {}, {}, 3);
        compare(keys(rows), ["l", "t:40", "h:app:Signal", "n:9"]);
        verify(rows[0].live);
        verify(rows[1].n.open);
        compare(rows[1].n.timeoutMs, undefined);
    }

    function test_only_notifications_and_folds_are_selectable() {
        const rows = Centre.rows(Centre.groups(history), [], {}, {}, 3);
        // 7 notifications shown, and Signal's "+2 older".
        compare(rows.filter(r => Centre.selectable(r)).length, 8);
        verify(!Centre.selectable(rows[0]));
    }

    function test_empty() {
        compare(Centre.rows(Centre.groups([]), [], {}, {}, 3), []);
    }

    function test_focus_time_left() {
        compare(Centre.focusLeft(100 + 42 * 60000, 100), "42 min");
        compare(Centre.focusLeft(100 + 65 * 60000 - 1, 100), "1 h 5 min");
        compare(Centre.focusLeft(100 + 2 * 3600000, 100), "2 h");
        compare(Centre.focusLeft(100 + 59000, 100), "<1 min");
        const notes = { focus: ["2", "5"], focusUntil: { "2": 1234 } };
        compare(Centre.focusUntil(notes, 2), 1234);
        compare(Centre.focusUntil(notes, 5), null);
        compare(Centre.focusUntil(null, 2), null);
    }

    function test_app_rules() {
        const rules = [{ app: "Spotify", rule: "mute", config: true }, { app: "Slack", rule: "noToasts", config: false }];
        compare(Centre.ruleOf(rules, "spotify").rule, "mute");
        compare(Centre.ruleOf(rules, "SLACK").config, false);
        compare(Centre.ruleOf(rules, "Firefox"), null);
        compare(Centre.ruleOf(undefined, "Firefox"), null);
        // m: none, silent, no toasts, muted, none.
        compare(Centre.nextRule(null), "silent");
        compare(Centre.nextRule("silent"), "noToasts");
        compare(Centre.nextRule("noToasts"), "mute");
        compare(Centre.nextRule("mute"), null);
        compare(Centre.ruleLabel("mute"), "muted");
        compare(Centre.ruleLabel("noToasts"), "no toasts");
        compare(Centre.ruleLabel("silent"), "silent");
        verify(Centre.ruleNotice("Spotify", "silent").includes("no sound"));
        verify(Centre.ruleNotice("Spotify", null).endsWith("m again: silent"));
        compare(Centre.ruleLabel(undefined), "");
        verify(Centre.ruleNotice("Spotify", "mute").startsWith("Spotify muted"));
    }
}
