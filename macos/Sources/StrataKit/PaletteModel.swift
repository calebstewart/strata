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
    public enum Mode { case search, clipboard }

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
    public private(set) var mode = Mode.search
    /// The clipboard's history was chosen from the search, where Escape
    /// goes back to.
    @ObservationIgnored private var cameFromSearch = false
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
    @ObservationIgnored private let clipboard: any ClipSource
    @ObservationIgnored private var timers: [RunningTimer] = []
    /// `nil` without a daemon to do it.
    @ObservationIgnored private var awake: Awake?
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
        if isOpen { refresh() }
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
        if isOpen { refresh() }
    }

    public func update(awake: Awake) {
        // Also sent for each tool an agent runs, which is not shown.
        guard awake != self.awake else { return }
        self.awake = awake
        if isOpen { refresh() }
    }

    public func update(connected: Bool) {
        // Also told of each try that fails.
        guard connected != self.connected else { return }
        self.connected = connected
        if !connected { awake = nil }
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

    /// Closes it if it shows `mode`, else shows that.
    public func toggle(_ mode: Mode = .search) {
        if isOpen, self.mode == mode { return close() }
        isOpen ? show(mode, fromSearch: false) : open(mode)
    }

    /// Goes back to the search, or closes.
    public func leave() {
        mode == .clipboard && cameFromSearch ? show(.search, fromSearch: false) : close()
    }

    private func show(_ mode: Mode, fromSearch: Bool) {
        self.mode = mode
        cameFromSearch = fromSearch
        query = ""
        begin()
        rows = []
        selected = nil
        if mode == .clipboard { clipboard.look() }
        refresh()
    }

    public func open(_ mode: Mode = .search) {
        guard !isOpen else { return }
        isOpen = true
        self.mode = mode
        cameFromSearch = false
        if mode == .clipboard { clipboard.look() }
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
            if search == self.search { failure = text(of: error) }
            return
        }
        if search == self.search {
            if case .clipboard = row.entry.target {
                show(.clipboard, fromSearch: true)
            } else {
                close()
            }
        }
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
        switch target {
        case .clip(let clip): return clipboard.copy(clip.id)
        case .clearClipboard: return clipboard.clear()
        case .clipboard: return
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
        case .app, .action, .clip, .clipboard, .clearClipboard: break
        }
    }

    /// Forgets the selected clip, and selects the next one.
    public func forget() {
        guard let at = rows.firstIndex(where: { $0.id == selected }),
            case .clip(let clip) = rows[at].entry.target
        else { return }
        rows.remove(at: at)
        selected = rows.isEmpty ? nil : rows[min(at, rows.count - 1)].id
        picked = true
        clipboard.forget(clip.id)
    }

    /// The clip to show under the list.
    var preview: Clip? {
        guard mode == .clipboard, let row = rows.first(where: { $0.id == selected }),
            case .clip(let clip) = row.entry.target
        else { return nil }
        return clip
    }

    /// Everything on offer. Where nothing else decides, it ranks in this order.
    private func entries() -> [Entry] {
        if mode == .clipboard { return clipboard.clips.map { Entry($0, now: .now) } }
        let byID = Dictionary(projects.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        return projects.map { Entry($0) }
            + windows.map { Entry($0, of: $0.project.flatMap { byID[$0] }) }
            + apps.map { Entry($0) }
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

    private func rank() async {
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
            problem = mode == .search ? text(of: error) : nil
            let offline = mode == .clipboard ? entries() : apps.map { Entry($0) } + ownActions()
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
        default: false
        }
    }

    private func text(of error: any Error) -> String {
        (error as? CallError)?.message ?? error.localizedDescription
    }
}
