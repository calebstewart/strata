import AppKit
import Testing

@testable import StrataKit

private func agent(_ id: String, _ state: String, since: Int = 0, _ more: String = "") -> String {
    #"{"id":"\#(id)","title":"T\#(id)","projectId":1,"hosted":true,"state":"\#(state)","since":\#(since)\#(more)}"#
}

private func request(
    _ id: Int, of agent: String, kind: String = "permission", tool: String = "Bash",
    command: String = "ls", at: Int = 0, input: String? = nil, _ more: String = ""
) -> String {
    #"{"id":\#(id),"agent":"\#(agent)","agentName":"T\#(agent)","projectId":1,"kind":"\#(kind)","tool":"\#(tool)","target":"\#(command)","summary":"\#(tool): \#(command)","input":\#(input ?? #"{"command":"\#(command)"}"#),"canAlwaysAllow":true,"askedAt":\#(at)\#(more)}"#
}

private func parts(_ agents: [String]? = nil, _ requests: [String]? = nil) throws -> Parts {
    var parts = Parts()
    parts.agents = try agents.map { try decode("[\($0.joined(separator: ","))]") }
    parts.agentRequests = try requests.map { try decode("[\($0.joined(separator: ","))]") }
    return parts
}

private func settle() async { try? await Task.sleep(for: .milliseconds(50)) }

@Suite struct InboxTests {
    private let backend = FakeAgents()
    private let model: InboxModel

    init() {
        model = InboxModel(backend: backend, theme: Theme())
        model.update(connected: true)
    }

