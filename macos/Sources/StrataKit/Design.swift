import Foundation
import Observation

/// The design an agent shows: an HTML page in its worktree (docs/agents.md,
/// "Design mode"). All but the paths and numbers is text from the page.
public nonisolated struct Design: Decodable, Equatable, Sendable {
    nonisolated struct Revision: Decodable, Equatable, Sendable {
        var rev: Int
        var summary: String
        var openedAt: Double
    }

    var design: Int
    var designTitle: String
    var agent: String
    /// The session's.
    var title: String
    var project: Int?
    var worktree: String
    var file: String
    var path: String
    var rev: Int
    var revSummary: String
    var revisions: [Revision]
    /// Another each time it is opened, also at the same revision.
    var lastOpenedAt: Double
    var remote: Bool
    var approved: Bool
    /// A plan's page: the request it was written from.
    var planRequest: Int?
    /// Those not sent yet, oldest first.
    var notes: [Note]
}

/// A design a session has opened, shown now or not.
public nonisolated struct DesignRecord: Decodable, Equatable, Sendable {
    var id: Int
    var agent: String
    var session: String
    var project: Int?
    var title: String
    var path: String
    var lastOpenedAt: Double
    var shown: Bool
    /// Its file is gone from the worktree.
    var missing: Bool

    var name: String { title.isEmpty ? path : title }
}

/// What is asked of the daemon about designs.
public protocol DesignBackend: DesignNoteBackend {
    /// Most recently opened first, of every agent without one.
    func designs(of agent: String?) async throws -> [DesignRecord]
    func open(design: Int, of agent: String) async throws
    func open(designAt path: String, of agent: String) async throws
    func closeDesign(of agent: String) async throws
    func forget(design: Int, of agent: String) async throws
    func allowRemote(of agent: String) async throws
    /// Which session the user is at, or no longer is.
    func focus(agent: String, _ focused: Bool) async throws
    /// Moves a window to a project's workspace, without following it.
    func place(window address: String, in project: Int) async throws
}

extension Daemon: DesignBackend {
    private nonisolated struct Which: Encodable {
        var agent: String?
        var design: Int?
        var path: String?
    }

    private nonisolated struct Focus: Encodable {
        var agent: String
        var focused: Bool
    }

    private nonisolated struct Place: Encodable {
        var address: String
        var project: Int
    }

    public func designs(of agent: String?) async throws -> [DesignRecord] {
        try await call("agent.design.list", Which(agent: agent))
    }

    public func open(design: Int, of agent: String) async throws {
        try await run("agent.design.open", Which(agent: agent, design: design))
    }

    public func open(designAt path: String, of agent: String) async throws {
        try await run("agent.design.open", Which(agent: agent, path: path))
    }

    public func closeDesign(of agent: String) async throws {
        try await run("agent.design.close", Which(agent: agent))
    }

    public func forget(design: Int, of agent: String) async throws {
        try await run("agent.design.forget", Which(agent: agent, design: design))
    }

    public func allowRemote(of agent: String) async throws {
        try await run("design.remote.allow", Which(agent: agent))
    }

    public func focus(agent: String, _ focused: Bool) async throws {
        try await run("agent.window.focus", Focus(agent: agent, focused: focused))
    }

    public func place(window address: String, in project: Int) async throws {
        try await run("window.toProject", Place(address: address, project: project))
    }
}

/// The designs shown now, and which of them are loaded, as they are now, in a
/// window that is not minimised. A plan is approved by that; whether another
/// window or workspace hides it is not known.
@Observable
public final class ShownDesigns {
    /// What a plan asks to have approved. The daemon changes it while the
    /// plan waits: a design that is opened takes the place of the plan's page.
    struct Page: Equatable {
        var path: String?
        /// It is a design of the agent's.
        var isOwn: Bool
        /// That design, when it was closed while the plan waits.
        var closed: Item.ClosedDesign?

        init(_ request: Item.Request) {
            closed = request.closedDesign
            path = closed?.path ?? request.target
            isOwn = closed != nil || request.ownDesign == true
        }
    }

    /// By agent.
    private(set) var all: [String: Design] = [:]
    /// By request.
    private(set) var plans: [String: Page] = [:]
    /// When the one that is loaded was opened, by agent.
    private(set) var loaded: [String: Double] = [:]
    /// The agents whose design has a window that is not minimised.
    private(set) var windows: Set<String> = []
    /// The agents on whose design a note is being written that is not saved.
    private(set) var writing: Set<String> = []
    /// What was being written on designs that went, by design.
    private(set) var kept: [Int: KeptNote] = [:]

    public init() {}

    func set(writing isWriting: Bool, for agent: String) {
        if isWriting != writing.contains(agent) { writing.formSymmetricDifference([agent]) }
    }

    func keep(_ note: KeptNote) { kept[note.design] = note }

    func takeKept(of design: Int) -> KeptNote? { kept[design] == nil ? nil : kept.removeValue(forKey: design) }

