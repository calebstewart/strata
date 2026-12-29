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

    func rank(_ query: String, _ items: [RankItem]) async throws -> [Ranked] {
        if let delay = delays[query] { try await Task.sleep(for: delay) }
        return items.indices
            .filter { query.isEmpty || items[$0].label.contains(query) }
            .map { Ranked(index: $0) }
    }
    func record(kind: String, key: String) async throws { recorded.append("\(kind) \(key)") }
    var open: [Window] = []
    var focused: [String] = []
    var paths: [String] = []
    func windows() async throws -> [Window] { open }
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
    func open(_ app: App) async throws { opened.append(app.name) }
}

@Suite struct PaletteModelTests {
    let backend = FakeBackend()
    let apps = FakeApps()
    let model: PaletteModel

    init() {
        model = PaletteModel(backend: backend, apps: apps)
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
    private var names: [String] { model.rows.map(\.entry.label) }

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
        #expect(model.selected == "project 1")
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
        #expect(model.rows.isEmpty)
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
        #expect(model.rows.map(\.entry.hint) == ["open", "closed", "beta", "workspace 3", "app", "here"])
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
        model.open()
        await settle()
        model.move(.down)
        model.close()
        backend.open = [Window(address: "7", app: "a", title: "first", workspace: "1")]
        model.open()
        await settle()
        #expect(model.selected == "project 2")
        model.move(.down)
        apps.apps = [Self.notes]
        model.update(projects: [Project(id: 3, name: "gamma", path: "/c")])
        await settle()
        #expect(model.selected == "project 3")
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
