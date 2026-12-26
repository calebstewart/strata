// Timers and alarms (#436): shell/timers.js; run by nix/tests/timers.nix.
// The timers are synthetic.
import QtQuick
import QtTest
import "../timers.js" as Timers

TestCase {
    name: "Timers"

    // 14:27 local, as the overlay's test clock.
    readonly property real now: new Date(2026, 11, 20, 14, 27, 0).getTime()

    function clock(ms) {
        const d = new Date(ms);
        return String(d.getHours()).padStart(2, "0") + ":" + String(d.getMinutes()).padStart(2, "0");
    }

    function at(hour, minute, dayOffset) {
        return new Date(2026, 11, 20 + (dayOffset ?? 0), hour, minute, 0).getTime();
    }

    function test_durations() {
        compare(Timers.parseDuration("10m"), 600);
        compare(Timers.parseDuration("45"), 45 * 60);
        compare(Timers.parseDuration("90s"), 90);
        compare(Timers.parseDuration("1h30m"), 5400);
        compare(Timers.parseDuration("1M30S"), 90);
        compare(Timers.parseDuration("30m1h"), 5400);
        compare(Timers.parseDuration("1h30"), null);
        compare(Timers.parseDuration("tea"), null);
        compare(Timers.parseDuration("0"), null);
        compare(Timers.parseDuration("0s"), null);
        compare(Timers.parseDuration("m"), null);
        compare(Timers.parseDuration(""), null);
        compare(Timers.parseDuration(String(7 * 24 * 60)), 7 * 24 * 3600);
        compare(Timers.parseDuration(String(7 * 24 * 60 + 1)), null);
    }

    function test_times_of_day() {
        compare(Timers.parseTime("7:30"), { hour: 7, minute: 30 });
        compare(Timers.parseTime("07:30"), { hour: 7, minute: 30 });
        compare(Timers.parseTime("19:30"), { hour: 19, minute: 30 });
        compare(Timers.parseTime("7:30pm"), { hour: 19, minute: 30 });
        compare(Timers.parseTime("7PM"), { hour: 19, minute: 0 });
        compare(Timers.parseTime("12am"), { hour: 0, minute: 0 });
        compare(Timers.parseTime("12pm"), { hour: 12, minute: 0 });
        compare(Timers.parseTime("0:05"), { hour: 0, minute: 5 });
        // A bare hour could be a duration; 13pm and 7:60 are no time.
        compare(Timers.parseTime("7"), null);
        compare(Timers.parseTime("13pm"), null);
        compare(Timers.parseTime("0am"), null);
        compare(Timers.parseTime("7:60"), null);
        compare(Timers.parseTime("24:00"), null);
        compare(Timers.parseTime("7:3"), null);
    }

    // The next time the clock reads it: today if still ahead, else tomorrow.
    function test_the_next_time_it_comes() {
        compare(Timers.nextAt({ hour: 19, minute: 30 }, now), at(19, 30));
        compare(Timers.nextAt({ hour: 7, minute: 30 }, now), at(7, 30, 1));
        compare(Timers.nextAt({ hour: 14, minute: 27 }, now), at(14, 27, 1));
    }

    function test_what_a_query_asks() {
        compare(Timers.parse("tea", now), null);
        compare(Timers.parse("timers", now), null);
        compare(Timers.parse("timer", now), { kind: "timer", empty: true });
        compare(Timers.parse("  Timer 10m tea  time ", now), { kind: "timer", seconds: 600, label: "tea time" });
        compare(Timers.parse("timer 90s", now), { kind: "timer", seconds: 90, label: null });
        verify(Timers.parse("timer tea", now).error.startsWith("Not a duration"));
        compare(Timers.parse("alarm 7:30", now), { kind: "alarm", time: { hour: 7, minute: 30 }, at: at(7, 30, 1), label: null });
        compare(Timers.parse("alarm 7:30 pm call mum", now), { kind: "alarm", time: { hour: 19, minute: 30 }, at: at(19, 30), label: "call mum" });
        compare(Timers.parse("alarm 7 pm", now), { kind: "alarm", time: { hour: 19, minute: 0 }, at: at(19, 0), label: null });
        verify(Timers.parse("alarm soon", now).error.startsWith("Not a time"));
        compare(Timers.parse("alarm", now), { kind: "alarm", empty: true });
    }

    function test_the_row_says_what_enter_does() {
        compare(Timers.head("firefox", now, clock), []);
        const [t] = Timers.head("timer 10m tea", now, clock);
        compare(t.label, "Start a 10 min timer: tea");
        compare(t.hint, "rings at 14:37");
        compare(t.timerCall, { method: "timer.start", params: { seconds: 600, label: "tea" } });
        compare(Timers.head("timer 1h30m", now, clock)[0].label, "Start a 1 h 30 min timer");
        compare(Timers.head("timer 1h30m", now, clock)[0].timerCall.params, { seconds: 5400 });

        const [a] = Timers.head("alarm 7:30 wake", now, clock);
        compare(a.label, "Set an alarm for 07:30 tomorrow: wake");
        compare(a.hint, "in 17 h 3 min");
        compare(a.timerCall, { method: "timer.start", params: { at: at(7, 30, 1), label: "wake" }, time: { hour: 7, minute: 30 } });
        compare(Timers.callParams(a.timerCall, now), { at: at(7, 30, 1), label: "wake" });
        compare(Timers.callParams(t.timerCall, now), { seconds: 600, label: "tea" });

        // Typed just before the time, chosen just after: tomorrow's, not
        // one in the past.
        const before = at(19, 29) + 50000;
        const [late] = Timers.head("alarm 19:30", before, clock);
        compare(late.timerCall.params.at, at(19, 30));
        compare(Timers.callParams(late.timerCall, at(19, 30) + 1000).at, at(19, 30, 1));
        compare(Timers.head("alarm 19:30", now, clock)[0].label, "Set an alarm for 19:30 today");

        // Not understood, or not finished: a row that says how.
        const [bad] = Timers.head("timer tea", now, clock);
        compare(bad.timerCall, undefined);
        verify(bad.timerHint.startsWith("Not a duration"));
        compare(Timers.head("alarm", now, clock)[0].timerHint, "Type a time: alarm 7:30");
    }

    function test_running_ones_can_be_cancelled() {
        const list = Timers.running([
            { id: 3, kind: "timer", label: "tea", seconds: 600, until: now + 9 * 60000 + 30000 },
            { id: 4, kind: "timer", label: null, seconds: 5400, until: now + 30000 },
            { id: 5, kind: "alarm", label: null, seconds: null, until: at(7, 30, 1) }
        ], now, clock);
        compare(list.map(e => e.label), ["Cancel timer: tea", "Cancel timer: 1 h 30 min timer", "Cancel alarm: Alarm"]);
        compare(list[0].hint, "10 min left · 14:36");
        compare(list[1].hint, "less than a minute left · 14:27");
        compare(list[0].timerCall, { method: "timer.cancel", params: { id: 3 } });
        verify(list[2].extra.includes("alarm"));
        compare(Timers.running(null, now, clock), []);
    }

    function test_spans_and_countdowns() {
        compare(Timers.spanWords(600), "10 min");
        compare(Timers.spanWords(90), "1 min 30 s");
        compare(Timers.spanWords(3600 + 7), "1 h");
        compare(Timers.countdown(9 * 60000 + 41000), "9:41");
        compare(Timers.countdown(9 * 60000 + 40500), "9:41");
        compare(Timers.countdown(-5000), "0:00");
        compare(Timers.countdown(3600000), "1 h");
        compare(Timers.countdown(102 * 60000), "1 h 42 min");
        compare(Timers.tile([], now, clock), null);
    }
}
