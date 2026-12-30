import AppKit
import Observation
import SwiftUI

/// What an agent window asks of the daemon.
public protocol AgentBackend: ModeBackend, MentionBackend, AttachmentBackend, QueueBackend,
    IntakeBackend, IntakeCardBackend, DesignBackend, ReviewBackend
{
    func follow(agent: String) async throws
    func unfollow(agent: String) async throws
    func history(of agent: String, limit: Int) async throws -> History
    func whole(call: String, of agent: String) async throws -> FullCall
    /// Starts an agent in a worktree of its own, and returns its id.
    func spawn(_ start: AgentStart) async throws -> String
    func prompt(agent: String, _ text: String, attachments: [String]) async throws
    /// Takes back the prompts its session ended without taking.
    func unsent(of agent: String) async throws -> [UnsentPrompt]
    func interrupt(agent: String) async throws
    func stop(agent: String) async throws
    func forget(agent: String) async throws
    func rename(agent: String, to title: String) async throws
    func resumeAtReset(agent: String, _ on: Bool) async throws
    /// Whether this answered the request: it was not answered already.
    func answer(_ answer: RequestAnswer) async throws -> Bool
    /// What approving the agent's plan asks for by default.
    func approval(of agent: String) async throws -> Approval
    /// Lets in a message the session holds, and returns what became of it.
    func deliver(held key: String, to agent: String) async throws -> String
}

/// A new agent, and what the user picked for it.
public nonisolated struct AgentStart: Encodable, Equatable, Sendable {
    var cwd: String
    var prompt: String
    var model: String?
    var permissionMode: String?
    /// The user agreed to Bypass.
    var confirm: Bool?
    var attachments: [String]?
}

/// A prompt its session ended without taking.
public nonisolated struct UnsentPrompt: Decodable, Equatable, Sendable {
    var uuid: String?
    var text: String?
    /// Only its start was kept.
    var truncated: Bool?
    var attachments: [Staged]?
    /// The names of those that are no longer held.
    var lost: [String]?
}

extension Daemon: AgentBackend {
    private nonisolated struct Limited: Encodable {
        var id: String
        var limit: Int
    }

    private nonisolated struct Resume: Encodable {
        var id: String
        var on: Bool
    }

    private nonisolated struct Spawned: Decodable, Sendable { var agent: String }

    private nonisolated struct Answered: Decodable, Sendable { var answered: Bool }

    private nonisolated struct Delivered: Decodable, Sendable { var outcome: String }

    private nonisolated struct Unsent: Decodable, Sendable { var prompts: [UnsentPrompt] }

    private nonisolated struct Prompt: Encodable {
        var id: String
        var prompt: String
        var attachments: [String]?
    }

    public func follow(agent: String) async throws {
        try await run("agent.messages.subscribe", ["id": agent])
    }

    public func unfollow(agent: String) async throws {
        try await run("agent.messages.unsubscribe", ["id": agent])
    }

    public func history(of agent: String, limit: Int) async throws -> History {
        try await call("agent.messages.get", Limited(id: agent, limit: limit))
    }

    public func whole(call: String, of agent: String) async throws -> FullCall {
        try await self.call("agent.messages.full", ["id": agent, "toolUseId": call])
    }

    public func spawn(_ start: AgentStart) async throws -> String {
        try await call("agent.spawn", start, returning: Spawned.self).agent
    }

    public func prompt(agent: String, _ text: String, attachments: [String]) async throws {
        try await run(
            "agent.prompt",
            Prompt(id: agent, prompt: text, attachments: attachments.isEmpty ? nil : attachments))
    }

    public func unsent(of agent: String) async throws -> [UnsentPrompt] {
        try await call("agent.prompt.unsent", ["id": agent], returning: Unsent.self).prompts
    }

    public func interrupt(agent: String) async throws { try await run("agent.interrupt", ["id": agent]) }
    public func stop(agent: String) async throws { try await run("agent.stop", ["id": agent]) }
    public func forget(agent: String) async throws { try await run("agent.forget", ["id": agent]) }

    public func rename(agent: String, to title: String) async throws {
        try await run("agent.rename", ["id": agent, "title": title])
    }

