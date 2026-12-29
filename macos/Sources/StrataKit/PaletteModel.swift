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
        didSet { if query != oldValue { refresh(selectFirst: true) } }
    }
    public private(set) var rows: [Row] = []
    public private(set) var selected: Int?
    /// Why there is nothing to show, or what went wrong.
    public private(set) var message: String?
    public private(set) var isOpen = false
    public private(set) var connected = false

    /// Called when the palette opened or closed itself.
    @ObservationIgnored public var onOpenChange: (Bool) -> Void = { _ in }

    @ObservationIgnored private weak var backend: (any PaletteBackend)?
    @ObservationIgnored private var projects: [Project] = []
    /// Only the latest ranking counts: an earlier one may answer later.
    @ObservationIgnored private var ranking: Task<Void, Never>?
    @ObservationIgnored private var choosing = false

    public init(backend: any PaletteBackend) {
        self.backend = backend
    }

    public func update(projects: [Project]) {
        self.projects = projects
        if isOpen { refresh(selectFirst: false) }
    }

    public func update(connected: Bool) {
        self.connected = connected
        if isOpen { refresh(selectFirst: false) }
    }

    public func toggle() {
        isOpen ? close() : open()
    }

    public func open() {
        guard !isOpen else { return }
        isOpen = true
        query = ""
        // What was shown last time would flash before the new ranking.
        rows = []
        refresh(selectFirst: true)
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
        // Enter pressed right after a letter means what that letter finds.
        await ranking?.value
        if let id { selected = id }
        guard isOpen, !choosing, let backend,
            let row = rows.first(where: { $0.id == selected })
        else { return }
        choosing = true
        defer { choosing = false }
        do {
            try await backend.open(project: row.project.id)
        } catch {
            message = text(of: error)
            return
        }
        close()
        try? await backend.record(kind: "project", key: row.project.path)
    }

    private func refresh(selectFirst: Bool) {
        ranking?.cancel()
        ranking = Task { await rank(selectFirst: selectFirst) }
    }

    private func rank(selectFirst: Bool) async {
        guard connected, let backend else {
            rows = []
            selected = nil
            message = text(of: CallError.disconnected)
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
            message = rows.isEmpty ? (query.isEmpty ? "No projects yet" : "No matches") : nil
        } catch {
            guard !Task.isCancelled else { return }
            rows = []
            message = text(of: error)
        }
        if selectFirst || !rows.contains(where: { $0.id == selected }) {
            selected = rows.first?.id
        }
    }

    private func text(of error: any Error) -> String {
        (error as? CallError)?.message ?? error.localizedDescription
    }
}
