import AppKit
import Observation

/// A change on GitHub that intake proposes. Nothing is posted until the user
/// approves it.
public nonisolated struct GithubWrite: Decodable, Equatable, Sendable {
    /// An issue or pull request, as GitHub has it.
    nonisolated struct Item: Decodable, Equatable, Sendable {
        var number: Int
        var title: String
        var state: String
        var pull: Bool?
        var labels: [String]?
    }

    enum Kind { case create, update, close }

    var id: Int
    /// `owner/name`
    var repo: String
    var kind: String
    var proposedAt: Double
    /// A new issue's, or an edit's where it changes them.
    var title: String?
    var body: String?
    var labels: [String]?
    /// The issue an edit is of.
    var issue: Item?
    /// What a close closes, what that is a duplicate of, and what it posts.
    var target: Item?
    var original: Item?
    var comment: String?

    /// What it does, if a card can show all of it.
    var action: Kind? {
        switch kind {
        case "create" where title != nil && body != nil && labels != nil: .create
        case "update" where issue != nil && (title != nil || body != nil || labels != nil): .update
        case "close_duplicate" where target != nil && original != nil && comment != nil: .close
        default: nil
        }
    }

    /// A label of an edited issue, and what becomes of it.
    nonisolated struct Label: Equatable {
        enum Change { case kept, added, removed }
        var name: String
        var change: Change
    }

    var labelChanges: [Label] {
        guard let labels, let issue else { return [] }
        let now = issue.labels ?? []
        func has(_ list: [String], _ name: String) -> Bool {
            list.contains { $0.lowercased() == name.lowercased() }
        }
        return labels.map { Label(name: $0, change: has(now, $0) ? .kept : .added) }
            + now.filter { !has(labels, $0) }.map { Label(name: $0, change: .removed) }
    }
}

/// How the last change the user approved ended, until their next prompt.
public nonisolated struct GithubReceipt: Decodable, Equatable, Sendable {
    /// All of it was written.
    var ok: Bool
    var text: String
    var url: String?
    var number: Int?
    /// `number` is an issue it filed.
    var created: Bool
    var repo: String

    /// The issue it filed, which a session can be started for.
    var filed: Int? { created ? number.flatMap { $0 > 0 ? $0 : nil } : nil }
    var page: URL? { Self.page(url) }

    /// The page the daemon named, if it is one on GitHub.
    static func page(_ address: String?) -> URL? {
        guard let address, address.hasPrefix("https://github.com/"), let url = URL(string: address),
            url.host() == "github.com"
        else { return nil }
        return url
    }
}

/// A message that intake wants to send to a session. Nothing is sent until
/// the user does.
public nonisolated struct IntakeMessage: Decodable, Equatable, Sendable {
    nonisolated struct Target: Decodable, Equatable, Sendable {
        var agent: String
        var title: String
        var branch: String?
        /// It runs in a terminal, not in strata's host.
        var terminal: Bool?
    }

    var id: Int
    var to: Target
    var text: String
    /// Every session it could go to.
    var targets: [Target]
    /// What strata adds after the text.
    var mark: String
    var proposedAt: Double
}

public nonisolated struct MessageReceipt: Decodable, Equatable, Sendable {
    /// `sending`, `sent`, `failed`, `declined` or `dropped`.
    var status: String
    var text: String
    var agent: String?
}

/// The card for a session on an issue, as strata fills it in.
public nonisolated struct IssueCard: Decodable, Equatable, Sendable {
    nonisolated struct Taken: Decodable, Equatable, Sendable {
        var kind: String
        var agent: String?
    }

    var issue: Int
    var title: String
    var branch: String
    var brief: String
    var url: String?
    /// The session that is on it already.
    var taken: Taken?
}

/// An intake conversation as it was at some point: one that had a prompt
/// since has gone on.
nonisolated struct IntakePoint: Equatable, Sendable {
    var agent: String
    var prompts: Int
}

// MARK: What is sent

