import Foundation
import Testing

@testable import StrataKit

/// The same as Linux's (nix/tests/timers.qml).
@Suite struct TimersTests {
    @Test func durations() {
        for (text, seconds) in [
            ("45", 2700), ("10m", 600), ("1h30m", 5400), ("90s", 90), ("2H", 7200), ("168h", 604800),
        ] {
            #expect(TimerRequest.duration(text) == seconds, "\(text)")
        }
        for text in ["", "0", "m", "10x", "1h30", "169h", "-5", "99999999999999999999h", "٣m"] {
            #expect(TimerRequest.duration(text) == nil, "\(text)")
        }
    }

    @Test func times() {
        for (text, hour, minute) in [
            ("7:30", 7, 30), ("07:30", 7, 30), ("19:30", 19, 30), ("7:30pm", 19, 30), ("7PM", 19, 0),
            ("12am", 0, 0), ("12pm", 12, 0),
        ] {
            let time = TimerRequest.time(text)
            #expect(time?.hour == hour && time?.minute == minute, "\(text)")
        }
        for text in ["7", "24:00", "7:60", "13pm", "0am", "7:3", "tea"] {
            #expect(TimerRequest.time(text) == nil, "\(text)")
        }
    }

    @Test func queries() {
        #expect(TimerRequest("timer 10m green tea") == .timer(seconds: 600, label: "green tea"))
        #expect(TimerRequest(" Timer 5 ") == .timer(seconds: 300, label: nil))
        #expect(TimerRequest("alarm 7:30 wake up") == .alarm(hour: 7, minute: 30, label: "wake up"))
        #expect(TimerRequest("alarm 7:30 pm tea") == .alarm(hour: 19, minute: 30, label: "tea"))
        #expect(TimerRequest("alarm 7 pm") == .alarm(hour: 19, minute: 0, label: nil))
        #expect(TimerRequest("timers") == nil)
        #expect(TimerRequest("") == nil)
        guard case .unread(false, _, false)? = TimerRequest("timer"),
            case .unread(true, _, true)? = TimerRequest("alarm soon")
        else {
            Issue.record("not asked for more")
            return
        }
    }

    @Test func anAlarmIsTheNextTimeTheClockReadsThat() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try #require(TimeZone(identifier: "America/New_York"))
        func at(_ day: Int, _ hour: Int, _ minute: Int) -> Date {
            calendar.date(
                from: DateComponents(year: 2026, month: 12, day: day, hour: hour, minute: minute))!
        }
        #expect(TimerRequest.next(hour: 7, minute: 30, after: at(1, 7, 29), in: calendar) == at(1, 7, 30))
        #expect(TimerRequest.next(hour: 7, minute: 30, after: at(1, 7, 30), in: calendar) == at(2, 7, 30))
    }

    @Test func wordsForSpans() {
        #expect([0, 45, 90, 600, 5400, 7207].map(TimerRequest.words) == [
            "0 s", "45 s", "1 min 30 s", "10 min", "1 h 30 min", "2 h",
        ])
    }
}
