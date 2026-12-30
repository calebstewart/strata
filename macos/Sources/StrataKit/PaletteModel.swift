import Foundation
import Observation

/// What the palette needs of the daemon.
public protocol PaletteBackend: AnyObject {
    func rank(_ query: String, _ items: [RankItem]) async throws -> [Ranked]
    /// Notes that an entry was chosen, for later ranking.
    func record(kind: String, key: String) async throws
    func windows() async throws -> [Window]
    func open(project id: Int) async throws
    /// Opens the project a directory is in, making it one if need be.
    func open(path: String) async throws
    func focus(window address: String) async throws
    func start(_ timer: TimerRequest) async throws
    func cancel(timer id: Int) async throws
    func keepAwake(_ which: AwakeSwitch) async throws
    func closedSessions() async throws -> [ClosedSession]
    /// What was said, best match first, or the last ones active.
    func conversations(_ query: String, in project: Int?) async throws -> [Hit]
    /// Returns the project it is in.
    func reopen(agent: String) async throws -> Int?
    /// Starts an agent, on a branch of that name if it has one.
    func spawn(in directory: String, prompt: String, name: String?) async throws -> String
    func designs(of agent: String?) async throws -> [DesignRecord]
    func open(design: Int, of agent: String) async throws
    func forget(design: Int, of agent: String) async throws
    func openIntake(of project: Int) async throws -> Intake
    /// Makes a parked idea the project's conversation, once the one it has is
    /// parked.
    func resume(idea: Int) async throws -> Intake
}

extension Daemon: PaletteBackend {
    private nonisolated struct RankParams: Encodable {
        var query: String
        var items: [RankItem]
        /// The most the daemon gives. It gives 50 unless asked.
        var limit = 200
    }

    public func rank(_ query: String, _ items: [RankItem]) async throws -> [Ranked] {
        try await call("palette.rank", RankParams(query: query, items: items))
    }

    public func record(kind: String, key: String) async throws {
        try await run("palette.record", ["kind": kind, "key": key])
    }

    public func open(project id: Int) async throws {
        try await run("project.open", ["project": id])
    }

    private nonisolated struct ShowParams: Encodable {
        var project: Int
        var terminal: Bool
    }

    /// Goes to it, without opening a terminal in an empty one.
    public func show(project id: Int) async throws {
        try await run("project.open", ShowParams(project: id, terminal: false))
    }

    private nonisolated struct OpenParams: Encodable {
        var project: Int
        var monitor: String
    }

    /// Shows it on `monitor`, unless another one shows it.
    public func open(project id: Int, on monitor: String) async throws {
        try await run("project.open", OpenParams(project: id, monitor: monitor))
    }

    public func open(path: String) async throws {
        try await run("project.open", ["path": path])
    }

    public func windows() async throws -> [Window] {
        try await call("window.list", [String: String]())
    }

    public func focus(window address: String) async throws {
        try await run("window.focus", ["address": address])
    }

    private nonisolated struct StartParams: Encodable {
        var seconds: Int?
        var at: Int64?
        var label: String?
    }

    public func start(_ timer: TimerRequest) async throws {
        let params: StartParams
        switch timer {
        case .timer(let seconds, let label): params = StartParams(seconds: seconds, label: label)
        case .alarm(let hour, let minute, let label):
            // From now: it may have been typed just before the time it names.
            let at = TimerRequest.next(hour: hour, minute: minute, after: .now)
            params = StartParams(at: Int64(at.timeIntervalSince1970 * 1000), label: label)
        case .unread: return
        }
        try await run("timer.start", params)
    }

    public func cancel(timer id: Int) async throws {
        try await run("timer.cancel", ["id": id])
    }

    private nonisolated struct AwakeParams: Encodable {
        var on: Bool
        var minutes: Int?
    }

    public func keepAwake(_ which: AwakeSwitch) async throws {
        try await run(
            "awake.set", AwakeParams(on: which != .off, minutes: which == .hour ? 60 : nil))
    }

    private nonisolated struct AnswerParams: Encodable {
        var id: Int
        var snooze: Bool
    }

    /// Answers a timer that rang.
    public func answer(timer id: Int, snooze: Bool) async throws {
        try await run("timer.answer", AnswerParams(id: id, snooze: snooze))
    }
}