/// A change as the user approved it: only the fields the card has.
public nonisolated struct GithubApproval: Encodable, Equatable, Sendable {
    var project: Int
    var id: Int
    var title: String?
    var body: String?
    var labels: [String]?
}

public nonisolated struct MessageSend: Encodable, Equatable, Sendable {
    var project: Int
    var id: Int
    /// The session's agent.
    var to: String
    var text: String
}

/// What the cards for a GitHub change and a message ask of the daemon.
public protocol IntakeCardBackend: AnyObject {
    func approve(_ approval: GithubApproval) async throws
    func decline(githubWrite id: Int, of project: Int) async throws
    func send(_ message: MessageSend) async throws
    func decline(message id: Int, of project: Int) async throws
    func card(ofIssue issue: Int, in repo: String, of project: Int) async throws -> IssueCard
    /// Returns the new session's agent. It ends the conversation `intake`,
    /// which filed the issue.
    func start(issue: Int, of project: Int, _ card: Proposal, from intake: String?) async throws -> String
}

nonisolated struct IssueStart: Encodable, Equatable, Sendable {
    var project: Int
    var issue: Int
    var title: String
    var branch: String
    var brief: String
    var model: String?
    var mode: String?
    var intake: String?
}

extension Daemon: IntakeCardBackend {
    private nonisolated struct IssueQuery: Encodable {
        var project: Int
        var issue: Int
        var repo: String
    }
    private nonisolated struct StartedIssue: Decodable, Sendable { var agent: String }

    public func approve(_ approval: GithubApproval) async throws {
        try await run("project.intake.github.approve", approval)
    }

    public func decline(githubWrite id: Int, of project: Int) async throws {
        try await run("project.intake.github.decline", ["project": project, "id": id])
    }

    public func send(_ message: MessageSend) async throws {
        try await run("project.intake.message.send", message)
    }

    public func decline(message id: Int, of project: Int) async throws {
        try await run("project.intake.message.decline", ["project": project, "id": id])
    }

    public func card(ofIssue issue: Int, in repo: String, of project: Int) async throws -> IssueCard {
        try await call("project.issue.card", IssueQuery(project: project, issue: issue, repo: repo))
    }

    public func start(
        issue: Int, of project: Int, _ card: Proposal, from intake: String?
    ) async throws -> String {
        try await call(
            "project.issue.start",
            IssueStart(
                project: project, issue: issue, title: card.title, branch: card.branch, brief: card.brief,
                model: card.model, mode: card.mode, intake: intake), returning: StartedIssue.self
        ).agent
    }
}

// MARK: The card

nonisolated extension String {
    /// The text without what takes no space or turns its direction, which
    /// would be sent unseen. An emoji keeps what joins it.
    var visible: String {
        var out = String.UnicodeScalarView()
        let (joiner, picture): (Unicode.Scalar, Unicode.Scalar) = ("\u{200D}", "\u{FE0F}")
        for character in self {
            let isEmoji = character.unicodeScalars.contains { $0.properties.isEmoji && $0.value > 0xFF }
            for scalar in character.unicodeScalars {
                let isHidden =
                    switch scalar.properties.generalCategory {
                    case .control: scalar != "\n" && scalar != "\t"
                    case .format: true
                    default: scalar.properties.isDefaultIgnorableCodePoint
                    }
                // Not a row of them, which would say something unseen too.
                let joins =
                    isEmoji && out.last != joiner
                    && (scalar == joiner || scalar == picture && out.last != picture)
                if !isHidden || joins { out.append(scalar) }
            }
        }
        return String(out)
    }
}

/// What intake asks to do in the user's name.
nonisolated enum Ask: Equatable, Sendable {
    case write(GithubWrite)
    case message(IntakeMessage)
}

/// The card of a GitHub change or a message, and what the user makes of it
/// (shell/agents/GithubWriteCard.qml, MessageCard.qml). It is of one
/// proposal only: another has a card of its own.
@Observable
final class AskModel {
    enum Answer: Equatable {
        case approve(GithubApproval)
        case send(MessageSend)
    }

