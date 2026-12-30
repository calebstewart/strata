import Foundation

/// One agent's changes in its window, and what is done with them
/// (shell/agents/DiffReview.qml). It acts only on what is shown: the daemon
/// is asked again first, and work that changed is shown instead.
@Observable
final class ReviewModel {
    enum Key: Equatable {
        case next, previous, pageDown, pageUp, escape
        case letter(Character)
    }

    /// A file of the diff. The daemon takes characters out of a path, which
    /// may leave two the same.
    struct FileID: Hashable {
        var path: String
        var nth = 0
    }

    let agent: String
    private(set) var info: Agent
    private(set) var diff: Diff?
    private(set) var files: [FileID] = []
    private(set) var selected: FileID?
    private(set) var isLoading = false
    /// Why the changes could not be read last.
    private(set) var error: String?
    private(set) var notice: ReviewNotice?
    /// What a second `x` loses.
    private(set) var losses: Losses?
    /// Asked for, while the daemon is asked whether it is still what is shown.
    private(set) var checking: ReviewAction?
    /// The pull request that a second `o` sends.
    let ask: PullRequestAsk

    /// Draws the selected file. It keeps its place while something else shows.
    @ObservationIgnored let list: DiffList
    /// Goes back to the conversation.
    @ObservationIgnored var onLeave: () -> Void = {}
    /// Opens a page in the browser.
    @ObservationIgnored var onBrowse: (URL) -> Void = { _ in }
    /// Something failed while the changes were not shown.
    @ObservationIgnored var onLateError: (String) -> Void = { _ in }
    @ObservationIgnored private let backend: any ReviewBackend
    private let reviews: Reviews
    @ObservationIgnored private(set) var isShown = false
    @ObservationIgnored private var loaded: Double?
    @ObservationIgnored private var isStale = true
    /// The reads begun, and the newest one taken: a slow one may end last.
    @ObservationIgnored private var reads = 0
    @ObservationIgnored private var taken = 0
    /// Counts what makes an answer to `x` too old to ask with.
    @ObservationIgnored private var asks = 0
    @ObservationIgnored private var shownAt = ContinuousClock.now
    @ObservationIgnored private var askedAt = ContinuousClock.now
    /// How long something is on screen before it can be agreed to.
    @ObservationIgnored let settling: Duration

    init(
        _ info: Agent, id: String, backend: any ReviewBackend, reviews: Reviews, theme: Theme,
        settling: Duration = .milliseconds(500)
    ) {
        agent = id
        self.info = info
        self.backend = backend
        self.reviews = reviews
        self.settling = settling
        ask = PullRequestAsk(backend: backend, reviews: reviews, settling: settling)
        list = DiffList(style: RowStyle(theme))
        list.onKey = { [weak self] in self?.press($0, isRepeat: $1) ?? false }
    }

    var branch: String { info.branch ?? info.name ?? "the branch" }
    var target: String { diff?.target ?? "its checkout's branch" }
    var isWorking: Bool { AgentStatus(agent: info, now: .now).isBusy }
    var isActing: Bool { checking != nil || ask.isChecking || reviews.isBusy(agent) }
    var canPullRequest: Bool { diff?.canPullRequest == true }
    /// The one last opened from the branch.
    var pullRequest: PullRequest? { diff?.pullRequest ?? info.pullRequest }
    var index: Int? { files.firstIndex { $0 == selected } }
    var file: Diff.File? { index.flatMap { diff?.files[$0] } }

    // MARK: From the daemon

    func update(_ info: Agent) {
        let wasWorking = isWorking
        if self.info != info { self.info = info }
        // It took up work again, or ended it.
        if isWorking != wasWorking { forgetAsk() }
        if isShown, info.updatedAt != loaded { load() }
    }

    func show() {
        guard !isShown else { return }
        isShown = true
        load()
    }

    func hide() {
        isShown = false
        forgetAsk()
    }

