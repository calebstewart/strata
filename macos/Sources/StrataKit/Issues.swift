import Foundation
import Observation

/// An open issue of the project's repository. Its words were written on
/// GitHub, and are shown as plain text.
nonisolated struct GitHubIssue: Decodable, Equatable, Sendable {
    nonisolated struct Label: Decodable, Equatable, Hashable, Sendable {
        var name: String
        /// `rrggbb`, or empty.
        var color: String
    }

    /// What has taken it: a session (`kind` is `session`) or a pull request
    /// (`pull`).
    nonisolated struct Taken: Decodable, Equatable, Sendable {
        var kind: String
        var agent: String?
        var title: String?
        var state: String?
        var number: Int?
        var url: String?
    }

    var number: Int
    var title: String
    var url: String
    var labels: [Label]
    var comments: Int
    var plusOne: Int
    var updatedAt: Double?
    var taken: Taken?
}

/// `project.issues`' answer (docs/protocol.md, "Open issues").
public nonisolated struct IssueList: Decodable, Equatable, Sendable {
    /// GitHub could not be read just now: this is the list from before.
    nonisolated struct Stale: Decodable, Equatable, Sendable {
        var reason: String
        var until: Double?
    }

    /// `owner/name`
    var repo: String
    var issues: [GitHubIssue]
    /// How many there are, listed or not.
    var total: Int
    var fetchedAt: Double
    var stale: Stale?
}

public nonisolated struct IssueQuery: Encodable, Equatable, Sendable {
    var project: Int
    var sort: String
    var label: String?
    var refresh: Bool?
}

/// A session's card, built from an issue.
public nonisolated struct IssueCard: Decodable, Equatable, Sendable {
    var issue: Int
    var title: String
    var branch: String
    var brief: String
    var url: String
    var taken: GitHubIssue.Taken?
}

/// The issue a card was built from.
nonisolated struct IssueSource: Equatable, Sendable {
    var project: Int
    var number: Int
    var repo: String
    var url: String
    /// The conversation that filed it, for a card opened from its receipt.
    var origin: IntakePoint?
}

public protocol IssueBackend: AnyObject {
    func issues(_ query: IssueQuery) async throws -> IssueList
    /// Reads the issue again. `repo` is where it was listed.
    func card(ofIssue number: Int, of project: Int, in repo: String) async throws -> IssueCard
    /// Returns the new session's agent. It ends the conversation `intake`,
    /// which filed the issue.
    func start(issue number: Int, of project: Int, _ card: Proposal, from intake: String?) async throws -> String
}

extension Daemon: IssueBackend {
    private nonisolated struct Wanted: Encodable {
        var project: Int
        var issue: Int
        var repo: String
    }

    private nonisolated struct StartedIssue: Decodable, Sendable { var agent: String }

    public func issues(_ query: IssueQuery) async throws -> IssueList {
        try await call("project.issues", query)
    }

    public func card(ofIssue number: Int, of project: Int, in repo: String) async throws -> IssueCard {
        try await call("project.issue.card", Wanted(project: project, issue: number, repo: repo))
    }

    public func start(
        issue number: Int, of project: Int, _ card: Proposal, from intake: String?
    ) async throws -> String {
        try await call(
            "project.issue.start", ProposalStart(card, project: project, issue: number, intake: intake),
            returning: StartedIssue.self
        ).agent
    }
}

/// The project's open issues, and the cards built from them
/// (shell/agents/IssueList.qml).
@Observable
final class IssuesModel {
    /// Why there is no list.
    struct Failure: Equatable {
        var reason: String
        var message: String
        var until: Double?

        init(_ error: any Error) {
            let error = error as? CallError
            // The daemon does not know the method.
            reason = error?.code == -32601 ? "old_core" : error?.data?.reason ?? "other"
            message = error?.message ?? "GitHub could not be read."
            until = error?.data?.until
        }

        /// The project has no issues to list, which is said only once.
        var isForGood: Bool { ["no_origin", "not_github", "old_core"].contains(reason) }
    }

    struct Chip: Equatable {
        var label: GitHubIssue.Label
        var count: Int
    }

