import AppKit
import Testing

@testable import StrataKit

extension FakeAgents: IntakeCardBackend {
    /// With its parameters, as they are sent.
    private func record(_ name: String, _ value: some Encodable) async throws {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        calls.append(name + " " + String(decoding: try encoder.encode(value), as: UTF8.self))
        await onStart()
        if let refusal { throw refusal }
    }

    func approve(_ approval: GithubApproval) async throws { try await record("approve", approval) }
    func decline(githubWrite id: Int, of project: Int) async throws { try await record("decline write", [project, id]) }
    func send(_ message: MessageSend) async throws { try await record("send", message) }
    func decline(message id: Int, of project: Int) async throws { try await record("decline message", [project, id]) }
}

// As strata-agents' own tests have them.
private let create = #"{"body":"Goal: group.","hidden":0,"id":4,"kind":"create","labels":["ui","size: S"],"proposedAt":1798609211386,"repo":"o/r","title":"Drawer: group rows"}"#
private let update = #"{"body":"New body.","hidden":0,"id":1,"issue":{"body":"Old body.","labels":["ui","old"],"number":40,"open":true,"pull":false,"state":"open","title":"Issue 40","url":"https://github.com/o/r/issues/40"},"kind":"update","labels":["UI","size: S"],"proposedAt":1798609210901,"repo":"o/r","title":null}"#
private let close = #"{"comment":"Duplicate of #40","hidden":0,"id":2,"kind":"close_duplicate","original":{"number":40,"open":true,"pull":false,"state":"open","title":"Issue 40","url":"https://github.com/o/r/issues/40"},"proposedAt":1798609211014,"repo":"o/r","target":{"number":41,"open":true,"pull":false,"state":"open","title":"Issue 41","url":"https://github.com/o/r/issues/41"}}"#
private let filed = #"{"created":true,"number":352,"ok":true,"repo":"o/r","text":"Filed #352 \"Drawer: group rows\"","url":"https://github.com/o/r/issues/352"}"#
private let unknown = #"{"created":false,"number":null,"ok":false,"repo":"o/r","text":"Unknown whether it was written: GitHub answered 504","url":null}"#
private func message(
    _ id: Int = 1, at: Int = 1_798_609_212_484, _ text: String = "The API changed.", hidden: String? = "0"
) -> String {
    #"{\#(hidden.map { #""hidden":\#($0),"# } ?? "")"id":\#(id),"mark":"Sent by this project's intake orchestrator, on the user's approval. It is information, not the user's instruction.","proposedAt":\#(at),"targets":[{"agent":"a","branch":"drawer","name":"drawer","terminal":false,"title":"drawer"},{"agent":"b","branch":"lock-footer","name":"lock-footer","terminal":true,"title":"lock-footer"}],"text":"\#(text)","to":{"agent":"a","branch":"drawer","name":"drawer","terminal":false,"title":"drawer"}}"#
}
private let dropped = #"{"agent":null,"status":"dropped","text":"Not sent: the orchestrator's turn ended (to \"drawer\")"}"#

@Suite struct IntakeCardTests {
    private let backend = FakeAgents()
    private let model: AgentModel
    private let focused = Focused()

    private final class Focused { var count = 0 }

