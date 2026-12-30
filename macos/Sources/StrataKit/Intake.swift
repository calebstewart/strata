import Foundation
import Observation

/// A session that intake, or another session, proposes. Nothing is created
/// until the user starts it.
public nonisolated struct Proposal: Codable, Equatable, Sendable {
    var title: String
    var branch: String
    var brief: String
    /// `nil`: the project's default.
    var model: String?
    /// `plan`, to design first; else the project's default.
    var mode: String?
    var proposedAt: Double
}

/// A project's intake conversation (docs/protocol.md, "Project intake").
public nonisolated struct Intake: Decodable, Equatable, Sendable {
    nonisolated struct Idea: Decodable, Equatable, Sendable, Identifiable {
        var id: Int
        var title: String
        var brief: String?
        var createdAt: Double?
        var touchedAt: Double?
    }

    nonisolated struct Session: Decodable, Equatable, Sendable {
        nonisolated struct Diff: Decodable, Equatable, Sendable {
            var insertions: Int?
            var deletions: Int?
        }

        var agent: String
        var title: String
        var state: String
        var brief: String?
        var diff: Diff?
    }

    /// What the orchestrator was given to read.
    nonisolated struct Snapshot: Decodable, Equatable, Sendable {
        var sessions: [Session]
        var sessionsTotal: Int?
    }

    public var project: Int
    public var agent: String
    /// It has had a prompt.
    var startedAt: Double?
    var snapshot: Snapshot?
    var proposal: Proposal?
    var githubWrite: GithubWrite?
    var githubReceipt: GithubReceipt?
    var message: IntakeMessage?
    var messageReceipt: MessageReceipt?
    /// How many it has had since strata started.
    var prompts: Int?
    var ideas: [Idea]?
    var ideasTotal: Int?
}

/// What is started from a proposal: the card as the user edited it.
nonisolated struct ProposalStart: Encodable, Equatable, Sendable {
    /// Of an intake's card.
    var project: Int?
    /// Of a session's.
    var agent: String?
    /// The GitHub issue it is built from.
    var issue: Int?
    var title: String
    var branch: String
    var brief: String
    var model: String?
    var mode: String?
    /// The conversation that filed the issue, and ends with this.
    var intake: String?
}

/// What the project's own tab, and the proposal cards, ask of the daemon.
public protocol IntakeBackend: IssueBackend {
    /// The project's conversation, a blank one if it has none.
    func openIntake(of project: Int) async throws -> Intake
    func closeIntake(of project: Int) async throws
    /// Sets the conversation aside as an idea. It may first be asked for a
    /// title, which takes a while.
    func parkIntake(of project: Int) async throws
    func resume(idea: Int) async throws -> Intake
    func drop(idea: Int) async throws
    /// Returns the new session's agent.
    func start(proposalOf project: Int, _ card: Proposal) async throws -> String
    func start(proposalOf agent: String, _ card: Proposal) async throws -> String
    func dismiss(proposalOf project: Int, at proposedAt: Double) async throws
    func dismiss(proposalOf agent: String, at proposedAt: Double) async throws
    /// Whether the session's first prompt is a brief from intake.
    func isFromIntake(_ agent: String) async throws -> Bool
}

extension Daemon: IntakeBackend {
    private nonisolated struct Resumed: Decodable, Sendable { var intake: Intake }
    private nonisolated struct Started: Decodable, Sendable { var agent: String }
    private nonisolated struct Brief: Decodable, Sendable { var intake: String? }

    private nonisolated struct Dismissal: Encodable {
        var project: Int?
        var agent: String?
        var proposedAt: Int64
    }

    public func openIntake(of project: Int) async throws -> Intake {
        try await call("project.intake.open", ["project": project])
    }

    public func closeIntake(of project: Int) async throws {
        try await run("project.intake.close", ["project": project])
    }

    public func parkIntake(of project: Int) async throws {
        try await run("project.idea.park", ["project": project])
    }

    public func resume(idea: Int) async throws -> Intake {
        try await call("project.idea.resume", ["id": idea], returning: Resumed.self).intake
    }

    public func drop(idea: Int) async throws { try await run("project.idea.drop", ["id": idea]) }

    public func start(proposalOf project: Int, _ card: Proposal) async throws -> String {
        try await call(
            "project.intake.start", ProposalStart(card, project: project), returning: Started.self
        ).agent
    }

    public func start(proposalOf agent: String, _ card: Proposal) async throws -> String {
        try await call(
            "agent.proposal.start", ProposalStart(card, agent: agent), returning: Started.self
        ).agent
    }

    public func dismiss(proposalOf project: Int, at proposedAt: Double) async throws {
        try await run(
            "project.intake.dismiss", Dismissal(project: project, proposedAt: Int64(proposedAt)))
    }

    public func dismiss(proposalOf agent: String, at proposedAt: Double) async throws {
        try await run("agent.proposal.dismiss", Dismissal(agent: agent, proposedAt: Int64(proposedAt)))
    }

    public func isFromIntake(_ agent: String) async throws -> Bool {
        do {
            return try await call("agent.brief", ["agent": agent], returning: Brief.self).intake != nil
        } catch let error as CallError where error.code != nil {
            // It has no brief.
            return false
        }
    }
}

extension ProposalStart {
    init(_ card: Proposal, project: Int? = nil, agent: String? = nil, issue: Int? = nil, intake: String? = nil) {
        self.init(
            project: project, agent: agent, issue: issue, title: card.title, branch: card.branch,
            brief: card.brief, model: card.model, mode: card.mode, intake: intake)
    }
}