/// The palette's state and behaviour, apart from any window.
@Observable
public final class PaletteModel {
    public struct Row: Equatable, Identifiable {
        public var entry: Entry
        /// The characters of the label that matched.
        public var positions: Set<Int> = []
        public var id: String { entry.id }
    }

    public enum Move { case up, down }

    /// What it lists.
    public enum Mode { case search, clipboard, conversations, newAgent, designs }

    public var query = "" {
        didSet {
            guard query != oldValue else { return }
            newAgent?.text = query
            begin()
            refresh()
        }
    }
    public private(set) var rows: [Row] = []
    public private(set) var selected: String?
    /// Why there is nothing to show, or what went wrong.
    public var message: String? { failure ?? opening ?? status }
    /// Why the chosen entry did not open. It stays until something is typed.
    private var failure: String?
    /// What became of an action after the palette closed, for its next opening.
    @ObservationIgnored private var notice: String?
    /// What is taking its time to open.
    private var opening: String?
    private var status: String?
    /// The entry that Enter again carries out.
    public private(set) var confirming: String?
    public private(set) var isOpen = false
    public private(set) var mode = Mode.search
    /// The clipboard's history was chosen from the search, where Escape
    /// goes back to.
    @ObservationIgnored private var cameFromSearch = false
    public private(set) var connected = false
    /// Where conversations are searched.
    private(set) var scope = SearchScope(nil)
    /// Whose prompt, or name, is typed instead of a search.
    private(set) var newAgent: NewAgent?
    /// Those that did not start after the user left them, by project.
    @ObservationIgnored private var unstarted: [Int: NewAgent] = [:]

    /// Called when the palette opened or closed itself.
    @ObservationIgnored public var onOpenChange: (Bool) -> Void = { _ in }
    /// Called when the query is not what was typed any more.
    @ObservationIgnored var onReplace: () -> Void = {}

    /// Tells which window is in front, by its address.
    @ObservationIgnored public var frontWindow: () -> String? = { nil }
    /// Tells which session is in front.
    @ObservationIgnored public var frontSession: () -> String? = { nil }
    /// Shows a session in its project's agent window.
    @ObservationIgnored public var onOpenSession: (_ project: Int, _ agent: String) -> Void = { _, _ in }
    /// How long typing pauses before conversations are searched.
    @ObservationIgnored var searchDelay = Duration.milliseconds(120)

    /// How long Enter again is ignored for: until the question can be seen.
    @ObservationIgnored var confirmDelay = Duration.milliseconds(300)
    @ObservationIgnored private var asked = ContinuousClock.now

    @ObservationIgnored private weak var backend: (any PaletteBackend)?
    @ObservationIgnored private let installed: any AppSource
    @ObservationIgnored private let actions: any ActionRunner
    @ObservationIgnored private let clipboard: any ClipSource
    @ObservationIgnored private var timers: [RunningTimer] = []
    /// `nil` without a daemon to do it.
    @ObservationIgnored private var awake: Awake?
    @ObservationIgnored private var projects: [Project] = []
    /// As they were when the palette last opened, until read again.
    @ObservationIgnored private var windows: [Window] = []
    @ObservationIgnored private var closed: [ClosedSession] = []
    /// `nil` until they are read.
    @ObservationIgnored private var designs: [DesignRecord]?
    @ObservationIgnored private var forgetting: Set<Int> = []
    @ObservationIgnored private var agents: [Agent] = []
    @ObservationIgnored private var sessions: [Entry] = []
    @ObservationIgnored private var apps: [App] = []
    /// Only the latest ranking counts: an earlier one may answer later.
    @ObservationIgnored private var ranking: Task<Void, Never>?
    /// The selection was moved, so it stays on its entry when the rows change.
    /// Otherwise the best match is selected.
    @ObservationIgnored private var picked = false
    @ObservationIgnored private var reading: [Task<Void, Never>] = []
    @ObservationIgnored private var choosing = false
    /// Counts the searches: what was chosen in one may only answer after the
    /// palette was opened again, or something else typed.
    @ObservationIgnored private var search = 0
    /// The window that was in front when it opened.
    @ObservationIgnored private var front: String?
    @ObservationIgnored private var frontAgent: String?