    public func resumeAtReset(agent: String, _ on: Bool) async throws {
        try await run("agent.resumeAtReset", Resume(id: agent, on: on))
    }

    public func answer(_ answer: RequestAnswer) async throws -> Bool {
        try await call("agent.request.answer", answer, returning: Answered.self).answered
    }

    public func approval(of agent: String) async throws -> Approval {
        try await call("agent.design.approval", ["agent": agent])
    }

    public func deliver(held key: String, to agent: String) async throws -> String {
        try await call("agent.held.deliver", ["id": agent, "key": key], returning: Delivered.self)
            .outcome
    }
}

/// One conversation: what the daemon sent of it, and the list that draws it,
/// which keeps its place while another tab is shown.
final class ConversationModel {
    /// The most the daemon gives.
    private static let most = 2000

    let agent: String
    let list: ConversationList
    private(set) var state = Conversation()
    /// The daemon has told of it, and so of what waits.
    private(set) var isKnown = false
    /// What waits for the user, by its row.
    private(set) var requests: [String: RequestModel] = [:]
    private var held: [String: HeldModel] = [:]
    /// The requests that wait changed.
    var onRequests: () -> Void = {}
    /// A plan's button: whether to approve it.
    var onPlan: (RequestModel, Bool) -> Void = { _, _ in }
    /// Brings the agent's design to the front. Whether it has a window.
    var onDesign: () -> Bool = { false }
    private let backend: any AgentBackend
    private let designs: ShownDesigns
    private let theme: Theme
    private var isLoading = false
    private var hasAll = false
    let tally = Tally()
    /// Whether its first prompt is a brief from intake, once that is known.
    private var isFromIntake: Bool?

    init(agent: String, backend: any AgentBackend, designs: ShownDesigns, theme: Theme) {
        self.agent = agent
        self.backend = backend
        self.designs = designs
        self.theme = theme
        list = ConversationList(theme: theme)
        list.card = { [weak self] in self?.card(of: $0) }
        list.onAction = { [weak self] in self?.act($0) }
        list.onKey = { [weak list] event in (list?.window as? AgentWindow)?.type(event) }
        list.onEarlier = { [weak self] in self?.loadEarlier() }
    }

    /// Its first prompt is a brief, though not from intake.
    func startsWithBrief() {
        isFromIntake = true
        state.startsWithBrief = true
        if let brief = state.brief { list.show(state, .row(brief)) }
    }

    /// Also after a reconnect: the daemon has forgotten who followed.
    func follow() {
        guard !state.ended else { return }
        Task {
            do {
                try await backend.follow(agent: agent)
            } catch {
                state.error = text(of: error)
                list.show(state, .all)
            }
        }
        guard isFromIntake == nil else { return }
        Task {
            isFromIntake = try? await backend.isFromIntake(agent)
            guard isFromIntake == true else { return }
            state.startsWithBrief = true
            if let brief = state.brief { list.show(state, .row(brief)) }
        }
    }

    func receive(_ event: MessageEvent) {
        if case .history = event { (hasAll, isKnown) = (false, true) }
        let change = state.add(event)
        followRequests()
        tally.count(state.rows)
        list.show(state, change)
    }

    /// The requests that wait, oldest first.
    var waiting: [RequestModel] { state.rows.compactMap { requests[$0.id] } }

    private func followRequests() {
        let rows = state.rows.filter { ($0.request != nil || $0.held != nil) && !state.isClosed($0) }
        let before = requests
        requests = [:]
        for row in rows {
            guard let request = row.request else { continue }
            // Sent again after a reconnect, it keeps what was typed. One
            // that is not the same must not have what was seen of another.
            if let known = before[row.id], known.request == request {
                requests[row.id] = known
            } else {
                requests[row.id] = make(request)
            }
        }
        let holds = held
        held = [:]
        for row in rows {
            guard let hold = row.held else { continue }
            held[row.id] = holds[row.id].flatMap { $0.held == hold ? $0 : nil } ?? make(hold, row: row.id)
        }
        let gone = before.filter { requests[$0.key] !== $0.value }
        // Its field had the keyboard.
        if gone.values.contains(where: \.isGivingReason) { focusReply() }
        if !gone.isEmpty || requests.count != before.count { onRequests() }
    }

