import AppKit
import Observation

/// The agent inbox: every project's hosted agents, the ones that need the
/// user first, and what its keys do (shell/inbox/Inbox.qml).
@Observable
public final class InboxModel {
    enum Group: String {
        case need, github, running, done, failed, idle

        var label: String {
            switch self {
            case .need: "Needs you"
            case .github: "GitHub · approve"
            case .running: "Running"
            case .done: "Done · review"
            case .failed: "Failed"
            case .idle: "Idle"
            }
        }
    }

    struct Row: Identifiable {
        enum What {
            case header
            case request(RequestModel)
            case agent(Agent)
            case intake(IntakeWait)
        }

        /// The same across updates.
        let id: String
        let group: Group
        let what: What

        var isHeader: Bool { if case .header = what { true } else { false } }
        var request: RequestModel? { if case .request(let request) = what { request } else { nil } }
        var agent: Agent? { if case .agent(let agent) = what { agent } else { nil } }
        var intake: IntakeWait? { if case .intake(let wait) = what { wait } else { nil } }
        var agentID: String? { request?.agent ?? agent?.id ?? intake?.agent }
        var project: Int? { request?.request.projectId ?? agent?.projectId ?? intake?.project }
        /// When it came to wait, or into its state.
        var since: Double? { request?.request.askedAt ?? agent?.since ?? intake?.since }

        /// A message the agent holds that can be delivered.
        var held: Agent.Live.Held? {
            agent?.live?.held?.first { $0.canDeliver != false && $0.key != nil }
        }

        /// A usage limit stopped it, and when that resets is known.
        var isResumable: Bool {
            group == .failed && agent?.isHosted == true && agent?.limit?.resetsAt != nil
        }

        var isPickable: Bool {
            guard let request else { return false }
            return request.isOneChoice && !(request.questions[0].options ?? []).isEmpty
        }
    }

    public enum Key: Equatable, Sendable {
        case up, down, enter, escape, space
        case letter(Character)
    }

    enum Tail: Equatable {
        case loading
        case lines([String])
        case failed(String)
    }

    /// The longest output a failed row opens to.
    static let tailLines = 50
    /// The most of a request a row shows. What does not fit is not allowed
    /// from here.
    static let mostLines: CGFloat = 12
    static let width: CGFloat = 760
    /// Of a request's text, in its box.
    static let textWidth: CGFloat = 660

    private(set) var isOpen = false
    private(set) var rows: [Row] = []
    private(set) var selected: String?
    /// The failed agent whose last lines show.
    private(set) var expanded: String?
    private(set) var tail = Tail.loading
    private(set) var status: String?
    private(set) var isConnected = false
    private(set) var agents: [Agent] = []
    private(set) var projects: [Int: Project] = [:]

    @ObservationIgnored public var onOpenChange: (Bool) -> Void = { _ in }
    /// Shows a session in its project's agent window.
    @ObservationIgnored public var onOpenSession: (_ project: Int, _ agent: String) -> Void = { _, _ in }
    /// The same, on its changes.
    @ObservationIgnored public var onOpenChanges: (_ project: Int, _ agent: String) -> Void = { _, _ in }
    let review: InboxReview
    @ObservationIgnored public var onOpenProject: (Int) async throws -> Void = { _ in }
    @ObservationIgnored private var requests: [RequestModel] = []
    @ObservationIgnored private var waits = IntakeWaits()
    @ObservationIgnored private let backend: any AgentBackend
    @ObservationIgnored let style: RowStyle

    public init(
        backend: any AgentBackend, theme: Theme, reviews: Reviews = Reviews(),
        settling: Duration = .milliseconds(500)
    ) {
        self.backend = backend
        review = InboxReview(backend: backend, reviews: reviews, settling: settling)
        style = RowStyle(theme)
    }

    var current: Row? { rows.first { $0.id == selected } }
    var needCount: Int { rows.count { $0.group == .need && !$0.isHeader } }

    // MARK: From the daemon

    public func update(connected: Bool) {
        isConnected = connected
        // They could not be answered.
        if !connected {
            agents = []
            requests = []
            waits = IntakeWaits()
            arrange()
        }
    }

    public func update(_ parts: Parts) {
        if let projects = parts.projects {
            self.projects = Dictionary(projects.map { ($0.id, $0) }) { $1 }
        }
        if let all = parts.agents { agents = all.filter(\.isSession) }
        if let all = parts.agentRequests {
            let known = Dictionary(requests.map { ($0.request.id, $0) }) { $1 }
            requests = all.compactMap { request in
                guard let agent = request.agent else { return nil }
                if let same = known[request.id], same.request == request { return same }
                return RequestModel(request, of: agent, backend: backend)
            }
        }
        let isWaitNew = waits.update(parts)
        if parts.agents != nil || parts.agentRequests != nil || isWaitNew { arrange() }
    }