    func load() {
        isStale = true
        guard !isLoading else { return }
        isLoading = true
        Task {
            // An agent at work changes more often than its diff can be read.
            while isStale {
                isStale = false
                loaded = info.updatedAt
                let read = begin()
                do {
                    take(try await backend.diff(of: agent), from: read)
                } catch {
                    self.error = StrataKit.text(of: error)
                }
            }
            isLoading = false
        }
    }

    private func begin() -> Int {
        reads += 1
        return reads
    }

    private func take(_ new: Diff, from read: Int) {
        guard read > taken else { return }
        taken = read
        error = nil
        let isSame = diff?.isSameWork(as: new) ?? false
        if !isSame {
            shownAt = .now
            let wasAsking = ask.isOpen
            forgetAsk()
            if wasAsking {
                notice = ReviewNotice(
                    text: "\(Self.changed) Press o again to \(ReviewAction.pullRequest.verb).", isError: true)
            }
        }
        guard diff != new else { return }
        diff = new
        var seen: [String: Int] = [:]
        files = new.files.map { file in
            defer { seen[file.path, default: 0] += 1 }
            return FileID(path: file.path, nth: seen[file.path] ?? 0)
        }
        let isOther = selected.map { !files.contains($0) } ?? true
        if isOther { selected = files.first }
        draw(fromTop: isOther)
    }

    private func draw(fromTop: Bool) {
        list.show(DiffRow.rows(of: file, in: info.worktree, omitted: diff?.omittedFiles ?? 0), fromTop: fromTop)
    }

    // MARK: From the user

    func select(_ file: FileID) {
        guard file != selected, files.contains(file) else { return }
        forgetAsk()
        selected = file
        draw(fromTop: true)
    }

    private func move(_ step: Int) {
        guard let index, files.indices.contains(index + step) else { return }
        select(files[index + step])
    }

    /// Whether the key is one of the review's.
    func press(_ key: Key, isRepeat: Bool = false) -> Bool {
        if ask.isOpen, key != .letter("o") {
            // Reading on does not close the card.
            if key == .pageDown || key == .pageUp {
                if !ask.page(key == .pageDown ? 1 : -1) { list.page(key == .pageDown ? 1 : -1) }
                return true
            }
            ask.cancel()
            if key == .escape { return true }
        }
        if key != .letter("x") { forgetLosses() }
        switch key {
        case .next, .letter("j"): move(1)
        case .previous, .letter("k"): move(-1)
        case .pageDown: list.page(1)
        case .pageUp: list.page(-1)
        // Held down, a key would confirm what it asks.
        case _ where isRepeat: break
        case .escape: onLeave()
        case .letter(let letter):
            guard let action = ReviewAction(key: letter), action != .pullRequest || canPullRequest else {
                return false
            }
            act(action)
        }
        return true
    }

    func act(_ action: ReviewAction) {
        guard !isActing else { return }
        if action == .pullRequest { return pullRequest(from: diff) }
        ask.cancel()
        if action == .discard { return discard() }
        forgetLosses()
        // With nothing to look at there is nothing to merge. A review can
        // be closed all the same.
        guard let seen = diff else {
            if action == .dismiss, error != nil { return start(action) }
            notice = ReviewNotice(text: error ?? "The changes are not shown yet.", isError: true)
            return
        }
        guard shownAt.duration(to: .now) >= settling else {
            return askAgain(action, "The changes have only just come up.")
        }
        // Shown anew by whatever else is read meanwhile.
        let shown = shownAt
        checking = action
        notice = nil
        let read = begin()
        Task {
            let fresh: Diff
            do {
                fresh = try await backend.diff(of: agent)
            } catch {
                checking = nil
                return say(ReviewNotice(text: StrataKit.text(of: error), isError: true))
            }
            checking = nil
            guard fresh.isSameWork(as: seen), shown == shownAt else {
                take(fresh, from: read)
                return askAgain(action, Self.changed)
            }
            start(action)
        }
    }