    public init(backend: any PaletteBackend, apps: any AppSource, actions: any ActionRunner,
        clipboard: any ClipSource
    ) {
        self.backend = backend
        installed = apps
        self.actions = actions
        self.clipboard = clipboard
        reading = [Task { await readApps() }]
        clipboard.onChange = { [weak self] in
            self?.clipsChanged()
        }
    }

    public func update(projects: [Project]) {
        self.projects = projects
        changed()
    }

    public func update(agents: [Agent]) {
        self.agents = agents
        // Most of what changes about an agent at work is not shown.
        let sessions = Entry.sessions(agents)
        guard sessions != self.sessions else { return }
        self.sessions = sessions
        changed()
    }

    /// What is on offer changed. What was said is asked for only when the
    /// user types.
    private func changed() {
        if isOpen, mode == .search || mode == .clipboard || mode == .designs { refresh() }
    }

    /// Clips that are gone leave at once, open or not: the screen may have
    /// locked.
    private func clipsChanged() {
        let kept = Set(clipboard.clips.map(\.id))
        rows.removeAll { row in
            if case .clip(let clip) = row.entry.target { !kept.contains(clip.id) } else { false }
        }
        if isOpen, mode == .clipboard { refresh() }
    }

    public func update(timers: [RunningTimer]) {
        self.timers = timers
        changed()
    }

    public func update(awake: Awake) {
        // Also sent for each tool an agent runs, which is not shown.
        guard awake != self.awake else { return }
        self.awake = awake
        changed()
    }

    public func update(connected: Bool) {
        // Also told of each try that fails.
        guard connected != self.connected else { return }
        self.connected = connected
        if !connected { awake = nil }
        // What went wrong otherwise is still so.
        if failure == CallError.disconnected.message { failure = nil }
        guard isOpen else { return }
        refresh()
        if connected {
            reading.append(Task { await readWindows() })
            reading.append(Task { await readClosed() })
            if mode == .designs { reading.append(Task { await readDesigns() }) }
        }
    }

    /// Starts another search, which nothing chosen before has a say in.
    private func begin() {
        search += 1
        choosing = false
        failure = nil
        opening = nil
        confirming = nil
        picked = false
    }

    /// Closes it if it shows `mode`, else shows that.
    public func toggle(_ mode: Mode = .search) {
        if isOpen, self.mode == mode { return close() }
        isOpen ? show(mode, fromSearch: false) : open(mode)
    }

    /// Goes back to the search, or closes.
    public func leave() {
        mode != .search && cameFromSearch ? show(.search, fromSearch: false) : close()
    }

    private func show(_ mode: Mode, fromSearch: Bool) {
        enter(mode)
        cameFromSearch = fromSearch
        query = ""
        onReplace()
        begin()
        status = nil
        rows = []
        selected = nil
        if mode == .clipboard { clipboard.look() }
        if mode == .designs { reading.append(Task { await readDesigns() }) }
        refresh()
    }

    private func enter(_ mode: Mode) {
        self.mode = mode
        newAgent = nil
        designs = nil
        if mode == .conversations { scope = SearchScope(projects.first(where: \.active)) }
    }

    /// Tab: the project's conversations or all, a new agent's prompt or its
    /// name.
    func tab() {
        switch mode {
        case .conversations:
            guard scope.id != nil else { return }
            scope.toggle()
            begin()
            refresh()
        case .newAgent:
            guard var agent = newAgent else { return }
            agent.field = agent.field == .prompt ? .name : .prompt
            write(agent)
        case .search, .clipboard, .designs: break
        }
    }

    private func write(_ agent: NewAgent) {
        // First, or the text would be taken for the other field's.
        newAgent = nil
        query = agent.text
        newAgent = agent
        onReplace()
    }

