import Foundation
import Testing

@testable import StrataKit

/// Matches names that contain the query, in the order given.
final class FakeBackend: PaletteBackend {
    var opened: [Int] = []
    var recorded: [String] = []
    var failure: CallError?
    /// How long the answer to a query takes.
    var delays: [String: Duration] = [:]
    var openDelay: Duration?
    /// The kind to rank first.
    var first: String?

    func rank(_ query: String, _ items: [RankItem]) async throws -> [Ranked] {
        if let delay = delays[query] { try await Task.sleep(for: delay) }
        return items.indices
            .filter { query.isEmpty || items[$0].label.contains(query) }
            .sorted { items[$0].kind == first && items[$1].kind != first }
            .map { Ranked(index: $0) }
    }
    func record(kind: String, key: String) async throws { recorded.append("\(kind) \(key)") }
    var open: [Window] = []
    var focused: [String] = []
    var paths: [String] = []
    var windowsDelay: Duration?
    func windows() async throws -> [Window] {
        if let windowsDelay { try await Task.sleep(for: windowsDelay) }
        return open
    }
    func focus(window address: String) async throws { focused.append(address) }
    func open(path: String) async throws { paths.append(path) }
    var started: [TimerRequest] = []
    var cancelled: [Int] = []
    func start(_ timer: TimerRequest) async throws { started.append(timer) }
    func cancel(timer id: Int) async throws { cancelled.append(id) }
    var awake: [AwakeSwitch] = []
    func keepAwake(_ which: AwakeSwitch) async throws { awake.append(which) }
    var closed: [ClosedSession] = []
    func closedSessions() async throws -> [ClosedSession] { closed }
    /// By query and project.
    var hits: [String: [Hit]] = [:]
    var searched: [String] = []
    func conversations(_ query: String, in project: Int?) async throws -> [Hit] {
        let key = "\(query)@\(project.map(String.init) ?? "all")"
        searched.append(key)
        if let delay = delays[query] { try await Task.sleep(for: delay) }
        if let failure { throw failure }
        return hits[key] ?? []
    }
    var reopened: [String] = []
    var reopenDelay: Duration?
    func reopen(agent: String) async throws -> Int? {
        if let reopenDelay { try await Task.sleep(for: reopenDelay) }
        if let failure { throw failure }
        reopened.append(agent)
        return 2
    }
    var spawned: [String] = []
    var spawnDelay: Duration?
    func spawn(in directory: String, prompt: String, name: String?) async throws -> String {
        spawned.append("\(directory) \(prompt) \(name ?? "-")")
        if let spawnDelay { try await Task.sleep(for: spawnDelay) }
        if let failure { throw failure }
        return "new"
    }
    var designs: [DesignRecord] = []
    var designCalls: [String] = []
    func designs(of agent: String?) async throws -> [DesignRecord] {
        if let failure { throw failure }
        return designs
    }
    func open(design: Int, of agent: String) async throws {
        designCalls.append("open \(agent) \(design)")
        if let failure { throw failure }
    }
    func forget(design: Int, of agent: String) async throws {
        designCalls.append("forget \(agent) \(design)")
        if let failure { throw failure }
    }
    var intakes: [String] = []
    private func intake(_ call: String) throws -> Intake {
        if let failure { throw failure }
        intakes.append(call)
        return try decode(#"{"project":2,"agent":"in"}"#)
    }
    func openIntake(of project: Int) async throws -> Intake { try intake("open \(project)") }
    func resume(idea: Int) async throws -> Intake { try intake("resume \(idea)") }
    func open(project id: Int) async throws {
        if let openDelay { try await Task.sleep(for: openDelay) }
        if let failure { throw failure }
        opened.append(id)
    }
}

final class FakeApps: AppSource {
    var apps: [App] = []
    var opened: [String] = []
    func installed() async -> [App] { apps }
    var delay: Duration?
    func open(_ app: App) async throws {
        opened.append(app.name)
        if let delay { try await Task.sleep(for: delay) }
    }
}

/// Only notes what it was to do.
final class FakeActions: ActionRunner {
    var ran: [SystemAction] = []
    /// How long macOS's question takes to answer, and a refusal.
    var question: Duration?
    var refusal: CallError?
    func prepare(_ action: SystemAction) async throws {
        if let question { try await Task.sleep(for: question) }
        if let refusal { throw refusal }
    }
    var failure: CallError?
    func run(_ action: SystemAction) async throws {
        if let failure { throw failure }
        ran.append(action)
    }
}

final class FakeClips: ClipSource {
    var isEnabled = true
    var clips: [Clip] = []
    var problem: String?
    var onChange: () -> Void = {}
    var looked = 0
    var copied: [Int] = []
    func look() { looked += 1 }
    func copy(_ id: Int) { copied.append(id) }
    func forget(_ id: Int) { set(clips.filter { $0.id != id }) }
    func clear() { set([Clip]()) }
    func set(_ clips: [Clip]) {
        self.clips = clips
        onChange()
    }
    /// The first is the newest.
    func set(_ texts: [String]) {
        set(texts.enumerated().map { Clip(id: $0 + 1, at: .now, content: .text($1)) })
    }
}

@Suite struct PaletteModelTests {
    let backend = FakeBackend()
    let apps = FakeApps()
    let actions = FakeActions()
    let clips = FakeClips()
    let model: PaletteModel