    private struct Shown: Equatable {
        var sort = "updated"
        var label: String?
    }

    private(set) var list: IssueList?
    private(set) var failure: Failure?
    private(set) var isLoading = false
    /// The failure was said before.
    private(set) var isQuiet = false
    /// What the user picked. The list may still be the one from before.
    private var picked = Shown()
    /// What the list was read with.
    @ObservationIgnored private var shown = Shown()
    @ObservationIgnored private var request = 0
    @ObservationIgnored private var isRefreshing = false
    /// The labels of the list without a filter, most used first.
    private(set) var labels: [Chip] = []
    private var labelled = 0

    /// The issue whose card is on its way.
    private(set) var opening: Int?
    private(set) var starting: Set<Int> = []
    /// The cards, by issue: the one shown, and others that were edited.
    private var cards: [Int: ProposalModel] = [:]
    private(set) var selected: Int?
    /// Sessions started here, whose first prompt is a brief.
    @ObservationIgnored private(set) var briefed: Set<String> = []
    /// The sessions on issues that the list may not have yet, by issue.
    private(set) var sessions: [Int: String] = [:]
    /// When the rows last moved: a click soon after was meant for another.
    @ObservationIgnored var settledAt = ContinuousClock.now
    /// The conversation that has the tab.
    private var conversation: String?

    /// Another order or label could not be read, and the list stays.
    @ObservationIgnored var onError: (String) -> Void = { _ in }
    /// Cards were closed, maybe the one shown.
    @ObservationIgnored var onClose: () -> Void = {}
    @ObservationIgnored private let project: Int
    @ObservationIgnored private let backend: any IssueBackend

    init(project: Int, backend: any IssueBackend) {
        self.project = project
        self.backend = backend
    }

    var sort: String { picked.sort }
    var label: String? { picked.label }
    var isVisible: Bool { !strays.isEmpty || list != nil || !isQuiet && (isLoading || failure != nil) }

    // MARK: The list

    /// The tab is shown.
    func appear() { isQuiet = failure?.isForGood == true }

    func choose(sort: String) {
        guard sort != picked.sort else { return }
        picked.sort = sort
        fetch()
    }

    func choose(label: String?) {
        guard label != picked.label else { return }
        picked.label = label
        fetch()
    }

    /// Asks for the list. The daemon has it for five minutes, unless this is
    /// to `refresh` it.
    func fetch(refresh: Bool = false) {
        request += 1
        let (number, asked) = (request, picked)
        // The answer that would have been fresh is not waited for.
        isRefreshing = isRefreshing || refresh
        isLoading = true
        let query = IssueQuery(
            project: project, sort: asked.sort, label: asked.label, refresh: isRefreshing ? true : nil)
        Task {
            let answer: Result<IssueList, any Error>
            do { answer = .success(try await backend.issues(query)) } catch { answer = .failure(error) }
            guard number == request else { return }
            isLoading = false
            isRefreshing = false
            switch answer {
            case .success(let list): show(list, asked)
            case .failure(let error): failed(error)
            }
        }
    }

    private func show(_ new: IssueList, _ asked: Shown) {
        if new.issues.map(\.number) != list?.issues.map(\.number)
            || new.issues.map({ $0.taken == nil }) != list?.issues.map({ $0.taken == nil })
        {
            settledAt = .now
        }
        // They are another repository's.
        closeCards(notOf: new.repo)
        shown = asked
        if list != new { list = new }
        failure = nil
        isQuiet = false
        guard asked.label == nil else { return }
        labelled = new.issues.count
        labels = Dictionary(grouping: new.issues.flatMap(\.labels), by: \.name)
            .map { Chip(label: $1[0], count: $1.count) }
            .sorted {
                $0.count != $1.count
                    ? $0.count > $1.count : $0.label.name.localizedCompare($1.label.name) == .orderedAscending
            }
    }

    private func failed(_ error: any Error) {
        let failure = Failure(error)
        if list != nil, picked != shown {
            picked = shown
            return onError(Self.why(error, failure))
        }
        // It is asked for again once the daemon is back.
        if error as? CallError == .disconnected { return }
        list = nil
        self.failure = failure
        if !failure.isForGood { isQuiet = false }
    }