    /// The intake conversation that asks.
    let agent: String
    let ask: Ask
    var title: String
    /// Of an issue, or the message.
    var text: String
    private(set) var labels: [String]
    /// The session the message goes to.
    private(set) var recipient: String
    /// Characters nobody could see that were taken out.
    let hidden: Int
    private let loaded: (title: String, text: String)

    /// It is on its way.
    private(set) var isApproving = false
    private(set) var isDeclining = false
    /// Which the daemon has yet to tell.
    private(set) var isAnswered = false
    private(set) var error: String?
    /// Why it cannot be answered any more. It is there for what was typed.
    private(set) var gone: String?
    /// The daemon said that it waits, and has been there since.
    private(set) var isCurrent = true
    private(set) var wasCutOff = false
    /// The connection went while it was on its way.
    private(set) var isUncertain = false
    @ObservationIgnored var hasKeyboard = false
    @ObservationIgnored var arrived = ContinuousClock.now

    init(_ ask: Ask, of agent: String) {
        self.agent = agent
        self.ask = ask
        let given: (title: String, text: String)
        switch ask {
        case .write(let write):
            given = (write.title ?? "", write.body ?? "")
            labels = write.labels ?? []
            recipient = ""
        case .message(let message):
            given = ("", message.text)
            labels = []
            recipient = message.to.agent
        }
        loaded = (given.title.visible, given.text.visible)
        hidden =
            given.title.unicodeScalars.count - loaded.title.unicodeScalars.count
            + given.text.unicodeScalars.count - loaded.text.unicodeScalars.count
        title = loaded.title
        text = loaded.text
    }

    var write: GithubWrite? { if case .write(let write) = ask { write } else { nil } }
    var message: IntakeMessage? { if case .message(let message) = ask { message } else { nil } }

    var hasTitle: Bool { write?.action != nil && write?.title != nil }
    var hasText: Bool { message != nil || write?.action != nil && write?.body != nil }
    var isEdited: Bool {
        title != loaded.title || text != loaded.text || labels != write?.labels ?? []
            || recipient != message?.to.agent ?? ""
    }

    var target: IntakeMessage.Target? {
        message.flatMap { message in ([message.to] + message.targets).first { $0.agent == recipient } }
    }

    var isIdle: Bool { !isApproving && !isDeclining && !isAnswered && gone == nil }

    var isReady: Bool {
        isIdle && isCurrent && (message != nil || write?.action != nil)
            && (!hasTitle || !Self.trim(title).isEmpty) && (!hasText || !Self.trim(text).isEmpty)
    }

    /// Whether it has been there for long enough to be what a key or a click
    /// was meant for.
    var isSettled: Bool { .now - arrived >= ProposalModel.grace }

    func remove(label: String) {
        if isIdle, write?.action == .create { labels.removeAll { $0 == label } }
    }

    func choose(_ agent: String) {
        guard isIdle, agent != recipient, message?.targets.contains(where: { $0.agent == agent }) == true
        else { return }
        recipient = agent
        arrived = .now
    }

    private static func trim(_ text: String) -> String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// Takes out what was pasted and cannot be seen, and says so. Whether
    /// there was any: the user looks at what is left before it goes.
    private func takeOutHidden() -> Bool {
        func count(_ text: String) -> Int { text.unicodeScalars.count }
        let seen = (title: title.visible, text: text.visible)
        let hidden = count(title) - count(seen.title) + count(text) - count(seen.text)
        guard hidden > 0 else { return false }
        (title, text) = seen
        error =
            (hidden == 1 ? "1 character that cannot be seen was" : "\(hidden) characters that cannot be seen were")
            + " taken out of your text. Nothing has gone yet: look at it, and try again."
        arrived = .now
        return true
    }