    init() {
        model = PaletteModel(backend: backend, apps: apps, actions: actions, clipboard: clips)
        model.confirmDelay = .zero
        model.update(connected: true)
        model.update(projects: [
            Project(id: 1, name: "alpha", path: "/a", active: true),
            Project(id: 2, name: "beta", path: "/b"),
            Project(id: 3, name: "gamma", path: "/c", open: false),
        ])
    }

    private func settle() async { await model.settled() }
    /// Lets what was started get under way.
    private func pause() async { try? await Task.sleep(for: .milliseconds(20)) }
    /// The rows but the system's actions, which are always there.
    private var others: [Entry] {
        model.rows.map(\.entry).filter { !$0.isAction }
    }
    private var names: [String] { others.map(\.label) }

    @Test func opensOnTheProjectToGoToNext() async {
        model.open()
        await settle()
        #expect(names == ["beta", "gamma", "alpha"])
        #expect(model.selected == "project 2")
    }

    @Test func typingNarrowsAndSelectsTheBestMatch() async {
        model.open()
        await settle()
        model.move(.down)
        model.query = "al"
        await settle()
        #expect(names == ["alpha"])
        #expect(model.selected == "project 1")
        model.query = "zzz"
        await settle()
        #expect(model.rows.isEmpty)
        #expect(model.message == "No matches")
    }

    @Test func aSlowerEarlierAnswerDoesNotReplaceALaterOne() async {
        backend.delays = ["a": .milliseconds(60)]
        model.open()
        model.query = "a"
        model.query = "gam"
        try? await Task.sleep(for: .milliseconds(120))
        #expect(names == ["gamma"])
    }

    @Test func enterRightAfterALetterWaitsForItsMatches() async {
        backend.delays = ["gam": .milliseconds(40)]
        model.open()
        await settle()
        model.query = "gam"
        await model.choose()
        #expect(backend.opened == [3])
        #expect(backend.recorded == ["project /c"])
        #expect(!model.isOpen)
    }

    @Test func movingWraps() async {
        model.open()
        await settle()
        model.move(.up)
        #expect(model.selected == "action logout")
        model.move(.down)
        #expect(model.selected == "project 2")
    }

    @Test func aFailureStaysOnScreenAndIsNotRecorded() async {
        backend.failure = CallError(message: "aerospace did not answer")
        model.open()
        await settle()
        await model.choose()
        #expect(model.isOpen)
        #expect(model.message == "aerospace did not answer")
        #expect(backend.recorded.isEmpty)
        // The daemon's state often changes on the way to failing.
        model.update(projects: [Project(id: 3, name: "gamma", path: "/c")])
        await settle()
        #expect(model.message == "aerospace did not answer")
        model.query = "g"
        #expect(model.message == nil)
    }

    @Test func aStateChangeWhileRankingChangesNeitherTheMatchNorWhatEnterOpens() async {
        backend.delays = ["a": .milliseconds(40), "gam": .milliseconds(40)]
        model.open()
        await settle()
        model.move(.down)
        model.query = "a"
        let projects = model.rows.compactMap {
            if case .project(let project) = $0.entry.target { project } else { nil }
        }
        model.update(projects: projects)
        await settle()
        #expect(model.selected == "project 2")

        model.query = "gam"
        async let chosen: Void = model.choose()
        await pause()
        model.update(projects: projects)
        await chosen
        #expect(backend.opened == [3])
    }

