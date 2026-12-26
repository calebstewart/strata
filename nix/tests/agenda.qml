// The agenda under the overlay's clock (shell/overlay/agenda.js); run by
// nix/tests/agenda.nix. The parts are synthetic; times are in minutes
// from a fixed noon, written as "+m" so the rows read without a clock.
import QtQuick
import QtTest
import "../overlay/agenda.js" as Agenda

TestCase {
    name: "Agenda"

    readonly property real noon: 1798113600000

    function at(min) {
        return noon + min * 60000;
    }

    function fmt(ms) {
        return "+" + Math.round((ms - noon) / 60000);
    }

    function timed(title, from, to) {
        return { title: title, allDay: false, continues: false, start: at(from), end: at(to), calendar: "Work", color: 0 };
    }

    function allDay(title) {
        return { title: title, allDay: true, continues: false, calendar: "Home", color: 1 };
    }

    function part(today, tomorrow, extra) {
        const p = {
            configured: true,
            days: [{ date: "2026-12-24", events: today }, { date: "2026-12-25", events: tomorrow }],
            calendars: [{ id: "c1", name: "Work", color: 0, fetched: at(-5), error: null }],
            skipped: 0,
            keyringLocked: false
        };
        return Object.assign(p, extra ?? {});
    }

    // Each row as text, to compare whole agendas at once.
    function show(rows) {
        return rows.map(r => r.kind === "head" ? "# " + r.label : r.kind === "note" ? "~ " + r.text : r.time + " " + r.title + (r.now ? " (now, " + r.left + ")" : ""));
    }

    function test_nothing_without_a_calendar() {
        compare(Agenda.rows(null, noon, 6, fmt), []);
        compare(Agenda.rows({ configured: false, days: [] }, noon, 6, fmt), []);
        compare(Agenda.rows(part([], []), noon, 0, fmt), []);
    }

    function test_past_events_drop_and_the_ongoing_one_is_marked() {
        const p = part([allDay("Christmas Eve"), timed("Breakfast", -240, -180), timed("Standup", -10, 20), timed("Dentist", 270, 300)], [allDay("Christmas Day")]);
        compare(show(Agenda.rows(p, noon, 8, fmt)), ["# Today", "all day Christmas Eve", "+-10 Standup (now, 20m)", "+270 Dentist", "# Tomorrow", "all day Christmas Day"]);
    }

    function test_time_left_reads_in_hours() {
        compare(Agenda.left(65 * 60000), "1h 5m");
        compare(Agenda.left(120 * 60000), "2h");
        compare(Agenda.left(1000), "1m");
    }

    function test_nothing_left_today() {
        const p = part([timed("Breakfast", -240, -180)], [timed("Planning", 1320, 1380)]);
        compare(show(Agenda.rows(p, noon, 6, fmt)), ["~ Nothing else today", "# Tomorrow", "+1320 Planning"]);
        compare(show(Agenda.rows(part([], []), noon, 6, fmt)), ["~ Nothing today"]);
    }

    // Past the room: as many of today as fit, then how many more.
    function test_too_many_for_the_room() {
        const today = [timed("A", 10, 20), timed("B", 30, 40), timed("C", 50, 60), timed("D", 70, 80), timed("E", 90, 100)];
        const tomorrow = [allDay("F"), allDay("G")];
        compare(show(Agenda.rows(part(today, tomorrow), noon, 4, fmt)), ["# Today", "+10 A", "+30 B", "~ +3 more today · 2 tomorrow"]);
        // Today fits; tomorrow gets only a count.
        compare(show(Agenda.rows(part(today.slice(0, 2), tomorrow), noon, 4, fmt)), ["# Today", "+10 A", "+30 B", "~ 2 tomorrow"]);
        // Tomorrow cut short.
        const many = [allDay("F"), allDay("G"), allDay("H"), allDay("I")];
        compare(show(Agenda.rows(part([timed("A", 10, 20)], many), noon, 6, fmt)), ["# Today", "+10 A", "# Tomorrow", "all day F", "all day G", "~ +2 more tomorrow"]);
    }

    function test_an_overnight_event_shows_when_it_ends() {
        const e = timed("Night shift", -900, 360);
        e.continues = true;
        compare(show(Agenda.rows(part([e], []), noon, 4, fmt)), ["# Today", "→+360 Night shift (now, 6h)"]);
    }

    // One status line, the most important: locked, failing, stale, skipped.
    function test_the_status_line() {
        const one = [timed("A", 10, 20)];
        compare(show(Agenda.rows(part(one, [], { keyringLocked: true }), noon, 4, fmt)).pop(), "~ Calendar: keyring locked");
        const failing = [{ id: "c1", name: "Family", color: 1, fetched: at(-5), error: "not found (the address may have been reset)" }];
        compare(show(Agenda.rows(part(one, [], { calendars: failing }), noon, 4, fmt)).pop(), "~ Family: not found (the address may have been reset)");
        const stale = [{ id: "c1", name: "Work", color: 0, fetched: at(-150), error: null }];
        compare(show(Agenda.rows(part(one, [], { calendars: stale }), noon, 4, fmt)).pop(), "~ updated 2 h ago");
        compare(show(Agenda.rows(part(one, [], { skipped: 2 }), noon, 4, fmt)).pop(), "~ 2 repeating events not shown");
        // The status line is kept even when the events do not all fit.
        compare(show(Agenda.rows(part([timed("A", 10, 20), timed("B", 30, 40), timed("C", 50, 60)], [], { skipped: 1 }), noon, 4, fmt)), ["# Today", "+10 A", "~ +2 more today", "~ 1 repeating event not shown"]);
    }

    // What a row opens (#376): links only when safe, and when Join shows.
    function test_safe_links() {
        verify(Agenda.safeLink("https://meet.google.com/abc-defg-hij"));
        verify(Agenda.safeLink("https://zoom.us/j/1?pwd=x"));
        verify(Agenda.safeLink("https://example.com"));
        for (const bad of ["http://meet.google.com/abc-defg-hij", "javascript:alert(1)", "file:///etc/passwd", "https://user@zoom.us/j/1", "https://zoom.us:444/j/1", "https://zoom.us/j/1 x", "https://zoom.us/j/\"1", "https://zoom.us\\@evil/j/1", "", null, undefined, 3, "https://e.org/" + "a".repeat(1024)])
            verify(!Agenda.safeLink(bad), String(bad));
    }

    function test_event_rows_carry_what_a_click_opens() {
        const e = timed("Review", 60, 105);
        Object.assign(e, { location: "Room 4B", description: "Notes", meeting: "https://meet.google.com/abc-defg-hij", url: "javascript:alert(1)" });
        const r = Agenda.rows(part([e], []), noon, 4, fmt)[1];
        compare(r.day, "Today");
        compare(r.range, "+60 – +105");
        compare(r.calendar, "Work");
        compare(r.location, "Room 4B");
        compare(r.description, "Notes");
        compare(r.meeting, "https://meet.google.com/abc-defg-hij");
        // An unsafe link is dropped.
        compare(r.url, "");
        compare(Agenda.rows(part([], [allDay("Boxing Day")]), noon, 4, fmt)[2].range, "all day");
        compare(Agenda.rows(part([], [allDay("Boxing Day")]), noon, 4, fmt)[2].day, "Tomorrow");
    }

    // Under way, or starting within 15 minutes; never an all-day event.
    function test_soon() {
        const rows = Agenda.rows(part([allDay("Eve"), timed("Now", -5, 25), timed("Soon", 15, 30), timed("Later", 16, 30)], []), noon, 8, fmt);
        compare(rows.filter(r => r.kind === "event").map(r => r.title + ":" + r.soon), ["Eve:false", "Now:true", "Soon:true", "Later:false"]);
    }
}