    /// The card as it is, to send, unless it may not be now.
    func begin(in project: Int) -> Answer? {
        guard isReady, isSettled, !takeOutHidden() else { return nil }
        isApproving = true
        error = nil
        switch ask {
        case .write(let write):
            return .approve(
                GithubApproval(
                    project: project, id: write.id, title: hasTitle ? Self.trim(title) : nil,
                    body: hasText ? Self.trim(text) : nil, labels: write.action == .create ? labels : nil))
        case .message(let message):
            return .send(MessageSend(project: project, id: message.id, to: recipient, text: Self.trim(text)))
        }
    }

    func beginDeclining() -> Bool {
        guard isIdle, isCurrent, isSettled else { return false }
        isDeclining = true
        error = nil
        return true
    }

    func answered() {
        (isApproving, isDeclining) = (false, false)
        isAnswered = true
    }

    func failed(_ error: any Error) {
        isUncertain = isApproving && error as? CallError == .disconnected
        (isApproving, isDeclining) = (false, false)
        self.error =
            !isUncertain
            ? StrataKit.text(of: error)
            : "The connection to strata was lost. "
                + (message == nil
                    ? "It may have been posted: look on GitHub before trying again."
                    : "It may have been sent: look at that session before trying again.")
        arrived = .now
    }

    /// Nobody tells any more whether it still waits.
    func lose(cutOff: Bool) {
        isCurrent = false
        if cutOff { wasCutOff = true }
    }

    /// It stays only for what was typed. What its last answer came to says
    /// to try again, which no longer holds.
    func go(_ why: String) { (gone, error) = (why, nil) }

    /// The daemon says that it waits.
    func confirm() { (isCurrent, wasCutOff, isUncertain) = (true, false, false) }

    /// What to say of a card that went without an answer.
    var loss: String {
        let nothing = message == nil ? "nothing was posted" : "nothing was sent"
        let what = message == nil ? "The GitHub change" : "The message"
        if isUncertain {
            return "strata restarted while this was on its way. "
                + (message == nil
                    ? "Look on GitHub whether it was posted." : "Look at that session whether it was sent.")
        }
        if wasCutOff { return "\(what) that waited for you is gone, since strata restarted: \(nothing)." }
        return "\(what) no longer waits for you: \(nothing) from here."
    }
}

/// What the project's tab shows of intake's cards, beside its proposal's.
@Observable
final class IntakeCards {
    fileprivate(set) var ask: AskModel?
    /// An issue's card, opened from the receipt of the change that filed it.
    var issue: ProposalModel?
    /// The issue whose card is being read, or whose session is starting.
    fileprivate(set) var opening: Int?
    /// The sessions started here, by their issue.
    var sessions: [Int: String] = [:]
    /// The state of each session of the project, in a terminal too.
    private(set) var states: [String: String] = [:]
    @ObservationIgnored fileprivate var receipt: GithubReceipt?
    /// The card that was shown last, a proposal's or one of intake's.
    @ObservationIgnored fileprivate weak var shown: AnyObject?
    /// A click before the receipt came was not for its buttons.
    @ObservationIgnored var receiptArrived = ContinuousClock.now

    func update(_ agents: [Agent], of project: Int) {
        var states: [String: String] = [:]
        for agent in agents where agent.projectId == project {
            if let id = agent.id { states[id] = agent.needsYou ? "waiting_input" : agent.state }
        }
        if states != self.states { self.states = states }
    }
}

// MARK: The window's part

extension AgentModel {
    /// The GitHub change or message shown above the reply box.
    var ask: AskModel? { selected == .intake ? cards.ask.flatMap { $0.isAnswered ? nil : $0 } : nil }

    /// How the last ones ended. A card goes before them, but an issue's only
    /// before the receipt it is from.
    var receipts: (github: GithubReceipt?, message: MessageReceipt?) {
        selected == .intake ? intakeReceipts : (nil, nil)
    }