    private func make(_ request: Item.Request) -> RequestModel {
        let model = RequestModel(request, of: agent, backend: backend, designs: designs)
        model.onDone = { [weak self] in self?.focusReply() }
        model.onPlan = { [weak self, unowned model] in self?.onPlan(model, $0) }
        model.onDesign = { [weak self] in self?.onDesign() ?? false }
        if model.kind == .plan {
            model.loadApproval()
            // Neither its page nor its card has all of it.
            if request.truncated == true { model.fetch(tries: 5) }
        }
        return model
    }

    private func make(_ hold: Item.Held, row: String) -> HeldModel {
        let model = HeldModel(hold, of: agent, backend: backend)
        model.onDone = { [weak self] in self?.focusReply() }
        model.onLeave = { [weak self] in self?.act(.toggle(row + ":away")) }
        return model
    }

    private func card(of item: Item) -> Card? {
        guard state.isWaiting(item) else { return nil }
        let onKey = { [weak list] (event: NSEvent) in _ = (list?.window as? AgentWindow)?.type(event) }
        if let model = requests[item.id] {
            return Card(
                model: model, view: AnyView(RequestCard(model: model, theme: theme, onKey: onKey)))
        }
        return held[item.id].map {
            Card(model: $0, view: AnyView(HeldCard(model: $0, theme: theme)))
        }
    }

    private func focusReply() { (list.window as? AgentWindow)?.focusReply() }

    private func act(_ action: RowAction) {
        switch action {
        case .toggle(let key):
            state.toggle(key)
            guard let row = state.rows.last(where: { key == $0.id || key.hasPrefix($0.id + ":") })
            else { return }
            list.reopen(state, row: row.id)
            // The click took the keyboard.
            focusReply()
        case .fetch(let call):
            Task {
                let result: Result<FullCall, any Error>
                do {
                    result = .success(try await backend.whole(call: call, of: agent))
                } catch {
                    result = .failure(error)
                }
                if case .row(let id) = state.filled(call, result) { list.reopen(state, row: id) }
            }
        }
    }

    private func loadEarlier() {
        guard state.omitted > 0, !isLoading, !hasAll else { return }
        isLoading = true
        Task {
            defer { isLoading = false }
            do {
                let history = try await backend.history(of: agent, limit: Self.most)
                hasAll = true
                let change = state.prepend(history)
                tally.count(state.rows)
                list.show(state, change)
            } catch {
                log("cannot read an agent's earlier messages: \(error)")
            }
        }
    }
}

func text(of error: any Error) -> String {
    (error as? CallError)?.message ?? error.localizedDescription
}

/// A project's agent window: its sessions, one of which is shown, and what
/// is typed to each.
@Observable
public final class AgentModel {
    /// A tab: the project's own, with its intake conversation, a session, or
    /// starting a new one.
    enum Tab: Hashable {
        case intake
        case new
        case agent(String)
    }

    let project: Int
    private(set) var name: String
    private(set) var color: Int?
    private var path: String
    private(set) var sessions: [Agent] = []
    private(set) var selected = Tab.intake
    /// What the reply box holds, by tab.
    private(set) var drafts: [Tab: String] = [:]
    /// Tabs whose prompt is on its way.
    private(set) var sending: Set<Tab> = []
    private(set) var isConnected = false
    /// The request the reply box answers, by agent.
    private var asking: [String: RequestModel] = [:]
    /// What went wrong last, by tab.
    private var errors: [Tab: String] = [:]
    /// What came of a change, by tab.
    private var notes: [Tab: String] = [:]
    var isRenaming = false
    private(set) var projectModel: String?
    private(set) var projectMode: String?
    /// Picked for the next new agent, over the project's defaults.
    var newModel: String?
    var newMode: String?
    /// Modes on their way to their agents, and whether they are confirmed.
    var askedModes: [String: String] = [:]
    @ObservationIgnored var confirmedModes: [String: Bool] = [:]
    @ObservationIgnored var isConfirming = false
    /// Asks whether to turn on Bypass, for a session's title or a new agent.
    @ObservationIgnored var onBypass: (String?) async -> Bool = { _ in false }
    /// Asks for a model's full id, starting from the one there is.
    @ObservationIgnored var onOtherModel: (String) async -> String? = { _ in nil }
    /// Opens a page in the browser.
    @ObservationIgnored var onBrowse: (URL) -> Void = { NSWorkspace.shared.open($0) }

