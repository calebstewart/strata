import AppKit
import Testing

@testable import StrataKit

private func decode<Value: Decodable>(_ json: String) throws -> Value {
    try JSONDecoder().decode(Value.self, from: Data(json.utf8))
}

private func item(_ json: String) throws -> Item { try decode(json) }

private func prompt(_ id: String, _ text: String = "hi") throws -> Item {
    try item(#"{"id":"\#(id)","at":1,"kind":"prompt","text":"\#(text)"}"#)
}

@Suite struct ConversationTests {
    private static func history(_ items: String, omitted: Int = 0) throws -> History {
        try decode(#"{"agent":"a","omitted":\#(omitted),"items":[\#(items)]}"#)
    }

    @Test func unknownItemsAreSkipped() throws {
        let history = try Self.history(
            #"{"id":"1","at":1,"kind":"hologram"},{"id":"2","at":1,"kind":"interrupted","new":{}}"#)
        #expect(history.items.map(\.id) == ["2"])
    }

    @Test func resultsBelongToTheirCall() throws {
        var conversation = Conversation()
        let call = try item(
            #"{"id":"1","at":1,"kind":"toolCall","toolUseId":"t","tool":"Bash","input":{"command":"ls"},"summary":"Bash: ls"}"#)
        let result = try item(
            #"{"id":"2","at":2,"kind":"toolResult","toolUseId":"t","output":"x","isError":true,"spans":[[1,"string"]]}"#)
        #expect(conversation.add(.message(agent: "a", call)) == .appended)
        // Sent twice around a reconnect.
        #expect(conversation.add(.message(agent: "a", call)) == .none)
        #expect(conversation.add(.message(agent: "a", result)) == .row("1"))
        #expect(conversation.rows.map(\.id) == ["1"])
        #expect(conversation.results["t"]?.isError == true)
    }

    @Test func aCallFetchedWhileItRanIsFetchedAgain() throws {
        var conversation = Conversation()
        let call = try item(#"{"id":"1","at":1,"kind":"toolCall","toolUseId":"t"}"#)
        let result = try item(
            #"{"id":"2","at":2,"kind":"toolResult","toolUseId":"t","output":"x","truncated":true}"#)
        _ = conversation.add(.message(agent: "a", call))
        _ = conversation.filled("t", .success(try decode(#"{"output":null,"isError":false}"#)))
        _ = conversation.add(.message(agent: "a", result))
        #expect(conversation.full["t"] == nil)
        _ = conversation.filled("t", .success(try decode(#"{"output":"xyz","isError":false}"#)))
        #expect(conversation.full["t"]?.output == "xyz")
    }

    @Test func aRequestClosesByNumberOrName() throws {
        var conversation = Conversation()
        let asked = try item(#"{"id":"1","at":1,"kind":"request","request":{"id":7,"summary":"Bash: ls"}}"#)
        let closed = try item(#"{"id":"2","at":1,"kind":"requestClosed","requestId":7,"outcome":"allowed"}"#)
        _ = conversation.add(.message(agent: "a", asked))
        #expect(conversation.add(.message(agent: "a", closed)) == .row("1"))
        #expect(conversation.outcomes["7"] == "allowed")
    }

    @Test func aLongerHistoryGoesBeforeTheRest() throws {
        func interrupted(_ ids: ClosedRange<Int>) -> String {
            ids.map { #"{"id":"\#($0)","at":1,"kind":"interrupted"}"# }.joined(separator: ",")
        }
        var conversation = Conversation()
        _ = conversation.add(.history(try Self.history(interrupted(5...6), omitted: 4)))
        #expect(conversation.note == "4 earlier messages are not shown.")
        // One arrived since the longer one was asked for.
        _ = conversation.add(.message(agent: "a", try prompt("7")))
        #expect(conversation.prepend(try Self.history(interrupted(2...6), omitted: 1)) == .prepended(3))
        #expect(conversation.rows.map(\.id) == ["2", "3", "4", "5", "6", "7"])
        #expect(conversation.note == "1 earlier message is not shown.")
    }

    @Test func whatWasOpenStaysOpen() throws {
        var conversation = Conversation()
        conversation.toggle("1")
        _ = conversation.add(.history(try Self.history("")))
        #expect(conversation.expanded == ["1"])
    }
}

@Suite struct RowTextTests {
    private let writer = RowWriter(style: RowStyle(Theme()))

    private func text(_ json: String, _ context: RowWriter.Context = .init()) throws -> String {
        writer.content(of: try item(json), context).text.string
    }

    private func markup(_ markup: String) -> NSAttributedString {
        Markup(style: writer.style, font: writer.style.body).text(markup)
    }

    @Test func markupIsTextWithAFewStyles() {
        #expect(markup("a <b>b</b> &lt;c&gt; &amp;lt; &x<br>d").string == "a b <c> &lt; &x\u{2028}d")
        // Nothing else is let through, and an unfinished tag ends it.
        #expect(markup(#"<img src="http://x/y.png">a<script>b</script>"#).string == "ab")
        #expect(markup("a <b").string == "a ")
        let code = markup("<code>x</code>")
        #expect(code.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor == writer.style.notify)
    }

    @Test func onlyWebAddressesAreLinks() {
        func link(_ address: String) -> URL? {
            markup("<a href=\"\(address)\">x</a>").attribute(.link, at: 0, effectiveRange: nil) as? URL
        }
        #expect(link("https://a.b/?c=1&amp;d=2")?.absoluteString == "https://a.b/?c=1&d=2")
        for address in ["file:///etc/passwd", "javascript:alert(1)", "x-apple:y", "http:", "a"] {
            #expect(link(address) == nil, "\(address)")
        }
        let shown = markup(#"<a href="https://evil.example">https://good.example</a>"#)
        let tip = shown.attribute(.toolTip, at: 0, effectiveRange: nil) as? String
        #expect(tip?.hasPrefix("https://evil.example") == true)
    }

    @Test func addressesInPlainTextAreFound() {
        let text = "one\nsee https://a.b/c, or file:///x or a.com"
        func at(_ part: String) -> String? {
            Markup.address(in: text, at: (text as NSString).range(of: part).location)?.absoluteString
        }
        #expect(at("a.b") == "https://a.b/c")
        #expect(at("see") == nil)
        #expect(at("file") == nil)
        #expect(at("a.com") == nil)
    }

    @Test func aToolCallIsOneLineUntilOpened() throws {
        let call = #"{"id":"1","at":1,"kind":"toolCall","toolUseId":"t","tool":"Bash","input":{"command":"ls","timeout":5},"summary":"Bash: ls","code":[{"field":"command","lang":"bash"}]}"#
        let result = try item(#"{"id":"2","at":2,"kind":"toolResult","toolUseId":"t","output":"a\nb","truncated":true}"#)
        #expect(try text(call) == "… Bash: ls")
        #expect(try text(call, .init(result: result)) == "✓ Bash: ls")
        #expect(
            try text(call, .init(result: result, expanded: ["1"])) == """
                ✓ Bash: ls
                command · bash
                ls
                {
                  "timeout": 5
                }
                output
                a
                b
                Cut short. Show all
                """)
    }

    @Test func aLongCodeBlockFolds() throws {
        let lines = (1...16).map(String.init).joined(separator: "\\n")
        let reply = #"{"id":"1","at":1,"kind":"reply","blocks":[{"type":"code","text":"\#(lines)\n","spans":[[99,"string"]]}]}"#
        #expect(try text(reply).hasSuffix("12\nShow 4 more lines"))
        #expect(try text(reply, .init(expanded: ["1:0:code"])).hasSuffix("16\nShow less"))
    }

    @Test func unevenTablesAndUnknownBlocksDraw() throws {
        let reply = #"{"id":"1","at":1,"kind":"reply","blocks":[{"type":"chart"},{"type":"table","align":[null],"header":["a","b"],"rows":[["1"],["1","2","3"]]}]}"#
        #expect(try text(reply) == "a\nb\n1\n\u{200B}\n1\n2")
    }

    @Test func inputWithoutTheFieldsShownApart() throws {
        let input: JSON = try decode(#"{"edits":[{"new":"x","old":"y"}],"path":"/a"}"#)
        #expect(input.string(at: "edits.0.new") == "x")
        #expect(input.string(at: "edits.1.new") == nil)
        #expect(input.without(["edits.0.new", "edits.0.old"])?.pretty == "{\n  \"path\": \"/a\"\n}")
        #expect(input.without(["edits.0.new", "edits.0.old", "path"]) == nil)
    }

    @Test func markdownIsColouredAsTyped() {
        let marks = MarkdownMark.find(in: "# a\n- **b** `**c**`\n```\n**d**")
        #expect(marks.map(\.kind) == [.code, .code, .strong, .heading, .sign])
    }
}

@Suite struct ConversationListTests {
    private func reply(_ id: Int) throws -> Item {
        let text = String(repeating: "some words ", count: 20 + id % 7 * 15)
        return try item(
            #"{"id":"\#(id)","at":1,"kind":"reply","blocks":[{"type":"paragraph","markup":"\#(text)"}]}"#)
    }

    /// A list of `count` replies, on screen.
    private func list(_ count: Int) throws -> (ConversationList, NSScrollView, Conversation) {
        let list = ConversationList(theme: Theme())
        list.frame = NSRect(x: 0, y: 0, width: 600, height: 400)
        var conversation = Conversation()
        for id in 0..<count { _ = conversation.add(.message(agent: "a", try reply(id))) }
        list.layoutSubtreeIfNeeded()
        list.show(conversation, .all)
        return (list, list.subviews[0] as! NSScrollView, conversation)
    }

    private func isAtEnd(_ scroll: NSScrollView) -> Bool {
        abs(scroll.contentView.bounds.maxY - scroll.documentView!.frame.maxY) < 1
    }

    @Test func itFollowsOnlyFromTheEnd() throws {
        var (list, scroll, conversation) = try list(40)
        #expect(isAtEnd(scroll))
        var change = conversation.add(.message(agent: "a", try reply(40)))
        list.show(conversation, change)
        #expect(isAtEnd(scroll))

        scroll.contentView.scroll(to: NSPoint(x: 0, y: 900))
        #expect(!list.isPinned)
        change = conversation.add(.message(agent: "a", try reply(41)))
        list.show(conversation, change)
        #expect(scroll.contentView.bounds.minY == 900)
    }

    @Test func earlierRowsPushNothingAway() throws {
        var (list, scroll, conversation) = try list(40)
        let table = scroll.documentView as! NSTableView
        scroll.contentView.scroll(to: .zero)
        let first = table.rect(ofRow: 1).minY - scroll.contentView.bounds.minY
        let ids = (-30..<1).map { #"{"id":"\#($0)","at":1,"kind":"interrupted"}"# }
        let longer: History = try decode(#"{"agent":"a","items":[\#(ids.joined(separator: ","))]}"#)
        let change = conversation.prepend(longer)
        list.show(conversation, change)
        #expect(table.numberOfRows == 71)
        #expect(table.rect(ofRow: 31).minY - scroll.contentView.bounds.minY == first)
    }

    @Test func anotherWidthKeepsThePlace() throws {
        let (list, scroll, _) = try list(40)
        let table = scroll.documentView as! NSTableView
        scroll.contentView.scroll(to: NSPoint(x: 0, y: table.rect(ofRow: 20).minY))
        let height = table.frame.height
        list.setFrameSize(NSSize(width: 420, height: 400))
        list.layoutSubtreeIfNeeded()
        #expect(table.frame.height > height)
        #expect(table.row(at: NSPoint(x: 1, y: scroll.contentView.bounds.minY + 1)) == 20)
    }

    @Test func rowsAreAsTallAsTheirText() throws {
        let (_, scroll, _) = try list(12)
        let table = scroll.documentView as! NSTableView
        for row in 1..<table.numberOfRows {
            let view = try #require(table.view(atColumn: 0, row: row, makeIfNecessary: true))
            let text = try #require(view.subviews.first { $0 is NSTextView } as? NSTextView)
            text.layoutManager!.ensureLayout(for: text.textContainer!)
            let used = text.layoutManager!.usedRect(for: text.textContainer!)
            #expect(abs(used.height - text.frame.height) <= 1)
        }
    }
}

@Suite struct AgentStatusTests {
    private func status(_ json: String, at now: Double = 1_000) throws -> AgentStatus {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .gmt
        return AgentStatus(agent: try decode(json), now: Date(timeIntervalSince1970: now), calendar: calendar)
    }

    @Test func statesReadAsOnLinux() throws {
        for (json, label) in [
            (#"{"hosted":true,"state":"running"}"#, "Working"),
            (#"{"hosted":true,"state":"waiting_input"}"#, "Waiting on you"),
            (#"{"hosted":true,"state":"running","live":{"held":[{"from":"x"}]}}"#, "Waiting on you"),
            (#"{"hosted":true,"state":"done","awaitingReview":true}"#, "Done · review"),
            (#"{"hosted":false,"handedOffAt":1,"state":"running"}"#, "Handed off"),
            (#"{"hosted":true,"state":"failed","limit":{"type":"five_hour","resetsAt":3600000}}"#, "Limited"),
            (#"{"hosted":true,"state":"failed","limit":{},"resumeAt":3660000}"#, "Resumes 01:01"),
        ] {
            #expect(try status(json).label == label)
        }
        #expect(
            try status(#"{"hosted":true,"state":"failed","limit":{"type":"five_hour","resetsAt":3600000}}"#)
                .detail == "5-hour limit · resets 01:00")
    }

    @Test func aTurnsFigures() throws {
        let working = try status(
            #"{"hosted":true,"state":"running","live":{"turnStartedAt":898000,"tokens":18400,"costUsd":0.21,"context":{"tokens":124000,"limit":200000}}}"#)
        #expect(working.stats == "turn 1m 42s · 18.4k tokens · $0.21")
        #expect(working.context == 62)
        #expect(AgentStatus.count(1_234_567) == "1.2M tokens")
        #expect(AgentStatus.clock(3_729_000) == "1:02:09")
        #expect(AgentStatus.long(3_780_000) == "1h 3m")
    }

    @Test func modelsHaveNames() {
        for (id, name) in [
            (nil, "Default model"), ("claude-opus-5-5", "Opus 5.5"), ("opus[1m]", "Opus (1M)"),
            ("claude-sonnet-4-5-20250929", "Sonnet 4.5"), ("claude-fable-5", "Fable 5"),
            ("opusplan", "Opus plan"), ("sonnet", "Sonnet"), ("other-1", "other-1"),
        ] {
            #expect(AgentStatus.model(id) == name)
        }
    }
}

/// Records what it is asked, and answers at once.
private final class FakeAgents: AgentBackend {
    var calls: [String] = []
    var refusal: CallError?
    var given: [String] = []
    var onPrompt: () -> Void = {}
    var onSpawn: () -> Void = {}

    private func call(_ name: String) throws {
        calls.append(name)
        if let refusal { throw refusal }
    }

    func follow(agent: String) async throws { try call("follow \(agent)") }
    func unfollow(agent: String) async throws { try call("unfollow \(agent)") }
    func history(of agent: String, limit: Int) async throws -> History { throw CallError(message: "") }
    func whole(call: String, of agent: String) async throws -> FullCall { throw CallError(message: "") }
    func spawn(in directory: String, prompt: String) async throws -> String {
        onSpawn()
        try call("spawn \(directory) \(prompt)")
        return "new"
    }
    func prompt(agent: String, _ text: String) async throws {
        onPrompt()
        try call("prompt \(agent) \(text)")
    }
    func unsent(of agent: String) async throws -> [String] { given }
    func interrupt(agent: String) async throws { try call("interrupt \(agent)") }
    func stop(agent: String) async throws { try call("stop \(agent)") }
    func forget(agent: String) async throws { try call("forget \(agent)") }
    func rename(agent: String, to title: String) async throws { try call("rename \(agent) \(title)") }
    func resumeAtReset(agent: String, _ on: Bool) async throws {}
}

@Suite struct AgentModelTests {
    private let backend = FakeAgents()
    private let model: AgentModel

    init() {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme())
    }

    private func agent(
        _ id: String, _ state: String = "idle", updated: Int = 0, project: Int = 2, more: String = ""
    ) throws -> Agent {
        try decode(
            #"{"id":"\#(id)","projectId":\#(project),"hosted":true,"state":"\#(state)","updatedAt":\#(updated)\#(more)}"#)
    }

    private func settle() async { try? await Task.sleep(for: .milliseconds(30)) }

    @Test func itOpensOnWhoNeedsYou() throws {
        model.update([try agent("a", updated: 9), try agent("b", "waiting_input"), try agent("c", project: 3)])
        #expect(model.sessions.map(\.id) == ["a", "b"])
        #expect(model.selected == .agent("b"))
        // What changes later does not move it.
        model.update([try agent("a", "waiting_input", updated: 10), try agent("b")])
        #expect(model.selected == .agent("b"))
    }

    @Test func onlySessionsHaveTabs() throws {
        model.update([
            try agent("a", more: #","intake":true"#),
            try decode(#"{"id":"b","projectId":2,"hosted":false,"state":"idle"}"#),
            try decode(#"{"id":"c","projectId":2,"hosted":false,"handedOffAt":1,"state":"idle"}"#),
        ])
        #expect(model.sessions.map(\.id) == ["c"])
        #expect(model.isReadOnly)
    }

    @Test func aClosedTabGivesWayToTheNext() throws {
        model.update([try agent("a"), try agent("b"), try agent("c")])
        model.select(.agent("b"))
        model.update([try agent("a"), try agent("c")])
        #expect(model.selected == .agent("c"))
        model.update([])
        #expect(model.selected == .new)
    }

    @Test func draftsStayWithTheirTab() async throws {
        model.update([try agent("a"), try agent("b")])
        model.select(.agent("a"))
        model.draft = "one"
        model.select(.agent("b"))
        #expect(model.draft == "")
        model.draft = " two\n"
        await model.send()
        #expect(backend.calls == ["prompt b two"])
        #expect(model.draft == "")
        model.select(.agent("a"))
        #expect(model.draft == "one")
    }

    @Test func aRefusedPromptIsKept() async throws {
        model.update([try agent("a")])
        model.draft = "one"
        backend.refusal = CallError(message: "no host")
        await model.send()
        #expect(model.draft == "one")
        #expect(model.error == "no host")
        #expect(!model.isReadOnly)
    }

    @Test func aNewAgentIsShownOnceItIsThere() async throws {
        model.update([try agent("a")])
        model.select(.new)
        model.draft = "go"
        await model.send()
        #expect(backend.calls == ["spawn /p go"])
        #expect(model.selected == .new)
        model.update([try agent("a"), try agent("new", "running")])
        #expect(model.selected == .agent("new"))
    }

    @Test func escapeEndsOnlyARunningTurn() async throws {
        model.update([try agent("a")])
        model.interrupt()
        model.update([try agent("a", "running")])
        model.interrupt()
        await settle()
        #expect(backend.calls == ["interrupt a"])
    }

    @Test func untakenPromptsComeBack() async throws {
        backend.given = ["lost"]
        model.update([try agent("a")])
        model.draft = "typed"
        model.update([try agent("a", more: #","live":{"unsent":[{"uuid":"1"}]}"#)])
        await settle()
        #expect(model.draft == "lost\n\ntyped")
    }

    @Test func aPromptGivenBackWhileSendingStays() async throws {
        backend.given = ["lost"]
        model.update([try agent("a")])
        model.draft = "next"
        let died = try agent("a", more: #","live":{"unsent":[{"uuid":"1"}]}"#)
        backend.onPrompt = { [model] in model.update([died]) }
        await model.send()
        await settle()
        #expect(model.draft == "lost")
    }

    @Test func aPromptOnItsWayOutlivesTheWindow() async throws {
        model.update([try agent("a")])
        model.select(.new)
        model.draft = "go"
        backend.onSpawn = { [model] in
            model.close()
            #expect(model.sending == [.new])
        }
        await model.send()
        #expect(model.drafts.isEmpty)
    }

    @Test func anErrorStaysWithItsTab() async throws {
        model.update([try agent("a"), try agent("b")])
        model.select(.agent("a"))
        model.draft = "one"
        backend.refusal = CallError(message: "no host")
        await model.send()
        model.select(.agent("b"))
        #expect(model.error == nil)
        model.select(.agent("a"))
        #expect(model.error == "no host")
        model.draft = "two"
        #expect(model.error == nil)
    }

    @Test func aReconnectFollowsAgain() async throws {
        model.update([try agent("a")])
        _ = model.conversation(of: "a")
        await settle()
        #expect(backend.calls.isEmpty)
        model.update(connected: true)
        model.update(connected: false)
        model.update(connected: true)
        await settle()
        #expect(backend.calls == ["follow a", "follow a"])
    }
}