    @Test func aLateAnswerLeavesAPaletteOpenedAgainAlone() async {
        backend.openDelay = .milliseconds(60)
        for failure in [nil, CallError(message: "late")] {
            backend.failure = failure
            model.open()
            await settle()
            async let chosen: Void = model.choose()
            await pause()
            model.close()
            model.open()
            await chosen
            #expect(model.isOpen)
            #expect(model.message == nil)
            model.close()
        }
    }

    @Test func aStateChangeKeepsTheSelection() async {
        model.open()
        await settle()
        model.move(.down)
        model.update(projects: [
            Project(id: 4, name: "delta", path: "/d"), Project(id: 3, name: "gamma", path: "/c"),
        ])
        await settle()
        #expect(names == ["delta", "gamma"])
        #expect(model.selected == "project 3")
    }

    @Test func saysWhenTheDaemonIsNotThereAndRecovers() async {
        model.update(connected: false)
        model.open()
        await settle()
        #expect(model.message == "strata is not running")
        #expect(others.isEmpty)
        // Only actions are left, and Enter alone is none of them.
        #expect(model.selected == nil)
        await model.choose()
        #expect(actions.ran.isEmpty)
        model.move(.down)
        #expect(model.selected == "action clipboard-history")
        model.update(connected: true)
        await settle()
        #expect(model.message == nil)
        #expect(names.count == 3)
    }

    private static let notes = App(
        name: "Notes", key: "com.apple.Notes", url: URL(filePath: "/System/Applications/Notes.app"))

    @Test func offersWindowsAndApps() async {
        backend.open = [
            Window(address: "7", app: "com.mitchellh.ghostty", title: "vim", workspace: "beta", project: 2),
            Window(address: "8", app: "com.apple.Notes", title: "", workspace: "3"),
            Window(address: "9", app: "slack", title: "general", workspace: "special:comms"),
        ]
        apps.apps = [Self.notes]
        model.open()
        await settle()
        #expect(names == ["beta", "gamma", "vim", "com.apple.Notes", "general", "Notes", "alpha"])
        #expect(others.map(\.hint) == ["open", "closed", "beta", "workspace 3", "comms", "app", "here"])
        await model.choose("window 7")
        #expect(backend.focused == ["7"])
        model.open()
        await settle()
        model.query = "Notes"
        await settle()
        model.move(.down)
        await model.choose()
        #expect(apps.opened == ["Notes"])
        #expect(backend.recorded == ["window com.mitchellh.ghostty", "app com.apple.Notes"])
    }

    @Test func windowsThatComeLaterDoNotMoveASelectionMadeByHand() async {
        backend.open = [Window(address: "7", app: "a", title: "late", workspace: "1")]
        backend.windowsDelay = .milliseconds(100)
        model.open()
        while model.rows.isEmpty { await pause() }
        #expect(!names.contains("late"))
        model.move(.down)
        await settle()
        #expect(names.contains("late"))
        #expect(model.selected == "project 3")
    }

    @Test func aBetterMatchThatComesLaterIsSelected() async {
        backend.open = [Window(address: "7", app: "a", title: "late", workspace: "1")]
        backend.windowsDelay = .milliseconds(100)
        model.update(projects: [Project(id: 1, name: "alpha", path: "/a", active: true)])
        model.open()
        while model.rows.isEmpty { await pause() }
        #expect(model.selected == "project 1")
        await settle()
        #expect(model.selected == "window 7")
    }

    @Test func enterAloneLeavesTheWindowInFront() async {
        backend.open = ["7", "8"].map {
            Window(address: $0, app: "a", title: "t\($0)", workspace: "1")
        }
        model.frontWindow = { "7" }
        model.update(projects: [])
        model.open()
        await settle()
        #expect(names == ["t8", "t7"])
    }

    @Test func windowsAreReadWhenTheDaemonComesBack() async {
        backend.open = [Window(address: "7", app: "a", title: "late", workspace: "1")]
        model.update(connected: false)
        model.open()
        await settle()
        model.update(connected: true)
        await settle()
        #expect(names.contains("late"))
    }

    @Test func typingWhileAnAppOpensStartsOver() async {
        apps.apps = [Self.notes]
        apps.delay = .milliseconds(100)
        model.open()
        await settle()
        async let first: Void = model.choose("app /System/Applications/Notes.app")
        await pause()
        model.query = "gam"
        await model.choose()
        #expect(backend.opened == [3])
        model.open()
        model.query = "be"
        await first
        #expect(model.isOpen)
        #expect(model.query == "be")
    }