    private func arrange() {
        let asking = Set(requests.map(\.agent))
        let rest = agents.filter { !asking.contains($0.id ?? "") }
            .sorted { ($0.since ?? 0) > ($1.since ?? 0) }
        func entries(_ group: Group, _ isIn: (Agent) -> Bool) -> [Row] {
            rest.filter(isIn).compactMap { agent in
                agent.id.map { Row(id: "a:" + $0, group: group, what: .agent(agent)) }
            }
        }
        let asked = requests.map { Row(id: "r:" + $0.request.id.text, group: .need, what: .request($0)) }
        let waiting = (asked + waits.rows(.need)).sorted { ($0.since ?? 0) < ($1.since ?? 0) }
        var all: [Row] = []
        for (group, rows) in [
            (Group.need, waiting + entries(.need, \.needsYou)),
            (.github, waits.rows(.github)),
            (.running, entries(.running) { !$0.needsYou && $0.state == "running" }),
            (.done, entries(.done) { !$0.needsYou && $0.state == "done" && $0.isFinished }),
            (.failed, entries(.failed) { !$0.needsYou && $0.hasFailed }),
            (.idle, entries(.idle) {
                !$0.needsYou && ($0.state == "idle" || $0.state == "done" && !$0.isFinished)
            }),
        ] where !rows.isEmpty {
            all.append(Row(id: "h:" + group.rawValue, group: group, what: .header))
            all += rows
        }
        // It runs again, and what it wrote before is old.
        if !all.contains(where: { $0.group == .failed && $0.agentID == expanded }) { expanded = nil }
        let index = rows.firstIndex { $0.id == selected } ?? 0
        rows = all
        followReviews(isMoved: all.firstIndex { $0.id == selected } != index)
        if !all.contains(where: { $0.id == selected }) {
            // The row that took its place, so that a queue is answered down.
            let next =
                all.indices.dropFirst(index).first { !all[$0].isHeader }
                ?? all.indices.prefix(index).last { !all[$0].isHeader }
            select(next.map { all[$0].id })
        }
    }

    /// Reads what done agents changed, while that is on screen.
    private func followReviews(isMoved: Bool = false) {
        guard isOpen else { return }
        review.update(rows.filter(\.isReviewable).compactMap(\.agent), isMoved: isMoved)
    }

    // MARK: What a row shows

    /// All that allowing a request lets run.
    func text(of request: RequestModel) -> NSAttributedString {
        let shown = request.shown
        return InputText.text((request.request.tool ?? "") + ": " + shown.main, shown.rest, style)
    }

    var mostHeight: CGFloat {
        (NSLayoutManager().defaultLineHeight(for: style.hint) * Self.mostLines).rounded(.up)
    }

    /// The selected row has all of it on screen.
    func isShownWhole(_ request: RequestModel) -> Bool {
        Ruler(text(of: request), width: Self.textWidth).size.height <= mostHeight
    }

    /// Why a row's session cannot be opened.
    func unopenable(_ row: Row) -> String? {
        row.project == nil || row.agentID == nil
            ? "This agent is in no project, so it has no agent window." : nil
    }

    func canAllow(_ row: Row) -> Bool {
        guard let request = row.request, request.kind == .permission, row.id == selected else {
            return false
        }
        return request.isSeenInFull && isShownWhole(request)
    }

    // MARK: From the user

    public func toggle() { isOpen ? close() : open() }

    public func open() {
        guard !isOpen else { return }
        expanded = nil
        status = nil
        select(rows.first { !$0.isHeader }?.id)
        isOpen = true
        followReviews()
        onOpenChange(true)
    }

    public func close() {
        guard isOpen else { return }
        isOpen = false
        review.leave()
        onOpenChange(false)
    }

    func select(_ id: String?) {
        if selected != id {
            status = nil
            // Not what failed while the inbox was closed.
            if isOpen { review.leave() }
        }
        selected = id
    }

    private func move(_ step: Int) {
        var index = (rows.firstIndex { $0.id == selected } ?? -1) + step
        while rows.indices.contains(index) {
            if !rows[index].isHeader { return select(rows[index].id) }
            index += step
        }
    }

