// The agenda's rows as the shade and the desktop show them (#376;
// shell/overlay/Agenda.qml); run by nix/tests/agenda.nix. The Join chip
// opens a meeting and closes the shade, a row opens its detail card and
// pins it, ‹ goes back and reset does too, and the desktop's rows (only
// `joinable`) open no card. `openUrl` is replaced, so nothing is opened.
import QtQuick
import QtTest
import "../overlay"

Item {
    id: top

    width: 400
    height: 400

    readonly property real noon: 1798113600000

    function at(min) {
        return noon + min * 60000;
    }

    function timed(title, from, to, extra) {
        return Object.assign({ title: title, allDay: false, continues: false, start: at(from), end: at(to), calendar: "Work", color: 0 }, extra ?? {});
    }

    function part(today) {
        return {
            configured: true,
            days: [{ date: "2026-12-24", events: today }, { date: "2026-12-25", events: [] }],
            calendars: [{ id: "c1", name: "Work", color: 0, fetched: at(-5), error: null }],
            skipped: 0,
            keyringLocked: false
        };
    }

    readonly property var events: [
        timed("Standup", -10, 20, { meeting: "https://meet.google.com/abc-defg-hij" }),
        timed("Review", 60, 105, { meeting: "https://zoom.us/j/123", url: "https://calendar.example.com/e/1", location: "Room 4B", description: "Walk through the card." }),
        timed("Dentist", 240, 270, { location: "Clinic" })
    ]

    QtObject {
        id: host

        property var log: []
        function pin() { log = log.concat(["pin"]); }
        function close() { log = log.concat(["close"]); }
        function pointerPressed() {}
        function pointerReleased() {}
    }

    property var opened: []

    Agenda {
        id: shade

        width: 290
        height: 200
        part: top.part(top.events)
        now: new Date(top.noon)
        interactive: true
        joinable: true
        host: host
        openUrl: url => top.opened = top.opened.concat([url])
    }

    Agenda {
        id: desktop

        y: 200
        width: 290
        height: 200
        part: top.part(top.events)
        now: new Date(top.noon)
        joinable: true
        openUrl: url => top.opened = top.opened.concat([url])
    }

    TestCase {
        name: "AgendaView"
        when: windowShown

        function find(item, name) {
            if (item.objectName === name)
                return item;
            for (const c of item.children) {
                const f = find(c, name);
                if (f)
                    return f;
            }
            return null;
        }

        function init() {
            shade.reset();
            host.log = [];
            top.opened = [];
        }

        function test_the_join_chip_opens_the_meeting_and_closes_the_shade() {
            const row = find(shade, "event:Standup");
            const join = find(row, "join");
            verify(join.visible);
            // Under way: shown without a hover.
            compare(join.opacity, 1);
            mouseClick(join);
            compare(top.opened, ["https://meet.google.com/abc-defg-hij"]);
            compare(host.log, ["close"]);
            compare(shade.selected, null);
        }

        function test_rows_without_a_meeting_have_no_chip() {
            verify(!find(find(shade, "event:Dentist"), "join").visible);
            // Later on: kept hidden until a hover.
            compare(find(find(shade, "event:Review"), "join").opacity, 0);
        }

        function test_a_row_opens_its_card_and_pins_the_shade() {
            mouseClick(find(shade, "event:Review"), 20, 5);
            compare(host.log, ["pin"]);
            compare(shade.selected.title, "Review");
            verify(find(shade, "detail").visible);
            compare(find(shade, "description").text, "Walk through the card.");
            verify(find(shade, "detailJoin").visible);
            verify(find(shade, "openPage").visible);
            // The button row lays out on the next polish.
            waitForItemPolished(find(shade, "openPage").parent);
            mouseClick(find(shade, "openPage"));
            compare(top.opened, ["https://calendar.example.com/e/1"]);
            compare(host.log, ["pin", "close"]);
        }

        function test_back_and_reset_return_to_the_list() {
            mouseClick(find(shade, "event:Dentist"), 20, 5);
            verify(find(shade, "detail").visible);
            // Nothing to open: no buttons.
            verify(!find(shade, "copyLink").parent.visible);
            mouseClick(find(shade, "back"));
            compare(shade.selected, null);
            mouseClick(find(shade, "event:Dentist"), 20, 5);
            shade.reset();
            verify(!find(shade, "detail").visible);
        }

        function test_unsafe_links_are_never_opened() {
            shade.open("javascript:alert(1)");
            shade.open("http://zoom.us/j/1");
            compare(top.opened, []);
            compare(host.log, []);
        }

        function test_the_desktop_rows_only_join() {
            mouseClick(find(desktop, "event:Review"), 20, 5);
            compare(desktop.selected, null);
            const join = find(find(desktop, "event:Standup"), "join");
            mouseClick(join);
            compare(top.opened, ["https://meet.google.com/abc-defg-hij"]);
        }
    }
}
