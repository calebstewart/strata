// The lock screen's agenda (shell/lock/LockAgenda.qml, lockagenda.js); run
// by nix/tests/lock-agenda.nix. Agenda and LockConfig are the test's own
// plain singletons.
import QtQuick
import QtTest
import ".."
import "../lockagenda.js" as LA

Rectangle {
    width: 900
    height: 300
    color: Theme.background

    // 12:00 on a fixed day, local time.
    readonly property real noon: new Date(2026, 11, 24, 12, 0).getTime()
    readonly property real minute: 60 * 1000

    function at(h, m) {
        return new Date(2026, 11, 24, h, m).getTime();
    }

    function hhmm(ms) {
        const d = new Date(ms);
        return String(d.getHours()).padStart(2, "0") + ":" + String(d.getMinutes()).padStart(2, "0");
    }

    LockAgenda {
        id: agenda

        x: 300
        width: 300
        now: new Date(2026, 11, 24, 12, 0)
    }

    TestCase {
        name: "LockAgenda"
        when: windowShown

        function init() {
            LockConfig.agenda = "titles";
            Agenda.events = [];
        }

        function test_1_clean_keeps_only_the_levels_string() {
            const reply = {
                events: [{
                        day: "today",
                        allDay: false,
                        start: at(14, 0),
                        end: at(14, 30),
                        color: 2,
                        title: "Dentist\nupstairs",
                        calendar: "Health",
                        location: "Clinic"
                    }]
            };
            const t = LA.clean(reply, "titles");
            compare(t.length, 1);
            compare(t[0].text, "Dentist upstairs");
            compare(t[0].color, 2);
            verify(!("location" in t[0]));
            // At busy only the calendar's name is kept, whatever else came.
            const b = LA.clean(reply, "busy");
            compare(b[0].text, "Health");
            verify(JSON.stringify(b).indexOf("Dentist") < 0);
            verify(JSON.stringify(b).indexOf("Clinic") < 0);
        }

        function test_2_clean_refuses_the_wrong_shape() {
            compare(LA.clean(null, "titles"), null);
            compare(LA.clean({}, "titles"), null);
            compare(LA.clean({ events: [{ day: "yesterday", allDay: true, title: "x" }] }, "titles"), null);
            compare(LA.clean({ events: [{ day: "today", allDay: false, start: "noon", end: 1, title: "x" }] }, "titles"), null);
            // At busy a title is no calendar name.
            compare(LA.clean({ events: [{ day: "today", allDay: false, start: 1, end: 2, title: "x" }] }, "busy"), null);
            compare(LA.clean({ events: [] }, "off"), null);
            // All-day events never show at busy; long strings are cut.
            compare(LA.clean({ events: [{ day: "today", allDay: true, calendar: "Family" }] }, "busy"), []);
            compare(LA.clean({ events: [{ day: "today", allDay: true, title: "y".repeat(500) }] }, "titles")[0].text.length, 200);
            // Never more than three.
            const many = [];
            for (let i = 0; i < 5; i++)
                many.push({ day: "today", allDay: true, title: "e" + i });
            compare(LA.clean({ events: many }, "titles").length, 3);
        }

        function test_3_rows() {
            const events = [
                { day: "today", allDay: false, start: at(9, 0), end: at(10, 0), color: 0, text: "Ended" },
                { day: "today", allDay: false, start: at(11, 30), end: at(12, 18), color: 0, text: "Work" },
                { day: "today", allDay: false, start: at(18, 0), end: at(20, 0), color: 1, text: "Family" },
                { day: "tomorrow", allDay: false, start: at(33, 0), end: at(34, 0), color: 0, text: "Work" }
            ];
            const busy = LA.rows(events, noon, "busy", hhmm);
            compare(busy.map(r => r.kind), ["event", "event", "head", "event"]);
            compare(busy[0].time, "→12:18");
            compare(busy[0].text, "busy · Work");
            verify(busy[0].now);
            compare(busy[0].left, "18m");
            compare(busy[1].time, "18:00–20:00");
            verify(!busy[1].now);
            compare(busy[2].label, "Tomorrow");
            const titles = LA.rows(events, noon, "titles", hhmm);
            compare(titles[1].time, "18:00");
            compare(titles[1].text, "Family");
            compare(LA.rows([{ day: "today", allDay: true, start: 0, end: 0, color: 0, text: "Eve" }], noon, "titles", hhmm)[0].time, "all day");
        }

        function test_4_draws_the_rows_and_nothing_without_events() {
            compare(Agenda.surfaces, 1);
            compare(agenda.rows.length, 0);
            compare(agenda.height, 0);
            Agenda.events = [
                { day: "today", allDay: false, start: at(11, 30), end: at(12, 18), color: 0, text: "Standup" },
                { day: "today", allDay: false, start: at(18, 0), end: at(20, 0), color: 1, text: "Dinner with someone whose name is far too long to fit beside the clock" }
            ];
            compare(agenda.rows.length, 2);
            tryVerify(() => agenda.height === 2 * agenda.rowHeight, 2000);
            // An event that ends drops at the next minute, without a poll.
            agenda.now = new Date(2026, 11, 24, 12, 18);
            compare(agenda.rows.length, 1);
            compare(agenda.rows[0].text.indexOf("Dinner"), 0);
        }

        function test_5_a_resume_reaches_agenda() {
            agenda.wakes = 1;
            compare(Agenda.woke, [1]);
        }
    }
}