    @Test func saysWhatIsSlowToOpen() async {
        apps.apps = [Self.notes]
        apps.delay = .milliseconds(600)
        model.open()
        await settle()
        async let chosen: Void = model.choose("app /System/Applications/Notes.app")
        for _ in 0..<50 where model.message == nil { await pause() }
        #expect(model.message == "Opening Notes…")
        await chosen
        #expect(!model.isOpen)
        #expect(model.message == nil)
    }

    @Test func aTypedPathOpensAsAProject() async {
        model.open()
        model.query = "~/src/new"
        await settle()
        #expect(names == ["Open project ~/src/new"])
        await model.choose()
        #expect(backend.paths == [NSHomeDirectory() + "/src/new"])
        #expect(backend.recorded.isEmpty)
    }

    @Test func appsStartWithoutTheDaemon() async {
        apps.apps = [Self.notes]
        model.update(connected: false)
        model.open()
        model.query = "note"
        await settle()
        #expect(names == ["Notes"])
        #expect(model.message == "strata is not running")
        await model.choose()
        #expect(apps.opened == ["Notes"])
        #expect(!model.isOpen)
    }

    @Test func enterAloneIsNeverAnAction() async {
        // As if they were what is used most.
        backend.first = "action"
        model.update(projects: [Project(id: 1, name: "alpha", path: "/a", active: true)])
        model.open()
        await settle()
        #expect(model.selected == "project 1")
    }

    @Test func locksAndSleepsAtOnce() async {
        for (query, action) in [("Lock", SystemAction.lock), ("Sleep", .sleep)] {
            model.open()
            model.query = query
            await model.choose()
            #expect(actions.ran.last == action)
            #expect(!model.isOpen)
        }
        #expect(backend.recorded == ["action lock", "action suspend"])
    }

    @Test func whatEndsEveryAppTakesASecondEnter() async {
        for (query, action) in [
            ("Restart", SystemAction.restart), ("Shut", .shutDown), ("Log", .logOut),
        ] {
            model.open()
            model.query = query
            await model.choose()
            #expect(actions.ran.last != action)
            #expect(model.confirming == "action \(action.rawValue)")
            await model.choose()
            #expect(actions.ran.last == action)
            #expect(!model.isOpen)
        }
    }

    @Test func anythingElseTakesTheConfirmationBack() async {
        let restart = "action reboot"
        model.open()
        await settle()
        for other in [
            { model.move(.down) },
            { model.query += "t" },
            {
                model.close()
                model.open()
            },
        ] {
            await model.choose(restart)
            #expect(model.confirming == restart)
            other()
            await settle()
            #expect(model.confirming == nil)
            model.query = ""
            await settle()
        }
        await model.choose(restart)
        await model.choose("action poweroff")
        #expect(model.confirming == "action poweroff")
        #expect(actions.ran.isEmpty)
    }

    @Test func aStateChangeKeepsTheConfirmation() async {
        model.open()
        await settle()
        await model.choose("action reboot")
        model.update(projects: [])
        await settle()
        #expect(model.confirming == "action reboot")
    }

    @Test func aSecondEnterTooSoonConfirmsNothing() async {
        model.confirmDelay = .milliseconds(100)
        model.open()
        await settle()
        await model.choose("action reboot")
        await model.choose("action reboot")
        #expect(actions.ran.isEmpty)
        #expect(model.confirming == "action reboot")
        try? await Task.sleep(for: .milliseconds(120))
        await model.choose("action reboot")
        #expect(actions.ran == [.restart])
    }

    @Test func aLateAnswerToMacOSStartsNothing() async {
        actions.question = .milliseconds(60)
        for refusal in [nil, CallError(message: "not allowed")] {
            actions.refusal = refusal
            model.open()
            await settle()
            await model.choose("action reboot")
            async let chosen: Void = model.choose("action reboot")
            await pause()
            // As when the question takes the keyboard.
            model.close()
            await chosen
            #expect(actions.ran.isEmpty)
            #expect(backend.recorded.isEmpty)
            model.open()
            #expect(
                model.message == refusal?.message ?? "Strata may do this now. Choose Restart again.")
            model.close()
            model.open()
            #expect(model.message == nil)
            model.close()
        }
    }