    /// What goes with the next prompt, by tab, and how many files are still
    /// on their way to the daemon.
    var attached: [Tab: [Chip]] = [:]
    var staging: [Tab: Int] = [:]
    /// Our copies of pasted images that may go as their path, by attachment.
    @ObservationIgnored var pasted: [String: URL] = [:]
    let completion: CompletionModel
    let queue: QueueModel
    let intake: IntakeModel
    let cards = IntakeCards()
    /// The cards of what is proposed, by the agent that did.
    var proposals: [String: ProposalModel] = [:]
    /// The session whose changes show instead of its conversation.
    var reviewing: String?
    var reviewModels: [String: ReviewModel] = [:]
    let closed: ClosedModel
    @ObservationIgnored let reviews: Reviews
    @ObservationIgnored var deletion: Deletion?
    /// Asks before a session is deleted, and tells why it was not.
    @ObservationIgnored var onDelete: (Deletion, @escaping @MainActor (String) -> Void) async -> Void = { _, _ in }
    /// Counts the proposals started.
    @ObservationIgnored var starts = 0

    /// The reply box should take the keyboard.
    @ObservationIgnored var onFocus: () -> Void = {}
    @ObservationIgnored let backend: any AgentBackend
    @ObservationIgnored let designs: ShownDesigns
    /// Brings the design's window of an agent to the front.
    @ObservationIgnored var onDesign: (String) -> Bool = { _ in false }
    /// Asks which design of a session to show.
    @ObservationIgnored var onOpenDesign: (Agent) -> Void = { _ in }
    @ObservationIgnored let theme: Theme
    @ObservationIgnored private var conversations: [String: ConversationModel] = [:]
    @ObservationIgnored private var restoring: Set<String> = []
    /// A session asked for that the daemon has not listed yet.
    @ObservationIgnored private var wanted: String?
    @ObservationIgnored private var hasChosen = false

    init(
        project: Project, backend: any AgentBackend, theme: Theme, designs: ShownDesigns = ShownDesigns(),
        reviews: Reviews = Reviews()
    ) {
        self.project = project.id
        name = project.name
        color = project.color
        path = project.path
        projectModel = project.defaultModel
        projectMode = project.defaultPermissionMode
        self.backend = backend
        self.designs = designs
        self.theme = theme
        completion = CompletionModel(backend: backend, project: project.id)
        queue = QueueModel(backend: backend)
        intake = IntakeModel(project: project.id, backend: backend)
        closed = ClosedModel(project: project.id, backend: backend)
        self.reviews = reviews
        queue.onError = { [weak self] error, agent in
            if let self { say(error, on: tab(of: agent)) }
        }
        queue.onFocus = { [weak self] in self?.onFocus() }
        followClosed()
        issues.onError = { [weak self] in self?.say($0, on: .intake) }
        issues.onClose = { [weak self] in self?.noteShownCard() }
        completion.titleOf = { [weak self] id in self?.sessions.first { $0.id == id }?.title }
    }

    var agent: Agent? { agent(on: selected) }

    var tabs: [Tab] { [.intake] + sessions.compactMap { $0.id.map(Tab.agent) } + [.new] }

    var draft: String {
        get { drafts[selected] ?? "" }
        set {
            queue.leave()
            drafts[selected] = newValue.isEmpty ? nil : newValue
            say(nil, on: selected)
        }
    }

    var error: String? { errors[selected] }
    func error(on tab: Tab) -> String? { errors[tab] }
    var note: String? { notes[selected] }

    /// What went wrong, or `nil` once that is over.
    func say(_ error: String?, on tab: Tab) {
        if errors[tab] != error { errors[tab] = error }
        if notes[tab] != nil { notes[tab] = nil }
    }