    public func open(_ mode: Mode = .search) {
        guard !isOpen else { return }
        isOpen = true
        enter(mode)
        cameFromSearch = false
        if mode == .clipboard { clipboard.look() }
        front = frontWindow()
        frontAgent = frontSession()
        query = ""
        onReplace()
        begin()
        failure = notice
        notice = nil
        // What was shown last time would flash before the new ranking.
        rows = []
        selected = nil
        refresh()
        // Neither is followed while it is closed.
        reading = [
            Task { await readWindows() }, Task { await readApps() }, Task { await readClosed() },
        ]
        if mode == .designs { reading.append(Task { await readDesigns() }) }
        onOpenChange(true)
    }

    private func readWindows() async {
        guard connected, let read = try? await backend?.windows(), read != windows else { return }
        windows = read
        changed()
    }

    private func readClosed() async {
        guard connected, let read = try? await backend?.closedSessions(), read != closed else { return }
        closed = read
        changed()
    }

    private func readDesigns() async {
        guard connected, let backend else { return }
        do {
            designs = try await backend.designs(of: nil)
        } catch {
            designs = []
            tell(text(of: error))
        }
        changed()
    }

    private func readApps() async {
        let read = await installed.installed()
        guard read != apps else { return }
        apps = read
        changed()
    }

    public func close() {
        guard isOpen else { return }
        isOpen = false
        choosing = false
        newAgent = nil
        ranking?.cancel()
        if mode == .clipboard {
            rows = []
            selected = nil
        }
        onOpenChange(false)
    }

    public func move(_ move: Move) {
        guard !rows.isEmpty else { return }
        let at = rows.firstIndex { $0.id == selected }
        let next = (at ?? (move == .down ? -1 : 0)) + (move == .down ? 1 : -1)
        selected = rows[(next + rows.count) % rows.count].id
        picked = true
        confirming = nil
    }

    /// Opens the selected entry. The palette closes once it is open, and stays
    /// to say why if it could not be.
    public func choose(_ id: String? = nil) async {
        if mode == .newAgent { return await start() }
        let search = search
        if id == nil { await ranked() }
        guard isOpen, search == self.search, !choosing,
            let row = rows.first(where: { $0.id == id ?? selected })
        else { return }
        selected = row.id
        picked = true
        failure = nil
        if row.entry.confirms {
            guard confirming == row.id else {
                confirming = row.id
                asked = .now
                return
            }
            guard ContinuousClock.now - asked >= confirmDelay else { return }
        }
        confirming = nil
        choosing = true
        let slow = Task {
            try await Task.sleep(for: .milliseconds(300))
            if search == self.search { opening = Self.progress(row.entry) }
        }
        defer {
            slow.cancel()
            if search == self.search {
                choosing = false
                opening = nil
            }
        }
        if case .timer(.unread(_, let hint, _)) = row.entry.target { return failure = hint }
        do {
            if case .action(let action) = row.entry.target {
                do {
                    try await actions.prepare(action)
                    // macOS's question may have closed the palette, and be
                    // answered much later. The answer alone starts nothing.
                    guard isOpen, search == self.search else {
                        return tell("Strata may do this now. Choose \(action.label) again.")
                    }
                } catch {
                    return tell(text(of: error))
                }
            }
            try await open(row.entry.target)
        } catch {
            let why = text(of: error)
            if search == self.search { tell(isOpen ? why : "\(row.entry.label): \(why)") }
            return
        }
        if search == self.search {
            switch row.entry.target {
            case .clipboard: show(.clipboard, fromSearch: true)
            case .conversations: show(.conversations, fromSearch: true)
            case .designs: show(.designs, fromSearch: true)
            case .newAgent(let project):
                show(.newAgent, fromSearch: true)
                write(unstarted.removeValue(forKey: project.id) ?? NewAgent(in: project))
            default: close()
            }
        }
        if let usage = row.entry.usage {
            try? await backend?.record(kind: usage.kind, key: usage.key)
        }
    }