    private static func why(_ error: any Error, _ failure: Failure) -> String {
        if (error as? CallError)?.code == -32602 { return "GitHub can't list issues by that label." }
        return switch failure.reason {
        case "rate_limited": "GitHub's rate limit is used up; showing the list from before."
        case "unreachable": "Can't reach GitHub; showing the list from before."
        case "no_token": "strata has no GitHub token; sign in with gh auth login."
        case "refused": "GitHub refused strata's token; sign in again with gh auth login."
        default: failure.message
        }
    }

    /// The labels to filter by, but for those on nearly every issue. One the
    /// daemon would refuse is left out.
    var chips: [Chip] {
        labels.filter { chip in
            let name = chip.label.name
            return !(labelled >= 5 && Double(chip.count) > 0.8 * Double(labelled))
                && (1...50).contains(name.count)
                && !name.unicodeScalars.contains { $0 == "\"" || $0 == "\\" || $0.value < 32 || $0.value == 127 }
        }
    }

    /// `area: agents` as `agents`, where every chip is an `area:`.
    func name(ofChip name: String) -> String {
        let prefixes = chips.map { $0.label.name.prefix { $0 != ":" } }
        guard prefixes.count > 1, Set(prefixes).count == 1, let prefix = prefixes.first, !prefix.isEmpty,
            chips.allSatisfy({ $0.label.name.contains(":") }), name.hasPrefix(prefix + ":")
        else { return name }
        return name.dropFirst(prefix.count + 1).trimmingCharacters(in: .whitespaces)
    }

    /// Labels on nearly every listed issue, which say nothing about one.
    var commonLabels: Set<String> {
        guard let issues = list?.issues, issues.count >= 5 else { return [] }
        return Set(
            Dictionary(grouping: issues.flatMap(\.labels), by: \.name)
                .filter { Double($1.count) > 0.8 * Double(issues.count) }.keys)
    }

    var hasPriorities: Bool {
        list?.issues.contains { issue in
            issue.labels.contains { label in
                let parts = label.name.split(separator: ":", maxSplits: 1)
                return parts.count == 2
                    && parts[0].trimmingCharacters(in: .whitespaces).lowercased() == "priority"
            }
        } ?? false
    }

    /// The page at `url`, if it is one of the repository's.
    static func page(_ url: String, in repo: String) -> URL? {
        guard !repo.isEmpty, url.hasPrefix("https://github.com/\(repo)/"), !url.contains("..") else { return nil }
        return URL(string: url)
    }

    /// The page of all the issues, as one of them has it.
    var allPage: URL? {
        guard let list, let issue = list.issues.first else { return nil }
        return Self.page(issue.url, in: list.repo)?.deletingLastPathComponent()
    }

    // MARK: The cards

    /// The one in sight. While a conversation has the tab, that is only one
    /// opened from its receipt.
    var card: ProposalModel? {
        guard let card = selected.flatMap({ cards[$0] }), !card.isSpent,
            conversation == nil || card.issue?.origin?.agent == conversation
        else { return nil }
        return card
    }

    /// It has a card that was edited, which is not in sight.
    func hasEdits(_ number: Int) -> Bool {
        number != selected && cards[number].map { $0.isEdited && !$0.isSpent } ?? false
    }

    /// Issues whose edited card has no row to click.
    var strays: [Int] {
        let listed = Set(list?.issues.map(\.number) ?? [])
        return cards.keys.filter { !listed.contains($0) && hasEdits($0) }.sorted()
    }

    private func closeCards(notOf repo: String) {
        let old = cards.filter { $1.issue?.repo != repo && $1.isIdle }
        guard !old.isEmpty else { return }
        let edited = old.filter { $1.isEdited }.keys.sorted()
        for number in old.keys { drop(number) }
        if !edited.isEmpty {
            let numbers = edited.map { "#\($0)" }.joined(separator: ", ")
            onError("This project's origin is \(repo) now: what you edited for \(numbers) of the one before is gone.")
        }
        onClose()
    }