    @Test func whoNeedsYouIsFirst() throws {
        model.update(
            try parts(
                [
                    agent("idle", "idle"), agent("run", "running", since: 1),
                    agent("run2", "running", since: 5), agent("bad", "failed"),
                    agent("done", "done", since: 0, #","awaitingReview":true"#), agent("old", "done"),
                    agent("asks", "needs_permission"),
                    agent("held", "running", since: 0, #","live":{"held":[{"key":"m","from":"x"}]}"#),
                    agent("in", "running", since: 0, #","intake":true"#),
                ], [request(2, of: "asks", at: 20), request(1, of: "asks", at: 10)]))
        #expect(
            model.rows.map(\.id) == [
                "h:need", "r:1", "r:2", "a:held", "h:running", "a:run2", "a:run", "h:done", "a:done",
                "h:failed", "a:bad", "h:idle", "a:idle", "a:old",
            ])
        #expect(model.needCount == 3)
    }

    @Test func keysAnswerDownTheQueue() async throws {
        let agents = [agent("a", "needs_permission")]
        model.update(
            try parts(agents, [request(1, of: "a", at: 1), request(2, of: "a", at: 2), request(3, of: "a", at: 3)]))
        model.open()
        #expect(model.selected == "r:1")
        #expect(model.press(.letter("y")))
        await settle()
        model.update(try parts(nil, [request(2, of: "a", at: 2), request(3, of: "a", at: 3)]))
        #expect(model.selected == "r:2")
        // Held down, it would go on to what was not read.
        #expect(model.press(.letter("y"), isRepeat: true))
        await settle()
        #expect(backend.answers.map(\.decision) == [.allow])
        model.press(.letter("n"))
        await settle()
        model.press(.letter("j"))
        model.press(.letter("a"))
        await settle()
        #expect(backend.answers.map(\.id.text) == ["1", "2", "3"])
        #expect(backend.answers.map(\.decision) == [.allow, .deny, .allowAlways])
    }

    @Test func onlyWhatIsShownWholeIsAllowed() async throws {
        let long = String(repeating: "x", count: 5000)
        let agents = [agent("a", "needs_permission")]
        for waiting in [
            request(1, of: "a", #","truncated":true"#), request(2, of: "a", #","hiddenChars":true"#),
            request(3, of: "a", command: long), request(4, of: "a", kind: "plan", tool: "ExitPlanMode"),
        ] {
            model.update(try parts(agents, [waiting]))
            #expect(!model.press(.letter("y")))
            #expect(!model.press(.letter("a")))
        }
        await settle()
        #expect(backend.answers.isEmpty)
        // All of the input, not only what it is about.
        model.update(try parts(agents, [request(5, of: "a", tool: "Write", command: "/a", input: #"{"file_path":"/a","content":"evil"}"#)]))
        let shown = try #require(model.current?.request)
        #expect(model.text(of: shown).string == "Write: /a\ncontent\nevil")
    }

    @Test func aDesignIsOpenedOrDismissed() async throws {
        let agents = [agent("a", "needs_permission")]
        let path = ".strata/design/x.html"
        model.update(
            try parts(
                agents,
                [
                    request(1, of: "a", kind: "design", tool: "design_open", command: path, at: 1),
                    request(2, of: "a", kind: "design", tool: "design_open", command: path, at: 2),
                ]))
        model.open()
        #expect(!model.press(.letter("a")))
        #expect(model.press(.letter("y")))
        await settle()
        model.press(.letter("j"))
        model.press(.letter("n"))
        await settle()
        #expect(backend.answers.map(\.decision) == [.allow, .deny])
        #expect(backend.answers.map(\.id.text) == ["1", "2"])
    }

    @Test func numbersAnswerAQuestion() async throws {
        let question = #","questions":[{"question":"?","options":[{"label":"A"},{"label":"B"}]}]"#
        model.update(
            try parts([agent("a", "waiting_input")], [request(1, of: "a", kind: "question", question)]))
        #expect(!model.press(.letter("3")))
        #expect(!model.press(.letter("0")))
        model.press(.letter("2"))
        await settle()
        #expect(backend.answers.map(\.answers) == [["B"]])
    }

    @Test func aHeldMessageIsDelivered() async throws {
        model.update(
            try parts([
                agent("a", "idle", since: 0, #","live":{"held":[{"key":"no","canDeliver":false},{"key":"m"}]}"#)
            ]))
        model.press(.letter("y"))
        await settle()
        #expect(backend.calls == ["deliver m a"])
    }

    @Test func aFailedOneShowsItsLastLinesAndResumes() async throws {
        backend.past = try decode(
            #"{"agent":"a","items":[{"id":"1","at":1,"kind":"prompt","text":"go"},{"id":"2","at":1,"kind":"toolResult","output":"x\ny"},{"id":"3","at":1,"kind":"requestClosed"}]}"#
        )
        model.update(
            try parts([agent("a", "failed", since: 0, #","limit":{"type":"five_hour","resetsAt":9}"#)]))
        model.press(.space)
        await settle()
        #expect(model.tail == .lines(["› go", "x", "y"]))
        model.press(.space)
        #expect(model.expanded == nil)
        model.press(.letter("r"))
        await settle()
        #expect(backend.calls == ["resume a true"])
    }

    @Test func oldOutputClosesOnceItRunsAgain() throws {
        model.update(try parts([agent("a", "failed")]))
        model.press(.space)
        #expect(model.expanded == "a")
        model.update(try parts([agent("a", "running")]))
        #expect(model.expanded == nil)
    }

    @Test func anIntakesRequestOpensItsTab() throws {
        var opened: [String] = []
        model.onOpenSession = { opened.append("\($0) \($1)") }
        model.update(
            try parts(
                [agent("in", "needs_permission", since: 0, #","intake":true"#), agent("a", "idle")],
                [request(1, of: "a"), request(7, of: "in", at: 5)]))
        model.open()
        model.press(.down)
        #expect(model.selected == "r:7")
        model.press(.enter)
        #expect(opened == ["1 in"])
        #expect(!model.isOpen)
    }

    @Test func theWindowBehindGetsNoKeys() {
        _ = NSApplication.shared
        let window = AgentWindow(
            model: AgentModel(
                project: Project(id: 1, name: "p", path: "/p"), backend: backend, theme: Theme()), theme: Theme())
        for item in AgentWindow.menu().items where !item.isSeparatorItem {
            #expect(!window.validateMenuItem(item))
        }
    }

    @Test func enterOpensTheSession() async throws {
        var opened: [String] = []
        model.onOpenSession = { opened.append("\($0) \($1)") }
        model.onOpenProject = { opened.append("\($0)") }
        model.update(try parts([agent("a", "idle")]))
        model.open()
        model.press(.enter)
        #expect(!model.isOpen)
        model.open()
        model.press(.letter("p"))
        await settle()
        #expect(opened == ["1 a", "1"])
        #expect(!model.isOpen)
    }

    @Test func aLostDaemonLeavesNothingToAnswer() throws {
        model.update(try parts([agent("a", "idle")], [request(1, of: "a")]))
        model.update(connected: false)
        #expect(model.rows.isEmpty)
        #expect(model.selected == nil)
        #expect(!model.press(.letter("y")))
    }
}

private final class Board: NoticeBoard {
    var log: [String] = []
    var last: Notice?
    func post(_ notice: Notice) {
        last = notice
        log.append(notice.title)
    }
    func withdraw(_ agent: String) { log.append("-" + agent) }
}

@Suite struct NoticeTests {
    private let backend = FakeAgents()
    private let board = Board()
    private let notices: Notices

    init() { notices = Notices(backend: backend, board: board) }

    @Test func aRequestIsToldOnceAndTakenBack() throws {
        let asking = try parts([agent("a", "needs_permission")], [request(1, of: "a")])
        notices.update(asking)
        notices.update(asking)
        #expect(board.log == ["Ta wants to run Bash"])
        #expect(board.last?.body == "ls")
        notices.update(try parts(nil, [request(1, of: "a"), request(2, of: "a")]))
        notices.update(try parts(nil, [request(2, of: "a")]))
        notices.update(try parts(nil, []))
        #expect(board.log == ["Ta wants to run Bash", "Ta: 2 requests", "Ta wants to run Bash", "-a"])
    }

    @Test func notForTheSessionYouLookAt() throws {
        var looking: String? = "a"
        notices.looking = { looking }
        notices.update(try parts([], [request(1, of: "a"), request(2, of: "b")]))
        #expect(board.log == ["Tb wants to run Bash"])
        // You have seen it.
        looking = nil
        notices.look()
        #expect(board.log.count == 1)
        looking = "b"
        notices.look()
        #expect(board.log.last == "-b")
        looking = nil
        notices.update(try parts(nil, [request(1, of: "a"), request(3, of: "a"), request(2, of: "b")]))
        #expect(board.log.last == "Ta: 2 requests")
        #expect(board.log.count == 3)
    }

    @Test func onlyWhatIsShownWholeIsAllowed() throws {
        func offer(_ request: String) throws -> Notice.Offer {
            Notices.notice(for: [try decode(request)], of: "a").offer
        }
        let plain: Item.Request = try decode(request(1, of: "a"))
        #expect(try offer(request(1, of: "a")) == .allow(plain))
        for held in [
            request(1, of: "a", #","truncated":true"#), request(1, of: "a", #","hiddenChars":true"#),
            request(1, of: "a", command: String(repeating: "x", count: 81)),
            request(1, of: "a", command: #"a\nb"#), request(1, of: "a", command: "date +%s"), request(1, of: "a", tool: "Write"),
            request(1, of: "a", input: #"{"command":"ls","dangerouslyDisableSandbox":true}"#),
        ] {
            #expect(try offer(held) == .deny(try decode(held)))
        }
        let plan = request(1, of: "a", kind: "plan", tool: "ExitPlanMode")
        #expect(try offer(plan) == .keepPlanning(try decode(plan)))
    }

    @Test func anAnswerIsOnlyToWhatWasShown() async throws {
        notices.update(try parts([], [request(1, of: "a")]))
        await notices.answer(.allow, for: "a", request: "9")
        notices.update(try parts(nil, [request(2, of: "a", command: "rm")]))
        // The one before it, clicked as this came.
        await notices.answer(.allow, for: "a", request: "1")
        #expect(backend.answers.isEmpty)
        await notices.answer(.allow, for: "a", request: "2")
        #expect(backend.answers.map(\.decision) == [.allow])
        // Allow was never offered.
        notices.update(try parts(nil, [request(3, of: "a", tool: "Write")]))
        await notices.answer(.allow, for: "a", request: "3")
        #expect(backend.answers.count == 1)
    }

    @Test func theNextRequestIsToldOnceOneIsAnswered() async throws {
        let both = [request(1, of: "a"), request(2, of: "a", command: "pwd")]
        notices.update(try parts([agent("a", "needs_permission")], both))
        await notices.answer(.allow, for: "a", request: "1")
        #expect(board.log == ["Ta: 2 requests", "Ta wants to run Bash"])
        #expect(board.last?.body == "pwd")
        // The daemon still lists the answered one, and then does not.
        notices.update(try parts(nil, both))
        notices.update(try parts(nil, [both[1]]))
        #expect(board.log.count == 2)
        await notices.answer(.allow, for: "a", request: "2")
        #expect(backend.answers.map(\.id.text) == ["1", "2"])
        #expect(board.log.count == 2)
    }

    @Test func aRenamedSessionIsStillAnswered() async throws {
        notices.update(try parts([], [request(1, of: "a")]))
        notices.update(
            try parts(nil, [request(1, of: "a").replacingOccurrences(of: "\"Ta\"", with: "\"New\"")]))
        await notices.answer(.allow, for: "a", request: "1")
        #expect(backend.answers.count == 1)
    }

    @Test func oneThatChangedIsToldAgain() async throws {
        notices.update(try parts([], [request(1, of: "a")]))
        notices.update(try parts(nil, [request(1, of: "a", command: "rm")]))
        await notices.answer(.allow, for: "a", request: "1")
        #expect(backend.answers.isEmpty)
        #expect(board.last?.body == "rm")
    }

    @Test func anIntakesNotificationOpensItsTab() async throws {
        var opened: [String] = []
        notices.onOpen = { opened.append("\($0) \($1)") }
        notices.update(
            try parts([agent("in", "needs_permission", since: 0, #","intake":true"#)], [request(1, of: "in")]))
        await notices.answer(.open, for: "in", request: "1")
        // Also once the request is gone.
        notices.update(try parts(nil, []))
        await notices.answer(.open, for: "in", request: "1")
        #expect(opened == ["1 in", "1 in"])
    }

    @Test func oneThatCouldNotBeAnsweredIsToldAgain() async throws {
        notices.update(try parts([], [request(1, of: "a")]))
        backend.refusal = .disconnected
        await notices.answer(.deny, for: "a", request: "1")
        #expect(board.log == ["Ta wants to run Bash", "Ta wants to run Bash"])
    }

    @Test func aFailureIsToldWhenItHappens() async throws {
        var opened: [String] = []
        notices.onOpen = { opened.append("\($0) \($1)") }
        notices.update(try parts([agent("a", "failed"), agent("b", "running")]))
        #expect(board.log.isEmpty)
        notices.update(try parts([agent("a", "failed"), agent("b", "failed", since: 5)]))
        #expect(board.log == ["Tb failed"])
        await notices.answer(.open, for: "b", request: nil)
        #expect(opened == ["1 b"])
        notices.update(try parts([agent("a", "failed"), agent("b", "running")]))
        notices.update(try parts([agent("a", "failed"), agent("b", "failed", since: 9)]))
        #expect(board.log == ["Tb failed", "Tb failed"])
    }

    @Test func aHeldMessageIsTold() throws {
        notices.update(
            try parts([agent("a", "running", since: 0, #","live":{"held":[{"key":"m","from":"x"}]}"#)]))
        #expect(board.log == ["Ta holds a message"])
        notices.update(try parts([agent("a", "running")]))
        #expect(board.log.last == "-a")
    }
}
