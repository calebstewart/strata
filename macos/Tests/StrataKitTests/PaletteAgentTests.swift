import Foundation
import Testing

@testable import StrataKit

@Suite struct PaletteAgentTests {
    let backend = FakeBackend()
    let model: PaletteModel
    let opened = Opened()

    final class Opened { var all: [String] = [] }

    init() {
        model = PaletteModel(
            backend: backend, apps: FakeApps(), actions: FakeActions(), clipboard: FakeClips())
        model.searchDelay = .milliseconds(5)
        let opened = opened
        model.onOpenSession = { opened.all.append("\($0) \($1)") }
        model.update(connected: true)
        model.update(projects: [
            Project(id: 9, name: "Home", path: "/h", home: true),
            Project(id: 1, name: "alpha", path: "/a"),
            Project(id: 2, name: "beta", path: "/b", active: true),
        ])
    }

    private func agents(_ json: String) throws { model.update(agents: try decode("[\(json)]")) }
    private func pause() async { try? await Task.sleep(for: .milliseconds(20)) }
    private func rows(_ prefix: String) -> [Entry] {
        model.rows.map(\.entry).filter { $0.id.hasPrefix(prefix) }
    }
    private func hit(_ agent: String, _ state: String, _ title: String = "T") throws -> Hit {
        try decode(
            #"{"kind":"session","agent":"\#(agent)","project":2,"projectName":"beta","title":"\#(title)","matched":"title","excerpt":"x","marks":[],"at":0,"state":"\#(state)"}"#
        )
    }

    // MARK: Rows