    /// The session at work on the card's issue.
    func taker(of card: ProposalModel) -> GitHubIssue.Taken? {
        // Its own session is told of before its start is answered.
        guard !card.isStarting else { return nil }
        return list?.issues.first { $0.number == card.issue?.number }?.taken.flatMap { $0.kind == "session" ? $0 : nil }
    }

    /// Shows the card there is of an issue. `false` if there is none.
    func reopen(_ number: Int) -> Bool {
        guard cards[number] != nil else { return false }
        if selected != number { select(number) }
        return true
    }

    func show(_ card: ProposalModel) {
        guard let number = card.issue?.number else { return }
        cards[number] = card
        select(number)
    }

    private func select(_ number: Int) {
        // What was edited waits for its row's next click.
        if let selected, selected != number, let old = cards[selected], old.isIdle, !old.isEdited {
            drop(selected)
        }
        selected = number
    }

    func drop(_ number: Int) {
        cards[number] = nil
        if selected == number { selected = nil }
    }

    /// Whether the card of an issue may be read now: one at a time.
    func claim(_ number: Int) -> Bool {
        guard opening == nil, !starting.contains(number) else { return false }
        opening = number
        return true
    }

    func release() { opening = nil }

    func begin(_ number: Int) { starting.insert(number) }
    func end(_ number: Int) { starting.remove(number) }

    /// A session is on it.
    func took(_ number: Int, _ agent: String) { sessions[number] = agent }

    /// Its row goes under Taken at once, so that it is not started again.
    func started(_ number: Int, as agent: String, titled title: String) {
        briefed.insert(agent)
        took(number, agent)
        drop(number)
        if let index = list?.issues.firstIndex(where: { $0.number == number }) {
            list?.issues[index].taken = GitHubIssue.Taken(kind: "session", agent: agent, title: title, state: "running")
            settledAt = .now
        }
        fetch()
    }

    /// `conversation` has the tab now, and `filed` is the issue its receipt
    /// is of. What was edited waits; another card goes with where it was
    /// opened: the list, or that receipt.
    func update(conversation: String?, filed: Int?) {
        if conversation != self.conversation { self.conversation = conversation }
        guard let selected, let card = cards[selected], card.isIdle, !card.isEdited else { return }
        let stays = card.issue?.origin.map { $0.agent == conversation && filed == selected } ?? (conversation == nil)
        if !stays { drop(selected) }
    }
}

// MARK: The window's part

extension AgentModel {
    var issues: IssuesModel { intake.issues }

    /// A click on a row: its card, or what took it.
    func open(_ issue: GitHubIssue) {
        guard let taken = issue.taken else {
            if !reopen(issue.number), let repo = issues.list?.repo, issues.claim(issue.number) {
                Task {
                    // A conversation may have begun meanwhile.
                    if let card = await card(of: issue.number, in: repo), !intake.isStarted {
                        replaceCard { issues.show(card) }
                    }
                }
            }
            return
        }
        if let agent = taken.agent {
            show(agent)
            // It was closed since.
            if !sessions.contains(where: { $0.id == agent }) { issues.fetch() }
        } else if let url = taken.url {
            browse(url)
        }
    }

    /// Shows the card there is of an issue. `false` if there is none.
    @discardableResult
    func reopen(_ number: Int) -> Bool { replaceCard { issues.reopen(number) } }

    private func replaceCard<Result>(_ change: () -> Result) -> Result {
        defer { noteShownCard() }
        return change()
    }

    /// Start on a row: its card as it is, unless one is open or was edited.
    func quickStart(_ issue: GitHubIssue) {
        guard issue.taken == nil, !issues.starting.contains(issue.number),
            .now - issues.settledAt >= ProposalModel.grace
        else { return }
        if issue.number == issues.selected, let card = issues.card {
            Task { await start(card, inBackground: false) }
        } else if !reopen(issue.number), let repo = issues.list?.repo, issues.claim(issue.number) {
            Task {
                guard let card = await card(of: issue.number, in: repo) else { return }
                // The click was for this one.
                card.arrived = .now - ProposalModel.grace
                await start(card, inBackground: false)
            }
        }
    }

