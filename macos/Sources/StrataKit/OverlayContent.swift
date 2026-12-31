import Foundation

/// What the overlay shows on one monitor at one moment, in Linux's words
/// (shell/overlay).
nonisolated struct OverlayContent: Equatable {
    enum Tone: Equatable { case normal, dim, accent, attention, ok, warn, error }

    /// A part of the status line, and its name.
    struct Tab: Equatable, Identifiable {
        var segment: StatusSegment
        /// Cut short where it does not fit, and what follows it is not.
        var name: String
        var tail = ""
        /// How many windows a project has, or how long the battery lasts.
        var hint: String?

        var id: StatusSegment.Key { segment.key }
        var project: Int? {
            if case .project(let id, _, _) = segment { id } else { nil }
        }
    }

    struct Tile: Equatable, Identifiable {
        enum Kind { case awake, timers, spend, battery }

        struct Meter: Equatable {
            var label: String
            /// 0 to 1.
            var level: Double
            var text: String
            var tone: Tone
        }

        /// A project's part of the spend.
        struct Share: Equatable {
            var color: Int?
            var weight: Double
        }

        var kind: Kind
        var icon: String
        var eyebrow: String
        var value: String
        var valueTone = Tone.normal
        var unit = ""
        var detail = ""
        var detailTone = Tone.dim
        /// Filled with the accent: it is on.
        var isOn = false
        /// Outlined with it: something else keeps the Mac awake.
        var isHeld = false
        /// In place of the detail.
        var shares: [Share] = []
        /// In place of the value and the detail.
        var meters: [Meter] = []
        /// Beside the eyebrow.
        var aside = ""

        var id: Kind { kind }
    }

    struct Chip: Equatable, Identifiable {
        var id: String
        var project: Int?
        /// Its session has a tab in its project's agent window.
        var hasTab: Bool
        var title: String
        var detail: String
        var state: String
        var tone: AgentStatus.Tone
    }

    var isConnected = false
    var clock = ""
    var date = ""
    var tabs: [Tab] = []
    var tiles: [Tile] = []
    var chips: [Chip] = []

    /// What the daemon said last.
    struct Source {
        var isConnected = false
        var projects: [Project] = []
        var agents: [Agent] = []
        var monitors: [AeroSpace.Monitor] = []
        var awake: Awake?
        var timers: [RunningTimer] = []
        var spend: Spend?
        var limits: Limits?
        /// Why keep awake could not be changed.
        var awakeError: String?

        mutating func update(_ parts: Parts) {
            projects = parts.projects ?? projects
            agents = parts.agents ?? agents
            monitors = parts.aerospace?.monitors ?? monitors
            awake = parts.awake ?? awake
            timers = parts.timers ?? timers
            spend = parts.spend ?? spend
            limits = parts.limits ?? limits
        }
    }

    init() {}

    init(_ source: Source, on monitor: String, battery: Battery?, now: Date) {
        clock = TimerRequest.clock(now)
        date = now.formatted(.dateTime.weekday(.wide).day().month(.wide))
        isConnected = source.isConnected
        // Without the daemon nothing else is known to be so.
        if isConnected {
            tabs = Self.tabs(source, on: monitor, battery: battery)
            chips = Self.chips(source.agents, now: now)
        }
        tiles = [
            Self.awake(source, now: now),
            isConnected ? Self.timers(source.timers, now: now) : nil,
            Self.spend(source, now: now),
            battery.map(Self.battery),
        ].compactMap(\.self)
    }

    // MARK: the status line

    static func tabs(_ source: Source, on name: String, battery: Battery? = nil) -> [Tab] {
        // Both name a monitor as macOS does, equal ones with a number.
        let monitor = source.monitors.first { $0.name == name }
        return StatusSegment.all(
            projects: source.projects, monitor: monitor, agents: source.agents, battery: battery
        )
            .map { segment in
                switch segment {
                case .project(let id, _, _):
                    let project = source.projects.first { $0.id == id }
                    let windows = project?.windows ?? 0
                    return Tab(
                        segment: segment, name: project?.name ?? "",
                        hint: windows > 0 ? "\(windows) win" : "idle")
                case .finished:
                    return Tab(segment: segment, name: "\(source.agents.count(where: \.isFinished)) to review")
                case .failed:
                    return Tab(segment: segment, name: "\(source.agents.count(where: \.hasFailed)) failed")
                case .needsYou:
                    let waiting = source.agents.filter(\.needsYou)
                    return waiting.count == 1
                        ? Tab(segment: segment, name: title(of: waiting[0]), tail: " needs you")
                        : Tab(segment: segment, name: "\(waiting.count) agents", tail: " need you")
                case .battery(let battery):
                    return Tab(segment: segment, name: "\(battery.percent)%", hint: battery.detail)
                }
            }
    }

    // MARK: the agents

    private static func title(of agent: Agent) -> String {
        [agent.title, agent.name, agent.projectName].lazy.compactMap(\.self).first { !$0.isEmpty }
            ?? "agent"
    }

    /// Those that wait for you first, then in the daemon's order.
    private static func chips(_ agents: [Agent], now: Date) -> [Chip] {
        // A project's intake conversation is no agent of its own.
        let chips = agents.enumerated().filter { !($0.element.intake ?? false) }
        return (chips.filter(\.element.needsYou) + chips.filter { !$0.element.needsYou })
            .map { index, agent in
                // One in a terminal has the same states.
                var stated = agent
                if agent.handedOffAt == nil || agent.needsYou { stated.hosted = true }
                let status = AgentStatus(agent: stated, now: now)
                return Chip(
                    id: agent.id ?? "\(index)", project: agent.projectId,
                    hasTab: agent.id != nil && agent.isSession,
                    title: title(of: agent), detail: status.detail, state: status.label,
                    tone: status.tone)
            }
    }

    // MARK: the tiles

    private static func awake(_ source: Source, now: Date) -> Tile {
        var tile = Tile(
            kind: .awake, icon: "cup.and.saucer", eyebrow: "Keep awake", value: "--",
            valueTone: .dim)
        guard source.isConnected, let awake = source.awake else {
            tile.detail = source.isConnected ? "" : "strata is not running"
            return tile
        }
        let holders = awake.holders.filter(\.held).map(\.app)
        let count = holders.count == 1 ? "1 session" : "\(holders.count) sessions"
        if awake.on {
            tile.icon = "cup.and.saucer.fill"
            tile.value = "Awake"
            tile.valueTone = .normal
            tile.isOn = true
            tile.detail = "until turned off"
            if let until = awake.until {
                let end = Date(timeIntervalSince1970: Double(until) / 1000)
                let left = end.timeIntervalSince(now)
                let words =
                    left < 60
                    ? "less than a minute" : TimerRequest.words(Int((left / 60).rounded(.up)) * 60)
                tile.detail = "\(words) left · until \(TimerRequest.clock(end))"
            }
            if !holders.isEmpty { tile.detail += " · +\(count)" }
        } else if !holders.isEmpty {
            tile.value = "Held"
            tile.valueTone = .normal
            tile.isHeld = true
            tile.detail =
                holders.count == 1
                ? "by \(holders[0])" : "by \(count) · " + holders.joined(separator: ", ")
        } else {
            tile.value = "Off"
            tile.detail = "click to turn on"
        }
        if let error = source.awakeError {
            tile.detail = error
            tile.detailTone = .error
        }
        return tile
    }

    private static func timers(_ timers: [RunningTimer], now: Date) -> Tile? {
        guard let next = timers.min(by: { $0.until < $1.until }) else { return nil }
        let left = max(0, Int(next.rings.timeIntervalSince(now).rounded(.up)))
        return Tile(
            kind: .timers, icon: next.isAlarm ? "alarm" : "timer",
            eyebrow: timers.count > 1
                ? "Timers · \(timers.count)" : next.isAlarm ? "Alarm" : "Timer",
            value: left < 3600
                ? String(format: "%d:%02d", left / 60, left % 60)
                : TimerRequest.words((left + 59) / 60 * 60),
            detail: "\(next.name) · rings at \(TimerRequest.clock(next.rings))")
    }

    private static func spend(_ source: Source, now: Date) -> Tile {
        var tile = Tile(
            kind: .spend, icon: "dollarsign", eyebrow: "Spend · week", value: "--", valueTone: .dim)
        guard source.isConnected else { return tile }
        tile.meters = ["five_hour", "seven_day"].compactMap { type in
            source.limits?.windows.first { $0.type == type }.map { meter($0, now: now) }
        }
        if let spend = source.spend {
            tile.value = String(format: "$%.2f", spend.costUsd)
            tile.valueTone = .normal
            tile.unit = "est."
            tile.shares = spend.projects.prefix(5).filter { $0.costUsd > 0 }.map { share in
                .init(
                    color: source.projects.first { $0.id == share.project }?.color,
                    weight: share.costUsd)
            }
        } else {
            tile.detail = "no spend yet"
        }
        if !tile.meters.isEmpty {
            tile.eyebrow = "Spend"
            tile.aside = String(format: "$%.0f est.", source.spend?.costUsd ?? 0)
        }
        return tile
    }

    private static func meter(_ window: Limits.Window, now: Date) -> Tile.Meter {
        let isRefused = window.status == "rejected"
        let used = min(1, max(0, window.utilization ?? 0))
        var text = window.stale ? "reset" : ""
        if !window.stale, let reset = window.resetsAt {
            let at = Date(timeIntervalSince1970: reset / 1000)
            let left = at.timeIntervalSince(now)
            text =
                left < 3600 && !isRefused
                ? "\(max(1, Int((left / 60).rounded(.up))))m"
                : left < 24 * 3600
                    ? TimerRequest.clock(at) : at.formatted(.dateTime.weekday(.abbreviated))
        }
        return .init(
            label: window.type == "five_hour" ? "5h" : "wk", level: isRefused ? 1 : used, text: text,
            tone: isRefused ? .error : window.status == "allowed_warning" || used >= 0.8 ? .warn : .normal)
    }

    private static func battery(_ battery: Battery) -> Tile {
        let icon =
            battery.isPluggedIn
            ? "battery.100percent.bolt"
            : "battery.\([0, 25, 50, 75, 100].min { abs($0 - battery.percent) < abs($1 - battery.percent) }!)percent"
        return Tile(
            kind: .battery, icon: icon, eyebrow: "Battery", value: "\(battery.percent)%",
            valueTone: battery.isCritical ? .error : battery.isLow ? .warn : .normal,
            detail: battery.detail)
    }
}