    /// Those of the project's tab, whether or not it is the one shown.
    private var intakeReceipts: (github: GithubReceipt?, message: MessageReceipt?) {
        guard cards.ask.map(\.isAnswered) ?? true, let part = intake.part else { return (nil, nil) }
        guard let card = card(on: .intake) else { return (part.githubReceipt, part.messageReceipt) }
        guard case .issue(let issue, _) = card.source else { return (nil, nil) }
        return (part.githubReceipt?.filed == issue.issue ? nil : part.githubReceipt, part.messageReceipt)
    }

    /// Call it when another card may be shown. A key or a click until now was
    /// not for one that comes up, also when it was only behind another.
    func noteShownCard() {
        let shown: AnyObject? = ask ?? card
        guard shown !== cards.shown else { return }
        // The keyboard would go with an issue's card that is only hidden.
        if let hidden = cards.issue, hidden === cards.shown, hidden.hasKeyboard {
            hidden.hasKeyboard = false
            if selected == .intake { onFocus() }
        }
        cards.shown = shown
        (shown as? AskModel)?.arrived = .now
        (shown as? ProposalModel)?.arrived = .now
    }

    private var pendingAsk: Ask? {
        intake.part.flatMap { $0.message.map(Ask.message) ?? $0.githubWrite.map(Ask.write) }
    }

    /// Something waits behind a card that is only there for what was typed.
    var hasNextCard: Bool {
        pendingAsk != nil || intake.part.flatMap { proposals[$0.agent] } != nil || cards.issue != nil
    }

    /// `isNews`: the daemon has just told of the conversation.
    func updateAsk(isNews: Bool = false) {
        updateReceipt()
        defer { noteShownCard() }
        let agent = intake.part?.agent
        if let ask = cards.ask {
            if agent == ask.agent, pendingAsk == ask.ask {
                if isNews { ask.confirm() }
                return
            }
            // What came of it is about to be told, or it is kept.
            if ask.isApproving || ask.isDeclining || ask.gone != nil { return }
            // The user parked or closed it, or answered.
            let isMeant = ask.isAnswered || intake.isChanging && agent != ask.agent
            let why = why(ask)
            if !isMeant, ask.isEdited {
                let verb = ask.message == nil ? "approved" : "sent"
                return ask.go(why ?? "The orchestrator asks for something else now: this can no longer be \(verb).")
            }
            cards.ask = nil
            // The keyboard would go with it.
            if ask.hasKeyboard { onFocus() }
            showPendingAsk()
            if !isMeant, let why, !isTold(ask) { say(why, on: .intake) }
        } else {
            showPendingAsk()
        }
    }

    private func showPendingAsk() {
        if let agent = intake.part?.agent, let pending = pendingAsk { cards.ask = AskModel(pending, of: agent) }
    }

    /// Why a card went, or `nil` if another took its place.
    private func why(_ ask: AskModel) -> String? {
        guard let part = intake.part, part.agent == ask.agent else {
            return ask.wasCutOff || ask.isUncertain
                ? ask.loss
                : "The conversation ended: " + (ask.message == nil ? "nothing was posted." : "nothing was sent.")
        }
        if let told = ask.message == nil ? part.githubReceipt?.text : part.messageReceipt?.text { return told }
        return pendingAsk != nil && !ask.wasCutOff ? nil : ask.loss
    }

    /// Its receipt says it, where the user sees it.
    private func isTold(_ ask: AskModel) -> Bool {
        guard let part = intake.part, part.agent == ask.agent else { return false }
        return ask.message == nil ? intakeReceipts.github != nil : intakeReceipts.message != nil
    }

    private func updateReceipt() {
        let receipt = intake.part?.githubReceipt
        if receipt != cards.receipt {
            cards.receipt = receipt
            cards.receiptArrived = .now
        }
        // An issue's card goes with the receipt it is from, but not what was
        // typed in it.
        if let card = cards.issue, card.isIdle, !card.isEdited, case .issue(let issue, .some) = card.source,
            receipt?.filed != issue.issue
        {
            cards.issue = nil
            if card.hasKeyboard { onFocus() }
        }
    }