    func note(_ text: String, on tab: Tab) { notes[tab] = text }
    /// Takes a note back, unless another has come.
    func drop(note text: String, on tab: Tab) { if notes[tab] == text { notes[tab] = nil } }

    /// The reply box takes no text: the session goes on in a terminal, or
    /// what was typed is being sent.
    var isReadOnly: Bool { sending.contains(selected) || agent.map { !$0.isHosted } ?? false }

    var isBusy: Bool { agent.map { AgentStatus(agent: $0, now: .now).isBusy } ?? false }

    /// The question or plan that waits, which the reply box answers.
    var asked: RequestModel? {
        guard let agent, agent.isHosted, let id = agent.id else { return nil }
        return asking[id]
    }

    func knowsRequests(of id: String) -> Bool { conversations[id]?.isKnown ?? false }

    var plan: RequestModel? { asked.flatMap { $0.kind == .plan ? $0 : nil } }

    /// The conversation of the tab shown.
    func conversation(of id: String) -> ConversationModel {
        if let known = conversations[id] { return known }
        let conversation = ConversationModel(agent: id, backend: backend, designs: designs, theme: theme)
        conversations[id] = conversation
        if issues.briefed.contains(id) { conversation.startsWithBrief() }
        conversation.onRequests = { [weak self, unowned conversation] in
            let waiting = conversation.waiting
            let asked = waiting.first(where: \.isOneQuestion) ?? waiting.first { $0.kind == .plan }
            // Cmd+Enter meant the plan until now.
            if self?.asking[id]?.kind == .plan, asked?.kind != .plan { self?.proposals[id]?.arrived = .now }
            self?.asking[id] = asked
        }
        // Nor is it known yet whether a plan waits.
        proposals[id]?.arrived = .now
        conversation.onPlan = { [weak self] plan, approve in
            Task { await self?.answer(plan, approve: approve) }
        }
        conversation.onDesign = { [weak self] in self?.onDesign(id) ?? false }
        if isConnected { conversation.follow() }
        return conversation
    }

    /// Folds the first prompt of a session that may have been opened already.
    func foldBrief(of id: String) { conversations[id]?.startsWithBrief() }

    // MARK: From the daemon

    func update(_ project: Project) {
        if name != project.name { name = project.name }
        if color != project.color { color = project.color }
        path = project.path
        if projectModel != project.defaultModel { projectModel = project.defaultModel }
        if projectMode != project.defaultPermissionMode { projectMode = project.defaultPermissionMode }
    }

    func update(_ agents: [Agent]) {
        let mine = agents.filter { $0.projectId == project && $0.isSession && $0.id != nil }
        let before = sessions
        if mine != before {
            sessions = mine
            completion.update(mine)
        }
        intake.update(agents)
        cards.update(agents, of: project)
        updateProposals(of: mine)
        noteShownCard()
        for id in Set(conversations.keys).union(before.compactMap(\.id))
        where !(mine + intake.agents).contains(where: { $0.id == id }) {
            conversations[id] = nil
            asking[id] = nil
            drafts[.agent(id)] = nil
            dropCopies(of: (attached[.agent(id)] ?? []).map(\.id))
            attached[.agent(id)] = nil
            say(nil, on: .agent(id))
            removeProposal(of: id)
        }
        if let wanted, (mine + intake.agents).contains(where: { $0.id == wanted }) {
            select(tab(of: wanted))
        } else if case .agent(let id) = selected, agent == nil {
            // Its tab went: show the one that took its place.
            let index = before.firstIndex { $0.id == id } ?? 0
            let next = mine.indices.contains(index) ? mine[index] : mine.last
            select(next?.id.map(Tab.agent) ?? .intake)
        } else if !hasChosen {
            // Before the daemon has told of them there is nothing to go by.
            if let id = mine.first(where: { $0.isHosted && $0.needsYou })?.id {
                select(.agent(id))
            } else if isConnected {
                select(.intake)
            }
        }
        follow()
        if mine.map(\.id) != before.map(\.id), selected == .new { closed.load() }
        queue.dropLostEdits(mine + intake.agents, but: restoring)
    }

