import Foundation

/// Keep awake, as the daemon tells of it.
public nonisolated struct Awake: Decodable, Equatable, Sendable {
    /// What else keeps the Mac up: an agent session that works.
    public nonisolated struct Holder: Decodable, Equatable, Sendable {
        public var app: String
        /// The Mac stays up for it now.
        public var held: Bool
    }

    public var on: Bool
    /// When it runs out, in Unix milliseconds. `nil`: not until turned off.
    public var until: Int64?
    public var holders: [Holder]
}

/// What the palette can do about it.
public nonisolated enum AwakeSwitch: String, Sendable {
    case off = "awake-off"
    case on = "awake-on"
    case hour = "awake-hour"
}

extension Entry {
    /// The same as Linux's palette.
    static func awake(_ awake: Awake, now: Date) -> [Entry] {
        let holders = awake.holders.filter(\.held).map(\.app)
        let heldBy = holders.isEmpty ? nil : "held by " + holders.joined(separator: ", ")
        func entry(_ which: AwakeSwitch, _ label: String, _ hint: String) -> Entry {
            Entry(
                .awake(which), label, extra: "awake idle sleep lock screen inhibit caffeine",
                hint: hint)
        }
        if awake.on {
            let until = awake.until.map {
                TimerRequest.clock(Date(timeIntervalSince1970: Double($0) / 1000))
            }
            let hint = ["on until \(until ?? "turned off")", heldBy].compactMap(\.self)
            return [entry(.off, "Stop keeping awake", hint.joined(separator: " · "))]
        }
        return [
            entry(.on, "Keep awake", heldBy ?? "until turned off"),
            entry(
                .hour, "Keep awake for 1 hour",
                "until \(TimerRequest.clock(now.addingTimeInterval(3600)))"),
        ]
    }
}