    @Test func enterTwiceBeforeTheMatchesShowConfirmsNothing() async {
        model.confirmDelay = .milliseconds(300)
        backend.delays = ["Restart": .milliseconds(40)]
        model.open()
        model.query = "Restart"
        async let first: Void = model.choose()
        async let second: Void = model.choose()
        _ = await (first, second)
        #expect(actions.ran.isEmpty)
        #expect(model.confirming == "action reboot")
    }

    @Test func saysWhenMacOSRefuses() async {
        actions.failure = CallError(message: "not allowed")
        model.open()
        model.query = "Restart"
        await model.choose()
        await model.choose()
        #expect(model.isOpen)
        #expect(model.message == "not allowed")
        #expect(model.confirming == nil)
        #expect(backend.recorded.isEmpty)
    }

    @Test func tryingToReachTheDaemonAgainKeepsAFailureOnScreen() async {
        actions.failure = CallError(message: "not allowed")
        model.update(connected: false)
        model.open()
        await settle()
        await model.choose("action lock")
        model.update(connected: false)
        await settle()
        #expect(model.message == "not allowed")
    }

    @Test func actionsWorkWithoutTheDaemon() async {
        model.update(connected: false)
        model.open()
        model.query = "power off"
        await settle()
        #expect(model.rows.map(\.entry.label) == ["Shut down"])
        await model.choose()
        await model.choose()
        #expect(actions.ran == [.shutDown])
    }

    @Test func theClipboardIsNewestFirstAndGoesBack() async {
        clips.set(["new", "old"])
        model.toggle(.clipboard)
        await settle()
        #expect(clips.looked == 1)
        #expect(names == ["new", "old"])
        #expect(model.preview?.id == 1)
        model.move(.down)
        await model.choose()
        #expect(clips.copied == [2])
        #expect(!model.isOpen)
        #expect(backend.recorded.isEmpty)
        // The next search is not of clips.
        model.toggle()
        await settle()
        #expect(names.contains("beta") && !names.contains("new"))
        #expect(model.preview == nil)
    }

    @Test func clipsThatAreGoneStayNowhere() async {
        clips.set(["secret"])
        model.open(.clipboard)
        await settle()
        // Locked while it is open: gone before anything is ranked.
        clips.clear()
        #expect(model.rows.isEmpty && model.preview == nil)
        clips.set(["secret"])
        await settle()
        #expect(names == ["secret"])
        model.close()
        #expect(model.rows.isEmpty && model.selected == nil)
    }

    @Test func tooMuchForTheDaemonIsSearchedHere() async {
        backend.first = "never asked"
        clips.set((0..<200).map { "clip\($0) " + String(repeating: "x", count: 5000) })
        model.open(.clipboard)
        model.query = "CLIP199"
        await settle()
        // The stand-in for the daemon minds the case.
        #expect(names.count == 1)
    }

    @Test func saysWhenTheHistoryIsOff() async {
        clips.isEnabled = false
        model.open(.clipboard)
        await settle()
        #expect(model.message == "Clipboard history is off")
    }

    @Test func theClipboardNeedsNoDaemon() async {
        clips.set(["new", "old"])
        model.update(connected: false)
        model.open(.clipboard)
        await settle()
        #expect(names == ["new", "old"])
        #expect(model.message == nil)
        model.query = "ol"
        await settle()
        #expect(names == ["old"])
        model.query = "timer 5"
        await settle()
        #expect(model.message == "No matches")
        clips.set([Clip]())
        model.query = ""
        await settle()
        #expect(model.message == "Nothing copied since the Mac was unlocked")
        clips.problem = "not allowed"
        clips.onChange()
        await settle()
        #expect(model.message == "not allowed")
    }

    @Test func escapeGoesBackToTheSearchItCameFrom() async {
        model.open()
        model.query = "Clipboard"
        await model.choose()
        #expect(model.isOpen && model.mode == .clipboard && model.query.isEmpty)
        #expect(backend.recorded == ["action clipboard-history"])
        model.leave()
        #expect(model.isOpen && model.mode == .search)
        model.leave()
        #expect(!model.isOpen)
        model.toggle(.clipboard)
        model.leave()
        #expect(!model.isOpen)
        // The other key shows the other list, the same key closes.
        model.toggle(.clipboard)
        model.toggle()
        #expect(model.isOpen && model.mode == .search)
        model.toggle()
        #expect(!model.isOpen)
    }

