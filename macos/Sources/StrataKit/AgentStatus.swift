import Foundation

/// How an agent's state reads in its window, in the words the Linux one uses
/// (shell/agents/StatusStrip.qml).
nonisolated struct AgentStatus {
    /// A colour of the theme.
    enum Tone { case accent, attention, ok, warn, error, quiet }

    var agent: Agent
    var now: Date
    var calendar = Calendar.current

    private var live: Agent.Live? { agent.live }
    private var held: [Agent.Live.Held] { live?.held ?? [] }
    var isHandedOff: Bool { !agent.isHosted }
    var isWorking: Bool { !isHandedOff && agent.state == "running" }
    var isWaiting: Bool { !isHandedOff && agent.needsYou }
    var isBusy: Bool { isWorking || isWaiting }
    private var asks: Bool { agent.state == "needs_permission" || agent.state == "waiting_input" }
    var limit: Agent.Limit? { agent.state == "failed" ? agent.limit : nil }

    var label: String {
        if limit != nil {
            return agent.resumeAt.map { "Resumes " + time($0) } ?? "Limited"
        }
        if isHandedOff { return "Handed off" }
        if isWaiting { return "Waiting on you" }
        switch agent.state {
        case "running": return "Working"
        case "done": return agent.isFinished ? "Done · review" : "Done"
        case "failed": return "Failed"
        case "idle": return "Idle"
        default: return agent.state
        }
    }

    var tone: Tone {
        if limit != nil { return agent.resumeAt == nil ? .error : .warn }
        if isHandedOff { return .quiet }
        if isWaiting { return .attention }
        switch agent.state {
        case "running": return .accent
        case "done": return .ok
        case "failed": return .error
        default: return .quiet
        }
    }

    /// The tool it runs, else what it last said.
    var detail: String {
        if let limit { return text(of: limit) }
        if isHandedOff { return "continues in a terminal" }
        if !asks, let first = held.first {
            return "message from \(first.from ?? "another session") held"
        }
        return (isWorking ? live?.tool : agent.detail) ?? ""
    }

    private func text(of limit: Agent.Limit) -> String {
        let name =
            [
                "five_hour": "5-hour limit", "seven_day": "Weekly limit",
                "seven_day_opus": "Weekly Opus limit", "seven_day_sonnet": "Weekly Sonnet limit",
            ][limit.type ?? ""] ?? "Usage limit"
        if let resume = agent.resumeAt {
            let minutes = max(1, Int(((resume / 1000 - now.timeIntervalSince1970) / 60).rounded(.up)))
            return "\(name) · in " + (minutes < 60 ? "\(minutes)m" : "\(minutes / 60)h \(minutes % 60)m")
        }
        guard let reset = limit.resetsAt else { return "\(name) · reset time unknown" }
        return "\(name) · resets \(time(reset))"
    }

    /// `turn 1m 42s · 18.4k tokens · $0.21`
    var stats: String {
        guard let live, let started = live.turnStartedAt else { return "" }
        let end = live.turnEndedAt ?? now.timeIntervalSince1970 * 1000
        var parts = ["turn " + Self.long(end - started)]
        if let tokens = live.tokens, tokens > 0 { parts.append(Self.count(tokens)) }
        if let cost = live.costUsd, cost > 0 {
            parts.append(cost < 0.01 ? "<$0.01" : String(format: "$%.2f", cost))
        }
        return parts.joined(separator: " · ")
    }

    /// How full its context is, in percent.
    var context: Int? {
        guard !isHandedOff, let context = live?.context, context.limit > 0 else { return nil }
        return Int((100 * context.tokens / context.limit).rounded())
    }

    /// `Todos · 3 of 7 done · Running the tests`
    static func summary(of todos: [Agent.Live.Todo]) -> String {
        var parts = ["Todos", "\(todos.count { $0.status == "completed" }) of \(todos.count) done"]
        if let doing = todos.first(where: \.isDoing) { parts.append(doing.label) }
        return parts.joined(separator: " · ")
    }

    /// `0:38 · 6 tools`, `done 0:52`
    func stats(of task: Agent.Live.Task) -> String {
        let end = task.endedAt ?? now.timeIntervalSince1970 * 1000
        var text = Self.clock(end - task.startedAt)
        if let tools = task.tools, tools > 0 { text += tools == 1 ? " · 1 tool" : " · \(tools) tools" }
        return task.status == "running" ? text : "\(task.status) \(text)"
    }

    /// `14:30`, or `Mon 09:00` on another day.
    func time(_ milliseconds: Double) -> String {
        let date = Date(timeIntervalSince1970: milliseconds / 1000)
        let format = DateFormatter()
        format.calendar = calendar
        format.timeZone = calendar.timeZone
        format.dateFormat = calendar.isDate(date, inSameDayAs: now) ? "HH:mm" : "EEE HH:mm"
        return format.string(from: date)
    }

    static func long(_ milliseconds: Double) -> String {
        let s = max(0, Int(milliseconds / 1000))
        if s < 60 { return "\(s)s" }
        if s < 3600 { return "\(s / 60)m \(s % 60)s" }
        return "\(s / 3600)h \(s % 3600 / 60)m"
    }

    static func clock(_ milliseconds: Double) -> String {
        let s = max(0, Int(milliseconds / 1000))
        if s < 3600 { return String(format: "%d:%02d", s / 60, s % 60) }
        return String(format: "%d:%02d:%02d", s / 3600, s % 3600 / 60, s % 60)
    }

    static func count(_ tokens: Int) -> String {
        if tokens < 1000 { return "\(tokens) tokens" }
        if tokens < 1_000_000 {
            return String(format: tokens < 100_000 ? "%.1fk tokens" : "%.0fk tokens", Double(tokens) / 1000)
        }
        return String(format: "%.1fM tokens", Double(tokens) / 1_000_000)
    }

    /// `claude-opus-5-5` → `Opus 5.5`, `opus[1m]` → `Opus (1M)`.
    static func model(_ id: String?) -> String {
        guard var name = id, !name.isEmpty, name != "default" else { return "Default model" }
        var suffix = ""
        if let context = name.firstMatch(of: /\[(\d+)m\]$/.ignoresCase()) {
            suffix = " (\(context.1)M)"
            name.removeSubrange(context.range)
        }
        if name == "opusplan" { return "Opus plan" + suffix }
        if let full = name.wholeMatch(of: /claude-([a-z]+)-(\d+)(?:-(\d))?(?:-\d{8})?/) {
            return full.1.capitalized + " \(full.2)" + (full.3.map { ".\($0)" } ?? "") + suffix
        }
        return (name.allSatisfy(\.isLetter) ? name.capitalized : name) + suffix
    }
}
