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
    func open(project id: Int) async throws {
        if let openDelay { try await Task.sleep(for: openDelay) }
        if let failure { throw failure }
        opened.append(id)
    }
}

@Suite struct PaletteModelTests {
    let backend = FakeBackend()
    let model: PaletteModel

    init() {
        model = PaletteModel(backend: backend)
        model.update(connected: true)
        model.update(projects: [
            Project(id: 1, name: "alpha", path: "/a", active: true),
            Project(id: 2, name: "beta", path: "/b"),
            Project(id: 3, name: "gamma", path: "/c", open: false),
        ])
    }

    private func settle() async { try? await Task.sleep(for: .milliseconds(20)) }
    private var names: [String] { model.rows.map(\.project.name) }

    @Test func opensOnTheProjectToGoToNext() async {
        model.open()
        await settle()
        #expect(names == ["beta", "gamma", "alpha"])
        #expect(model.selected == 2)
    }

    @Test func typingNarrowsAndSelectsTheBestMatch() async {
        model.open()
        await settle()
        model.move(.down)
        model.query = "al"
        await settle()
        #expect(names == ["alpha"])
        #expect(model.selected == 1)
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
        #expect(model.selected == 1)
        model.move(.down)
        #expect(model.selected == 2)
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
        let projects = model.rows.map(\.project)
        model.update(projects: projects)
        try? await Task.sleep(for: .milliseconds(80))
        #expect(model.selected == 2)

        model.query = "gam"
        async let chosen: Void = model.choose()
        await settle()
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
            await settle()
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
        #expect(model.selected == 3)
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
