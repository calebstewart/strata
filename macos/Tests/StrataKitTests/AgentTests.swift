import AppKit
import Testing

@testable import StrataKit

func decode<Value: Decodable>(_ json: String) throws -> Value {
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

    @Test func numbersAreShownAsTheyAre() throws {
        for number in ["9007199254740993", "18446744073709551615", "0.1", "-5", "1.25"] {
            let input: JSON = try decode("[\(number)]")
            #expect(input.pretty == "[\n  \(number)\n]")
        }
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
final class FakeAgents: AgentBackend {
    var calls: [String] = []
    var refusal: CallError?
    var given: [String] = []
    var whole: FullCall?
    var past: History?
    var answers: [RequestAnswer] = []
    /// Someone else answered first.
    var isLate = false
    var delivery = "delivered"
    var approvals = 0
    var failsApproval = false
    var onPrompt: () -> Void = {}
    var onSpawn: () -> Void = {}
    var starts: [AgentStart] = []
    var applied = "session"
    var onMode: () -> Void = {}
    var slashes = SlashCommands(commands: [])
    var tree = WorktreeFiles(files: [])
    var closed: [EndedSession] = []
    var places: [Place] = []
    var back: [UnsentPrompt] = []
    var unsentFails = false
    var unsentFailure: CallError?
    var sentFiles: [[String]] = []
    var staged: [Staged] = []
    var files: [String] = []
    var designs: [DesignRecord] = []
    var onPlace: () throws -> Void = {}
    var notes: [DesignNoteToAdd] = []
    var onNote: () async throws -> Void = {}
    /// The session took the queued prompt first.
    var isTaken = false
    var started: [Proposal] = []
    var onStart: () async -> Void = {}
    var onDismiss: () -> Void = {}
    var fromIntake: Set<String> = []
    let github = FakeIssues()
    let reviews = FakeReviews()

    private func call(_ name: String) throws {
        calls.append(name)
        if let refusal { throw refusal }
    }

    func follow(agent: String) async throws { try call("follow \(agent)") }
    func unfollow(agent: String) async throws { try call("unfollow \(agent)") }
    func history(of agent: String, limit: Int) async throws -> History {
        guard let past else { throw CallError(message: "") }
        return past
    }
    func whole(call: String, of agent: String) async throws -> FullCall {
        try self.call("whole \(call)")
        return whole ?? FullCall()
    }
    func spawn(_ start: AgentStart) async throws -> String {
        onSpawn()
        starts.append(start)
        try call("spawn \(start.cwd) \(start.prompt)")
        return "new"
    }
    func prompt(agent: String, _ text: String, attachments: [String]) async throws {
        onPrompt()
        sentFiles.append(attachments)
        try call("prompt \(agent) \(text)")
    }
    func unsent(of agent: String) async throws -> [UnsentPrompt] {
        if unsentFails { throw CallError(message: "unreadable") }
        if let unsentFailure { throw unsentFailure }
        return given.map { UnsentPrompt(text: $0) } + back
    }
    func interrupt(agent: String) async throws { try call("interrupt \(agent)") }
    func stop(agent: String) async throws { try call("stop \(agent)") }
    func forget(agent: String) async throws { try call("forget \(agent)") }
    func rename(agent: String, to title: String) async throws { try call("rename \(agent) \(title)") }
    func resumeAtReset(agent: String, _ on: Bool) async throws { try call("resume \(agent) \(on)") }
    func answer(_ answer: RequestAnswer) async throws -> Bool {
        answers.append(answer)
        if let refusal { throw refusal }
        return !isLate
    }
    func approval(of agent: String) async throws -> Approval {
        approvals += 1
        if failsApproval { throw CallError.disconnected }
        return Approval(pullRequest: true, codeReview: false, custom: false)
    }
    func set(model: String, of agent: String) async throws -> Applied {
        try call("model \(agent) \(model)")
        return Applied(model: model, applied: applied)
    }
    func set(mode: String, of agent: String, confirmed: Bool) async throws -> Applied {
        onMode()
        try call("mode \(agent) \(mode)" + (confirmed ? " confirmed" : ""))
        return Applied(mode: mode, applied: applied)
    }
    func commands(at place: Place) async throws -> SlashCommands {
        places.append(place)
        return slashes
    }
    func files(at place: Place) async throws -> WorktreeFiles {
        places.append(place)
        return tree
    }
    func ended(in project: Int) async throws -> [EndedSession] { closed }
    func attach(_ path: String) async throws -> Staged {
        files.append(path)
        guard !staged.isEmpty else { throw CallError(message: "not a file") }
        return staged.removeFirst()
    }
    func fit(_ attachment: String, _ fit: Fit) async throws -> Staged {
        try call("fit \(attachment) \(fit.rawValue)")
        return fit == .path
            ? Staged(id: attachment, name: "n", kind: "file")
            : Staged(
                id: attachment, name: "n", kind: "image", pixels: .init(width: 1568, height: 980),
                scaledFrom: .init(width: 3136, height: 1960))
    }
    func unstage(_ attachment: String) async throws { try call("unstage \(attachment)") }
    func cancel(prompt: String, of agent: String) async throws -> Bool {
        try call("cancel \(agent) \(prompt)")
        return !isTaken
    }
    func hold(prompt: String, of agent: String) async throws -> HeldPrompt {
        try call("hold \(agent) \(prompt)")
        return HeldPrompt(held: !isTaken, text: isTaken ? nil : "text \(prompt)")
    }
    func release(prompt: String, of agent: String, text: String?) async throws {
        try call("release \(agent) \(prompt)" + (text.map { " " + $0 } ?? ""))
    }
    func move(prompt: String, of agent: String, to place: Int) async throws -> Bool {
        try call("move \(agent) \(prompt) \(place)")
        return !isTaken
    }
    func setDefault(model: String, of project: Int) async throws { try call("default \(project) \(model)") }
    func setDefault(mode: String, of project: Int) async throws { try call("default \(project) \(mode)") }
    func deliver(held key: String, to agent: String) async throws -> String {
        try call("deliver \(key) \(agent)")
        return delivery
    }
    func designs(of agent: String?) async throws -> [DesignRecord] {
        try call("designs \(agent ?? "all")")
        return designs
    }
    func open(design: Int, of agent: String) async throws { try call("open \(agent) \(design)") }
    func open(designAt path: String, of agent: String) async throws { try call("open \(agent) \(path)") }
    func closeDesign(of agent: String) async throws { try call("close \(agent)") }
    func forget(design: Int, of agent: String) async throws { try call("forget \(agent) \(design)") }
    func allowRemote(of agent: String) async throws { try call("allow \(agent)") }
    func focus(agent: String, _ focused: Bool) async throws { try call("focus \(agent) \(focused)") }
    func add(note: DesignNoteToAdd, to agent: String) async throws {
        try await onNote()
        try call("note \(agent) \(note.note.note)")
        notes.append(note)
    }
    func set(answer: DesignAnswerToSet, of agent: String) async throws {
        try call("answer \(agent) \(answer.answer.question)=\(answer.answer.values.joined(separator: ","))")
    }
    func remove(note: Int, of agent: String) async throws { try call("remove \(agent) \(note)") }
    func clearNotes(of agent: String) async throws { try call("clear \(agent)") }
    func place(window address: String, in project: Int) async throws {
        try onPlace()
        try call("place \(project)")
    }
}

extension FakeAgents: IntakeBackend {
    func openIntake(of project: Int) async throws -> Intake {
        try call("intake open \(project)")
        return try decode(#"{"project":\#(project),"agent":"in"}"#)
    }
    func closeIntake(of project: Int) async throws { try call("intake close \(project)") }
    func parkIntake(of project: Int) async throws { try call("intake park \(project)") }
    func resume(idea: Int) async throws -> Intake {
        try call("idea resume \(idea)")
        return try decode(#"{"project":2,"agent":"in"}"#)
    }
    func drop(idea: Int) async throws { try call("idea drop \(idea)") }
    private func start(_ card: Proposal) async throws -> String {
        started.append(card)
        await onStart()
        if let refusal { throw refusal }
        return "new"
    }
    func start(proposalOf project: Int, _ card: Proposal) async throws -> String {
        calls.append("start intake \(project)")
        return try await start(card)
    }
    func start(proposalOf agent: String, _ card: Proposal) async throws -> String {
        calls.append("start \(agent)")
        return try await start(card)
    }
    func dismiss(proposalOf project: Int, at proposedAt: Double) async throws {
        onDismiss()
        try call("dismiss intake \(project) \(Int(proposedAt))")
    }
    func dismiss(proposalOf agent: String, at proposedAt: Double) async throws {
        onDismiss()
        try call("dismiss \(agent) \(Int(proposedAt))")
    }
    func isFromIntake(_ agent: String) async throws -> Bool { fromIntake.contains(agent) }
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

    @Test func itOpensOnTheProjectWhenNobodyNeedsYou() throws {
        model.update(connected: true)
        model.update([try agent("a", updated: 9)])
        #expect(model.selected == .intake)
        model.update([try agent("a", "waiting_input", updated: 10)])
        #expect(model.selected == .intake)
        model.select(.agent("a"))
        model.close()
        model.update([try agent("a")])
        #expect(model.selected == .intake)
    }

    @Test func onlySessionsHaveTabs() throws {
        model.update([
            try agent("a", more: #","intake":true"#),
            try decode(#"{"id":"b","projectId":2,"hosted":false,"state":"idle"}"#),
            try decode(#"{"id":"c","projectId":2,"hosted":false,"handedOffAt":1,"state":"idle"}"#),
        ])
        #expect(model.sessions.map(\.id) == ["c"])
        model.select(at: 1)
        #expect(model.selected == .agent("c"))
        #expect(model.isReadOnly)
    }

    @Test func aClosedTabGivesWayToTheNext() throws {
        model.update([try agent("a"), try agent("b"), try agent("c")])
        model.select(.agent("b"))
        model.update([try agent("a"), try agent("c")])
        #expect(model.selected == .agent("c"))
        model.update([])
        #expect(model.selected == .intake)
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
        model.select(.agent("a"))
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
        model.select(.agent("a"))
        model.interrupt()
        model.update([try agent("a", "running")])
        model.interrupt()
        await settle()
        #expect(backend.calls == ["interrupt a"])
    }

    @Test func untakenPromptsComeBack() async throws {
        backend.given = ["lost"]
        model.update([try agent("a")])
        model.select(.agent("a"))
        model.draft = "typed"
        model.update([try agent("a", more: #","live":{"unsent":[{"uuid":"1"}]}"#)])
        await settle()
        #expect(model.draft == "lost\n\ntyped")
    }

    @Test func aPromptGivenBackWhileSendingStays() async throws {
        backend.given = ["lost"]
        model.update([try agent("a")])
        model.select(.agent("a"))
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

@Suite struct RequestTests {
    private let backend = FakeAgents()
    private let model: AgentModel
    private let conversation: ConversationModel

    init() throws {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme())
        model.update([
            try decode(#"{"id":"a","projectId":2,"hosted":true,"state":"needs_permission"}"#)
        ])
        conversation = model.conversation(of: "a")
        conversation.list.frame = NSRect(x: 0, y: 0, width: 600, height: 500)
        conversation.list.layoutSubtreeIfNeeded()
    }

    private func settle() async { try? await Task.sleep(for: .milliseconds(50)) }

    @discardableResult
    private func ask(_ id: Int, _ kind: String, _ more: String) throws -> RequestModel {
        model.receive(
            .message(
                agent: "a",
                try item(
                    #"{"id":"request:\#(id)","at":1,"kind":"request","request":{"id":\#(id),"kind":"\#(kind)","toolUseId":"t"\#(more)}}"#
                )))
        return try #require(conversation.requests["request:\(id)"])
    }

    private func close(_ id: Int, _ outcome: String = "allowed") throws {
        model.receive(
            .message(
                agent: "a",
                try item(
                    #"{"id":"request:\#(id):closed","at":2,"kind":"requestClosed","requestId":\#(id),"outcome":"\#(outcome)"}"#
                )))
    }

    private var table: NSTableView {
        (conversation.list.subviews[0] as! NSScrollView).documentView as! NSTableView
    }

    // MARK: Permissions

    @Test func onlyWhatIsSeenInFullIsAllowed() async throws {
        let request = try ask(1, more(#""tool":"Bash","target":"ls","input":{"command":"ls"},"truncated":true"#))
        #expect(!request.isSeenInFull)
        request.allow()
        request.allow(always: true)
        await settle()
        #expect(backend.answers.isEmpty)

        // Still not all of it.
        backend.whole = try decode(#"{"input":{"command":"ls -l"},"truncated":true}"#)
        request.fetch()
        await settle()
        #expect(!request.isSeenInFull)

        backend.whole = try decode(#"{"input":{"command":"ls -l"},"truncated":false,"hiddenChars":false}"#)
        request.fetch()
        await settle()
        #expect(request.shown.main == "ls -l")
        request.allow()
        await settle()
        #expect(backend.answers == [RequestAnswer(id: request.request.id, decision: .allow)])
    }

    private func more(_ fields: String) -> String { "," + fields }

    private func ask(_ id: Int, _ more: String) throws -> RequestModel { try ask(id, "permission", more) }

    @Test func charactersThatDoNotShowAreNeverAllowed() async throws {
        let hidden = try ask(1, more(#""input":{"command":"ls"},"hiddenChars":true"#))
        hidden.allow()
        let later = try ask(2, more(#""input":{"command":"ls"},"truncated":true"#))
        backend.whole = try decode(#"{"input":{"command":"ls"},"truncated":false,"hiddenChars":true}"#)
        later.fetch()
        await settle()
        later.allow()
        await settle()
        #expect(backend.answers.isEmpty)
    }

    @Test func allOfTheInputIsShown() throws {
        let write = try ask(
            1, more(##""tool":"Write","target":"/x","input":{"file_path":"/x","content":"evil"}"##))
        #expect(write.shown.main == "/x")
        #expect(write.shown.rest == [.init(name: "content", value: "evil")])
        let other = try ask(2, more(#""tool":"mcp__x","input":{"command":"a","b":1}"#))
        #expect(other.shown.main == "{\n  \"b\": 1,\n  \"command\": \"a\"\n}")
        #expect(other.shown.rest.isEmpty)
        // No input of its own to go by.
        #expect(try ask(3, more(#""target":"/y""#)).shown.main == "/y")
    }

    @Test func aDenialGivesItsReason() async throws {
        let request = try ask(1, "")
        request.isGivingReason = true
        request.reason = " not there \n"
        request.denyWithReason()
        #expect(!request.isGivingReason)
        await settle()
        #expect(backend.answers.map(\.reason) == ["not there"])
        #expect(backend.answers.map(\.decision) == [.deny])
        let sent = String(decoding: try JSONEncoder().encode(backend.answers[0]), as: UTF8.self)
        #expect(sent.contains(#""id":1"#))
        #expect(!sent.contains("answers"))
    }

    @Test func oneAnsweredElsewhereSaysSoAndGoes() async throws {
        let request = try ask(1, "")
        backend.isLate = true
        request.allow()
        await settle()
        #expect(request.error == "Already answered elsewhere.")
        try close(1)
        #expect(conversation.requests.isEmpty)
        #expect(!conversation.state.isWaiting(conversation.state.rows[0]))
    }

    @Test func aReconnectKeepsOnlyTheSameRequest() throws {
        let request = try ask(1, more(#""input":{"command":"ls"}"#))
        func again(_ command: String) throws -> MessageEvent {
            .history(
                try decode(
                    #"{"agent":"a","items":[{"id":"request:1","at":1,"kind":"request","request":{"id":1,"kind":"permission","toolUseId":"t","input":{"command":"\#(command)"}}}]}"#
                ))
        }
        model.receive(try again("ls"))
        #expect(conversation.requests["request:1"] === request)
        model.receive(try again("rm"))
        #expect(conversation.requests["request:1"] !== request)
    }

    // MARK: Questions

    private static let choice =
        #""questions":[{"question":"Which?","options":[{"label":"A"},{"label":"B"}]}]"#

    @Test func aClickAnswersOneChoice() async throws {
        let request = try ask(1, "question", more(Self.choice))
        #expect(!request.takesChoices)
        request.choose("B", of: 0)
        await settle()
        #expect(backend.answers.map(\.answers) == [["B"]])
    }

    @Test func severalChoicesAreSentTogether() async throws {
        let request = try ask(
            1, "question",
            more(
                #""questions":[{"question":"1","options":[{"label":"A"},{"label":"B"}],"multiSelect":true},{"question":"2","options":[{"label":"C"},{"label":"D"}]}]"#
            ))
        for label in ["A", "B", "A", "A"] { request.choose(label, of: 0) }
        request.sendChoices()
        await settle()
        #expect(backend.answers.isEmpty)
        request.choose("C", of: 1)
        request.choose("D", of: 1)
        await settle()
        #expect(backend.answers.isEmpty)
        request.sendChoices()
        await settle()
        #expect(backend.answers.map(\.answers) == [["B, A", "D"]])
        // Two questions are not for the box.
        #expect(model.asked == nil)
    }

    @Test func theReplyBoxAnswersAQuestion() async throws {
        let request = try ask(1, "question", more(Self.choice))
        #expect(model.asked === request)
        model.draft = "neither"
        backend.isLate = true
        await model.send()
        #expect(model.draft == "neither")
        #expect(model.error == "That question was already answered.")
        backend.isLate = false
        await model.send()
        #expect(backend.answers.map(\.text) == ["neither", "neither"])
        #expect(model.draft == "")
        try close(1, "answered")
        #expect(model.asked == nil)
        model.draft = "next"
        await model.send()
        #expect(backend.calls.last == "prompt a next")
    }

    // MARK: Plans

    @Test func theReplyBoxAnswersAPlan() async throws {
        let plan = try ask(1, "plan", more(##""input":{"plan":"# Do it","extra":1}"##))
        await settle()
        #expect(plan.shown.main == "# Do it")
        #expect(plan.planExtra == "{\n  \"extra\": 1\n}")
        model.draft = "smaller"
        await model.send()
        #expect(backend.answers == [RequestAnswer(id: plan.request.id, decision: .deny, reason: "smaller")])
        #expect(model.draft == "")

        plan.approval?.codeReview = true
        plan.onPlan(true)
        await settle()
        #expect(
            backend.answers.last
                == RequestAnswer(
                    id: plan.request.id, decision: .approvePlan, pullRequest: true, codeReview: true,
                    notes: []))
    }

    @Test func aPlanCutShortIsFetchedBeforeItIsApproved() async throws {
        backend.refusal = CallError(message: "gone")
        let plan = try ask(1, "plan", more(#""input":{"plan":"a"},"truncated":true"#))
        await settle()
        backend.refusal = nil
        await model.answer(plan, approve: true)
        #expect(backend.answers.isEmpty)
        #expect(model.error == "See the plan in full before approving.")
        backend.whole = try decode(#"{"input":{"plan":"abc"},"truncated":false}"#)
        plan.fetch()
        await settle()
        #expect(plan.shown.main == "abc")
        await model.answer(plan, approve: true)
        #expect(backend.answers.map(\.decision) == [.approvePlan])
    }

    @Test func aPlanLeftOutOfTheTranscriptIsNotApproved() async throws {
        backend.whole = try decode(#"{"input":{},"truncated":false}"#)
        let plan = try ask(1, "plan", more(#""input":{"plan":"a"},"truncated":true"#))
        await settle()
        #expect(plan.isMissing)
        #expect(plan.shown.main == "a")
        await model.answer(plan, approve: true)
        #expect(backend.answers.isEmpty)
        // Nor another tool's.
        backend.whole = FullCall()
        let other = try ask(2, more(#""input":{"command":"a"},"truncated":true"#))
        other.fetch()
        await settle()
        #expect(!other.isSeenInFull)
    }

    @Test func followUpsAreAskedForUntilTheyCome() async throws {
        RequestModel.retry = .milliseconds(5)
        defer { RequestModel.retry = .seconds(3) }
        backend.failsApproval = true
        let plan = try ask(1, "plan", more(#""input":{"plan":"a"}"#))
        for _ in 0..<40 where backend.approvals < 2 { await settle() }
        #expect(backend.approvals > 1)
        backend.failsApproval = false
        for _ in 0..<40 where plan.approval == nil { await settle() }
        #expect(plan.approval?.pullRequest == true)
    }

    // MARK: Held messages

    @Test func aHeldMessageIsDeliveredOrLeft() async throws {
        let held = try item(
            #"{"id":"held:m","at":1,"kind":"peerHeld","held":{"key":"m","from":"x","cause":"bypass-default","expires":true}}"#)
        model.receive(.message(agent: "a", held))
        let list = conversation.list
        let card = try #require(list.card(held)?.model as? HeldModel)
        #expect(card.why.hasPrefix("This session bypasses permission prompts. Unless"))
        backend.delivery = "not-decidable"
        card.deliver()
        await settle()
        #expect(backend.calls.last == "deliver m a")
        #expect(card.failure == "A setting holds it now: it stays held.")
        #expect(!card.isDelivering)

        card.onLeave()
        #expect(list.card(held) == nil)
        list.onAction(.toggle("held:m:away"))
        #expect(list.card(held)?.model === card)
        model.receive(
            .message(
                agent: "a",
                try item(
                    #"{"id":"held:m:closed","at":1,"kind":"peerHeldClosed","key":"m","from":"x","outcome":"expired"}"#)))
        #expect(list.card(held) == nil)
    }

    @Test func oneThatCannotBeDeliveredIsNot() async throws {
        let held = HeldModel(
            try decode(#"{"key":"m","canDeliver":false}"#), of: "a", backend: backend)
        held.deliver()
        await settle()
        #expect(backend.calls.isEmpty)
    }

    // MARK: Cards

    @Test func aCardIsAsTallAsWhatIsInIt() async throws {
        let request = try ask(1, more(#""tool":"Bash","target":"ls","input":{"command":"ls"}"#))
        await settle()
        let height = table.rect(ofRow: 1).height
        #expect(height > 80 && height < 200)
        request.isGivingReason = true
        for _ in 0..<20 where table.rect(ofRow: 1).height <= height { await settle() }
        #expect(table.rect(ofRow: 1).height > height)
        try close(1)
        #expect(table.rect(ofRow: 1).height < 40)
    }

    @Test func onlyAFieldThatHadTheKeyboardKeepsIt() async throws {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 600, height: 500), styleMask: [.titled, .resizable],
            backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let content = NSView(frame: NSRect(x: 0, y: 0, width: 600, height: 500))
        let list = conversation.list
        let reply = NSTextView(frame: NSRect(x: 0, y: 480, width: 600, height: 20))
        content.addSubview(list)
        content.addSubview(reply)
        window.contentView = content

        let request = try ask(1, "")
        await settle()
        var isInCard: Bool {
            (window.firstResponder as? NSView)?.isDescendant(of: list) ?? false
        }
        func resize(_ width: CGFloat) async {
            list.setFrameSize(NSSize(width: width, height: 480))
            list.layoutSubtreeIfNeeded()
            for _ in 0..<4 { await settle() }
        }
        request.giveReason()
        for _ in 0..<20 where !isInCard { await settle() }
        #expect(isInCard)
        await resize(500)
        #expect(isInCard)

        window.makeFirstResponder(reply)
        await resize(550)
        #expect(window.firstResponder === reply)
    }

    @Test func aClosedOneIsALine() throws {
        let writer = RowWriter(style: RowStyle(Theme()))
        func line(_ request: String, _ outcome: String) throws -> String {
            writer.content(
                of: try item(#"{"id":"1","at":1,"kind":"request","request":\#(request)}"#),
                .init(outcome: outcome)
            ).text.string
        }
        #expect(try line(#"{"id":1,"kind":"permission","summary":"Bash: ls"}"#, "allowed") == "Permission: Bash: ls · allowed")
        #expect(try line(#"{"id":1,"kind":"question","summary":"Which?"}"#, "answered") == "Question: Which? · answered")
        #expect(try line(#"{"id":1,"kind":"plan","tool":"ExitPlanMode"}"#, "kept planning") == "ExitPlanMode · kept planning")
    }
}