    func update(intakes: [Intake]) {
        intake.update(intakes)
        updateIntakeProposal()
        updateAsk(isNews: true)
        if let wanted, intake.agent?.id == wanted { select(.intake) }
        follow()
    }

    /// The agent shown may be another, or have been handed off.
    private func follow() {
        showCompletion()
        showQueue()
        restoreUnsent()
        followReview()
    }

    func update(connected: Bool) {
        isConnected = connected
        if connected {
            completion.loadEnded()
            if selected == .new { closed.load() }
            review?.load()
            for conversation in conversations.values { conversation.follow() }
        } else {
            intake.leave()
            cards.ask?.lose(cutOff: true)
            for review in reviewModels.values { review.forgetAsk() }
        }
    }

    func receive(_ event: MessageEvent) {
        conversations[event.agent]?.receive(event)
        // A queued prompt may be there before the queue says that it went.
        if case .message(let agent, let item) = event, let uuid = item.uuid, agent == self.agent?.id,
            queue.prompts.contains(where: { $0.uuid == uuid })
        {
            showQueue()
        }
    }

    private func showQueue() {
        let rows = agent?.id.flatMap { conversations[$0]?.state.rows } ?? []
        let queued = Set((agent?.live?.queued ?? []).compactMap(\.uuid))
        queue.show(
            agent, delivered: queued.isEmpty ? [] : Set(rows.compactMap(\.uuid)).intersection(queued))
    }

    /// Its window closed. It is used again for the next one.
    func close() {
        for id in conversations.keys {
            Task { try? await backend.unfollow(agent: id) }
        }
        conversations = [:]
        asking = [:]
        isRenaming = false
        hasChosen = false
        for review in reviewModels.values { review.hide() }
        intake.leave()
        cards.ask?.lose(cutOff: false)
        // It was agreed to for an agent that was not started.
        if newMode == Choices.bypass { newMode = nil }
    }

    /// A session that ended before it took a prompt gives it back.
    private func restoreUnsent() {
        for agent in sessions + (intake.agent.map { [$0] } ?? []) {
            guard let id = agent.id, !(agent.live?.unsent ?? []).isEmpty,
                !sending.contains(tab(of: id)),
                restoring.insert(id).inserted
            else { continue }
            // An intake may have ended by the time they are here.
            let tab = tab(of: id)
            Task {
                defer { restoring.remove(id) }
                let prompts: [UnsentPrompt]
                do {
                    prompts = try await backend.unsent(of: id)
                } catch {
                    log("cannot take back what \(id) did not take: \(error)")
                    // It ended meanwhile: the next conversation has them.
                    if tab == .intake, (error as? CallError)?.code == -32001 { return }
                    return say(
                        "The session ended before taking your reply, which could not be put back: "
                            + StrataKit.text(of: error), on: tab)
                }
                guard !prompts.isEmpty else { return }
                // The one being edited comes back as it was typed.
                giveBack(
                    queue.asTyped(prompts), editedAs: queue.takeEdit(of: id), to: tab,
                    who: tab == .intake
                        ? "The orchestrator had not taken" : "The session ended before taking")
            }
        }
    }

    /// `who` never took them.
    func giveBack(
        _ prompts: [UnsentPrompt], editedAs edit: QueueModel.Edit?, to tab: Tab,
        who: String = "The session ended before taking"
    ) {
        let prompts = prompts.map {
            guard let edit, $0.uuid == edit.uuid else { return $0 }
            var prompt = $0
            (prompt.text, prompt.truncated) = (edit.text, false)
            return prompt
        }
        let texts = prompts.compactMap(\.text).filter { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }
        let files = prompts.flatMap { $0.attachments ?? [] }
        let lost = prompts.flatMap { $0.lost ?? [] }
        for file in files { add(file, to: tab) }
        let draft = drafts[tab] ?? ""
        if !texts.isEmpty { drafts[tab] = (texts + (draft.isEmpty ? [] : [draft])).joined(separator: "\n\n") }
        var words =
            texts.isEmpty
            ? "\(who) your reply: its attachments are back."
            : texts.count == 1
                ? "\(who) your reply: it is back in the box."
                : "\(who) \(texts.count) replies: they are back in the box."
        if prompts.contains(where: { $0.truncated == true }) { words += " Only the start of one was kept." }
        if !lost.isEmpty {
            words += " \(lost.joined(separator: ", ")) \(lost.count == 1 ? "is" : "are") no longer attached."
        }
        say(words, on: tab)
    }