/// How much of the overlay fits on a monitor. It is as tall as what it shows,
/// at most 60% of the monitor.
nonisolated struct OverlayLayout: Equatable {
    static let tabs = 36.0
    static let header = 104.0
    static let row = 28.0
    /// An agent's line is no wider, so that its state stays near its title.
    static let line = 800.0
    static let boxHeading = 34.0
    static let boxEnd = 8.0
    static let space = 24.0

    var size: CGSize
    var notch: Notch?

    /// The names are beside a camera housing, not under it.
    var tabRow: Double { notch.map { $0.height + StatusLine.height } ?? Self.tabs }

    var most: Double { (size.height * 0.6).rounded() }

    /// The shade's height with `count` agents.
    func height(for count: Int) -> Double {
        let shown = shown(of: count)
        let rows = max(1, shown < count ? shown + 1 : count)
        return fixed + Double(rows) * Self.row
    }

    /// All but the agents' rows.
    private var fixed: Double {
        tabRow + Self.space + Self.header + 16 + Self.boxHeading + Self.boxEnd + Self.space
    }

    /// How many of `count` agents to name, each on its own line. The others
    /// are only counted, on the last one.
    func shown(of count: Int) -> Int {
        let rows = max(1, Int((most - fixed) / Self.row))
        return count <= rows ? count : rows - 1
    }
}