    /// It was saved after all.
    func forget(_ card: UUID) {
        if let design = kept.first(where: { $0.value.draft.card == card })?.key { kept[design] = nil }
    }

    public func update(_ parts: Parts) {
        if let designs = parts.designs, designs != all {
            all = designs
            loaded = loaded.filter { designs[$0.key] != nil }
        }
        if let requests = parts.agentRequests {
            let plans = Dictionary(
                requests.filter { $0.kind == "plan" }.map { ($0.id.text, Page($0)) }) { $1 }
            if plans != self.plans { self.plans = plans }
        }
    }

    /// The page of `agent`'s design is loaded, or `nil`: it is not, or
    /// not as the file is now.
    func set(loaded opened: Double?, for agent: String) {
        if loaded[agent] != opened { loaded[agent] = opened }
    }

    func set(window isThere: Bool, for agent: String) {
        if isThere != windows.contains(agent) {
            windows.formSymmetricDifference([agent])
        }
    }

    func isLoaded(_ design: Design) -> Bool { loaded[design.agent] == design.lastOpenedAt }
    func isSeen(_ design: Design) -> Bool { isLoaded(design) && windows.contains(design.agent) }
}

/// A design's file, read whole.
nonisolated enum DesignFile {
    /// Bigger ones are not shown.
    static let most = 64 << 20

    struct Refusal: Error, Equatable { var why: String }

    /// Reads `file` if it is a regular .html file inside `worktree`. The
    /// agent can put a link in its place at any time, so what is checked is
    /// the file that was opened and is then read, not its name.
    static func read(_ file: String, in worktree: String) throws(Refusal) -> Data {
        let outside = Refusal(why: "it is not an .html file inside the worktree (any more).")
        let tree = open(worktree, O_RDONLY | O_DIRECTORY | O_CLOEXEC)
        guard tree >= 0 else { throw outside }
        defer { close(tree) }
        // Not blocking, or a pipe would keep it waiting.
        let page = open(file, O_RDONLY | O_NONBLOCK | O_CLOEXEC)
        guard page >= 0 else { throw outside }
        let handle = FileHandle(fileDescriptor: page, closeOnDealloc: true)
        guard let root = path(of: tree), let real = path(of: page) else { throw outside }
        var info = stat()
        guard real.hasPrefix(root == "/" ? root : root + "/"), real.lowercased().hasSuffix(".html"),
            fstat(page, &info) == 0, info.st_mode & S_IFMT == S_IFREG
        else { throw outside }
        guard info.st_size <= most else { throw Refusal(why: "it is too big.") }
        do {
            return try handle.read(upToCount: most) ?? Data()
        } catch {
            throw Refusal(why: error.localizedDescription)
        }
    }

    /// Where an open file is, with no link on the way.
    private static func path(of file: Int32) -> String? {
        var buffer = [CChar](repeating: 0, count: Int(MAXPATHLEN))
        guard fcntl(file, F_GETPATH, &buffer) == 0 else { return nil }
        return buffer.withUnsafeBufferPointer { $0.baseAddress.map { String(cString: $0) } }
    }
}

/// Tells when a file is written, or replaced by another.
final class FileWatch {
    private var sources: [any DispatchSourceFileSystemObject] = []
    private let path: String
    private let onChange: () -> Void

    init(_ path: String, onChange: @escaping () -> Void) {
        self.path = path
        self.onChange = onChange
        watch()
    }

    /// The file itself, and its directory for one that takes its place.
    private func watch() {
        stop()
        let directory = (path as NSString).deletingLastPathComponent
        for (path, isDirectory) in [(path, false), (directory, true)] {
            let file = open(path, O_EVTONLY | O_CLOEXEC)
            guard file >= 0 else { continue }
            let source = DispatchSource.makeFileSystemObjectSource(
                fileDescriptor: file, eventMask: isDirectory ? .write : [.write, .extend, .delete, .rename],
                queue: .main)
            source.setEventHandler { [weak self] in
                MainActor.assumeIsolated {
                    guard let self else { return }
                    if isDirectory {
                        // Also for each other file in it.
                        let now = Self.identity(of: self.path)
                        guard now != self.identity else { return }
                    }
                    self.watch()
                    self.onChange()
                }
            }
            source.setCancelHandler { close(file) }
            source.resume()
            sources.append(source)
        }
        identity = Self.identity(of: path)
    }

    private var identity: [UInt64] = []

    private static func identity(of path: String) -> [UInt64] {
        var info = stat()
        guard stat(path, &info) == 0 else { return [] }
        return [
            UInt64(info.st_ino), UInt64(info.st_size), UInt64(info.st_mtimespec.tv_sec),
            UInt64(info.st_mtimespec.tv_nsec),
        ]
    }

    private func stop() {
        for source in sources { source.cancel() }
        sources = []
    }

    isolated deinit { stop() }
}