    // MARK: From the user

    func select(_ tab: Tab) {
        wanted = nil
        hasChosen = true
        isRenaming = false
        if selected != tab {
            selected = tab
        }
        noteShownCard()
        showCompletion()
        showQueue()
        followReview()
        if tab == .new {
            closed.choose(nil)
            closed.load()
        }
        onFocus()
    }

    private func showCompletion() {
        switch selected {
        case .new: completion.show(.project(project))
        case .intake, .agent:
            completion.show(agent.flatMap { $0.isHosted ? $0.id : nil }.map(Place.agent))
        }
    }

    /// A key the reply box asks about. Whether it is not to type it.
    func press(_ key: ReplyKey, isRepeat: Bool) -> Bool {
        guard !isReadOnly else { return false }
        if pressClosed(key, isRepeat: isRepeat) { return true }
        if queue.press(key, isRepeat: isRepeat) || completion.press(key, isRepeat: isRepeat) { return true }
        guard let newest = queue.prompts.last?.uuid else { return false }
        switch key {
        // As in Claude Code: the newest one.
        case .up where draft.isEmpty:
            if !isRepeat { queue.edit(newest) }
        case .leave: queue.enter()
        default: return false
        }
        return true
    }

    /// Shows a session, once the daemon lists it.
    func show(_ id: String) {
        if reviewing == id { reviewing = nil }
        if (sessions + intake.agents).contains(where: { $0.id == id }) {
            select(tab(of: id))
        } else {
            wanted = id
            hasChosen = true
        }
    }

    func cycle(_ step: Int) {
        let tabs = tabs
        let index = tabs.firstIndex(of: selected) ?? 0
        select(tabs[(index + step + tabs.count) % tabs.count])
    }

    func select(at index: Int) {
        if tabs.indices.contains(index) { select(tabs[index]) }
    }

    func send() async {
        let tab = selected
        let typed = draft
        let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        // An answer is only text: what is attached waits for the next prompt.
        let files = asked == nil ? chips.map(\.id) : []
        guard !text.isEmpty || !files.isEmpty || sendsNotesAlone || asked == nil && staging[tab] != nil, !isReadOnly
        else {
            return
        }
        if asked == nil, let why = waitsForFiles { return say(why, on: tab) }
        if asked == nil, case .agent(let id) = tab, reviews.notes.writing[id] == .saving {
            return say("A note is still being saved. Try again in a moment.", on: tab)
        }
        if let asked {
            if asked.kind == .plan { return await answer(asked, approve: false) }
            return await send(typed, from: tab) {
                try await asked.send(RequestAnswer(id: asked.request.id, text: text))
                    ? nil : "That question was already answered."
            }
        }
        await send(typed, from: tab, with: files) {
            switch tab {
            case .new:
                let mode = self.newMode
                let id = try await self.backend.spawn(
                    AgentStart(
                        cwd: self.path, prompt: text, model: self.newModel, permissionMode: mode,
                        confirm: mode == Choices.bypass ? true : nil,
                        attachments: files.isEmpty ? nil : files))
                // It was agreed to for this agent, not for the next.
                if mode == Choices.bypass, self.newMode == mode { self.newMode = nil }
                // Not when the user has gone to another tab meanwhile.
                if self.selected == .new { self.show(id) }
            case .intake, .agent:
                guard let id = self.agent(on: tab)?.id else {
                    throw CallError(
                        message: self.intake.error ?? "The project's intake is not open yet. Try again in a moment.")
                }
                try await self.backend.prompt(agent: id, text, attachments: files)
            }
            return nil
        }
    }

