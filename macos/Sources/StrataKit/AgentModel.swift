import AppKit
import Observation

/// What an agent window asks of the daemon.
public protocol AgentBackend: AnyObject {
    func follow(agent: String) async throws
    func unfollow(agent: String) async throws
    func history(of agent: String, limit: Int) async throws -> History
    func whole(call: String, of agent: String) async throws -> FullCall
    /// Starts an agent in a worktree of its own, and returns its id.
    func spawn(in directory: String, prompt: String) async throws -> String
    func prompt(agent: String, _ text: String) async throws
    /// Takes back the prompts its session ended without taking.
    func unsent(of agent: String) async throws -> [String]
    func interrupt(agent: String) async throws
    func stop(agent: String) async throws
    func forget(agent: String) async throws
    func rename(agent: String, to title: String) async throws
    func resumeAtReset(agent: String, _ on: Bool) async throws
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

    private nonisolated struct Unsent: Decodable, Sendable {
        nonisolated struct Prompt: Decodable, Sendable { var text: String? }
        var prompts: [Prompt]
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

    public func spawn(in directory: String, prompt: String) async throws -> String {
        try await call(
            "agent.spawn", ["cwd": directory, "prompt": prompt], returning: Spawned.self
        ).agent
    }

    public func prompt(agent: String, _ text: String) async throws {
        try await run("agent.prompt", ["id": agent, "prompt": text])
    }

    public func unsent(of agent: String) async throws -> [String] {
        try await call("agent.prompt.unsent", ["id": agent], returning: Unsent.self)
            .prompts.compactMap(\.text)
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
}

/// One conversation: what the daemon sent of it, and the list that draws it,
/// which keeps its place while another tab is shown.
final class ConversationModel {
    /// The most the daemon gives.
    private static let most = 2000

    let agent: String
    let list: ConversationList
    private(set) var state = Conversation()
    private let backend: any AgentBackend
    private var isLoading = false
    private var hasAll = false

    init(agent: String, backend: any AgentBackend, theme: Theme) {
        self.agent = agent
        self.backend = backend
        list = ConversationList(theme: theme)
        list.onAction = { [weak self] in self?.act($0) }
        list.onKey = { [weak list] event in (list?.window as? AgentWindow)?.type(event) }
        list.onEarlier = { [weak self] in self?.loadEarlier() }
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
    }

    func receive(_ event: MessageEvent) {
        if case .history = event { hasAll = false }
        let change = state.add(event)
        list.show(state, change)
    }

    private func act(_ action: RowAction) {
        switch action {
        case .toggle(let key):
            state.toggle(key)
            guard let row = state.rows.last(where: { key == $0.id || key.hasPrefix($0.id + ":") })
            else { return }
            list.reopen(state, row: row.id)
            // The click took the keyboard.
            (list.window as? AgentWindow)?.focusReply()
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
    /// A tab: a session, or starting a new one.
    enum Tab: Hashable {
        case new
        case agent(String)
    }

    let project: Int
    private(set) var name: String
    private(set) var color: Int?
    private var path: String
    private(set) var sessions: [Agent] = []
    private(set) var selected = Tab.new
    /// What the reply box holds, by tab.
    private(set) var drafts: [Tab: String] = [:]
    /// Tabs whose prompt is on its way.
    private(set) var sending: Set<Tab> = []
    private(set) var isConnected = false
    /// What went wrong last, by tab.
    private var errors: [Tab: String] = [:]
    var isRenaming = false

    /// The reply box should take the keyboard.
    @ObservationIgnored var onFocus: () -> Void = {}
    @ObservationIgnored private let backend: any AgentBackend
    @ObservationIgnored private let theme: Theme
    @ObservationIgnored private var conversations: [String: ConversationModel] = [:]
    @ObservationIgnored private var restoring: Set<String> = []
    /// A session asked for that the daemon has not listed yet.
    @ObservationIgnored private var wanted: String?
    @ObservationIgnored private var hasChosen = false

    init(
        project: Project, backend: any AgentBackend, theme: Theme
    ) {
        self.project = project.id
        name = project.name
        color = project.color
        path = project.path
        self.backend = backend
        self.theme = theme
    }

    var agent: Agent? {
        guard case .agent(let id) = selected else { return nil }
        return sessions.first { $0.id == id }
    }

    var tabs: [Tab] { sessions.compactMap { $0.id.map(Tab.agent) } + [.new] }

    var draft: String {
        get { drafts[selected] ?? "" }
        set {
            drafts[selected] = newValue.isEmpty ? nil : newValue
            errors[selected] = nil
        }
    }

    var error: String? { errors[selected] }

    /// The reply box takes no text: the session goes on in a terminal, or
    /// what was typed is being sent.
    var isReadOnly: Bool { sending.contains(selected) || agent.map { !$0.isHosted } ?? false }

    var isBusy: Bool { agent.map { AgentStatus(agent: $0, now: .now).isBusy } ?? false }

    /// The conversation of the tab shown.
    func conversation(of id: String) -> ConversationModel {
        if let known = conversations[id] { return known }
        let conversation = ConversationModel(agent: id, backend: backend, theme: theme)
        conversations[id] = conversation
        if isConnected { conversation.follow() }
        return conversation
    }

    // MARK: From the daemon

    func update(_ project: Project) {
        if name != project.name { name = project.name }
        if color != project.color { color = project.color }
        path = project.path
    }

    func update(_ agents: [Agent]) {
        let mine = agents.filter { $0.projectId == project && $0.isSession && $0.id != nil }
        let before = sessions
        if mine != before { sessions = mine }
        for id in conversations.keys where !mine.contains(where: { $0.id == id }) {
            conversations[id] = nil
            drafts[.agent(id)] = nil
            errors[.agent(id)] = nil
        }
        if let wanted, mine.contains(where: { $0.id == wanted }) {
            select(.agent(wanted))
        } else if case .agent(let id) = selected, agent == nil {
            // Its tab went: show the one that took its place.
            let index = before.firstIndex { $0.id == id } ?? 0
            let next = mine.indices.contains(index) ? mine[index] : mine.last
            select(next?.id.map(Tab.agent) ?? .new)
        } else if !hasChosen {
            let first = mine.first(where: \.needsYou)
                ?? mine.max { ($0.updatedAt ?? 0) < ($1.updatedAt ?? 0) }
            if let id = first?.id { select(.agent(id)) }
        }
        restoreUnsent()
    }

    func update(connected: Bool) {
        isConnected = connected
        if connected {
            for conversation in conversations.values { conversation.follow() }
        }
    }

    func receive(_ event: MessageEvent) {
        conversations[event.agent]?.receive(event)
    }

    /// Its window closed. It is used again for the next one.
    func close() {
        for id in conversations.keys {
            Task { try? await backend.unfollow(agent: id) }
        }
        conversations = [:]
        isRenaming = false
        hasChosen = false
    }

    /// A session that ended before it took a prompt gives it back.
    private func restoreUnsent() {
        for agent in sessions {
            guard let id = agent.id, !(agent.live?.unsent ?? []).isEmpty,
                !sending.contains(.agent(id)),
                restoring.insert(id).inserted
            else { continue }
            Task {
                defer { restoring.remove(id) }
                guard let texts = try? await backend.unsent(of: id) else { return }
                let tab = Tab.agent(id)
                let all = (texts + [drafts[tab] ?? ""]).filter { !$0.isEmpty }
                guard !texts.isEmpty else { return }
                drafts[tab] = all.joined(separator: "\n\n")
                errors[tab] = "The session ended before taking your reply: it is back in the box."
            }
        }
    }

    // MARK: From the user

    func select(_ tab: Tab) {
        wanted = nil
        hasChosen = true
        isRenaming = false
        if selected != tab {
            selected = tab
        }
        onFocus()
    }

    /// Shows a session, once the daemon lists it.
    func show(_ id: String) {
        if sessions.contains(where: { $0.id == id }) {
            select(.agent(id))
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
        if sessions.indices.contains(index), let id = sessions[index].id { select(.agent(id)) }
    }

    func send() async {
        let tab = selected
        let typed = draft
        let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !isReadOnly else { return }
        sending.insert(tab)
        errors[tab] = nil
        defer {
            sending.remove(tab)
            restoreUnsent()
        }
        do {
            switch tab {
            case .new:
                let id = try await backend.spawn(in: path, prompt: text)
                sent(typed, from: tab)
                // Not when the user has gone to another tab meanwhile.
                if selected == .new { show(id) }
            case .agent(let id):
                try await backend.prompt(agent: id, text)
                sent(typed, from: tab)
            }
        } catch {
            errors[tab] = StrataKit.text(of: error)
        }
    }

    /// Takes what was sent out of the box. A prompt the session gave back
    /// meanwhile is before it, and stays.
    private func sent(_ text: String, from tab: Tab) {
        guard let draft = drafts[tab], draft.hasSuffix(text) else { return }
        let rest = draft.dropLast(text.count).trimmingCharacters(in: .whitespacesAndNewlines)
        drafts[tab] = rest.isEmpty ? nil : rest
    }

    func interrupt() {
        guard let agent, agent.isHosted, isBusy, let id = agent.id else { return }
        attempt { try await $0.interrupt(agent: id) }
    }

    func stop(_ agent: Agent) {
        guard agent.isHosted, let id = agent.id else { return }
        attempt(on: .agent(id)) { try await $0.stop(agent: id) }
    }

    /// Stops it and takes its tab away. Its worktree and branch stay.
    func close(_ agent: Agent) {
        guard let id = agent.id else { return }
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

    func resumeAtReset(_ on: Bool) {
        guard let id = agent?.id else { return }
        attempt { try await $0.resumeAtReset(agent: id, on) }
    }

    private func attempt(on tab: Tab? = nil, _ call: @escaping @MainActor (any AgentBackend) async throws -> Void) {
        let tab = tab ?? selected
        errors[tab] = nil
        Task {
            do {
                try await call(backend)
            } catch {
                errors[tab] = StrataKit.text(of: error)
            }
        }
    }
}
