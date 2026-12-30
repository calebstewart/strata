import Foundation

/// The inbox's review of done agents: how much each changed, and merge,
/// rebase, pull request, dismiss and discard (shell/inbox/Inbox.qml). As in the window, it
/// acts only on what the row shows.
@Observable
final class InboxReview {
    private struct Known {
        var stat: Diff.Stat?
        /// The agent's `updatedAt` it was read at.
        var at: Double?
        var shownAt = ContinuousClock.now
    }

    /// Asked with the first `x`, about one agent, where its row was.
    private struct Ask {
        var agent: Agent
        var losses: Losses?
        var unsent = UnsentNotes()
        var at = ContinuousClock.now
    }

    private var known: [String: Known] = [:]
    private var ask: Ask?
    /// Asked once more, for notes that were not sent, and of what agent.
    private var notesAsk: (agent: Agent, asked: NotesAsk)?
    /// What it is asking the daemon about first, by agent.
    private var checking: [String: ReviewAction] = [:]
    private(set) var notice: ReviewNotice?
    /// The pull request that a second `o` sends, and of what agent.
    let pullRequest: PullRequestAsk
    @ObservationIgnored private var asked: Agent?
    @ObservationIgnored private let backend: any ReviewBackend
    private let reviews: Reviews
    @ObservationIgnored private let settling: Duration

    init(backend: any ReviewBackend, reviews: Reviews, settling: Duration = .milliseconds(500)) {
        self.backend = backend
        self.reviews = reviews
        self.settling = settling
        pullRequest = PullRequestAsk(backend: backend, reviews: reviews, settling: settling)
    }

    func stat(of agent: String?) -> Diff.Stat? { agent.flatMap { known[$0]?.stat } }
    func isBusy(_ agent: String?) -> Bool {
        guard let agent else { return false }
        return checking[agent] != nil || reviews.isBusy(agent)
            || pullRequest.agent == agent && pullRequest.isChecking
    }
    /// The notes on the branch of the pull request that is shown.
    var unsent: UnsentNotes { pullRequest.agent.map(reviews.notes.unsent) ?? UnsentNotes() }
    func canPullRequest(_ agent: String?) -> Bool { stat(of: agent)?.canPullRequest == true }
    /// What it would lose is shown, and a second `x` discards it.
    func isAsking(_ agent: String?) -> Bool { ask?.losses != nil && ask?.agent.id == agent }

    /// What the inbox says below its rows.
    var message: ReviewNotice? {
        if let ask {
            let branch = ask.agent.branch ?? "its branch"
            guard let losses = ask.losses else { return ReviewNotice(text: "Looking at what would be lost…") }
            let again = notice.map { $0.text + " " } ?? ""
            return ReviewNotice(text: again + losses.question(branch) + (ask.unsent.loss.map { " " + $0 } ?? ""), isError: true)
        }
        // The card says it, but for what failed since it came up.
        return pullRequest.isOpen && notice?.isError != true ? nil : notice
    }

    // MARK: From the daemon

    /// Reads how much the agents in `done` changed, those that did something
    /// since. `isMoved`: their rows are not where they were.
    func update(_ done: [Agent], isMoved: Bool) {
        if let ask, isMoved || !done.contains(where: { $0.id == ask.agent.id && $0.updatedAt == ask.agent.updatedAt }) {
            forgetAsk()
        }
        if let old = notesAsk?.agent, isMoved || !done.contains(where: { $0.id == old.id && $0.updatedAt == old.updatedAt }) {
            forgetAsk()
        }
        followPullRequest(done, isMoved: isMoved)
        for agent in done {
            guard let id = agent.id, known[id] == nil || known[id]?.at != agent.updatedAt else { continue }
            known[id, default: Known()].at = agent.updatedAt
            Task {
                let stat = try? await backend.diffStat(of: id)
                // It did something else meanwhile, and is asked about again.
                if known[id]?.at == agent.updatedAt { take(stat, of: id) }
            }
        }
    }