    /// Starts the agent that was written. What was typed stays until it runs,
    /// so that a name that is taken can be changed.
    private func start() async {
        guard let agent = newAgent, !agent.isStarting else { return }
        let prompt = agent.prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !prompt.isEmpty else { return failure = "Type a prompt for the agent first." }
        failure = nil
        newAgent?.isStarting = true
        let wasConnected = connected
        do {
            guard let backend else { throw CallError.disconnected }
            let id = try await backend.spawn(in: agent.project.path, prompt: prompt, name: agent.name)
            // The palette may be gone, or at something else.
            guard newAgent?.id == agent.id else { return }
            close()
            onOpenSession(agent.project.id, id)
        } catch {
            var why = text(of: error)
            if wasConnected, error as? CallError == .disconnected {
                why = "The connection to strata was lost. The agent may have started: look before trying again."
            }
            if newAgent?.id == agent.id {
                newAgent?.isStarting = false
                failure = why
            } else {
                unstarted[agent.project.id] = agent
                tell("New agent in \(agent.project.name): \(why)")
            }
        }
    }

    private func reopen(_ agent: String) async throws {
        try await openTab { backend in try await backend.reopen(agent: agent).map { ($0, agent) } }
    }

    private func openIntake(_ get: @MainActor (any PaletteBackend) async throws -> Intake) async throws {
        try await openTab { backend in
            let intake = try await get(backend)
            return (intake.project, intake.agent)
        }
    }

    private func openTab(
        _ find: @MainActor (any PaletteBackend) async throws -> (project: Int, agent: String)?
    ) async throws {
        guard let backend else { throw CallError.disconnected }
        let search = search
        let found = try await find(backend)
        // Its window would take the keyboard from what the user went on to.
        guard let found, !isOpen || search == self.search else { return }
        onOpenSession(found.project, found.agent)
    }

    /// Its tab, or it is reopened. What was found can be out of date.
    private func open(_ hit: Hit) async throws {
        if let idea = hit.idea { return try await openIntake { try await $0.resume(idea: idea) } }
        guard let id = hit.agent else { return }
        if let agent = agents.first(where: { $0.id == id }), let project = agent.projectId {
            return try await go(to: Session(id: id, project: project, isHosted: agent.isHosted, tone: .quiet))
        }
        if hit.state == "gone" { throw CallError(message: "Discarded: nothing to reopen.") }
        try await reopen(id)
    }

    /// One in a terminal is somewhere in its project.
    private func go(to session: Session) async throws {
        if session.isHosted { return onOpenSession(session.project, session.id) }
        guard let backend else { throw CallError.disconnected }
        try await backend.open(project: session.project)
    }

    /// Shows it now, or when the palette opens next.
    private func tell(_ text: String) {
        if isOpen { failure = text } else { notice = text }
    }

    private static func progress(_ entry: Entry) -> String {
        // Most likely for its question whether Strata may.
        switch entry.target {
        case .action: return "Waiting for macOS…"
        case .reopen(let closed): return "Reopening \(closed.title)…"
        case .session: return "Opening its project…"
        case .hit(let hit, _) where hit.idea != nil: return "Resuming \(entry.label)…"
        default: return "Opening \(entry.label)…"
        }
    }

    private func open(_ target: Entry.Target) async throws {
        if case .app(let app) = target { return try await installed.open(app) }
        if case .action(let action) = target { return try await actions.run(action) }
        switch target {
        case .clip(let clip): return clipboard.copy(clip.id)
        case .clearClipboard: return clipboard.clear()
        case .clipboard, .conversations, .newAgent, .designs: return
        case .session(let session): return try await go(to: session)
        case .reopen(let closed): return try await reopen(closed.agent)
        case .hit(let hit, _): return try await open(hit)
        case .intake(let project):
            return try await openIntake { try await $0.openIntake(of: project.id) }
        default: break
        }
        guard let backend else { throw CallError.disconnected }
        switch target {
        case .timer(let timer): try await backend.start(timer)
        case .cancelTimer(let timer): try await backend.cancel(timer: timer.id)
        case .awake(let which): try await backend.keepAwake(which)
        case .project(let project): try await backend.open(project: project.id)
        case .window(let window): try await backend.focus(window: window.address)
        case .path(let path): try await backend.open(path: path)
        case .design(let design):
            if let why = design.refusal { throw CallError(message: why) }
            try await backend.open(design: design.id, of: design.agent)
        case .app, .action, .clip, .clipboard, .clearClipboard, .session, .newAgent, .intake,
            .reopen, .conversations, .hit, .designs:
            break
        }
    }

