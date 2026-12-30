import Foundation

/// One agent's changes in its window, and what is done with them
/// (shell/agents/DiffReview.qml). It acts only on what is shown: the daemon
/// is asked again first, and work that changed is shown instead.
@Observable
final class ReviewModel {
    enum Key: Equatable {
        case next, previous, pageDown, pageUp, escape
        /// Shift with the first two.
        case extendNext, extendPrevious
        case left, right, tab, enter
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
    /// Asked once more, for notes that were not sent.
    private var notesAsk: NotesAsk?
    /// Asked for, while the daemon is asked whether it is still what is shown.
    private(set) var checking: ReviewAction?
    /// The pull request that a second `o` sends.
    let ask: PullRequestAsk

    /// Draws the selected file. It keeps its place while something else shows.
    @ObservationIgnored let list: DiffList
    /// On its lines.
    let notes: DiffNotes
    /// Goes back to the conversation.
    @ObservationIgnored var onLeave: () -> Void = {}
    /// Opens a page in the browser.
    @ObservationIgnored var onBrowse: (URL) -> Void = { _ in }
    /// Something failed while the changes were not shown.
    @ObservationIgnored var onLateError: (String) -> Void = { _ in }
    /// The notes that go with `losses`.
    @ObservationIgnored private var lostNotes = UnsentNotes()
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
        notes = DiffNotes(agent: id, store: reviews.notes, backend: backend, list: list, theme: theme)
        list.onKey = { [weak self] in self?.press($0, isRepeat: $1) ?? false }
        notes.review = self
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
        notes.hide()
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
        // One kept from before is shown with the first changes.
        let (before, writing) = (notes.shown, notes.isWritingHere || diff == nil ? notes.draft?.path : nil)
        diff = new
        var seen: [String: Int] = [:]
        files = new.files.map { file in
            defer { seen[file.path, default: 0] += 1 }
            return FileID(path: file.path, nth: seen[file.path] ?? 0)
        }
        var isOther = selected.map { !files.contains($0) } ?? true
        if isOther { selected = files.first }
        // The note being written stays in sight.
        if let writing, selected?.path != writing, let file = files.first(where: { $0.path == writing }) {
            (selected, isOther) = (file, true)
        }
        notes.moved(from: before, isOther: isOther)
        draw(fromTop: isOther)
    }

    func draw(fromTop: Bool) {
        let rows = DiffRow.rows(of: file, in: info.worktree, omitted: diff?.omittedFiles ?? 0)
        list.show(notes.rows(over: rows), fromTop: fromTop)
        notes.mark()
    }

    /// What was asked was about the notes there were.
    func notesChanged() { if let notesAsk, notesAsk.unsent != notes.unsent { forgetLosses() } }

    // MARK: From the user

    func select(_ file: FileID) {
        guard file != selected, files.contains(file) else { return }
        forgetAsk()
        notes.closeEmpty()
        selected = file
        notes.reset()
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
        if key != .letter("x"), notesAsk == nil || key != notesAsk?.key { forgetLosses() }
        if let isTaken = notes.press(key, isRepeat: isRepeat) { return isTaken }
        switch key {
        case .next, .extendNext, .letter("j"): move(1)
        case .previous, .extendPrevious, .letter("k"): move(-1)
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
        case .left, .right, .tab, .enter: return false
        }
        return true
    }

    func act(_ action: ReviewAction) {
        guard !isActing else { return }
        if action == .pullRequest { return pullRequest(from: diff) }
        ask.cancel()
        let asked = notesAsk
        if action == .discard {
            if asked != nil { forgetLosses() }
            return discard()
        }
        forgetLosses()
        // With nothing to look at there is nothing to merge. A review can
        // be closed all the same.
        guard let seen = diff else {
            if action == .dismiss, error != nil { return agrees(to: action, asked) ? start(action) : () }
            notice = ReviewNotice(text: error ?? "The changes are not shown yet.", isError: true)
            return
        }
        guard shownAt.duration(to: .now) >= settling else {
            return askAgain(action, "The changes have only just come up.")
        }
        guard agrees(to: action, asked) else { return }
        // Shown anew by whatever else is read meanwhile.
        let (shown, unsent) = (shownAt, notes.unsent)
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
            guard unsent == notes.unsent else { return askOfNotes(action) }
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
        if !notes.unsent.isEmpty, action != .pullRequest { return askOfNotes(action, why + " ") }
        say(ReviewNotice(text: "\(why) Press \(action.key) again to \(action.verb).", isError: true))
    }

    /// Asks once while there are notes that did not go to the agent.
    private func askOfNotes(_ action: ReviewAction, _ why: String = "", at: ContinuousClock.Instant = .now) {
        let unsent = notes.unsent
        guard !unsent.isEmpty else { return askAgain(action, "The notes are not what they were.") }
        say(ReviewNotice(text: why + unsent.question(action, canSend: true), isError: true))
        notesAsk = NotesAsk(action: action, unsent: unsent, at: at)
    }

    private func agrees(to action: ReviewAction, _ asked: NotesAsk?) -> Bool {
        guard !notes.unsent.isEmpty else { return true }
        guard let asked, asked.action == action, asked.unsent == notes.unsent else {
            askOfNotes(action)
            return false
        }
        if asked.at.duration(to: .now) >= settling { return true }
        askOfNotes(action, at: asked.at)
        return false
    }

    /// The first `x` says what would be lost, and only one pressed after
    /// that is shown discards it.
    private func discard() {
        let (agreed, unsent) = (losses, notes.unsent)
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
            if let agreed, agreed.isSame(as: found), unsent == lostNotes, unsent == notes.unsent { return start(.discard) }
            if case .work(let diff) = found { take(diff, from: read) }
            (losses, lostNotes) = (found, notes.unsent)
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
        if losses != nil || notesAsk != nil {
            losses = nil
            notesAsk = nil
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

    /// Takes back what was said, unless something else was since.
    func drop(notice text: String) { if notice?.text == text { notice = nil } }

    func say(_ notice: ReviewNotice) {
        self.notice = notice
        if notice.isError, !isShown { onLateError(notice.text) }
    }

    /// What it says above its buttons.
    var message: ReviewNotice? {
        if let losses {
            let again = notice.map { $0.text + " " } ?? ""
            let notes = lostNotes.loss.map { " " + $0 } ?? ""
            return ReviewNotice(text: again + losses.question(branch) + notes, isError: true)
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