    private static let changed = "The changes are not what they were. They are shown now."

    private func pullRequest(from seen: Diff?) {
        guard let seen, canPullRequest, !isWorking else { return }
        forgetLosses()
        guard ask.isOpen || shownAt.duration(to: .now) >= settling else {
            return askAgain(.pullRequest, "The changes have only just come up.")
        }
        ask.press(
            agent,
            on: .init(
                check: { [self] in
                    let read = begin()
                    let fresh = try await backend.diff(of: agent)
                    if fresh.isSameWork(as: seen) { return nil }
                    return { [self] in
                        take(fresh, from: read)
                        return Self.changed
                    }
                },
                say: { [self] in if let notice = $0 { say(notice) } else { notice = nil } },
                onSent: { [self] in if isShown { load() } }))
    }

    func openPullRequest() {
        if let page = pullRequest?.page { onBrowse(page) }
    }

    private func askAgain(_ action: ReviewAction, _ why: String) {
        say(ReviewNotice(text: "\(why) Press \(action.key) again to \(action.verb).", isError: true))
    }

    /// The first `x` says what would be lost, and only one pressed after
    /// that is shown discards it.
    private func discard() {
        let agreed = losses
        if agreed != nil, askedAt.duration(to: .now) < settling { return }
        checking = .discard
        notice = nil
        asks += 1
        let ask = asks
        let read = begin()
        Task {
            let found = await Losses.read(agent, backend)
            checking = nil
            // Another key was pressed, or the changes left the screen.
            guard ask == asks else { return }
            if let agreed, agreed.isSame(as: found) { return start(.discard) }
            if case .work(let diff) = found { take(diff, from: read) }
            losses = found
            askedAt = .now
            if agreed != nil {
                notice = ReviewNotice(text: "The changes are not what they were.", isError: true)
            }
        }
    }

    /// What a key would agree to is not on screen any more, or not alone.
    func forgetAsk() {
        ask.cancel()
        forgetLosses()
    }

    private func forgetLosses() {
        asks += 1
        if losses != nil {
            losses = nil
            notice = nil
        }
    }

    private func start(_ action: ReviewAction) {
        losses = nil
        notice = nil
        Task {
            say(await reviews.run(action, on: agent, branch: branch, backend))
            if action != .discard, isShown { load() }
        }
    }

    private func say(_ notice: ReviewNotice) {
        self.notice = notice
        if notice.isError, !isShown { onLateError(notice.text) }
    }

    /// What it says above its buttons.
    var message: ReviewNotice? {
        if let losses {
            let again = notice.map { $0.text + " " } ?? ""
            return ReviewNotice(text: again + losses.question(branch), isError: true)
        }
        // The card says it.
        if ask.isOpen, !ask.isChecking { return nil }
        if checking == .discard { return ReviewNotice(text: "Looking at what would be lost…") }
        if isActing { return ReviewNotice(text: "Working…") }
        if let notice { return notice }
        if isWorking {
            return ReviewNotice(
                text: "\(info.title ?? info.name ?? "The agent") is still working: merge and rebase wait until it "
                    + "is done.")
        }
        return nil
    }

    /// `lock-footer → main · 2 commits · +48 −11 in 3 files`
    var summary: String {
        guard let diff else { return isLoading ? "Loading the changes…" : "" }
        var parts = ["\(diff.branch) → \(target)", count(diff.commits, "commit"), diff.stat.text]
        if let at = diff.checkedOut { parts.insert(at.branch.map { "on the branch \($0)" } ?? "on no branch", at: 0) }
        if diff.behind > 0 { parts.append("\(target) is \(count(diff.behind, "commit")) ahead") }
        if diff.uncommitted { parts.append("not all committed") }
        if let pullRequest { parts.append("PR #\(pullRequest.number)") }
        return parts.joined(separator: " · ")
    }
}