    /// Forgets the selected clip or design, and selects the next one.
    public func forget() {
        guard let at = rows.firstIndex(where: { $0.id == selected }) else { return }
        if case .design(let design) = rows[at].entry.target { return forget(design) }
        guard case .clip(let clip) = rows[at].entry.target else { return }
        rows.remove(at: at)
        selected = rows.isEmpty ? nil : rows[min(at, rows.count - 1)].id
        picked = true
        clipboard.forget(clip.id)
    }

    /// Its file stays.
    private func forget(_ design: DesignRecord) {
        guard forgetting.insert(design.id).inserted else { return }
        failure = nil
        let search = search
        Task {
            defer { forgetting.remove(design.id) }
            do {
                guard let backend else { throw CallError.disconnected }
                try await backend.forget(design: design.id, of: design.agent)
            } catch {
                if search == self.search { tell(text(of: error)) }
                return
            }
            designs?.removeAll { $0.id == design.id }
            guard isOpen, mode == .designs else { return }
            if let at = rows.firstIndex(where: { $0.entry.target == .design(design) }) {
                let wasSelected = selected == rows[at].id
                rows.remove(at: at)
                if wasSelected { selected = rows.isEmpty ? nil : rows[min(at, rows.count - 1)].id }
                picked = true
            }
            refresh()
        }
    }

    /// The clip to show under the list.
    var preview: Clip? {
        guard mode == .clipboard, let row = rows.first(where: { $0.id == selected }),
            case .clip(let clip) = row.entry.target
        else { return nil }
        return clip
    }

    /// The conversation whose text to show under the list.
    var hit: Hit? {
        guard mode == .conversations, let row = rows.first(where: { $0.id == selected }),
            case .hit(let hit, _) = row.entry.target
        else { return nil }
        return hit
    }

    /// The keys of a search of conversations, or of designs.
    var keys: String {
        if mode == .designs {
            return (rows.isEmpty ? "" : "↑↓ choose  -  Enter open  -  Shift+Del forget  -  ")
                + "Esc " + (cameFromSearch ? "back" : "close")
        }
        return [rows.isEmpty ? nil : "↑↓ choose  -  Enter open", scope.next, "Esc " + (cameFromSearch ? "back" : "close")]
            .compactMap(\.self).joined(separator: "  -  ")
    }