    /// Reads the card of an issue that was claimed.
    private func card(
        of number: Int, in repo: String, from origin: IntakePoint? = nil
    ) async -> ProposalModel? {
        defer { issues.release() }
        say(nil, on: .intake)
        do {
            let card = try await backend.card(ofIssue: number, of: project, in: repo)
            // Someone was faster.
            if let agent = card.taken?.agent {
                issues.took(number, agent)
                issues.fetch()
                if selected == .intake { show(agent) }
                return nil
            }
            return ProposalModel(
                Proposal(
                    title: card.title, branch: card.branch, brief: card.brief,
                    proposedAt: (Date.now.timeIntervalSince1970 * 1000).rounded()),
                of: "",
                from: .issue(IssueSource(project: project, number: number, repo: repo, url: card.url, origin: origin)))
        } catch {
            say(StrataKit.text(of: error), on: .intake)
            return nil
        }
    }

    /// Starts a session for the issue a change filed, or shows its card first,
    /// beside the conversation.
    func openIssue(of receipt: GithubReceipt, editing: Bool) async {
        guard let number = receipt.filed, let part = intake.part, part.githubReceipt == receipt,
            .now - cards.receiptArrived >= ProposalModel.grace, !reopen(number), issues.claim(number)
        else { return }
        let origin = IntakePoint(agent: part.agent, prompts: part.prompts ?? 0)
        guard let card = await card(of: number, in: receipt.repo, from: origin) else { return }
        guard editing else {
            // The click was for this one.
            card.arrived = .now - ProposalModel.grace
            return await start(card, inBackground: false)
        }
        // They went on meanwhile.
        guard intake.part?.githubReceipt == receipt else { return }
        let before = issues.card
        replaceCard { issues.show(card) }
        if let old = before?.issue?.number, issues.hasEdits(old) {
            note("What you edited for #\(old) is in the list of open issues once this conversation ends.", on: .intake)
        }
    }

    /// The conversation to end with a session started from it, unless it has
    /// gone on.
    func current(_ point: IntakePoint?) -> String? {
        guard let point, let part = intake.part, part.agent == point.agent, part.prompts ?? 0 == point.prompts
        else { return nil }
        return part.agent
    }

    /// The session on an issue: as strata told of it, or whose branch names
    /// it.
    func session(onIssue issue: Int) -> String? {
        let known = [issues.sessions[issue], issues.list?.issues.first { $0.number == issue }?.taken?.agent]
        return known.compactMap(\.self).first { id in sessions.contains { $0.id == id } }
            ?? sessions.first { Self.names(branch: $0.branch ?? "", issue) }?.id
    }

    /// `issue-12` anywhere in it, or `12-` at its start, as strata has it.
    static func names(branch: String, _ issue: Int) -> Bool {
        let parts = branch.lowercased().split(omittingEmptySubsequences: false) { "-_/.".contains($0) }
        let number = String(issue)
        return parts.count > 1 && parts[0] == number
            || zip(parts, parts.dropFirst()).contains { $0 == "issue" && $1 == number }
    }

    /// Puts the issue to the orchestrator, which reads it for itself. What
    /// was edited is there again once the conversation ends.
    func talk(through card: ProposalModel) {
        guard let issue = card.issue, card.isIdle else { return }
        guard let agent = intake.agent?.id else {
            return say(
                intake.error ?? "The project's intake is not open yet. Try again in a moment.", on: .intake)
        }
        guard let proposal = card.beginClosing() else { return }
        attempt(on: .intake) { [weak self] backend in
            do {
                try await backend.prompt(
                    agent: agent, "Let's scope issue #\(issue.number) before starting it.", attachments: [])
                card.closed(proposal, !card.isEdited)
                if card.isSpent { self?.issues.drop(issue.number) }
                self?.noteShownCard()
            } catch {
                card.closed(proposal, false)
                throw error
            }
        }
        onFocus()
    }

    /// Opens a page of the repository in the browser.
    func browse(_ url: String) {
        if let repo = issues.list?.repo, let page = IssuesModel.page(url, in: repo) { onBrowse(page) }
    }

    func browse(_ issue: IssueSource) {
        if let page = IssuesModel.page(issue.url, in: issue.repo) { onBrowse(page) }
    }

    func browseAllIssues() { issues.allPage.map(onBrowse) }
}
