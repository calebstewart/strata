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

@Suite struct PaletteModelTests {
    let backend = FakeBackend()
    let apps = FakeApps()
    let actions = FakeActions()
    let model: PaletteModel

    init() {
        model = PaletteModel(backend: backend, apps: apps, actions: actions)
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
        model.rows.map(\.entry).filter { if case .action = $0.target { false } else { true } }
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
        #expect(model.selected == "action lock")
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
        ]
        apps.apps = [Self.notes]
        model.open()
        await settle()
        #expect(names == ["beta", "gamma", "vim", "com.apple.Notes", "Notes", "alpha"])
        #expect(others.map(\.hint) == ["open", "closed", "beta", "workspace 3", "app", "here"])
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
