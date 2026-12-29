import Foundation

/// A running timer or alarm, as the daemon lists it.
public nonisolated struct RunningTimer: Decodable, Equatable, Sendable, Identifiable {
    public var id: Int
    /// `timer`, or `alarm`: at a time of day.
    public var kind: String
    public var label: String?
    /// How long a timer was set for.
    public var seconds: Int?
    /// When it rings, in Unix milliseconds.
    public var until: Int64

    var isAlarm: Bool { kind == "alarm" }
    var rings: Date { Date(timeIntervalSince1970: Double(until) / 1000) }
    var name: String {
        label ?? (isAlarm ? "Alarm" : "\(TimerRequest.words(seconds ?? 0)) timer")
    }

    /// "9 min left · 14:32".
    func hint(now: Date) -> String {
        let left = rings.timeIntervalSince(now)
        let words =
            left < 60
            ? "less than a minute" : TimerRequest.words(Int((left / 60).rounded(.up)) * 60)
        return "\(words) left · \(TimerRequest.clock(rings))"
    }
}

/// One that rang and waits for an answer.
public nonisolated struct RungTimer: Decodable, Equatable, Sendable, Identifiable {
    public var id: Int
    public var summary: String
    public var body: String
}

/// What `timer 10m tea` or `alarm 7:30` asks for, read as Linux's palette
/// reads it (shell/timers.js).
public nonisolated enum TimerRequest: Equatable, Sendable {
    case timer(seconds: Int, label: String?)
    case alarm(hour: Int, minute: Int, label: String?)
    /// Not enough, or not understood: what to type.
    case unread(alarm: Bool, hint: String, wrong: Bool)

    /// A week, the daemon's limit.
    static let maxSeconds = 7 * 24 * 60 * 60

    /// `nil` for a query about neither.
    init?(_ query: String) {
        let words = query.split(whereSeparator: \.isWhitespace).map(String.init)
        guard let kind = words.first?.lowercased(), kind == "timer" || kind == "alarm" else {
            return nil
        }
        let rest = words.dropFirst()
        func label(_ words: some Sequence<String>) -> String? {
            let text = words.joined(separator: " ")
            return text.isEmpty ? nil : text
        }
        guard let first = rest.first else {
            self =
                kind == "timer"
                ? .unread(alarm: false, hint: "Type a duration: timer 10m tea", wrong: false)
                : .unread(alarm: true, hint: "Type a time: alarm 7:30", wrong: false)
            return
        }
        if kind == "timer" {
            if let seconds = Self.duration(first) {
                self = .timer(seconds: seconds, label: label(rest.dropFirst()))
            } else {
                self = .unread(
                    alarm: false,
                    hint: "Not a duration: try timer 10m tea, timer 1h30m or timer 90s (a week at most)",
                    wrong: true)
            }
            return
        }
        // "7:30 pm": am or pm may be a word of its own.
        if let half = rest.dropFirst().first, ["am", "pm"].contains(half.lowercased()),
            let (hour, minute) = Self.time(first + half)
        {
            self = .alarm(hour: hour, minute: minute, label: label(rest.dropFirst(2)))
        } else if let (hour, minute) = Self.time(first) {
            self = .alarm(hour: hour, minute: minute, label: label(rest.dropFirst()))
        } else {
            self = .unread(
                alarm: true, hint: "Not a time: try alarm 7:30, alarm 19:30 or alarm 7pm",
                wrong: true)
        }
    }

    /// `45` (minutes), or numbers each with `h`, `m` or `s`: `1h30m`.
    static func duration(_ text: String) -> Int? {
        var total = 0
        var number: Int?
        for c in text.lowercased() {
            if let digit = c.isASCII ? c.wholeNumberValue : nil {
                number = (number ?? 0) * 10 + digit
                guard number! <= maxSeconds else { return nil }
            } else {
                guard let unit = ["h": 3600, "m": 60, "s": 1][c], let count = number else { return nil }
                total += count * unit
                number = nil
            }
        }
        if let minutes = number {
            guard text.allSatisfy(\.isNumber) else { return nil }
            total = minutes * 60
        }
        return (1...maxSeconds).contains(total) ? total : nil
    }

    /// `7:30`, `19:30`, `7:30pm`, `7pm`. A bare hour could be a duration.
    static func time(_ text: String) -> (hour: Int, minute: Int)? {
        guard
            let match = text.lowercased().wholeMatch(of: /([0-9]{1,2})(?::([0-9]{2}))?(am|pm)?/),
            match.2 != nil || match.3 != nil, let hour = Int(match.1)
        else { return nil }
        let minute = match.2.flatMap { Int($0) } ?? 0
        guard minute < 60 else { return nil }
        if let half = match.3 {
            return (1...12).contains(hour) ? (hour % 12 + (half == "pm" ? 12 : 0), minute) : nil
        }
        return hour < 24 ? (hour, minute) : nil
    }

    /// When the clock next reads that.
    static func next(hour: Int, minute: Int, after now: Date, in calendar: Calendar = .current) -> Date
    {
        calendar.nextDate(
            after: now, matching: DateComponents(hour: hour, minute: minute, second: 0),
            matchingPolicy: .nextTime) ?? now
    }

    var isAlarm: Bool {
        switch self {
        case .timer: false
        case .alarm: true
        case .unread(let alarm, _, _): alarm
        }
    }

    /// What Enter does.
    func label(now: Date) -> String {
        switch self {
        case .timer(let seconds, let label):
            return "Start a \(Self.words(seconds)) timer" + (label.map { ": \($0)" } ?? "")
        case .alarm(let hour, let minute, let label):
            let at = Self.next(hour: hour, minute: minute, after: now)
            let day = Calendar.current.isDate(at, inSameDayAs: now) ? "today" : "tomorrow"
            return "Set an alarm for \(Self.clock(at)) \(day)" + (label.map { ": \($0)" } ?? "")
        case .unread(let alarm, _, _): return alarm ? "Set an alarm…" : "Start a timer…"
        }
    }

    func hint(now: Date) -> String {
        switch self {
        case .timer(let seconds, _):
            return "rings at \(Self.clock(now.addingTimeInterval(Double(seconds))))"
        case .alarm(let hour, let minute, _):
            let left = Self.next(hour: hour, minute: minute, after: now).timeIntervalSince(now)
            return "in \(Self.words(Int((left / 60).rounded(.up)) * 60))"
        case .unread(_, _, let wrong): return wrong ? "not understood" : ""
        }
    }

    /// "1 h 30 min"; no seconds from an hour up.
    static func words(_ seconds: Int) -> String {
        let (h, m, s) = (seconds / 3600, seconds % 3600 / 60, seconds % 60)
        let parts = [
            h > 0 ? "\(h) h" : nil, m > 0 ? "\(m) min" : nil, s > 0 && h == 0 ? "\(s) s" : nil,
        ].compactMap(\.self)
        return parts.isEmpty ? "0 s" : parts.joined(separator: " ")
    }

    /// The time of day as the Mac shows it.
    static func clock(_ date: Date) -> String {
        date.formatted(date: .omitted, time: .shortened)
    }
}
