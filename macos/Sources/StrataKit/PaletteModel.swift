import Foundation
import Observation

/// What the palette needs of the daemon.
public protocol PaletteBackend: AnyObject {
    func rank(_ query: String, _ items: [RankItem]) async throws -> [Ranked]
    /// Notes that an entry was chosen, for later ranking.
    func record(kind: String, key: String) async throws
    func open(project id: Int) async throws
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
}

/// The palette's state and behaviour, apart from any window.
@Observable
public final class PaletteModel {
    public struct Row: Equatable, Identifiable {
        public var project: Project
        /// The characters of the name that matched.
        public var positions: Set<Int>
        public var id: Int { project.id }
    }

    public enum Move { case up, down }

    public var query = "" {
        didSet {
            guard query != oldValue else { return }
            failure = nil
            selectFirst = true
            refresh()
        }
    }
    public private(set) var rows: [Row] = []
    public private(set) var selected: Int?
    /// Why there is nothing to show, or what went wrong.
    public var message: String? { failure ?? status }
    /// Why the chosen project did not open. It stays until something is typed.
    private var failure: String?
    private var status: String?
    public private(set) var isOpen = false
    public private(set) var connected = false

    /// Called when the palette opened or closed itself.
    @ObservationIgnored public var onOpenChange: (Bool) -> Void = { _ in }

    @ObservationIgnored private weak var backend: (any PaletteBackend)?
    @ObservationIgnored private var projects: [Project] = []
    /// Only the latest ranking counts: an earlier one may answer later.
    @ObservationIgnored private var ranking: Task<Void, Never>?
    /// The next ranking shown selects its best match, even if a state change
    /// started it over.
    @ObservationIgnored private var selectFirst = false
    @ObservationIgnored private var choosing = false
    /// Counts the times it opened: an answer may come after it was closed
    /// and opened again.
    @ObservationIgnored private var session = 0

    public init(backend: any PaletteBackend) {
        self.backend = backend
    }

    public func update(projects: [Project]) {
        self.projects = projects
        if isOpen { refresh() }
    }

    public func update(connected: Bool) {
        self.connected = connected
        failure = nil
        if isOpen { refresh() }
    }

    public func toggle() {
        isOpen ? close() : open()
    }

    public func open() {
        guard !isOpen else { return }
        isOpen = true
        session += 1
        query = ""
        failure = nil
        // What was shown last time would flash before the new ranking.
        rows = []
        selected = nil
        selectFirst = true
        refresh()
        onOpenChange(true)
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
        let at = rows.firstIndex { $0.id == selected } ?? 0
        let next = at + (move == .down ? 1 : -1)
        selected = rows[(next + rows.count) % rows.count].id
    }

    /// Opens the selected project. The palette closes once it is open, and
    /// stays to say why if it could not be.
    public func choose(_ id: Int? = nil) async {
        let session = session
        if id == nil { await ranked() }
        guard isOpen, session == self.session, !choosing, let backend,
            let row = rows.first(where: { $0.id == id ?? selected })
        else { return }
        selected = row.id
        choosing = true
        defer { if session == self.session { choosing = false } }
        do {
            try await backend.open(project: row.project.id)
        } catch {
            if session == self.session { failure = text(of: error) }
            return
        }
        if session == self.session { close() }
        try? await backend.record(kind: "project", key: row.project.path)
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

    private func rank() async {
        guard connected, let backend else {
            rows = []
            selected = nil
            status = text(of: CallError.disconnected)
            return
        }
        let projects = projects
        let query = query.trimmingCharacters(in: .whitespaces)
        let items = projects.map {
            RankItem(kind: "project", key: $0.path, label: $0.name, extra: $0.path)
        }
        do {
            let ranked = try await backend.rank(query, items)
            guard !Task.isCancelled else { return }
            rows = ranked.filter { projects.indices.contains($0.index) }.map {
                Row(project: projects[$0.index], positions: Set($0.positions))
            }
            if query.isEmpty {
                // The project in front last, so that Enter alone goes to the
                // one used most besides it.
                rows = rows.filter { !$0.project.active } + rows.filter(\.project.active)
            }
            status = rows.isEmpty ? (query.isEmpty ? "No projects yet" : "No matches") : nil
        } catch {
            guard !Task.isCancelled else { return }
            rows = []
            status = text(of: error)
        }
        if selectFirst || !rows.contains(where: { $0.id == selected }) {
            selected = rows.first?.id
        }
        selectFirst = false
    }

    private func text(of error: any Error) -> String {
        (error as? CallError)?.message ?? error.localizedDescription
    }
}