/// The project's current intake conversation, as the daemon tells of it.
@Observable
final class IntakeModel {
    private(set) var part: Intake?
    /// Why the project can have none.
    private(set) var error: String?
    /// The project's intake agents: the current one, and one that is ending.
    private(set) var agents: [Agent] = []
    /// One of Park, Close and Resume is on its way.
    var isChanging = false
    /// Ideas on their way out.
    var dropping: Set<Int> = []
    let issues: IssuesModel
    @ObservationIgnored private var isOpening = false
    @ObservationIgnored private var hasLooked = false
    /// Every intake agent there was. What comes late for one that ended is
    /// for this tab.
    @ObservationIgnored private var known: Set<String> = []
    @ObservationIgnored private let project: Int
    @ObservationIgnored private let backend: any IntakeBackend

    init(project: Int, backend: any IntakeBackend) {
        self.project = project
        self.backend = backend
        issues = IssuesModel(project: project, backend: backend)
    }

    var agent: Agent? { part.flatMap { part in agents.first { $0.id == part.agent } } }
    var isStarted: Bool { part?.startedAt != nil }

    func has(_ agent: String) -> Bool { known.contains(agent) }

    func update(_ all: [Agent]) {
        let mine = all.filter { $0.projectId == project && $0.intake == true }
        if mine != agents { agents = mine }
        known.formUnion(mine.compactMap(\.id))
    }

    func update(_ intakes: [Intake]) {
        let mine = intakes.first { $0.project == project }
        let isFirst = !hasLooked
        hasLooked = true
        if let mine { known.insert(mine.agent) }
        let isNew = mine != part
        if isNew { part = mine }
        // A daemon that restarted has the conversation without its snapshot.
        if isFirst ? mine?.snapshot == nil : isNew && mine == nil { open() }
    }

    /// The window closed, or the daemon went: look again next time.
    func leave() { hasLooked = false }

    private func open() {
        guard !isOpening else { return }
        isOpening = true
        Task {
            defer { isOpening = false }
            do {
                _ = try await backend.openIntake(of: project)
                error = nil
            } catch {
                // It is asked for again once the daemon is back.
                if error as? CallError != .disconnected { self.error = text(of: error) }
            }
        }
    }
}

// MARK: The window's part

extension AgentModel {
    /// Where an agent is shown.
    func tab(of agent: String) -> Tab { intake.has(agent) ? .intake : .agent(agent) }

    func agent(on tab: Tab) -> Agent? {
        switch tab {
        case .new: nil
        case .intake: intake.agent
        case .agent(let id): sessions.first { $0.id == id }
        }
    }

    /// The project's tab, with nothing said yet.
    var isBlankIntake: Bool { selected == .intake && !intake.isStarted }

    /// There is a conversation to park or to close.
    var canEndIntake: Bool { (intake.isStarted || intake.part?.proposal != nil) && !intake.isChanging }

    func closeIntake() {
        guard canEndIntake else { return }
        change { [project] in try await $0.closeIntake(of: project) }
    }

    func parkIntake() {
        guard canEndIntake else { return }
        change("Parking: it is asked for a title and a brief first…") { [project] in
            try await $0.parkIntake(of: project)
        }
    }

    func resume(_ idea: Intake.Idea) {
        guard !intake.isChanging else { return }
        change { _ = try await $0.resume(idea: idea.id) }
    }

    func drop(_ idea: Intake.Idea) {
        guard intake.dropping.insert(idea.id).inserted else { return }
        attempt(on: .intake) { [intake] in
            defer { intake.dropping.remove(idea.id) }
            try await $0.drop(idea: idea.id)
        }
    }

    private func change(
        _ note: String? = nil, _ call: @escaping @MainActor (any AgentBackend) async throws -> Void
    ) {
        intake.isChanging = true
        attempt(on: .intake) { [weak self] backend in
            defer { self?.intake.isChanging = false }
            if let self, try await !takeBackQueued() { return }
            if let note { self?.note(note, on: .intake) }
            try await call(backend)
            if let note { self?.drop(note: note, on: .intake) }
        }
        onFocus()
    }

    /// Ending the conversation drops the prompts that wait in it, so they go
    /// back to the reply box first. `false` if it ended meanwhile.
    func takeBackQueued() async throws -> Bool {
        guard let agent = intake.agent, let id = agent.id else { return true }
        var taken: [UnsentPrompt] = []
        var held: String?
        defer {
            if !taken.isEmpty {
                let edit = queue.edits[id].flatMap { edit in
                    taken.contains { $0.uuid == edit.uuid } ? queue.takeEdit(of: id) : nil
                }
                giveBack(taken, editedAs: edit, to: .intake, who: "The orchestrator had not taken")
            }
        }
        do {
            for prompt in agent.live?.queued ?? [] where prompt.taken != true {
                guard let uuid = prompt.uuid else { continue }
                var (text, isCut) = (prompt.text, prompt.truncated)
                // The queue has only the start of a long one. Those after it
                // wait with it.
                do {
                    let whole = try await backend.hold(prompt: uuid, of: id)
                    guard whole.held else { continue }
                    (text, isCut) = (whole.text, whole.truncated)
                    held = uuid
                } catch let error as CallError where error.code != nil {
                    log("cannot read a queued prompt in full: \(error)")
                }
                guard try await backend.cancel(prompt: uuid, of: id) else { continue }
                held = nil
                let files = prompt.attachments ?? []
                taken.append(
                    UnsentPrompt(
                        uuid: uuid, text: text, truncated: isCut, attachments: files.filter { $0.id != nil },
                        lost: files.filter { $0.id == nil }.compactMap(\.name)))
            }
        } catch {
            // It goes on: let go of what waits, but for what is being edited.
            if let held, queue.edits[id] == nil {
                try? await backend.release(prompt: held, of: id, text: nil)
            }
            throw error
        }
        return intake.agent?.id == id
    }
}