    private func take(_ stat: Diff.Stat?, of id: String) {
        let old = known[id]?.stat
        guard old != stat else { return }
        known[id, default: Known()].stat = stat
        if let old, let stat, old.isSame(as: stat) { return }
        known[id]?.shownAt = .now
    }

    private func followPullRequest(_ done: [Agent], isMoved: Bool) {
        guard let asked, pullRequest.isOpen else { return }
        if !done.contains(where: { $0.id == asked.id && $0.updatedAt == asked.updatedAt }) {
            pullRequest.cancel()
            notice = ReviewNotice(
                text: "“\(asked.title ?? "The agent")” did something meanwhile, so its pull request was not sent.",
                isError: true)
        } else if isMoved {
            pullRequest.moved()
        }
    }

    // MARK: From the user

    func forgetAsk() {
        guard ask != nil || notesAsk != nil else { return }
        ask = nil
        notesAsk = nil
        notice = nil
    }

    func isAskingAgain(_ key: InboxModel.Key) -> Bool { notesAsk.map { key == .letter(Character($0.asked.action.key)) } ?? false }

    /// Another row is selected.
    func leave() {
        pullRequest.cancel()
        forgetAsk()
        notice = nil
    }

    /// `isLooking`: the row is still the selected one, once it is over.
    func act(_ action: ReviewAction, on agent: Agent, isLooking: @escaping () -> Bool) {
        guard let id = agent.id, !isBusy(id) else { return }
        if action == .pullRequest { return pullRequest(of: agent, id, isLooking) }
        pullRequest.cancel()
        let agreed = notesAsk?.agent.id == id ? notesAsk?.asked : nil
        if action == .discard {
            if notesAsk != nil { forgetAsk() }
            return discard(agent, id, isLooking)
        }
        forgetAsk()
        notice = nil
        guard agrees(to: action, on: agent, id, agreed) else { return }
        let unsent = reviews.notes.unsent(of: id)
        let seen = known[id]
        guard let stat = seen?.stat, let seen else {
            checking[id] = action
            Task {
                let fresh = await read(id)
                checking[id] = nil
                // Nothing to look at, which is no reason to keep it.
                if case .failure = fresh, action == .dismiss, unsent == reviews.notes.unsent(of: id) {
                    return start(action, on: agent, id, isLooking)
                }
                finish(action, on: agent, fresh, isLooking)
            }
            return
        }
        guard seen.shownAt.duration(to: .now) >= settling else {
            return finish(action, on: agent, .success(stat), isLooking)
        }
        checking[id] = action
        notice = ReviewNotice(text: "Working…")
        Task {
            let fresh = await read(id)
            checking[id] = nil
            // Nor may the row have shown another figure meanwhile.
            if case .success(let now) = fresh, now.isSame(as: stat), known[id]?.shownAt == seen.shownAt,
                unsent == reviews.notes.unsent(of: id)
            {
                return start(action, on: agent, id, isLooking)
            }
            finish(action, on: agent, fresh, isLooking)
        }
    }

    private func read(_ id: String) async -> Result<Diff.Stat, CallError> {
        do {
            return .success(try await backend.diffStat(of: id))
        } catch {
            return .failure(CallError(message: text(of: error)))
        }
    }

    /// It did not act: the row did not show what there is.
    private func finish(
        _ action: ReviewAction, on agent: Agent, _ fresh: Result<Diff.Stat, CallError>, _ isLooking: () -> Bool
    ) {
        switch fresh {
        case .failure(let error): say(ReviewNotice(text: error.message, isError: true), of: agent, isLooking())
        case .success(let stat):
            if let id = agent.id { take(stat, of: id) }
            let now = Self.now(agent, stat)
            let unsent = agent.id.map(reviews.notes.unsent) ?? UnsentNotes()
            // A pull request's card says it itself.
            if isLooking(), !unsent.isEmpty, action != .pullRequest { return ask(action, on: agent, unsent, now + " ") }
            say(
                ReviewNotice(text: "\(now) Press \(action.key) again to \(action.verb).", isError: true), of: agent,
                isLooking())
        }
    }