    @Test func sessionsAreListedThoseThatWaitFirst() async throws {
        try agents(
            #"""
            {"id":"r","projectId":1,"projectName":"alpha","title":"Run","state":"running","hosted":true},
            {"id":"i","projectId":1,"title":"Intake","state":"needs_permission","hosted":true,"intake":true},
            {"id":"n","title":"Nowhere","state":"idle","hosted":true},
            {"id":"t","projectId":2,"projectName":"beta","name":"dir","state":"idle"},
            {"id":"w","projectId":2,"projectName":"beta","title":"Wait","state":"waiting_input","hosted":true}
            """#)
        model.open()
        await model.settled()
        #expect(rows("agent ").map(\.label) == ["Go to Wait", "Go to Run", "Go to dir"])
        #expect(rows("agent ").map(\.hint) == ["beta · needs you", "alpha · running", "beta · idle"])
        await model.choose("agent w")
        #expect(opened.all == ["2 w"])
        #expect(!model.isOpen)
        #expect(backend.recorded == ["agent go:w"])
        // One in a terminal has no tab.
        model.open()
        await model.settled()
        await model.choose("agent t")
        #expect(backend.opened == [2])
        #expect(opened.all.count == 1)
    }

    @Test func enterAloneLeavesTheSessionInFront() async throws {
        model.update(projects: [])
        model.frontSession = { "a" }
        try agents(
            #"{"id":"a","projectId":1,"title":"A","state":"idle","hosted":true},{"id":"b","projectId":1,"title":"B","state":"idle","hosted":true}"#
        )
        model.open()
        await model.settled()
        #expect(model.selected == "agent b")
    }

    @Test func aClosedSessionIsReopened() async throws {
        backend.closed = try decode(
            #"[{"agent":"c","projectName":"beta","title":"Old","branch":"old","left":"worktree"},{"agent":"d","title":"Older","left":"transcriptOnly"},{"agent":"e","title":"Back","left":"branch"}]"#
        )
        try agents(#"{"id":"e","projectId":1,"title":"Back","state":"idle","hosted":true}"#)
        model.open()
        await model.settled()
        #expect(rows("reopen ").map(\.label) == ["Reopen Old", "Reopen Older (transcript only)"])
        backend.failure = CallError(message: "in the way")
        await model.choose("reopen c")
        #expect(model.isOpen && model.message == "in the way")
        backend.failure = nil
        await model.choose("reopen c")
        #expect(backend.reopened == ["c"])
        #expect(opened.all == ["2 c"])
        #expect(!model.isOpen)
    }

    @Test func aSlowReopenDoesNotTakeTheKeyboard() async throws {
        backend.closed = try decode(#"[{"agent":"c","title":"Old","left":"worktree"}]"#)
        backend.reopenDelay = .milliseconds(60)
        func choose(then act: () -> Void) async {
            model.open()
            await model.settled()
            async let chosen: Void = model.choose("reopen c")
            await pause()
            act()
            await chosen
        }
        await choose { model.query = "something else" }
        #expect(opened.all.isEmpty && model.isOpen && model.query == "something else")
        model.close()
        await choose { model.toggle(.conversations) }
        #expect(opened.all.isEmpty && model.isOpen)
        model.close()
        // It is what was asked for, and nothing else was since.
        await choose { model.close() }
        #expect(opened.all == ["2 c"])
        backend.failure = CallError(message: "in the way")
        await choose { model.close() }
        model.open()
        #expect(model.message == "Reopen Old: in the way")
    }

    // MARK: A new agent

    private func write(_ prompt: String) async {
        model.open()
        await model.settled()
        await model.choose("new-agent 2")
        model.query = prompt
    }

    @Test func aNewAgentIsWrittenAndStarted() async {
        model.open()
        await model.settled()
        #expect(rows("new-agent ").map(\.label) == ["New agent in beta", "New agent in alpha"])
        await model.choose("new-agent 2")
        #expect(model.isOpen && model.mode == .newAgent && model.rows.isEmpty)
        await model.choose()
        #expect(model.message == "Type a prompt for the agent first.")
        model.query = "Fix the build, please"
        #expect(model.newAgent?.branch == "fix-the-build-please")
        await model.choose()
        #expect(backend.spawned == ["/b Fix the build, please -"])
        #expect(opened.all == ["2 new"])
        #expect(!model.isOpen)
        #expect(backend.recorded.isEmpty)
    }

    @Test func itsNameCanBeChanged() async {
        await write("Fix it")
        model.tab()
        #expect(model.query == "fix-it")
        model.query = "mine"
        model.tab()
        #expect(model.query == "Fix it")
        #expect(model.newAgent?.branch == "mine")
        backend.failure = CallError(message: "taken")
        await model.choose()
        // All of it is still there, to change.
        #expect(model.isOpen && model.message == "taken" && model.query == "Fix it")
        backend.failure = nil
        model.tab()
        #expect(model.query == "mine")
        model.query = ""
        await model.choose()
        #expect(backend.spawned == ["/b Fix it mine", "/b Fix it -"])
    }

    /// What the field must then have, before the next key.
    @Test func aReplacedTextIsToldOfAtOnce() async {
        var texts: [String] = []
        model.onReplace = { [unowned model] in texts.append(model.query) }
        await write("Fix it")
        model.tab()
        model.tab()
        model.leave()
        #expect(texts == ["", "", "", "fix-it", "Fix it", ""])
    }

    @Test func itIsStartedOnlyOnce() async {
        backend.spawnDelay = .milliseconds(60)
        await write("Fix it")
        async let first: Void = model.choose()
        await pause()
        model.query = "Fix it now"
        await model.choose()
        await first
        #expect(backend.spawned.count == 1)
        #expect(opened.all.count == 1)
    }

    @Test func aLateStartLeavesAPaletteOpenedAgainAlone() async {
        backend.spawnDelay = .milliseconds(60)
        await write("Fix it")
        async let first: Void = model.choose()
        await pause()
        model.close()
        await write("Another")
        await first
        #expect(model.isOpen && model.query == "Another")
        #expect(opened.all.isEmpty)
        #expect(model.newAgent?.isStarting == false)
    }

    @Test func aStartThatFailsUnseenIsToldOf() async {
        backend.spawnDelay = .milliseconds(60)
        backend.failure = CallError(message: "no host")
        await write("Fix it")
        async let first: Void = model.choose()
        await pause()
        model.close()
        await first
        model.open()
        #expect(model.message == "New agent in beta: no host")
    }

    @Test func aStartThatFailsAfterEscapeKeepsWhatWasTyped() async {
        backend.spawnDelay = .milliseconds(60)
        backend.failure = CallError(message: "taken.")
        await write("Fix it")
        model.tab()
        model.query = "mine"
        async let first: Void = model.choose()
        await pause()
        model.leave()
        await first
        #expect(model.mode == .search)
        #expect(model.message == "New agent in beta: taken.")
        await model.settled()
        // Another project's is its own.
        await model.choose("new-agent 1")
        #expect(model.query.isEmpty)
        model.leave()
        await model.settled()
        backend.failure = nil
        backend.spawnDelay = nil
        await model.choose("new-agent 2")
        #expect(model.query == "mine" && model.newAgent?.prompt == "Fix it")
        await model.choose()
        #expect(backend.spawned.last == "/b Fix it mine")
        #expect(opened.all == ["2 new"])
    }

    @Test func aStartTheDisconnectBrokeIsNotSentAgainUnawares() async {
        backend.spawnDelay = .milliseconds(40)
        backend.failure = .disconnected
        await write("Fix it")
        async let first: Void = model.choose()
        await pause()
        model.update(connected: false)
        await first
        let message = model.message
        #expect(message?.contains("may have started") == true)
        model.update(connected: true)
        #expect(model.message == message && model.query == "Fix it")
        // One that was never sent is only that.
        model.update(connected: false)
        await model.choose()
        #expect(model.message == "strata is not running")
        model.update(connected: true)
        #expect(model.message == nil)
    }

    @Test func escapeGoesBackFromAPrompt() async {
        await write("Fix it")
        model.leave()
        await model.settled()
        #expect(model.isOpen && model.mode == .search && model.query.isEmpty)
        #expect(model.newAgent == nil && !model.rows.isEmpty)
    }

    @Test func aBranchIsNamedAsTheDaemonNamesIt() {
        #expect(NewAgent.slug("\n  Fix: the Wi-Fi! ") == "fix-the-wi-fi")
        #expect(NewAgent.slug("") == "agent")
        #expect(NewAgent.slug("éé") == "agent")
        #expect(NewAgent.slug(String(repeating: "a", count: 40)) == String(repeating: "a", count: 32))
        #expect(NewAgent.slug("one two three four five six seven eight") == "one-two-three-four-five-six")
    }

    // MARK: Conversations

    @Test func designsAreShownAgainOrForgotten() async throws {
        backend.designs = try decode(
            #"[{"id":1,"agent":"a","session":"s","project":2,"title":"One","path":"1.html","lastOpenedAt":0,"shown":false,"missing":false},{"id":2,"agent":"b","session":"t","project":2,"title":"Two","path":"2.html","lastOpenedAt":0,"shown":false,"missing":true},{"id":3,"agent":"c","session":"u","project":1,"title":"Three","path":"3.html","lastOpenedAt":0,"shown":true,"missing":false}]"#)
        model.open()
        await model.settled()
        await model.choose("action design-list")
        await model.settled()
        #expect(model.mode == .designs)
        #expect(model.rows.map(\.id) == ["design 1", "design 2", "design 3"])
        #expect(model.keys == "↑↓ choose  -  Enter open  -  Shift+Del forget  -  Esc back")
        await model.choose("design 2")
        #expect(model.isOpen && model.message == "2.html is gone from the worktree. Shift+Del forgets it.")
        #expect(backend.designCalls == [])
        model.forget()
        model.forget()
        await pause()
        await model.settled()
        #expect(backend.designCalls == ["forget b 2"])
        #expect(model.rows.map(\.id) == ["design 1", "design 3"])
        #expect(model.selected == "design 3")
        await model.choose()
        #expect(backend.designCalls.last == "open c 3")
        #expect(!model.isOpen)

        backend.designs = []
        model.open(.designs)
        await model.settled()
        #expect(model.message == "No designs yet. Agents make them in design mode.")
        #expect(model.keys == "Esc close")
        model.close()
        model.update(connected: false)
        model.open(.designs)
        await model.settled()
        #expect(model.message == "strata is not running")
    }

    @Test func conversationsAreSearchedHereThenEverywhere() async throws {
        backend.hits = [
            "@2": [try hit("a", "closed")], "wifi@2": [],
            "wifi@all": [
                try hit("a", "closed", "Wifi"),
                try decode(#"{"kind":"idea","idea":4,"title":"Idea","at":0,"state":"parked"}"#),
            ],
        ]
        model.open()
        await model.settled()
        await model.choose("action history-search")
        await model.settled()
        #expect(model.mode == .conversations)
        #expect(model.scope.label == "beta")
        #expect(model.rows.map(\.id) == ["hit a"])
        #expect(model.keys == "↑↓ choose  -  Enter open  -  Tab all projects  -  Esc back")
        model.query = "wifi"
        await model.settled()
        #expect(model.message == "No session in beta said that. Tab searches all projects.")
        model.tab()
        await model.settled()
        #expect(model.scope.label == "all")
        #expect(model.rows.map(\.id) == ["hit a", "idea 4"])
        #expect(model.rows.first?.positions == [0, 1, 2, 3])
        #expect(model.rows.first?.entry.hint.hasPrefix("beta · title · ") == true)
        await model.choose()
        #expect(backend.reopened == ["a"])
        #expect(opened.all == ["2 a"])
        // The order is the daemon's: what is chosen has no say.
        #expect(backend.recorded.isEmpty)
    }

    @Test func aParkedIdeaIsResumedInItsProjectsTab() async throws {
        backend.hits = [
            "@2": [
                try decode(
                    #"{"kind":"idea","agent":null,"idea":4,"project":2,"projectName":"beta","title":"Idea","matched":"recent","excerpt":"","marks":[],"at":0,"state":"parked"}"#
                )
            ]
        ]
        model.toggle(.conversations)
        await model.settled()
        backend.failure = CallError(message: "started already")
        await model.choose()
        #expect(model.isOpen && model.message == "started already")
        backend.failure = nil
        await model.choose()
        #expect(backend.intakes == ["resume 4"])
        #expect(opened.all == ["2 in"])
        #expect(!model.isOpen && backend.recorded.isEmpty)
    }

    @Test func eachProjectHasItsIntake() async {
        model.open()
        await model.settled()
        #expect(rows("intake ").map(\.label) == ["Project intake in beta", "Project intake in alpha"])
        await model.choose("intake 2")
        #expect(backend.intakes == ["open 2"])
        #expect(opened.all == ["2 in"])
        #expect(backend.recorded == ["action intake:/b"])
    }

    @Test func whatIsTypedLastIsSearched() async throws {
        backend.hits = ["a@2": [try hit("old", "closed")], "ab@2": [try hit("new", "closed")]]
        backend.delays = ["a": .milliseconds(60)]
        model.toggle(.conversations)
        model.query = "a"
        await pause()
        model.query = "ab"
        await model.choose()
        #expect(backend.reopened == ["new"])
        try? await Task.sleep(for: .milliseconds(80))
        #expect(!model.isOpen)
    }

    @Test func anOpenSessionIsGoneToAndADiscardedOneRefused() async throws {
        backend.hits = ["@2": [try hit("o", "closed"), try hit("g", "gone")]]
        model.toggle(.conversations)
        await model.settled()
        await model.choose("hit g")
        #expect(model.isOpen && model.message == "Discarded: nothing to reopen.")
        // Reopened since it was found.
        try agents(#"{"id":"o","projectId":2,"title":"O","state":"idle","hosted":true}"#)
        await model.choose("hit o")
        #expect(opened.all == ["2 o"])
        #expect(backend.reopened.isEmpty)
    }

    @Test func agentsAtWorkDoNotRepeatTheSearch() async throws {
        backend.hits = ["@2": [try hit("a", "closed"), try hit("b", "closed")]]
        model.toggle(.conversations)
        await model.settled()
        model.move(.down)
        try agents(#"{"id":"o","projectId":2,"title":"O","state":"running","hosted":true}"#)
        model.update(projects: [])
        await model.settled()
        #expect(backend.searched == ["@2"])
        #expect(model.selected == "hit b")
        model.update(connected: false)
        await model.settled()
        #expect(model.rows.isEmpty && model.message == "strata is not running")
        model.update(connected: true)
        await model.settled()
        #expect(model.rows.count == 2 && model.message == nil)
        model.leave()
        #expect(!model.isOpen)
    }

    @Test func fromHomeEverythingIsSearched() async {
        model.update(projects: [Project(id: 9, name: "Home", path: "/h", active: true, home: true)])
        model.toggle(.conversations)
        model.tab()
        await model.settled()
        #expect(backend.searched == ["@all"])
        #expect(model.message == "No sessions yet")
        #expect(model.keys == "Esc close")
    }

    @Test func theWordsAreMarked() throws {
        #expect(Hit.positions(of: "wi fi", in: "Fix Wi-Fi") == [0, 1, 4, 5, 7, 8])
        #expect(Hit.positions(of: "", in: "a").isEmpty)
        let hit: Hit = try decode(
            #"{"kind":"session","at":0,"excerpt":"a 😀 wifi b","marks":[[5,4],[2,2],[6,2],[9,90],[3]]}"#)
        #expect(hit.pieces.map(\.text) == ["a ", "😀", " ", "wifi", " b"])
        #expect(hit.pieces.map(\.isMarked) == [false, true, false, true, false])
    }
}