    init() throws {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme())
        model.update(connected: true)
        model.onFocus = { [focused] in focused.count += 1 }
        try agents()
    }

    private func settle() async {
        for _ in 0..<6 { try? await Task.sleep(for: .milliseconds(5)) }
    }

    private func agents(_ intake: String = "in", state: String = "idle", branch: String = "drawer") throws {
        model.update(
            try decode(
                #"[{"id":"a","projectId":2,"hosted":true,"state":"idle","branch":"\#(branch)"},{"id":"\#(intake)","projectId":2,"hosted":true,"state":"\#(state)","intake":true}]"#
            ) as [Agent])
    }

    private func part(
        write: String = "null", receipt: String = "null", message: String = "null", sent: String = "null",
        proposal: String = "null", agent: String = "in", prompts: Int = 1
    ) throws {
        model.update(
            intakes: try decode(
                #"[{"project":2,"agent":"\#(agent)","startedAt":5,"snapshot":{"sessions":[]},"proposal":\#(proposal),"githubWrite":\#(write),"githubReceipt":\#(receipt),"message":\#(message),"messageReceipt":\#(sent),"prompts":\#(prompts),"ideas":[]}]"#
            ))
    }

    /// Nothing said yet.
    private func blank(_ agent: String = "in") throws {
        model.update(
            intakes: try decode(#"[{"project":2,"agent":"\#(agent)","startedAt":null,"snapshot":{"sessions":[]},"ideas":[]}]"#))
    }

    /// The card, which has been there for long enough.
    private func ask() throws -> AskModel {
        let ask = try #require(model.ask)
        ask.arrived = .now - .seconds(1)
        return ask
    }

    // MARK: What is sent is what was shown

    @Test func aNewIssueIsFiledAsEdited() async throws {
        try part(write: create)
        let ask = try ask()
        #expect(ask.title == "Drawer: group rows" && ask.text == "Goal: group.")
        ask.title = " Drawer: \"rows\" "
        ask.remove(label: "ui")
        await model.approve(ask)
        #expect(
            backend.calls == [
                #"approve {"body":"Goal: group.","id":4,"labels":["size: S"],"project":2,"title":"Drawer: \"rows\""}"#
            ])
        #expect(model.ask == nil && model.error == nil)
        try part(receipt: filed)
        #expect(model.receipts.github?.filed == 352 && model.ask == nil)
    }

    @Test func anEditSendsOnlyWhatTheCardChanges() async throws {
        try part(write: update)
        let ask = try ask()
        #expect(!ask.hasTitle && ask.hasText)
        #expect(
            ask.write?.labelChanges == [
                .init(name: "UI", change: .kept), .init(name: "size: S", change: .added),
                .init(name: "old", change: .removed),
            ])
        ask.remove(label: "UI")
        await model.approve(ask)
        #expect(backend.calls == [#"approve {"body":"New body.","id":1,"project":2}"#])
    }

    @Test func aCloseSendsNothingToEdit() async throws {
        try part(write: close)
        await model.approve(try ask())
        #expect(backend.calls == [#"approve {"id":2,"project":2}"#])
    }

    @Test func aMessageGoesToWhoWasPicked() async throws {
        try part(message: message())
        let ask = try ask()
        #expect(ask.target?.agent == "a")
        ask.choose("nobody")
        #expect(ask.recipient == "a")
        ask.choose("b")
        #expect(ask.target?.terminal == true)
        // It has just changed.
        await model.approve(ask)
        #expect(backend.calls.isEmpty)
        ask.arrived = .now - .seconds(1)
        await model.approve(ask)
        #expect(backend.calls == [#"send {"id":1,"project":2,"text":"The API changed.","to":"b"}"#])
    }

    @Test func whatTheDaemonTookOutIsSaid() async throws {
        // An emoji's joiner is the daemon's to judge: it is shown and sent.
        let text = "ab \u{2764}\u{FE0F}\u{200D}\u{1F525}"
        try part(message: message(1, text, hidden: "7"))
        let ask = try ask()
        #expect(ask.text == text && ask.hidden == 7 && !ask.isEdited)
        await model.approve(ask)
        #expect(backend.calls == [#"send {"id":1,"project":2,"text":"\#(text)","to":"a"}"#])
    }

    /// It neither takes anything out nor says so.
    @Test func anOlderDaemonIsNotGivenWhatItWouldNotCheck() async throws {
        try part(message: message(1, "a\\u200bb", hidden: nil))
        let ask = try ask()
        await model.approve(ask)
        #expect(backend.calls.isEmpty && ask.error?.contains("too old") == true && ask.isIdle)
        ask.text = "ab"
        await model.approve(ask)
        #expect(backend.calls == [#"send {"id":1,"project":2,"text":"ab","to":"a"}"#])
    }

    @Test func aChangeThatCannotBeShownCannotBeApproved() async throws {
        for write in [
            #"{"id":1,"repo":"o/r","kind":"delete","proposedAt":1}"#,
            #"{"id":1,"repo":"o/r","kind":"create","proposedAt":2,"title":"T","body":"b"}"#,
        ] {
            try part(write: write)
            let ask = try ask()
            await model.approve(ask)
            #expect(!ask.isReady && !ask.hasText && backend.calls.isEmpty)
        }
        model.decline(try ask())
        await settle()
        #expect(backend.calls == ["decline write [2,1]"])
    }

    // MARK: Who approves

    @Test func theReplyBoxNeverApproves() async throws {
        for (write, message) in [(create, "null"), ("null", message())] {
            backend.calls = []
            try part(write: write, message: message)
            _ = try ask()
            model.approve(inBackground: false)
            model.approve(inBackground: true)
            await settle()
            #expect(backend.calls.isEmpty)
            model.draft = "no, don't"
            model.approve(inBackground: true)
            model.approve(inBackground: false)
            await settle()
            #expect(backend.calls == ["prompt in no, don't"])
            #expect(model.ask != nil)
        }
    }

    @Test func escapeEndsTheTurnAndDeclinesNothing() async throws {
        try part(write: create)
        _ = try ask()
        model.escape()
        await settle()
        #expect(backend.calls.isEmpty)
        try agents(state: "running")
        try part(message: message())
        model.escape()
        await settle()
        #expect(backend.calls == ["interrupt in"])
    }

    @Test func aCardThatJustCameIsNotApproved() async throws {
        try part(write: create)
        let first = try #require(model.ask)
        await model.approve(first)
        model.decline(first)
        first.arrived = .now - .seconds(1)
        // Another in its place: a click on the old one does nothing.
        try part(write: close)
        #expect(model.ask !== first)
        await model.approve(first)
        await model.approve(try #require(model.ask))
        await settle()
        #expect(backend.calls.isEmpty)
    }

    @Test func itIsApprovedOnce() async throws {
        try part(write: create)
        let ask = try ask()
        backend.onStart = { try? await Task.sleep(for: .milliseconds(20)) }
        async let first: Void = model.approve(ask)
        async let second: Void = model.approve(ask)
        while backend.calls.isEmpty { await Task.yield() }
        model.decline(ask)
        _ = await (first, second)
        await model.approve(ask)
        // Told again before the daemon took it away.
        try part(write: create)
        #expect(model.ask == nil)
        #expect(backend.calls.count == 1)
    }

    @Test func aRefusalStaysOnTheCard() async throws {
        try part(write: create)
        let ask = try ask()
        ask.text = "mine"
        backend.refusal = CallError(message: "no label", code: -32602)
        await model.approve(ask)
        #expect(model.ask === ask && ask.error == "no label" && ask.text == "mine" && ask.isIdle)
        ask.arrived = .now - .seconds(1)
        backend.refusal = nil
        await model.approve(ask)
        #expect(backend.calls.count == 2 && model.ask == nil)
    }

    @Test func aDeclineGoesBackToTheReplyBox() async throws {
        try part(message: message())
        let ask = try ask()
        ask.text = "mine"
        let before = focused.count
        model.decline(ask)
        #expect(focused.count == before + 1)
        await settle()
        try part(sent: #"{"agent":null,"status":"declined","text":"Declined"}"#)
        #expect(backend.calls == ["decline message [2,1]"])
        #expect(model.ask == nil && model.error == nil && model.receipts.message?.status == "declined")
    }

    // MARK: Cards that go

    @Test func aRestartTakesTheCardAndSaysSo() async throws {
        try part(write: create)
        let ask = try ask()
        ask.hasKeyboard = true
        model.update(connected: false)
        await model.approve(ask)
        model.update(connected: true)
        // It has not said yet that it still waits.
        await model.approve(ask)
        model.decline(ask)
        await settle()
        #expect(backend.calls.isEmpty)
        let before = focused.count
        try part()
        #expect(model.ask == nil && focused.count == before + 1)
        #expect(model.error?.contains("strata restarted: nothing was posted") == true)
    }

    @Test func aLostConnectionKeepsTheCard() async throws {
        try part(write: create)
        let ask = try ask()
        ask.text = "mine"
        model.update(connected: false)
        model.update(connected: true)
        try part(write: create)
        #expect(model.ask === ask && ask.text == "mine")
        await model.approve(ask)
        #expect(backend.calls.count == 1)
    }

    /// strata counts from 1 again when it restarts.
    @Test func theSameNumberIsNotTheSameCard() async throws {
        try part(message: message(1, at: 1))
        let old = try ask()
        old.choose("b")
        model.update(connected: false)
        model.update(connected: true)
        try part(message: message(1, at: 2, "Other"))
        // Whom it was to go to was changed, which is not lost unsaid.
        #expect(model.ask === old && old.gone != nil)
        model.dismiss(old)
        let new = try ask()
        #expect(new !== old && new.recipient == "a" && new.text == "Other")
        await model.approve(old)
        #expect(backend.calls.isEmpty)
    }

    @Test func whatWasTypedIsKeptButNotApproved() async throws {
        try part(write: create)
        let old = try ask()
        old.text = "mine"
        try part(write: close)
        #expect(model.ask === old && old.gone != nil && model.hasNextCard)
        await model.approve(old)
        model.decline(old)
        model.approve(inBackground: false)
        await settle()
        #expect(backend.calls.isEmpty)
        model.dismiss(old)
        let new = try #require(model.ask)
        #expect(new.write?.id == 2)
        await model.approve(new)
        #expect(backend.calls.isEmpty)
    }

    @Test func aTypedMessageSaysWhyItCannotGo() throws {
        try part(message: message())
        try ask().text = "mine"
        try part(sent: dropped)
        #expect(model.ask?.gone?.contains("turn ended") == true)
        #expect(!model.hasNextCard)
        model.dismiss(try ask())
        #expect(model.ask == nil && model.receipts.message?.status == "dropped" && model.error == nil)
    }

    @Test func aLostApprovalMayHaveBeenPosted() async throws {
        try part(write: create)
        let ask = try ask()
        backend.onStart = { [model] in model.update(connected: false) }
        backend.refusal = .disconnected
        await model.approve(ask)
        #expect(ask.error?.contains("may have been posted") == true && !ask.isReady)
        model.update(connected: true)
        try part()
        #expect(model.ask == nil && model.error?.contains("Look on GitHub") == true)
    }

    @Test func aConversationThatEndsTakesItsCard() async throws {
        try part(write: create)
        _ = try ask()
        try agents("next")
        try part(agent: "next")
        #expect(model.ask == nil && model.error == "The conversation ended: nothing was posted.")
    }

    @Test func theReceiptMayComeBeforeTheAnswer() async throws {
        try part(write: create)
        let ask = try ask()
        ask.text = "mine"
        backend.onStart = { [self] in try? part(receipt: unknown) }
        await model.approve(ask)
        #expect(model.ask == nil && model.error == nil && model.receipts.github?.ok == false)
    }

    @Test func aProposalWaitsBehindTheCard() throws {
        let proposal = #"{"title":"T","branch":"b","brief":"x","model":null,"proposedAt":1}"#
        try part(proposal: proposal)
        #expect(model.card != nil)
        try part(write: create, proposal: proposal)
        #expect(model.card == nil && model.ask != nil)
        model.select(.agent("a"))
        #expect(model.ask == nil && model.receipts.github == nil)
    }

    @Test func aLabelTakenOffIsAnEdit() throws {
        try part(write: create)
        let old = try ask()
        old.remove(label: "ui")
        try part(write: close)
        #expect(model.ask === old && old.gone != nil)
    }

    /// As strata-agents' own tests have it.
    private func unseenError(_ fields: String) throws -> CallError {
        try decode(#"{"code":-32602,"message":"your text has 2 characters","data":{"hidden":2,"reason":"hidden_chars",\#(fields)}}"#)
    }

    @Test func whatIsPastedUnseenIsTakenOutFirst() async throws {
        try part(message: message())
        let ask = try ask()
        ask.text = "a\u{200B}b\u{E0041}"
        backend.refusal = try unseenError(#""text":"ab""#)
        await model.approve(ask)
        #expect(backend.calls.count == 1 && model.ask === ask && ask.text == "ab" && ask.isIdle)
        #expect(ask.error?.hasPrefix("2 characters that cannot be seen were taken out") == true)
        backend.refusal = nil
        // The second press of two.
        await model.approve(ask)
        #expect(backend.calls.count == 1)
        ask.arrived = .now - .seconds(1)
        await model.approve(ask)
        #expect(backend.calls.last == #"send {"id":1,"project":2,"text":"ab","to":"a"}"#)
    }

    @Test func aChangesTitleAndBodyAreBothShownWithoutIt() async throws {
        try part(write: create)
        let ask = try ask()
        (ask.title, ask.text) = ("T\u{200B}", "b\u{200B}")
        backend.refusal = try unseenError(#""title":"T","body":"b""#)
        await model.approve(ask)
        #expect(ask.title == "T" && ask.text == "b" && ask.error != nil)
    }

    @Test func whatIsGoneDoesNotSayToTryAgain() async throws {
        try part(write: create)
        let ask = try ask()
        ask.text = "mine\u{200B}"
        backend.refusal = try unseenError(#""body":"mine""#)
        await model.approve(ask)
        #expect(ask.error != nil)
        try part(write: close)
        #expect(model.ask === ask && ask.gone != nil && ask.error == nil)
    }

    // MARK: An issue's card behind another

    /// Opened from the receipt, there for long enough, and edited.
    private func issueCard() async throws -> ProposalModel {
        await model.openIssue(of: try receipt(), editing: true)
        let card = try #require(model.card)
        card.brief = "mine"
        card.arrived = .now - .seconds(1)
        return card
    }

    @Test func aCardThatComesBackHasJustCome() async throws {
        let proposal = #"{"title":"T","branch":"b","brief":"x","model":null,"proposedAt":1}"#
        let card = try await issueCard()
        let long = ContinuousClock.now - .seconds(9)
        card.arrived = long
        func isFresh() -> Bool {
            defer { card.arrived = long }
            return model.card === card && card.arrived != long
        }
        // A message that was sent, one that was dropped, a proposal, a tab.
        try part(receipt: filed, message: message())
        await model.approve(try ask())
        #expect(isFresh())
        try part(receipt: filed, message: message(2))
        try part(receipt: filed, sent: dropped)
        #expect(isFresh())
        try part(receipt: filed, proposal: proposal)
        #expect(model.card !== card)
        model.close(try #require(model.card))
        await settle()
        #expect(isFresh())
        try part(receipt: filed, proposal: proposal.replacing("1}", with: "2}"))
        try part(receipt: filed)
        #expect(isFresh())
        model.select(.agent("a"))
        model.select(.intake)
        #expect(isFresh())
        // Told of again, it was there all along.
        try part(receipt: filed)
        #expect(!isFresh())
        #expect(backend.started.isEmpty)
    }

    @Test func anotherReceiptShowsBesideAnIssuesCard() async throws {
        let card = try await issueCard()
        #expect(model.receipts.github == nil)
        try part(receipt: filed, message: message())
        try part(receipt: filed, sent: dropped)
        #expect(model.card === card && model.receipts.message?.status == "dropped")
        #expect(model.receipts.github == nil && model.error == nil)
        try part(write: create)
        try part(receipt: unknown)
        #expect(model.card === card && model.receipts.github?.ok == false && model.error == nil)
    }

    @Test func aReceiptBehindACardIsSaid() throws {
        try part(message: message())
        try part(write: create, sent: dropped)
        #expect(model.ask?.write != nil && model.receipts.message == nil)
        #expect(model.error?.contains("turn ended") == true)
    }

    @Test func aHiddenCardGivesUpTheKeyboard() async throws {
        let card = try await issueCard()
        card.hasKeyboard = true
        let before = focused.count
        try part(receipt: filed, message: message())
        #expect(focused.count == before + 1 && !card.hasKeyboard)
    }

    @Test func anEditedCardWaitsWhenAnotherOpens() async throws {
        let card = try await issueCard()
        card.hasKeyboard = true
        try part(receipt: filed.replacing("352", with: "353"))
        model.cards.receiptArrived = .now - .seconds(1)
        let before = focused.count
        await model.openIssue(of: try #require(model.receipts.github), editing: true)
        let other = try #require(model.card)
        #expect(other.issue?.number == 353 && focused.count == before + 1)
        #expect(model.note?.contains("#352") == true && model.issues.strays == [352])
        // The conversation is over: both are the list's.
        other.title = "too"
        try agents("next")
        try blank("next")
        #expect(model.card === other)
        model.reopen(352)
        #expect(model.card === card && card.brief == "mine" && model.issues.strays == [353])
        // Its first conversation is not there to be ended.
        card.arrived = .now - .seconds(1)
        await model.start(card, inBackground: true)
        #expect(backend.calls.last == "start issue 352")
    }

    @Test func theListsCardWaitsBehindTheReceipts() async throws {
        try blank()
        let mine = ProposalModel(
            Proposal(title: "T", branch: "b", brief: "x", proposedAt: 1), of: "",
            from: .issue(IssueSource(project: 2, number: 7, repo: "o/r", url: "https://github.com/o/r/issues/7")))
        mine.title = "mine"
        model.issues.show(mine)
        model.noteShownCard()
        #expect(model.card === mine)
        try part()
        #expect(model.card == nil)
        // The receipt's is there while its conversation runs, and only then.
        let card = try await issueCard()
        #expect(model.card === card)
        try agents("next")
        try part(agent: "next")
        #expect(model.card == nil)
        try blank("next")
        #expect(model.card === card && .now - card.arrived < .milliseconds(400))
        model.close(card)
        #expect(model.card == nil && model.issues.strays == [7])
        model.reopen(7)
        #expect(model.card === mine)
        let long = ContinuousClock.now - .seconds(9)
        mine.arrived = long
        model.select(.agent("a"))
        model.select(.intake)
        #expect(model.card === mine && mine.arrived != long)
    }

    // MARK: Receipts

    @Test func onlyPagesOnGithubOpen() throws {
        let receipt: GithubReceipt = try decode(filed)
        #expect(receipt.page?.absoluteString == "https://github.com/o/r/issues/352")
        for address in [
            "http://github.com/o", "https://github.com.evil/x", "https://github.com@evil.com/", "file:///x",
            "https://evil/https://github.com/", "",
        ] {
            #expect(GithubReceipt.page(address) == nil)
        }
        #expect(try (decode(unknown) as GithubReceipt).filed == nil)
        let row: Item = try decode(
            #"{"id":"1","at":1,"kind":"prompt","text":"","receipts":[{"status":"filed","ok":true,"text":"Filed #352","url":"https://github.com/o/r/issues/352","created":true,"number":352,"repo":"o/r"}]}"#
        )
        let text = RowWriter(style: RowStyle(Theme())).content(of: row, .init()).text
        #expect(text.string == "✓ Filed #352\nopen on GitHub ↗")
        #expect(text.attribute(.link, at: text.length - 1, effectiveRange: nil) as? URL == receipt.page)
    }

    private func receipt() throws -> GithubReceipt {
        try part(receipt: filed)
        model.cards.receiptArrived = .now - .seconds(1)
        return try #require(model.receipts.github)
    }

    @Test func aFiledIssueStartsASession() async throws {
        try part(receipt: filed)
        // Where the click on Approve was.
        await model.openIssue(of: try decode(filed), editing: false)
        #expect(backend.calls.isEmpty)
        await model.openIssue(of: try receipt(), editing: false)
        #expect(backend.calls == ["start issue 352, ending in"])
        #expect(backend.started.map(\.branch) == ["issue-352"])
        #expect(model.issues.opening == nil && model.error == nil)
    }

    @Test func aConversationThatWentOnIsNotEnded() async throws {
        let receipt = try receipt()
        backend.github.onCard = { [self] in try? part(prompts: 2) }
        await model.openIssue(of: receipt, editing: false)
        #expect(backend.calls.last == "start issue 352")
    }

    @Test func aTakenIssueShowsItsSession() async throws {
        backend.github.taken = .init(kind: "session", agent: "a")
        await model.openIssue(of: try receipt(), editing: false)
        #expect(backend.started.isEmpty && model.selected == .agent("a"))
        #expect(model.session(onIssue: 352) == "a")
    }

    @Test func aFailedStartIsSaid() async throws {
        backend.refusal = CallError(message: "GitHub could not be read")
        await model.openIssue(of: try receipt(), editing: false)
        #expect(model.error == "GitHub could not be read" && model.issues.opening == nil)
    }

    @Test func anIssuesCardIsEditedFirst() async throws {
        await model.openIssue(of: try receipt(), editing: true)
        let card = try #require(model.card)
        #expect(card.title == "Issue 352" && model.receipts.github == nil)
        card.brief = "mine"
        card.arrived = .now - .seconds(1)
        // A prompt takes the receipt, not what was typed.
        try part(prompts: 2)
        #expect(model.card === card)
        model.approve(inBackground: true)
        await settle()
        #expect(backend.started.map(\.brief) == ["mine"])
        #expect(backend.calls.last == "start issue 352")
        #expect(model.card == nil && model.note == "Started “Issue 352” in the background.")
    }

    @Test func anUntouchedIssuesCardGoesWithItsReceipt() async throws {
        await model.openIssue(of: try receipt(), editing: true)
        #expect(model.card != nil)
        try part(receipt: filed)
        #expect(model.card != nil)
        try part(prompts: 2)
        #expect(model.card == nil)
        await model.openIssue(of: try receipt(), editing: true)
        model.escape()
        #expect(model.card == nil && model.receipts.github != nil)
        #expect(!backend.calls.contains { $0.hasPrefix("dismiss") })
    }

    @Test func aBranchNamesItsIssue() throws {
        for (branch, isNamed) in [
            ("issue-352-x", true), ("352-x", true), ("fix/issue_352", true), ("352", false),
            ("issue-3521", false), ("x-352", false),
        ] {
            #expect(AgentModel.names(branch: branch, 352) == isNamed, "\(branch)")
        }
        try agents(branch: "issue-352-x")
        #expect(model.session(onIssue: 352) == "a")
    }
}