    /// The notes stay with the agent: only the user knows whether they still
    /// matter.
    private func ask(
        _ action: ReviewAction, on agent: Agent, _ unsent: UnsentNotes, _ why: String = "",
        at: ContinuousClock.Instant = .now
    ) {
        notice = ReviewNotice(text: why + unsent.question(action, canSend: false), isError: true)
        notesAsk = (agent, NotesAsk(action: action, unsent: unsent, at: at))
    }

    private func agrees(to action: ReviewAction, on agent: Agent, _ id: String, _ asked: NotesAsk?) -> Bool {
        let unsent = reviews.notes.unsent(of: id)
        guard !unsent.isEmpty else { return true }
        guard let asked, asked.action == action, asked.unsent == unsent else {
            ask(action, on: agent, unsent)
            return false
        }
        if asked.at.duration(to: .now) >= settling { return true }
        ask(action, on: agent, unsent, at: asked.at)
        return false
    }

    private static func now(_ agent: Agent, _ stat: Diff.Stat) -> String {
        "\(agent.branch ?? "The branch") has \(stat.text) now."
    }

    private func pullRequest(of agent: Agent, _ id: String, _ isLooking: @escaping () -> Bool) {
        guard let seen = known[id], let stat = seen.stat, stat.canPullRequest == true else { return }
        forgetAsk()
        guard pullRequest.agent == id || seen.shownAt.duration(to: .now) >= settling else {
            return finish(.pullRequest, on: agent, .success(stat), isLooking)
        }
        asked = agent
        pullRequest.press(
            id,
            on: .init(
                check: { [self] in
                    let fresh = try await backend.diffStat(of: id)
                    if fresh.isSame(as: stat), known[id]?.shownAt == seen.shownAt { return nil }
                    return { [self] in
                        take(fresh, of: id)
                        return Self.now(agent, fresh)
                    }
                },
                say: { [self] in if let notice = $0 { say(notice, of: agent, isLooking()) } else { notice = nil } },
                onSent: { [self] in
                    Task { if let stat = try? await backend.diffStat(of: id) { take(stat, of: id) } }
                }))
    }

    private func discard(_ agent: Agent, _ id: String, _ isLooking: @escaping () -> Bool) {
        let agreed = isAsking(id) ? ask : nil
        if let agreed, agreed.at.duration(to: .now) < settling { return }
        if agreed == nil { ask = Ask(agent: agent) }
        let unsent = reviews.notes.unsent(of: id)
        notice = nil
        checking[id] = .discard
        Task {
            let found = await Losses.read(id, backend)
            checking[id] = nil
            // Another key was pressed, or the row changed.
            guard ask?.agent.id == id, isLooking() else { return }
            if let losses = agreed?.losses, losses.isSame(as: found), agreed?.unsent == unsent,
                unsent == reviews.notes.unsent(of: id)
            {
                ask = nil
                return start(.discard, on: agent, id, isLooking)
            }
            if agreed != nil { notice = ReviewNotice(text: "The changes are not what they were.", isError: true) }
            ask = Ask(agent: agent, losses: found, unsent: reviews.notes.unsent(of: id))
        }
    }

    private func start(_ action: ReviewAction, on agent: Agent, _ id: String, _ isLooking: @escaping () -> Bool) {
        notice = ReviewNotice(text: "Working…")
        Task {
            let done = await reviews.run(action, on: id, branch: agent.branch ?? agent.name ?? "the branch", backend)
            say(done, of: agent, isLooking())
            if action != .discard, let stat = try? await backend.diffStat(of: id) { take(stat, of: id) }
        }
    }

    /// Beside another row it says whose it is.
    private func say(_ notice: ReviewNotice, of agent: Agent, _ isLooking: Bool) {
        // Not over what another row asks.
        if ask != nil, !notice.isError { return }
        ask = nil
        var notice = notice
        if notice.isError, !isLooking { notice.text = "“\(agent.title ?? "An agent")”: \(notice.text)" }
        self.notice = notice
    }
}

extension InboxModel.Row {
    /// A done agent, whose work waits for a review.
    var isReviewable: Bool { group == .done && agent?.worktree != nil }
}