    @Test func forgettingAClipSelectsTheNext() async {
        clips.set(["a", "b", "c"])
        model.open(.clipboard)
        await settle()
        model.move(.down)
        model.forget()
        await settle()
        #expect(names == ["a", "c"])
        #expect(model.selected == "clip 3")
        model.forget()
        await settle()
        #expect(model.selected == "clip 1")
        model.forget()
        await settle()
        #expect(model.rows.isEmpty && model.isOpen)
    }

    @Test func clearingAndTurningOff() async {
        clips.set(["a"])
        model.open()
        await settle()
        await model.choose("action clipboard-clear")
        #expect(clips.clips.isEmpty && !model.isOpen)
        clips.isEnabled = false
        model.open()
        await settle()
        #expect(!model.rows.contains { $0.id.contains("clipboard") })
    }

    @Test func aTypedTimerComesFirstAndStarts() async {
        apps.apps = [App(name: "timer 10m", key: "t", url: URL(filePath: "/t.app"))]
        model.open()
        await settle()
        model.query = "timer 10m"
        await settle()
        #expect(names == ["Start a 10 min timer", "timer 10m"])
        await model.choose()
        #expect(backend.started == [.timer(seconds: 600, label: nil)])
        #expect(backend.recorded.isEmpty)
        #expect(!model.isOpen)
    }

    @Test func anUnreadTimerSaysWhatToType() async {
        model.open()
        model.query = "timer soon"
        await model.choose()
        #expect(model.isOpen)
        #expect(model.message?.hasPrefix("Not a duration") == true)
        #expect(backend.started.isEmpty)
        model.query = "timer 5"
        await model.choose()
        #expect(backend.started == [.timer(seconds: 300, label: nil)])
    }

    @Test func aRunningTimerCanBeCancelled() async {
        let until = Int64(Date.now.addingTimeInterval(570).timeIntervalSince1970 * 1000)
        model.update(timers: [RunningTimer(id: 4, kind: "timer", label: "tea", seconds: 600, until: until)])
        model.open()
        await settle()
        let row = model.rows.first { $0.id == "timer 4" }
        #expect(row?.entry.label == "Cancel timer: tea")
        #expect(row?.entry.hint.hasPrefix("10 min left · ") == true)
        // Not what Enter alone does.
        #expect(model.selected == "project 2")
        await model.choose("timer 4")
        #expect(backend.cancelled == [4])
    }

    private func awakeRows() async -> [Entry] {
        await settle()
        return model.rows.map(\.entry).filter { if case .awake = $0.target { true } else { false } }
    }

    @Test func keepAwakeCanBeTurnedOn() async {
        model.open()
        // Not before the daemon tells of it.
        #expect(await awakeRows().isEmpty)
        model.update(awake: Awake(on: false, until: nil, holders: []))
        let rows = await awakeRows()
        #expect(rows.map(\.label) == ["Keep awake", "Keep awake for 1 hour"])
        #expect(rows[0].hint == "until turned off")
        #expect(rows[1].hint.hasPrefix("until "))
        #expect(model.selected == "project 2")
        await model.choose("action awake-hour")
        #expect(backend.awake == [.hour])
        #expect(backend.recorded == ["action awake-hour"])
        #expect(!model.isOpen)
    }

    @Test func keepAwakeSaysWhatHoldsAndCanBeTurnedOff() async {
        let until = Date.now.addingTimeInterval(600)
        let working = Awake.Holder(app: "fix the build", held: true)
        let refused = Awake.Holder(app: "refused", held: false)
        model.update(awake: Awake(on: false, until: nil, holders: [working, refused]))
        model.open()
        #expect(await awakeRows()[0].hint == "held by fix the build")
        model.update(
            awake: Awake(
                on: true, until: Int64(until.timeIntervalSince1970 * 1000), holders: [working]))
        let rows = await awakeRows()
        #expect(rows.map(\.label) == ["Stop keeping awake"])
        #expect(rows[0].hint == "on until \(TimerRequest.clock(until)) · held by fix the build")
        model.update(awake: Awake(on: true, until: nil, holders: []))
        #expect(await awakeRows()[0].hint == "on until turned off")
        await model.choose("action awake-off")
        #expect(backend.awake == [.off])
        // Without the daemon nothing does it.
        model.update(connected: false)
        model.open()
        #expect(await awakeRows().isEmpty)
    }

    @Test func opensEmptyEachTime() async {
        model.open()
        model.query = "gam"
        await settle()
        model.toggle()
        #expect(!model.isOpen)
        model.toggle()
        #expect(model.query.isEmpty)
        #expect(model.rows.isEmpty)
    }
}