    /// Everything on offer. Where nothing else decides, it ranks in this order.
    private func entries() -> [Entry] {
        if mode == .clipboard { return clipboard.clips.map { Entry($0, now: .now) } }
        if mode == .designs { return Entry.designs(designs ?? [], projects, now: .now) }
        let byID = Dictionary(projects.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        return projects.map { Entry($0) }
            + windows.map { Entry($0, of: $0.project.flatMap { byID[$0] }) }
            + sessions
            + apps.map { Entry($0) }
            + Entry.newAgents(projects)
            + Entry.intakes(projects)
            + closed.filter { closed in !agents.contains { $0.id == closed.agent } }.map { Entry($0) }
            + [.conversations, .designs]
            + ownActions()
    }

    /// Those that need nothing of the daemon, the timers to cancel, and keep
    /// awake.
    private func ownActions() -> [Entry] {
        timers.map { Entry($0, now: .now) }
            + (clipboard.isEnabled ? Entry.clipboard : [])
            + (awake.map { Entry.awake($0, now: .now) } ?? [])
            + SystemAction.allCases.map { Entry($0) }
    }

    private func refresh() {
        ranking?.cancel()
        ranking = Task { await rank() }
    }

    /// Waits for the latest ranking: Enter pressed right after a letter means
    /// what that letter finds.
    private func ranked() async {
        while let current = ranking {
            await current.value
            if current == ranking { return }
        }
    }

    /// Waits until the rows show everything there is. For tests.
    func settled() async {
        for read in reading { await read.value }
        await ranked()
    }

    private func searchConversations() async {
        // Nothing is asked for while the user types.
        try? await Task.sleep(for: searchDelay)
        guard !Task.isCancelled else { return }
        let query = query.trimmingCharacters(in: .whitespaces)
        let scope = scope
        var found: [Row] = []
        var problem: String?
        do {
            guard connected, let backend else { throw CallError.disconnected }
            found = try await backend.conversations(query, in: scope.project)
                .filter { $0.kind == "session" ? $0.agent != nil : $0.kind == "idea" && $0.idea != nil }
                .map { hit in
                    let agent = agents.first { $0.id == hit.agent }
                    let entry = Entry(hit, tone: agent.map(Entry.tone), isAll: scope.isAll, now: .now)
                    return Row(entry: entry, positions: Hit.positions(of: query, in: entry.label))
                }
        } catch {
            problem = text(of: error)
        }
        guard !Task.isCancelled else { return }
        rows = found
        status = problem ?? (found.isEmpty ? scope.nothing(for: query) : nil)
        if !picked || !found.contains(where: { $0.id == selected }) {
            selected = found.first?.id
            picked = false
        }
    }

    private func rank() async {
        if mode == .conversations { return await searchConversations() }
        if mode == .newAgent { return }
        let query = query.trimmingCharacters(in: .whitespaces)
        var found: [Row]
        var problem: String?
        let mode = mode
        do {
            // Newest first, and there without the daemon.
            if mode == .clipboard, query.isEmpty { throw CallError.disconnected }
            guard connected, let backend else { throw CallError.disconnected }
            let entries = entries()
            // The daemon takes a line of 1 MiB at most, in which JSON may
            // double a character.
            let size = entries.reduce(0) { $0 + $1.label.utf8.count + $1.extra.utf8.count }
            if mode == .clipboard, size > 450_000 { throw CallError(message: "too much to rank") }
            let items = entries.map {
                RankItem(
                    kind: $0.usage?.kind ?? "", key: $0.usage?.key ?? "", label: $0.label,
                    extra: $0.extra)
            }
            found = try await backend.rank(query, items)
                .filter { entries.indices.contains($0.index) }
                .map { Row(entry: entries[$0.index], positions: Set($0.positions)) }
            if query.isEmpty {
                // The project and window in front late, so that Enter alone
                // goes somewhere else. The system's actions last, however
                // often used: Enter alone must not lock the Mac.
                let place = { [self] (row: Row) in
                    row.entry.isAction ? 2 : isInFront(row.entry) ? 1 : 0
                }
                found = (0...2).flatMap { at in found.filter { place($0) == at } }
            }
            if mode == .search, let path = Entry(path: query) {
                found.insert(Row(entry: path), at: 0)
            }
        } catch {
            // Apps and the system's actions do without the daemon.
            problem = mode == .clipboard ? nil : text(of: error)
            let offline = mode != .search ? entries() : apps.map { Entry($0) } + ownActions()
            found = offline.filter {
                query.isEmpty || $0.label.localizedCaseInsensitiveContains(query)
                    || $0.extra.localizedCaseInsensitiveContains(query)
            }.map { Row(entry: $0) }
        }
        guard !Task.isCancelled else { return }
        if mode == .search, let timer = TimerRequest(query) {
            found.insert(Row(entry: Entry(timer, now: .now)), at: 0)
        }
        rows = found
        if mode == .clipboard {
            let nothing =
                !clipboard.isEnabled
                ? "Clipboard history is off"
                : query.isEmpty ? "Nothing copied since the Mac was unlocked" : "No matches"
            status = clipboard.problem ?? (rows.isEmpty ? nothing : nil)
        } else if mode == .designs {
            let nothing = query.isEmpty ? "No designs yet. Agents make them in design mode." : "No matches"
            status = problem ?? (rows.isEmpty && designs != nil ? nothing : nil)
        } else {
            status = problem ?? (rows.isEmpty ? "No matches" : nil)
        }
        if !picked || !rows.contains(where: { $0.id == selected }) {
            // Enter alone is no action, not even when there is nothing
            // else, as before the apps are read.
            let first = rows.first
            selected = query.isEmpty && first?.entry.isAction == true ? nil : first?.id
            picked = false
        }
        if confirming != selected { confirming = nil }
    }

    private func isInFront(_ entry: Entry) -> Bool {
        switch entry.target {
        case .project(let project): project.active
        case .window(let window): window.address == front
        case .session(let session): session.id == frontAgent
        default: false
        }
    }

    private func text(of error: any Error) -> String {
        (error as? CallError)?.message ?? error.localizedDescription
    }
}