    /// Sends the unsent notes as a prompt of their own. What is typed stays.
    func sendNotes(of id: String) {
        guard canSendNotes(of: id) else { return }
        let tab = selected
        // From now: another press must not send again.
        sending.insert(tab)
        showChanges(false)
        Task {
            await send("", from: tab) {
                try await self.backend.prompt(agent: id, "", attachments: [])
                return nil
            }
        }
    }

    /// Approves the plan or keeps planning, with what the reply box holds.
    func answer(_ plan: RequestModel, approve: Bool) async {
        let tab = tab(of: plan.agent)
        guard !sending.contains(tab), !plan.isAnswering else { return }
        guard !approve || plan.canApprove else {
            say(
                plan.isWhole
                    ? "See the \(plan.isOwnDesign ? "design" : "plan") before approving."
                    : "See the plan in full before approving.", on: tab)
            return
        }
        let typed = drafts[tab] ?? ""
        let trimmed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        let text = trimmed.isEmpty ? nil : trimmed
        let id = plan.request.id
        let answer =
            approve
            ? RequestAnswer(
                id: id, decision: .approvePlan, text: text, pullRequest: plan.approval?.pullRequest,
                codeReview: plan.approval?.codeReview, notes: plan.notes.map(\.id))
            : RequestAnswer(id: id, decision: .deny, reason: text)
        await send(typed, from: tab) {
            try await plan.send(answer) ? nil : "That plan was already answered."
        }
        if selected == tab { onFocus() }
    }

    /// Sends what was typed, which stays in the box when `call` fails or says
    /// why it did not go.
    private func send(
        _ typed: String, from tab: Tab, with files: [String] = [], _ call: @MainActor () async throws -> String?
    ) async {
        sending.insert(tab)
        say(nil, on: tab)
        defer {
            sending.remove(tab)
            restoreUnsent()
        }
        do {
            if let refusal = try await call() {
                say(refusal, on: tab)
            } else {
                sent(typed, from: tab)
                detach(files, from: tab)
            }
        } catch {
            say(StrataKit.text(of: error), on: tab)
        }
    }

    /// Takes what was sent out of the box. A prompt the session gave back
    /// meanwhile is before it, and stays.
    private func sent(_ text: String, from tab: Tab) {
        guard !text.isEmpty, let draft = drafts[tab], draft.hasSuffix(text) else { return }
        let rest = draft.dropLast(text.count).trimmingCharacters(in: .whitespacesAndNewlines)
        drafts[tab] = rest.isEmpty ? nil : rest
    }

    func interrupt() {
        guard let agent, agent.isHosted, isBusy, let id = agent.id else { return }
        attempt { try await $0.interrupt(agent: id) }
    }

    func stop(_ agent: Agent) {
        guard agent.isHosted, let id = agent.id else { return }
        attempt(on: tab(of: id)) { try await $0.stop(agent: id) }
    }

    /// Stops it and takes its tab away. Its worktree and branch stay.
    func close(_ agent: Agent) {
        guard agent.isSession, let id = agent.id else { return }
        attempt(on: .agent(id)) { try await $0.forget(agent: id) }
    }

    func rename(to title: String) {
        isRenaming = false
        let title = title.trimmingCharacters(in: .whitespacesAndNewlines)
        if let id = agent?.id, !title.isEmpty, title != agent?.title {
            attempt { try await $0.rename(agent: id, to: title) }
        }
        onFocus()
    }

    var hasDesign: Bool { agent?.id.map { designs.all[$0] != nil } ?? false }

    func focusDesign() {
        guard let id = agent?.id, !onDesign(id) else { return }
        say("The design window is not open yet.", on: selected)
    }

    func resumeAtReset(_ on: Bool) {
        guard let id = agent?.id else { return }
        attempt { try await $0.resumeAtReset(agent: id, on) }
    }

    func attempt(on tab: Tab? = nil, _ call: @escaping @MainActor (any AgentBackend) async throws -> Void) {
        let tab = tab ?? selected
        say(nil, on: tab)
        Task {
            do {
                try await call(backend)
            } catch {
                say(StrataKit.text(of: error), on: tab)
            }
        }
    }
}
