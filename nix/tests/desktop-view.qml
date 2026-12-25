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
        names: ["clock", "weather", "agenda", "agents", "projects", "system", "media"]
        media: media
        project: null
    }

    DesktopShown {
        id: shown
    }

    // A `weather` part fetched `ago` ms before now, raining from two hours
    // ahead.
    function weatherPart(ago) {
        const now = Date.now();
        const hour = 3600000;
        const start = now - now % hour;
        const hours = [];
        for (let i = 0; i < 12; i++)
            hours.push({ at: start + i * hour, temp: 4 + i / 3, code: i === 2 ? 61 : 3, isDay: true, rain: i === 2 });
        return {
            at: now - ago, units: "metric", offset: 0,
            now: { temp: 4.1, code: 2, isDay: true },
            today: { date: "2026-12-25", high: 7, low: 1.2 },
            rainFrom: start + 2 * hour,
            hours: hours,
            error: null
        };
    }

    TestCase {
        name: "DesktopView"
        when: windowShown

        function init() {
            StrataState.calls = [];
            StrataState.holding = [];
            StrataState.held = [];
            StrataState.errors = {};
            StrataState.replies = {
                "sysmon.watch": { watch: 7 },
                "project.issues": { repo: "o/r", total: 24, fetchedAt: view.noon, stale: null, issues: [{ number: 407, title: "Desktop widgets: issues and pull requests", url: "https://github.com/o/r/issues/407", labels: [], pulls: [{ number: 410, url: "https://github.com/o/r/pull/410" }] }, { number: 402, title: "System monitor: scroll", url: "https://github.com/o/r/issues/402", labels: [], pulls: [] }] },
                "project.pulls": { repo: "o/r", total: 2, fetchedAt: view.noon, stale: null, pulls: [{ number: 410, title: "Desktop: issues card", url: "https://github.com/o/r/pull/410", checks: "running" }, { number: 408, title: "Intake: relay", url: "https://github.com/o/r/pull/408", checks: "passing" }] },
                "projects.githubCounts": { "1": { issues: 24, pulls: 3 } }
            };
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
                projectTime: { day: "2026-12-25", seconds: { "1": 4320 } },
                weather: view.weatherPart(0)
            };
            widgets.paused = false;
            widgets.names = ["clock", "weather", "agenda", "agents", "projects", "system", "media"];
            widgets.project = null;
            wait(0);
            view.width = 1500;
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
        // each a run of the list, each card its column's width, the columns
        // apart, none overlapping, all inside the screen.
        function problems() {
            const s = slots();
            const right = widgets.width - widgets.rightWidth;
            if (widgets.leftWidth > right)
                return "the columns meet";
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
                if (c.width !== (column === 0 ? widgets.leftWidth : widgets.rightWidth))
                    return name + " " + c.width + " wide";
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
            compare(Object.keys(slots()).sort(), ["agenda", "agents", "clock", "media", "projects", "system", "weather"]);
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

        function test_issues_on_a_project() {
            widgets.names = ["clock", "agents", "issues", "projects"];
            settle();
            // Home: no card and no reads.
            verify(!("issues" in slots()));
            verify(!StrataState.calls.some(c => c.method === "project.issues" || c.method === "project.pulls"));
            widgets.project = { id: 1, name: "strata" };
            tryVerify(() => "issues" in slots());
            settle();
            verify(StrataState.calls.some(c => c.method === "project.issues" && c.params.project === 1));
            verify(StrataState.calls.some(c => c.method === "project.pulls" && c.params.project === 1));
            const card = slots().issues.item;
            compare(card.pullRows.length, 2);
            compare(card.issueRows.length, 2);
            verify(card.pullsHeight > 0);
            tryVerify(() => problems() === "", 1000, problems());
        }

        // The issues card's column is the wide one; the other stays as it
        // was, and on a narrow screen both are a third of it at most.
        function test_issues_column_is_wide() {
            widgets.names = ["clock", "agents", "issues", "projects"];
            widgets.project = { id: 1, name: "strata" };
            for (const w of [2880, 1280, 900]) {
                view.width = w;
                tryVerify(() => "issues" in slots());
                settle();
                tryVerify(() => problems() === "", 1000, w + ": " + problems());
                const c = slots().issues;
                const wide = c.x === 0 ? widgets.leftWidth : widgets.rightWidth;
                const other = c.x === 0 ? widgets.rightWidth : widgets.leftWidth;
                compare(c.width, widgets.wideColumnWidth);
                compare(wide, Math.min(Theme.desktopWideColumnWidth, w / 3));
                compare(other, Math.min(Theme.desktopColumnWidth, w / 3));
                verify(wide <= w / 3 && other <= w / 3);
            }
            view.width = 2880;
            settle();
            verify(slots().issues.width > widgets.columnWidth, "wider than the others on a wide screen");
        }

        // A part's numbers are as wide as its widest; no checks, no detail.
        function test_issue_numbers_fit() {
            StrataState.replies = Object.assign({}, StrataState.replies, {
                "project.pulls": { repo: "o/r", total: 2, fetchedAt: view.noon, stale: null, pulls: [{ number: 10413, title: "A long title that elides on the desktop issues card", url: "https://github.com/o/r/pull/10413", checks: "none" }, { number: 9, title: "Short", url: "https://github.com/o/r/pull/9", checks: "passing" }] }
            });
            widgets.names = ["clock", "issues"];
            widgets.project = { id: 1, name: "strata" };
            tryVerify(() => "issues" in slots());
            settle();
            const card = slots().issues.item;
            tryVerify(() => card.pullRows.length === 2);
            const numbers = [];
            const details = [];
            const walk = item => {
                for (const c of item.children) {
                    if (c.objectName === "number")
                        numbers.push(c);
                    if (c.objectName === "detail")
                        details.push(c);
                    walk(c);
                }
            };
            walk(card);
            const pr = numbers.find(n => n.text === "PR #10413");
            verify(pr, "the five-digit pull request is listed");
            verify(pr.width >= pr.contentWidth, "PR #10413 fits its column: " + pr.width + " < " + pr.contentWidth);
            const short = numbers.find(n => n.text === "PR #9");
            compare(short.width, pr.width, "a part's titles line up");
            const issue = numbers.find(n => n.text === "#407");
            verify(issue.width < pr.width, "the issue part's numbers are narrower");
            verify(issue.width >= issue.contentWidth);
            // The first pull request has no checks: no dot, no word.
            verify(details.some(d => !d.visible), "no checks shows nothing");
            verify(details.some(d => d.visible), "passing still shows");
        }

        function test_agenda_heading() {
            widgets.names = ["clock", "agenda"];
            settle();
            const card = slots().agenda.item;
            const heading = findChild(card, "heading");
            verify(heading.visible);
            compare(heading.text, "Agenda");
            const height = () => heading.implicitHeight + Theme.spaceS + Math.round(Theme.bodySize * 1.9) * card.rowCount + 2 * card.padding;
            compare(card.implicitHeight, height());
            // An empty day ("Nothing today" alone) still says what it is.
            StrataState.parts = Object.assign({}, StrataState.parts, { calendar: Object.assign({}, StrataState.parts.calendar, { days: [{ date: "2026-12-25", events: [] }, { date: "2026-12-26", events: [] }], calendars: [{ id: "c1", name: "Work", color: 0, fetched: Date.now(), error: null }] }) });
            tryCompare(card, "rowCount", 1);
            verify(heading.visible, "the heading stays when the day is empty");
            compare(card.implicitHeight, height());
            tryVerify(() => problems() === "", 1000, problems());
        }

        function test_issues_without_github() {
            widgets.names = ["clock", "issues"];
            StrataState.errors = {
                "project.issues": { code: -32006, message: "no origin", data: { reason: "no_origin" } },
                "project.pulls": { code: -32006, message: "no origin", data: { reason: "no_origin" } }
            };
            widgets.project = { id: 2, name: "notes" };
            tryVerify(() => StrataState.calls.some(c => c.method === "project.issues"));
            settle();
            verify(!("issues" in slots()), "no GitHub origin: the card drops out");
        }

        function test_issues_error_line() {
            widgets.names = ["clock", "issues"];
            StrataState.errors = {
                "project.issues": { code: -32006, message: "down", data: { reason: "unreachable" } },
                "project.pulls": { code: -32006, message: "down", data: { reason: "unreachable" } }
            };
            widgets.project = { id: 1, name: "strata" };
            tryVerify(() => "issues" in slots());
            const card = slots().issues.item;
            compare(card.issueRows.length, 0);
            verify(!card.hasPulls);
            compare(card.feed.error.reason, "unreachable");
        }

        function test_pulls_error_line() {
            widgets.names = ["clock", "issues"];
            StrataState.errors = {
                "project.pulls": { code: -32006, message: "limit", data: { reason: "rate_limited" } }
            };
            widgets.project = { id: 1, name: "strata" };
            tryVerify(() => "issues" in slots());
            const card = slots().issues.item;
            tryVerify(() => card.pullsFailed, 1000, "a failed pull request read says so");
            verify(card.hasPulls);
            verify(card.pullsHeight > 0);
            compare(card.issueRows.length, 2);
        }

        function test_issues_turned_off() {
            widgets.names = ["clock", "issues"];
            StrataState.errors = {
                "project.issues": { code: -32006, message: "issues off", data: { reason: "no_access" } }
            };
            widgets.project = { id: 1, name: "strata" };
            tryVerify(() => "issues" in slots());
            const card = slots().issues.item;
            tryVerify(() => card.feed.issuesOff);
            verify(!card.hasIssues);
            compare(card.issuesHeight, 0);
            compare(card.pullRows.length, 2);
        }

        function test_dropped_for_room_reads_nothing() {
            widgets.names = ["clock"];
            wait(0);
            view.height = 300;
            StrataState.calls = [];
            widgets.names = ["clock", "agenda", "agents", "system", "projects"];
            settle();
            wait(50);
            verify(!slots().projects.visible, "projects drops from the end");
            verify(!StrataState.calls.some(c => c.method === "projects.githubCounts"), "no counts for a card not shown");
            // Room again: it is placed, and asks.
            view.height = 960;
            tryVerify(() => StrataState.calls.some(c => c.method === "projects.githubCounts"));
        }

        function test_home_counts() {
            // A Projects card made now, as when the desktop shows.
            widgets.names = ["clock"];
            wait(0);
            StrataState.calls = [];
            widgets.names = ["clock", "agents", "projects"];
            settle();
            const projects = slots().projects.item;
            tryVerify(() => StrataState.calls.some(c => c.method === "projects.githubCounts"));
            const asked = StrataState.calls.find(c => c.method === "projects.githubCounts");
            compare(asked.params.projects, [1, 3]);
            tryVerify(() => projects.rows[0].detail === "1 agent · 1h 12m · 24 issues · 3 PRs", 1000, projects.rows[0].detail);
            compare(projects.rows[1].detail, "1 agent");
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

        // Hidden, the cards stay but nothing of theirs asks strata-core
        // for anything; shown again, they ask at once.
        function test_paused_home() {
            settle();
            tryCompare(sysmon, "watch", 7);
            const clock = slots().clock.item;
            const system = slots().system.item;
            StrataState.calls = [];
            widgets.paused = true;
            compare(sysmon.users, 0);
            verify(StrataState.calls.some(c => c.method === "sysmon.unwatch" && c.params.watch === 7), "the watch goes");
            compare(system.cpu, null, "no old samples");
            // A card coming while hidden asks nothing either; the layout
            // still follows, so it is in place on show.
            StrataState.calls = [];
            widgets.names = ["clock", "agenda", "agents", "projects", "system"];
            wait(2 * Theme.motionGrace);
            compare(StrataState.calls.map(c => c.method), []);
            tryVerify(() => problems() === "", 1000, problems());
            widgets.now = new Date(2000, 0, 1);
            widgets.paused = false;
            verify(widgets.now.getFullYear() > 2000, "the clock is set to now");
            verify(slots().clock.item === clock, "the cards stay");
            verify(slots().system.item === system);
            compare(sysmon.users, 1);
            verify(StrataState.calls.some(c => c.method === "sysmon.watch"));
            verify(StrataState.calls.some(c => c.method === "calendar.refresh"));
            tryVerify(() => StrataState.calls.some(c => c.method === "projects.githubCounts"));
        }

        function test_paused_project() {
            widgets.names = ["clock", "agents", "issues"];
            settle();
            StrataState.calls = [];
            widgets.paused = true;
            // A switch to a project's workspace while hidden reads nothing.
            widgets.project = { id: 1, name: "strata" };
            wait(50);
            verify(!StrataState.calls.some(c => c.method === "project.issues" || c.method === "project.pulls"));
            widgets.paused = false;
            verify(StrataState.calls.some(c => c.method === "project.issues"));
            verify(StrataState.calls.some(c => c.method === "project.pulls"));
            tryVerify(() => slots().issues !== undefined && slots().issues.visible);
        }

        function test_paused_drops_the_last_projects_reads() {
            widgets.names = ["clock", "issues"];
            StrataState.holding = ["project.issues", "project.pulls"];
            widgets.project = { id: 1, name: "strata" };
            tryVerify(() => StrataState.held.length >= 2);
            // Left for a project's workspace with windows before GitHub
            // answered: the late answer is not project 2's.
            widgets.paused = true;
            widgets.project = { id: 2, name: "notes" };
            // Each read's callbacks, issues then pulls.
            StrataState.held.forEach((callback, i) => callback(null, StrataState.replies[i % 2 === 0 ? "project.issues" : "project.pulls"]));
            const feed = widgets.children.find(c => c.item?.projectId !== undefined).item;
            compare(feed.answered, false);
            compare(feed.issues, null);
            compare(feed.pulls, null);
            StrataState.holding = [];
            StrataState.calls = [];
            widgets.paused = false;
            verify(StrataState.calls.some(c => c.method === "project.issues" && c.params.project === 2), "shown, it reads project 2");
        }

        function test_calendar_refresh() {
            // The agenda asks for fresh calendars as it comes up.
            widgets.names = ["clock"];
            settle();
            StrataState.calls = [];
            widgets.names = ["clock", "agenda"];
            tryVerify(() => StrataState.calls.some(c => c.method === "calendar.refresh"));
        }
    
        function test_weather() {
            settle();
            const card = slots().weather.item;
            verify(card.hasReading);
            verify(!card.stale);
            compare(card.hours.length, 6);
            verify(card.rain.startsWith("Rain from "), card.rain);
            verify(!findChild(card, "status").visible, "no status while fresh");
            tryVerify(() => card.implicitHeight > slots().clock.item.implicitHeight, 1000, "taller than the clock: " + card.implicitHeight + " vs " + slots().clock.item.implicitHeight);
        }

        function test_weather_stale() {
            StrataState.parts = Object.assign({}, StrataState.parts, { weather: view.weatherPart(3 * 3600000) });
            settle();
            const card = slots().weather.item;
            tryVerify(() => card.stale);
            const status = findChild(card, "status");
            verify(status.visible);
            verify(status.text.startsWith("· as of ") && status.text.endsWith(" · offline"), status.text);
        }

        function test_weather_no_reading() {
            StrataState.parts = Object.assign({}, StrataState.parts, {
                weather: { at: null, units: "metric", offset: null, now: null, today: null, rainFrom: null, hours: [], error: "cannot reach Open-Meteo (offline?)" }
            });
            settle();
            const card = slots().weather.item;
            tryVerify(() => !card.hasReading);
            compare(findChild(card, "status").text, "· cannot reach Open-Meteo (offline?)");
            tryVerify(() => card.implicitHeight < slots().clock.item.implicitHeight, 1000, "one line: " + card.implicitHeight + " vs the clock's " + slots().clock.item.implicitHeight);
        }

        function test_weather_without_a_location() {
            StrataState.parts = Object.assign({}, StrataState.parts, { weather: null });
            settle();
            verify(!("weather" in slots()));
            verify(!widgets.weatherShown, "no card, no fetching");
        }

        function test_weather_shown_only_when_placed() {
            settle();
            tryVerify(() => widgets.weatherShown);
            // Not listed: nothing to fetch for.
            widgets.names = ["clock", "agenda"];
            settle();
            tryVerify(() => !widgets.weatherShown);
            // Listed, but dropped for room.
            widgets.names = ["clock", "agenda", "agents", "projects", "system", "media", "weather"];
            view.height = 300;
            settle();
            tryVerify(() => !widgets.weatherShown);
        }

        function test_desktop_shown() {
            StrataState.calls = [];
            const sent = () => StrataState.calls.filter(c => c.method === "desktop.shown").map(c => JSON.stringify(c.params.monitors));
            shown.set("DP-1", true);
            tryVerify(() => sent().length === 1);
            compare(sent(), ['["DP-1"]']);
            // Nothing new, nothing sent.
            shown.set("DP-1", true);
            wait(0);
            compare(sent().length, 1);
            shown.set("eDP-1", true);
            tryVerify(() => sent().length === 2);
            compare(sent()[1], '["DP-1","eDP-1"]');
            shown.set("DP-1", false);
            shown.set("eDP-1", false);
            tryVerify(() => sent().length === 3);
            compare(sent()[2], "[]");
            // A new connection is told again.
            StrataState.connected = false;
            StrataState.connected = true;
            tryVerify(() => sent().length === 4);
            compare(sent()[3], "[]");
        }
    }
}