    /// Whether the key is one of the inbox's.
    @discardableResult
    public func press(_ key: Key, isRepeat: Bool = false) -> Bool {
        if review.pullRequest.isOpen, key != .letter("o") {
            // Reading on does not close the card.
            if key == .space {
                _ = review.pullRequest.page(1)
                return true
            }
            review.pullRequest.cancel()
            if key == .escape { return true }
        }
        if key != .letter("x"), !review.isAskingAgain(key) { review.forgetAsk() }
        switch key {
        case .escape: close()
        case .down, .letter("j"): move(1)
        case .up, .letter("k"): move(-1)
        // Holding `y` would allow, one after another, the requests that take
        // the place of the answered one before they are read.
        case _ where isRepeat: return true
        default:
            guard let row = current else { return false }
            return act(key, on: row)
        }
        return true
    }

    private func act(_ key: Key, on row: Row) -> Bool {
        switch key {
        case .enter: openSession(row)
        case .letter("p"): openProject(row)
        case .letter("y") where row.held != nil: deliver(row)
        case .letter("y") where row.request?.kind == .design: row.request?.open()
        case .letter("y") where canAllow(row): row.request?.allow()
        case .letter("a") where canAllow(row) && row.request?.request.canAlwaysAllow == true:
            row.request?.allow(always: true)
        case .letter("n") where row.request != nil: row.request?.deny()
        case .letter("r") where row.isResumable: resume(row)
        case .letter("d") where row.isReviewable: openChanges(row)
        case .letter(let letter) where row.isReviewable && ReviewAction(key: letter) != nil:
            guard let agent = row.agent, let action = ReviewAction(key: letter),
                action != .pullRequest || review.canPullRequest(agent.id)
            else { return false }
            status = nil
            review.act(action, on: agent) { [weak self] in self?.isOpen == true && self?.selected == row.id }
        case .space where row.group == .failed: toggleTail(row)
        case .letter(let digit) where row.isPickable:
            guard let request = row.request, let number = digit.wholeNumberValue,
                let options = request.questions[0].options, (1...options.count).contains(number)
            else { return false }
            request.choose(options[number - 1].label, of: 0)
        default: return false
        }
        return true
    }

    func openSession(_ row: Row) {
        guard let project = row.project, let agent = row.agentID, unopenable(row) == nil else {
            status = unopenable(row)
            return
        }
        close()
        onOpenSession(project, agent)
    }

    private func openChanges(_ row: Row) {
        guard let project = row.project, let agent = row.agentID else {
            status = "This agent is in no project, so it has no agent window; m, r, o, x and z work here."
            return
        }
        close()
        onOpenChanges(project, agent)
    }

    private func openProject(_ row: Row) {
        guard let project = row.project else {
            status = "This agent is in no project."
            return
        }
        attempt {
            try await self.onOpenProject(project)
            self.close()
        }
    }

    private func deliver(_ row: Row) {
        guard let agent = row.agentID, let key = row.held?.key else { return }
        attempt {
            if try await self.backend.deliver(held: key, to: agent) == "not-decidable" {
                self.status = "A setting holds it now: it stays held."
            }
        }
    }

    private func resume(_ row: Row) {
        guard let agent = row.agent, let id = agent.id else { return }
        attempt { try await self.backend.resumeAtReset(agent: id, agent.resumeAt == nil) }
    }

    private func attempt(_ call: @escaping @MainActor () async throws -> Void) {
        status = nil
        Task {
            do {
                try await call()
            } catch {
                status = StrataKit.text(of: error)
            }
        }
    }

    private func toggleTail(_ row: Row) {
        guard let id = row.agentID else { return }
        if expanded == id {
            expanded = nil
            return
        }
        expanded = id
        tail = .loading
        Task {
            let read: Tail
            do {
                read = .lines(Self.lines(of: try await backend.history(of: id, limit: Self.tailLines).items))
            } catch {
                read = .failed(StrataKit.text(of: error))
            }
            if expanded == id { tail = read }
        }
    }

    /// The last lines an agent wrote, and its tools.
    static func lines(of items: [Item]) -> [String] {
        let texts = items.compactMap { item -> String? in
            switch item.kind {
            case .prompt: item.text.flatMap { $0.isEmpty ? nil : "› " + $0 }
            case .reply, .result: item.text
            case .toolCall: "· " + (item.summary ?? item.tool ?? "")
            case .toolResult: item.output
            case .interrupted: "(interrupted)"
            default: nil
            }
        }
        return texts.filter { !$0.isEmpty }
            .flatMap { $0.split(separator: "\n", omittingEmptySubsequences: false).map(String.init) }
            .suffix(tailLines)
    }
}
