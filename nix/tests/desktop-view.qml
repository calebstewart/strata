// The desktop widgets (shell/desktop/DesktopWidgets.qml) for synthetic
// parts; run by nix/tests/desktop-view.nix.
import QtQuick
import QtTest
import ".."
import "../desktop"

Item {
    id: view

    width: 1500
    height: 960

    readonly property double noon: new Date(2026, 11, 25, 12, 0).getTime()

    QtObject {
        id: media

        property var players: [{ name: "org.mpris.MediaPlayer2.chromium", identity: "Chromium", playing: true, stopped: false, title: "Holocene", artist: "Bon Iver", album: "", artUrl: "", canPrevious: true, canNext: true, canToggle: true, canRaise: false }]
        function previous(name) {}
        function next(name) {}
        function toggle(name) {}
        function raise(name) {}
        function dismiss(name) {}
    }

    SysmonWatch {
        id: sysmon
    }

    DesktopWidgets {
        id: widgets

        sysmon: sysmon

        anchors.fill: parent
        names: ["clock", "agenda", "agents", "projects", "system", "media"]
        media: media
        project: null
    }

    TestCase {
        name: "DesktopView"
        when: windowShown

        function init() {
            StrataState.calls = [];
            StrataState.holding = [];
            StrataState.held = [];
            StrataState.replies = { "sysmon.watch": { watch: 7 } };
            StrataState.parts = {
                calendar: {
                    configured: true,
                    days: [{ date: "2026-12-25", events: [{ title: "Standup", allDay: false, continues: false, start: view.noon + 3600000, end: view.noon + 5400000, calendar: "Work", color: 0 }] }, { date: "2026-12-26", events: [] }],
                    calendars: [{ id: "c1", name: "Work", color: 0, fetched: view.noon, error: null }],
                    skipped: 0,
                    keyringLocked: false
                },
                agents: [{ id: "a1", project: "1", projectId: 1, projectName: "strata", state: "needs_permission", title: "Fix the test", detail: "Bash: cargo test", hosted: true }, { id: "a2", project: "3", projectId: 3, projectName: "stewos", state: "running", title: "Docs", detail: "", hosted: false }],
                projects: [{ id: 0, name: "Home", home: true, open: true, color: null }, { id: 1, name: "strata", open: true, color: 0, lastOpenedAt: 5 }, { id: 3, name: "stewos", open: true, color: 1, lastOpenedAt: 4 }],
                projectTime: { day: "2026-12-25", seconds: { "1": 4320 } }
            };
            widgets.names = ["clock", "agenda", "agents", "projects", "system", "media"];
            widgets.project = null;
            view.height = 960;
        }

        // The loaded cards, by widget name.
        function slots() {
            const out = {};
            for (const c of widgets.children)
                if (c.key !== undefined && c.item)
                    out[c.key] = c;
            return out;
        }

        function settle() {
            tryVerify(() => Object.keys(widgets.places).length > 0);
            wait(0);
        }

        // What is wrong with the columns, or "": two columns at the edges,
        // each a run of the list, none overlapping, all inside the screen.
        function problems() {
            const s = slots();
            const right = widgets.width - widgets.columnWidth;
            let prev = null;
            let column = 0;
            for (const name of widgets.shownNames) {
                const c = s[name];
                if (!c || !c.visible)
                    return name + " not shown";
                if (c.x !== 0 && c.x !== right)
                    return name + " at x " + c.x;
                if (c.x === right)
                    column = 1;
                if (c.x !== (column === 0 ? 0 : right))
                    return name + " out of its run";
                if (prev && prev.x === c.x) {
                    if (c.y < prev.y + prev.height)
                        return name + " overlaps " + prev.key;
                } else if (c.y !== 0) {
                    return name + " does not head its column";
                }
                if (c.y + c.height > widgets.height)
                    return name + " runs off the screen";
                prev = c;
            }
            return "";
        }

        function test_columns() {
            settle();
            compare(Object.keys(slots()).sort(), ["agenda", "agents", "clock", "media", "projects", "system"]);
            tryVerify(() => problems() === "", 1000, problems());
            verify(widgets.columnWidth <= widgets.width / 3);
            // Both columns are used.
            verify(widgets.shownNames.some(n => slots()[n].x > 0));
        }

        function test_grows() {
            settle();
            tryVerify(() => problems() === "");
            // More agents make the Agents card taller; the columns follow.
            const agents = [];
            for (let i = 0; i < 6; i++)
                agents.push({ id: "b" + i, project: "1", projectId: 1, projectName: "strata", state: "running", title: "Task " + i, detail: "", hosted: false });
            const before = slots().agents.height;
            StrataState.parts = Object.assign({}, StrataState.parts, { agents: agents });
            tryVerify(() => slots().agents.height > before);
            tryVerify(() => problems() === "", 1000, problems());
        }

        function test_project() {
            widgets.project = { id: 1, name: "strata" };
            settle();
            const s = slots();
            verify(!("projects" in s), "Projects is Home's");
            // Only that project's agents, under its name.
            compare(s.agents.item.count, 1);
            widgets.project = null;
            settle();
            compare(slots().agents.item.count, 2);
        }

        function test_drops_from_the_end() {
            view.height = 300;
            settle();
            const s = slots();
            verify(s.clock.visible, "the clock leads");
            verify(!s.media.visible, "the last widget drops first");
        }

        function test_no_calendar_no_player() {
            StrataState.parts = Object.assign({}, StrataState.parts, { calendar: { configured: false, days: [] } });
            const players = media.players;
            media.players = [];
            settle();
            const s = slots();
            verify(!("agenda" in s));
            verify(!("media" in s));
            media.players = players;
        }

        function test_cards_stay() {
            settle();
            const clock = slots().clock.item;
            const system = slots().system.item;
            // A part update that changes nothing shown keeps every card.
            StrataState.parts = Object.assign({}, StrataState.parts, { calendar: Object.assign({}, StrataState.parts.calendar) });
            wait(0);
            verify(slots().clock.item === clock);
            verify(slots().system.item === system);
        }

        function test_system_watch() {
            widgets.names = ["clock"];
            settle();
            tryCompare(sysmon, "users", 0);
            StrataState.calls = [];
            widgets.names = ["clock", "system"];
            tryVerify(() => slots().system !== undefined);
            compare(sysmon.users, 1);
            verify(StrataState.calls.some(c => c.method === "sysmon.watch"));
            compare(sysmon.watch, 7);
            const card = slots().system.item;
            // Another watch's sample is not this one's.
            StrataState.event("sysmon.sample", { watch: 3, cpu: { total: 0.9 }, memory: { total: 4, used: 4 } });
            compare(card.cpu, null);
            StrataState.event("sysmon.sample", { watch: 7, cpu: { total: 0.25 }, memory: { total: 32 * 1073741824, used: 8 * 1073741824 } });
            compare(card.cpu.total, 0.25);
            compare(card.hist.total, [0.25]);
            // Leaving the list unwatches.
            widgets.names = ["clock"];
            tryVerify(() => StrataState.calls.some(c => c.method === "sysmon.unwatch" && c.params.watch === 7));
            compare(sysmon.watch, -1);
        }

        function test_watch_answered_after_the_card_went() {
            widgets.names = ["clock"];
            settle();
            tryCompare(sysmon, "users", 0);
            StrataState.calls = [];
            StrataState.holding = ["sysmon.watch"];
            widgets.names = ["clock", "system"];
            tryVerify(() => StrataState.held.length === 1);
            // The card goes before strata-core answers.
            widgets.names = ["clock"];
            tryCompare(sysmon, "users", 0);
            StrataState.held[0](null, { watch: 9 });
            verify(StrataState.calls.some(c => c.method === "sysmon.unwatch" && c.params.watch === 9), "the late watch is unwatched");
            compare(sysmon.watch, -1);
        }

        function test_calendar_refresh() {
            // The agenda asks for fresh calendars as it comes up.
            widgets.names = ["clock"];
            settle();
            StrataState.calls = [];
            widgets.names = ["clock", "agenda"];
            tryVerify(() => StrataState.calls.some(c => c.method === "calendar.refresh"));
        }
    }
}
