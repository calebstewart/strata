import Foundation
import Testing

@testable import StrataKit

private let conversation =
    #"{"id":"in","title":"app intake","projectId":1,"hosted":true,"intake":true,"state":"waiting_input","detail":"Message to \"Drawer rows\"","since":5}"#
private let session =
    #"{"id":"s","title":"Ts","projectId":1,"hosted":true,"state":"running","since":1}"#

private func message(_ id: Int = 1, at: Int = 50, to: String = "Drawer rows") -> String {
    #""message":{"id":\#(id),"to":{"agent":"s","title":"\#(to)","branch":"drawer","name":"d","terminal":false},"text":"Delete the branch.","targets":[],"mark":"m","proposedAt":\#(at)}"#
}

private func change(_ action: String) -> String {
    #""githubWrite":{"id":1,"repo":"me/app","proposedAt":60,\#(action)}"#
}

private let filed = change(#""kind":"create","title":"Group rows","body":"b","labels":[]"#)

private func request(_ id: Int, of agent: String, at: Int) -> String {
    #"{"id":\#(id),"agent":"\#(agent)","agentName":"T","projectId":1,"kind":"permission","tool":"Bash","target":"ls","summary":"Bash: ls","input":{"command":"ls"},"askedAt":\#(at)}"#
}

private func parts(_ waits: String?..., requests: [String] = []) throws -> Parts {
    let more = waits.compactMap(\.self).map { "," + $0 }.joined()
    var parts = Parts()
    parts.agents = try decode("[\(conversation),\(session)]")
    parts.agentRequests = try decode("[\(requests.joined(separator: ","))]")
    parts.intake = try decode(#"[{"project":1,"agent":"in"\#(more)}]"#)
    return parts
}

@Suite struct IntakeWaitInboxTests {
    private let model = InboxModel(backend: FakeAgents(), theme: Theme())

    init() { model.update(connected: true) }

    @Test func aMessageWaitsInTheQueueAndEnterOpensItsTab() throws {
        var opened: [String] = []
        model.onOpenSession = { opened.append("\($0) \($1)") }
        model.update(
            try parts(message(), requests: [request(1, of: "s", at: 70), request(2, of: "in", at: 20)]))
        #expect(model.rows.map(\.id) == ["h:need", "r:2", "i:in:message:1:50", "r:1"])
        #expect(model.needCount == 3)
        model.open()
        model.press(.down)
        let wait = try #require(model.current?.intake)
        #expect(wait.name == "app intake")
        #expect(wait.text == "Message to Drawer rows")
        #expect(!"\(wait)".contains("Delete the branch"))
        // Neither sends nor declines what it does not show.
        for key in "yandmrxz1" { #expect(!model.press(.letter(key))) }
        model.press(.enter)
        #expect(opened == ["1 in"])
    }

    @Test func aChangeIsListedButDoesNotNeedYou() throws {
        model.update(try parts(filed))
        #expect(model.rows.map(\.id) == ["h:github", "i:in:change:1:60", "h:running", "a:s"])
        #expect(model.needCount == 0)
        #expect(model.rows[1].intake?.text == "New issue in me/app: Group rows")
        let item = #"{"number":4,"title":"Rows","state":"open"}"#
        model.update(try parts(change(#""kind":"update","issue":\#(item),"title":"New""#)))
        #expect(model.rows[1].intake?.text == "Edit #4 in me/app: Rows")
        model.update(
            try parts(
                change(
                    #""kind":"close_duplicate","target":\#(item),"original":{"number":2,"title":"x","state":"open"},"comment":"c""#
                )))
        #expect(model.rows[1].intake?.text == "Close #4 in me/app as a duplicate of #2")
    }

    @Test func aRowGoesWithItsCard() throws {
        model.update(try parts(message()))
        // The part alone says so.
        var after = Parts()
        after.intake = try decode(#"[{"project":1,"agent":"in"}]"#)
        model.update(after)
        #expect(model.needCount == 0)
        model.update(try parts(message()))
        model.update(connected: false)
        #expect(model.rows.isEmpty)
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

@Suite struct IntakeWaitNoticeTests {
    private let backend = FakeAgents()
    private let board = Board()
    private let notices: Notices
    private let told = "app intake wants to send a message"

    init() { notices = Notices(backend: backend, board: board) }

    @Test func aMessageIsToldOnceWithoutItsText() async throws {
        var opened: [String] = []
        notices.onOpen = { opened.append("\($0) \($1)") }
        notices.update(try parts(message()))
        // The daemon says all of it again after a reconnect.
        notices.update(try parts(message()))
        #expect(board.log == [told])
        let notice = try #require(board.last)
        #expect(notice.body == "Message to Drawer rows. Open it to read it, and to send or decline it.")
        #expect(notice.offer == .open)
        await notices.answer(.allow, for: "in", request: "1")
        #expect(backend.calls.isEmpty && backend.answers.isEmpty && opened.isEmpty)
        await notices.answer(.open, for: "in", request: nil)
        #expect(opened == ["1 in"])
        // Opened, and left as it was.
        notices.update(try parts(message()))
        #expect(board.log == [told])
    }

    @Test func itGoesWithItsCard() throws {
        notices.update(try parts(message()))
        // Answered or dropped, here or by another client. Its part alone may
        // say so.
        var after = Parts()
        after.intake = try parts().intake
        notices.update(after)
        #expect(board.log == [told, "-in"])
        // Another, which the restarted daemon counts from 1.
        notices.update(try parts(message(1, at: 50)))
        notices.update(try parts(message(1, at: 90)))
        #expect(board.log == [told, "-in", told, told])
    }

    @Test func notWhileYouLookAtItsTab() throws {
        var looking: String? = "in"
        notices.looking = { looking }
        notices.update(try parts(message()))
        looking = nil
        notices.look()
        #expect(board.log.isEmpty)
        notices.update(try parts(message(2, at: 90)))
        looking = "in"
        notices.look()
        #expect(board.log == [told, "-in"])
    }

    @Test func aLongNameIsCut() throws {
        notices.update(try parts(message(to: String(repeating: "x", count: 500))))
        let body = try #require(board.last?.body)
        #expect(body.count < 240 && body.contains("…. Open it"))
    }

    @Test func aChangeIsNotTold() throws {
        notices.update(try parts(filed))
        #expect(board.log.isEmpty)
    }

    @Test func aRequestComesFirst() throws {
        notices.update(try parts(message(), requests: [request(1, of: "in", at: 1)]))
        #expect(board.log == ["T wants to run Bash"])
        notices.update(try parts(message()))
        #expect(board.log == ["T wants to run Bash", told])
    }
}

/// The daemon says the conversation waits, and every place that counts them
/// reads that.
@Suite struct IntakeWaitStatusTests {
    @Test func everyPlaceAgrees() throws {
        let agents = try #require(try parts(message()).agents)
        let status = AgentStatus(agent: agents[0], now: .now)
        #expect(status.label == "Waiting on you")
        #expect(status.detail == #"Message to "Drawer rows""#)
        #expect(StatusSegment.all(projects: [], monitor: nil, agents: agents) == [.needsYou])
        var source = OverlayContent.Source()
        source.isConnected = true
        source.agents = agents
        let content = OverlayContent(source, on: "m", battery: nil, now: .now)
        #expect(content.tabs.map(\.name) == ["app intake"])
    }
}
