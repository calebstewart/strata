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

    public func open(path: String) async throws {
        try await run("project.open", ["path": path])
    }

    public func windows() async throws -> [Window] {
        try await call("window.list", [String: String]())
    }

    public func focus(window address: String) async throws {
        try await run("window.focus", ["address": address])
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

    public var query = "" {
        didSet {
            guard query != oldValue else { return }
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
    public private(set) var connected = false

    /// Called when the palette opened or closed itself.
    @ObservationIgnored public var onOpenChange: (Bool) -> Void = { _ in }

    /// Tells which window is in front, by its address.
    @ObservationIgnored public var frontWindow: () -> String? = { nil }

    /// How long Enter again is ignored for: until the question can be seen.
    @ObservationIgnored var confirmDelay = Duration.milliseconds(300)
    @ObservationIgnored private var asked = ContinuousClock.now

    @ObservationIgnored private weak var backend: (any PaletteBackend)?
    @ObservationIgnored private let installed: any AppSource
    @ObservationIgnored private let actions: any ActionRunner
    @ObservationIgnored private var projects: [Project] = []
    /// As they were when the palette last opened, until read again.
    @ObservationIgnored private var windows: [Window] = []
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

    public init(backend: any PaletteBackend, apps: any AppSource, actions: any ActionRunner) {
        self.backend = backend
        installed = apps
        self.actions = actions
        reading = [Task { await readApps() }]
    }

    public func update(projects: [Project]) {
        self.projects = projects
        if isOpen { refresh() }
    }

    public func update(connected: Bool) {
        // Also told of each try that fails.
        guard connected != self.connected else { return }
        self.connected = connected
        failure = nil
        guard isOpen else { return }
        refresh()
        if connected { reading.append(Task { await readWindows() }) }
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

    public func toggle() {
        isOpen ? close() : open()
    }

    public func open() {
        guard !isOpen else { return }
        isOpen = true
        front = frontWindow()
        query = ""
        begin()
        failure = notice
        notice = nil
        // What was shown last time would flash before the new ranking.
        rows = []
        selected = nil
        refresh()
        // Neither is followed while it is closed.
        reading = [Task { await readWindows() }, Task { await readApps() }]
        onOpenChange(true)
    }

    private func readWindows() async {
        guard connected, let read = try? await backend?.windows(), read != windows else { return }
        windows = read
        if isOpen { refresh() }
    }

    private func readApps() async {
        let read = await installed.installed()
        guard read != apps else { return }
        apps = read
        if isOpen { refresh() }
    }

    public func close() {
        guard isOpen else { return }
        isOpen = false
        choosing = false
        ranking?.cancel()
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
            if search == self.search { failure = text(of: error) }
            return
        }
        if search == self.search { close() }
        if let usage = row.entry.usage {
            try? await backend?.record(kind: usage.kind, key: usage.key)
        }
    }

    /// Shows it now, or when the palette opens next.
    private func tell(_ text: String) {
        if isOpen { failure = text } else { notice = text }
    }

    private static func progress(_ entry: Entry) -> String {
        // Most likely for its question whether Strata may.
        if case .action = entry.target { return "Waiting for macOS…" }
        return "Opening \(entry.label)…"
    }

    private func open(_ target: Entry.Target) async throws {
        if case .app(let app) = target { return try await installed.open(app) }
        if case .action(let action) = target { return try await actions.run(action) }
        guard let backend else { throw CallError.disconnected }
        switch target {
        case .project(let project): try await backend.open(project: project.id)
        case .window(let window): try await backend.focus(window: window.address)
        case .path(let path): try await backend.open(path: path)
        case .app, .action: break
        }
    }

    /// Everything on offer. Where nothing else decides, it ranks in this order.
    private func entries() -> [Entry] {
        let byID = Dictionary(projects.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        return projects.map { Entry($0) }
            + windows.map { Entry($0, of: $0.project.flatMap { byID[$0] }) }
            + apps.map { Entry($0) }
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

    private func rank() async {
        let query = query.trimmingCharacters(in: .whitespaces)
        var found: [Row]
        var problem: String?
        do {
            guard connected, let backend else { throw CallError.disconnected }
            let entries = entries()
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
                    if case .action = row.entry.target { 2 } else { isInFront(row.entry) ? 1 : 0 }
                }
                found = (0...2).flatMap { at in found.filter { place($0) == at } }
            }
            if let path = Entry(path: query) { found.insert(Row(entry: path), at: 0) }
        } catch {
            // Apps and the system's actions do without the daemon.
            problem = text(of: error)
            found = (apps.map { Entry($0) } + SystemAction.allCases.map { Entry($0) }).filter {
                query.isEmpty || $0.label.localizedCaseInsensitiveContains(query)
                    || $0.extra.localizedCaseInsensitiveContains(query)
            }.map { Row(entry: $0) }
        }
        guard !Task.isCancelled else { return }
        rows = found
        status = problem ?? (rows.isEmpty ? "No matches" : nil)
        if !picked || !rows.contains(where: { $0.id == selected }) {
            // Enter alone is no action, not even when there is nothing
            // else, as before the apps are read.
            let first = rows.first
            selected = if query.isEmpty, case .action = first?.entry.target { nil } else { first?.id }
            picked = false
        }
        if confirming != selected { confirming = nil }
    }

    private func isInFront(_ entry: Entry) -> Bool {
        switch entry.target {
        case .project(let project): project.active
        case .window(let window): window.address == front
        case .app, .action, .path: false
        }
    }

    private func text(of error: any Error) -> String {
        (error as? CallError)?.message ?? error.localizedDescription
    }
}