    /// Approves the change or sends the message, as the card has it. Only its
    /// button and the keys in its own fields do.
    func approve(_ ask: AskModel) async {
        guard isConnected, cards.ask === ask, let answer = ask.begin(in: project) else { return }
        say(nil, on: .intake)
        await finish(ask) { [backend] in
            switch answer {
            case .approve(let approval): try await backend.approve(approval)
            case .send(let message): try await backend.send(message)
            }
        }
    }

    func decline(_ ask: AskModel) {
        guard isConnected, cards.ask === ask, ask.beginDeclining() else { return }
        say(nil, on: .intake)
        Task {
            await finish(ask) { [backend, project] in
                switch ask.ask {
                case .write(let write): try await backend.decline(githubWrite: write.id, of: project)
                case .message(let message): try await backend.decline(message: message.id, of: project)
                }
            }
        }
        onFocus()
    }

    private func finish(_ ask: AskModel, _ call: @MainActor () async throws -> Void) async {
        do {
            try await call()
            let hadKeyboard = ask.hasKeyboard
            ask.answered()
            if hadKeyboard { onFocus() }
            updateAsk()
        } catch {
            ask.failed(error)
            updateAsk()
            // Nothing shows the card's own.
            if cards.ask !== ask, self.error(on: .intake) == nil, let why = ask.error { say(why, on: .intake) }
        }
    }

    /// Takes away a card that was only there for what was typed.
    func dismiss(_ ask: AskModel) {
        guard cards.ask === ask, ask.gone != nil else { return }
        cards.ask = nil
        updateAsk()
        onFocus()
    }

    // MARK: The issue it filed

    /// The session on an issue: one started here, or whose branch names it.
    func session(onIssue issue: Int) -> String? {
        if let id = cards.sessions[issue], sessions.contains(where: { $0.id == id }) { return id }
        return sessions.first { Self.names(branch: $0.branch ?? "", issue) }?.id
    }

    /// `issue-12` anywhere in it, or `12-` at its start, as strata has it.
    static func names(branch: String, _ issue: Int) -> Bool {
        let parts = branch.lowercased().split(omittingEmptySubsequences: false) { "-_/.".contains($0) }
        let number = String(issue)
        return parts.count > 1 && parts[0] == number
            || zip(parts, parts.dropFirst()).contains { $0 == "issue" && $1 == number }
    }

    /// Starts a session for the issue a change filed, with the card strata
    /// makes of it, or shows that card first.
    func openIssue(of receipt: GithubReceipt, editing: Bool) async {
        guard let issue = receipt.filed, let part = intake.part, part.githubReceipt == receipt,
            cards.opening == nil, .now - cards.receiptArrived >= ProposalModel.grace
        else { return }
        if editing, let open = cards.issue, open.isEdited || !open.isIdle {
            return say("Start or close the card above first: it has your edits.", on: .intake)
        }
        let point = IntakePoint(agent: part.agent, prompts: part.prompts ?? 0)
        cards.opening = issue
        defer { cards.opening = nil }
        say(nil, on: .intake)
        do {
            let read = try await backend.card(ofIssue: issue, in: receipt.repo, of: project)
            if let taken = read.taken, taken.kind == "session", let agent = taken.agent {
                cards.sessions[issue] = agent
                if selected == .intake { show(agent) }
                return
            }
            let card = ProposalModel(read, of: part.agent, from: point)
            if editing {
                // They went on meanwhile.
                if intake.part?.githubReceipt == receipt { cards.issue = card }
                noteShownCard()
            } else {
                card.arrived = .now - ProposalModel.grace
                await start(card, inBackground: false)
            }
        } catch {
            say(StrataKit.text(of: error), on: .intake)
        }
    }

    /// The conversation to end with a session started from it, unless it has
    /// gone on.
    func current(_ point: IntakePoint?) -> String? {
        guard let point, let part = intake.part, part.agent == point.agent, part.prompts ?? 0 == point.prompts
        else { return nil }
        return part.agent
    }
}
