import AppKit
import SwiftUI
import Testing

@testable import StrataKit

private func proposal(_ title: String = "T", at: Int = 1, brief: String = "Goal: x", _ more: String = "") -> String {
    #"{"title":"\#(title)","branch":"b","brief":"\#(brief)","model":null,"proposedAt":\#(at)\#(more)}"#
}

@Suite struct IntakeTests {
    private let backend = FakeAgents()
    private let model: AgentModel
    private var focused = Focused()

    private final class Focused { var count = 0 }

    init() throws {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme())
        model.update(connected: true)
        let focused = focused
        model.onFocus = { focused.count += 1 }
    }

    /// In steps: other suites keep the main actor busy, and what is awaited
    /// may start a task of its own.
    private func settle() async {
        for _ in 0..<6 { try? await Task.sleep(for: .milliseconds(5)) }
    }

    private func agents(_ intake: String = "in", _ state: String = "idle", session: String = "") throws {
        model.update(
            try decode(
                #"[{"id":"a","projectId":2,"hosted":true,"state":"idle"\#(session)},{"id":"\#(intake)","projectId":2,"hosted":true,"state":"\#(state)","intake":true}]"#
            ) as [Agent])
    }

    /// The `intake` part. A conversation that has started, unless it is blank.
    private func part(_ proposal: String? = nil, agent: String = "in", blank: Bool = false) throws {
        model.update(intakes: 
            try decode(
                #"[{"project":2,"agent":"\#(agent)","startedAt":\#(blank ? "null" : "5"),"snapshot":{"sessions":[]},"proposal":\#(proposal ?? "null"),"ideas":[]}]"#
            ))
    }

    /// The card, which has been there long enough to be started.
    private func card() throws -> ProposalModel {
        let card = try #require(model.card)
        card.arrived = .now - .seconds(1)
        return card
    }

    // MARK: The tab

    @Test func itsConversationIsAnAgents() async throws {
        try agents()
        try part(blank: true)
        #expect(model.selected == .intake && model.isBlankIntake)
        #expect(model.agent?.id == "in")
        #expect(model.tabs == [.intake, .agent("a"), .new])
        model.draft = "an idea"
        await model.send()
        #expect(backend.calls == ["prompt in an idea"])
        #expect(model.draft == "")
        model.show("in")
        #expect(model.selected == .intake)
        model.choose(model: "opus", on: .intake)
        await settle()
        #expect(backend.calls.last == "model in opus")
        // Nothing takes the tab away.
        model.agent.map(model.close)
        await settle()
        #expect(!backend.calls.contains("forget in"))
    }

    @Test func whatIsTypedOutlivesTheConversation() async throws {
        try agents()
        try part()
        model.draft = "typed"
        model.closeIntake()
        model.closeIntake()
        await settle()
        #expect(backend.calls == ["intake close 2"])
        try agents("next")
        #expect(model.agent == nil && !model.isReadOnly)
        await model.send()
        #expect(model.error?.contains("not open yet") == true)
        try part(agent: "next", blank: true)
        #expect(model.agent?.id == "next" && model.draft == "typed")
    }

    @Test func aConversationIsOpenedOnceIfThereIsNone() async throws {
        model.update(intakes: [])
        model.update(intakes: [])
        await settle()
        #expect(backend.calls == ["intake open 2"])
        // A daemon that restarted lacks the snapshot.
        model.update(connected: false)
        model.update(connected: true)
        model.update(intakes: try decode(#"[{"project":2,"agent":"in","snapshot":null}]"#))
        await settle()
        #expect(backend.calls.count == 2)
    }

    @Test func aProjectWithoutOneSaysWhy() async throws {
        backend.refusal = CallError(message: "not a git repository", code: -32602)
        model.update(intakes: [])
        await settle()
        #expect(model.intake.error == "not a git repository")
        model.draft = "x"
        await model.send()
        #expect(model.error == "not a git repository" && model.draft == "x")
    }

    @Test func untakenPromptsComeBackToTheTab() async throws {
        try agents()
        try part()
        model.select(.agent("a"))
        backend.given = ["lost"]
        model.update(
            try decode(
                #"[{"id":"a","projectId":2,"hosted":true,"state":"idle"},{"id":"in","projectId":2,"hosted":true,"state":"idle","intake":true,"live":{"unsent":[{"uuid":"1"}]}}]"#
            ) as [Agent])
        await settle()
        #expect(model.draft == "")
        #expect(model.drafts[.intake] == "lost")
    }

    @Test func ideasAreResumedAndDropped() async throws {
        try agents()
        try part(blank: true)
        let idea: Intake.Idea = try decode(#"{"id":4,"title":"I","brief":null,"createdAt":1,"touchedAt":2}"#)
        model.drop(idea)
        model.drop(idea)
        model.resume(idea)
        model.resume(idea)
        await settle()
        #expect(backend.calls.sorted() == ["idea drop 4", "idea resume 4"])
        // There is nothing to park yet.
        model.parkIntake()
        await settle()
        #expect(backend.calls.count == 2)
    }

    // MARK: The card

    @Test func whatWasEditedOutlivesUpdatesAndTabs() async throws {
        try agents()
        try part(proposal())
        try card().brief = "mine"
        try part(proposal())
        model.select(.agent("a"))
        #expect(model.card == nil)
        model.update(connected: false)
        model.close()
        model.update(connected: true)
        model.select(.intake)
        try part(proposal())
        #expect(model.card?.brief == "mine")
        #expect(model.card?.newer == nil)
    }

    @Test func aNewerProposalWaitsForWhoIsEditing() async throws {
        try agents()
        try part(proposal())
        let card = try card()
        // Untouched, it only changes.
        try part(proposal("Two", at: 2))
        #expect(card.title == "Two" && card.newer == nil)
        // The key was meant for the one before.
        await model.start(card, inBackground: false)
        card.arrived = .now - .seconds(1)
        card.brief = "mine"
        try part(proposal("Three", at: 3))
        #expect(card.title == "Two" && card.brief == "mine" && card.newer?.title == "Three")
        await model.start(card, inBackground: false)
        #expect(backend.started.isEmpty)
        card.keepEdits()
        try part(proposal("Three", at: 3))
        #expect(card.newer == nil && card.isEdited)
        await model.start(card, inBackground: false)
        #expect(backend.started.map(\.brief) == ["mine"])
    }

    @Test func theNewerOneIsShownWhenAsked() async throws {
        try agents()
        try part(proposal())
        let card = try card()
        card.title = "mine"
        try part(proposal("Two", at: 2))
        // Closing this one leaves the other.
        model.close(card)
        await settle()
        #expect(backend.calls.isEmpty)
        #expect(card.title == "Two" && card.newer == nil)
    }

    @Test func itStartsOnceAsEdited() async throws {
        try agents()
        try part(proposal(#"T"#, #","mode":"plan""#))
        let card = try card()
        #expect(card.isPlan)
        card.isPlan = false
        card.model = "opus"
        card.title = "  Mine "
        backend.onStart = { try? await Task.sleep(for: .milliseconds(20)) }
        async let first: Void = model.start(card, inBackground: false)
        async let second: Void = model.start(card, inBackground: false)
        _ = await (first, second)
        // The daemon has not told of it yet.
        #expect(model.card == nil)
        model.approve(inBackground: false)
        await settle()
        #expect(backend.calls == ["start intake 2"])
        #expect(backend.started.map(\.title) == ["Mine"])
        #expect(backend.started.map(\.model) == ["opus"])
        #expect(backend.started.map(\.mode) == [nil])
        #expect(model.selected == .intake)
        model.update(
            try decode(#"[{"id":"new","projectId":2,"hosted":true,"state":"running"}]"#) as [Agent])
        #expect(model.selected == .agent("new"))
    }

    @Test func inTheBackgroundTheTabStays() async throws {
        try agents()
        try part(proposal())
        await model.start(try card(), inBackground: true)
        #expect(model.note == "Started “T” in the background.")
        try agents("next")
        try part(agent: "next", blank: true)
        #expect(model.selected == .intake)
    }

    @Test func aFailedStartKeepsTheCard() async throws {
        try agents()
        try part(proposal())
        let card = try card()
        card.brief = "mine"
        backend.refusal = CallError(message: "taken")
        // Another came meanwhile.
        backend.onStart = { [model] in
            model.update(intakes: 
                try! decode(
                    #"[{"project":2,"agent":"in","startedAt":5,"proposal":\#(proposal("Two", at: 2))}]"#
                ))
        }
        await model.start(card, inBackground: false)
        #expect(model.card === card)
        #expect(card.error == "taken" && card.brief == "mine" && card.newer?.title == "Two")
        #expect(!card.isReady)
    }

    @Test func escapeEndsTheTurnBeforeTheCard() async throws {
        try agents("in", "running")
        try part(proposal())
        let card = try card()
        model.escape()
        await settle()
        #expect(backend.calls == ["interrupt in"])
        try agents()
        // The first only leaves the field.
        card.brief = "mine"
        model.escape(from: card)
        await settle()
        #expect(backend.calls.count == 1)
        model.escape()
        model.escape()
        await settle()
        #expect(backend.calls == ["interrupt in", "dismiss intake 2 1"])
        #expect(model.card == nil)
        try part(proposal("Two", at: 2))
        #expect(model.card?.title == "Two")
    }

    @Test func aPromptOnItsWayKeepsTheCard() async throws {
        try agents()
        try part(proposal())
        model.draft = "smaller"
        backend.onPrompt = { [model] in model.escape() }
        await model.send()
        await settle()
        #expect(backend.calls == ["prompt in smaller"])
    }

    @Test func aCloseThatCrossesAnotherLeavesThat() async throws {
        try agents()
        try part(proposal())
        let card = try card()
        backend.refusal = CallError(message: "it was replaced")
        backend.onDismiss = { [model] in
            model.update(intakes: 
                try! decode(
                    #"[{"project":2,"agent":"in","startedAt":5,"proposal":\#(proposal("Two", at: 2))}]"#
                ))
        }
        model.close(card)
        await settle()
        #expect(model.card?.title == "Two" && model.card?.isIdle == true)
        #expect(model.error == nil)
    }

    @Test func theKeyboardLeavesWithTheCard() async throws {
        try agents()
        try part(proposal())
        try card().hasKeyboard = true
        let before = focused.count
        try part()
        #expect(model.card == nil)
        #expect(focused.count == before + 1)
    }

    @Test func aSessionProposesToo() async throws {
        try agents(session: #","proposal":\#(proposal("Split", at: 7))"#)
        try part(proposal())
        #expect(model.card?.title == "T")
        model.select(.agent("a"))
        let card = try card()
        #expect(card.title == "Split" && card.source == .session)
        backend.onStart = { [model] in model.select(.intake) }
        await model.start(card, inBackground: false)
        #expect(backend.calls == ["start a"])
        // The user went elsewhere meanwhile.
        #expect(model.selected == .intake)
        #expect(model.note == nil)
        model.select(.agent("a"))
        #expect(model.note == "Started “Split” in the background.")
        try agents(session: #","proposal":\#(proposal("More", at: 8))"#)
        model.close(try self.card())
        await settle()
        #expect(backend.calls.last == "dismiss a 8")
    }

    @Test func aPlanIsAnsweredBeforeTheCard() async throws {
        try agents(session: #","proposal":\#(proposal())"#)
        model.select(.agent("a"))
        _ = model.conversation(of: "a")
        model.receive(
            .message(
                agent: "a",
                try decode(
                    #"{"id":"r","at":1,"kind":"request","request":{"id":1,"kind":"plan","toolUseId":"t","input":{"plan":"x"}}}"#
                )))
        _ = try card()
        await settle()
        model.approve(inBackground: true)
        model.approve(inBackground: false)
        await settle()
        #expect(backend.answers.map(\.decision) == [.approvePlan])
        #expect(backend.started.isEmpty)
    }

    @Test func aKeyMeantForThePlanStartsNothing() async throws {
        let plan = #"{"id":"r","at":1,"kind":"request","request":{"id":1,"kind":"plan","toolUseId":"t","input":{"plan":"x"}}}"#
        try agents(session: #","proposal":\#(proposal())"#)
        model.select(.agent("a"))
        _ = model.conversation(of: "a")
        model.receive(.message(agent: "a", try decode(plan)))
        let card = try card()
        #expect(model.plan != nil)
        let arrived = card.arrived
        model.receive(
            .message(agent: "a", try decode(#"{"id":"d","at":2,"kind":"requestClosed","requestId":1,"outcome":"approved"}"#)))
        #expect(model.plan == nil)
        // At once: tests of other suites can take longer than the grace.
        #expect(card.arrived > arrived)
        #expect(backend.started.isEmpty)
        card.arrived = .now - .seconds(1)
        model.approve(inBackground: false)
        await settle()
        #expect(backend.started.count == 1)
    }

    @Test func escapeLeavesTheChoiceOfAProposal() async throws {
        try agents("in", "running")
        try part(proposal())
        let card = try card()
        card.title = "mine"
        try part(proposal("Two", at: 2))
        model.escape()
        await settle()
        #expect(backend.calls == ["interrupt in"])
        try agents()
        model.escape(from: card)
        model.escape()
        await settle()
        #expect(backend.calls.count == 1)
        #expect(card.title == "mine" && card.newer?.title == "Two")
    }

    @Test func aModelIsForTheCardItWasOfferedOn() throws {
        try agents()
        try part(proposal())
        let card = try card()
        try part(proposal("Two", at: 2))
        card.choose(model: "opus", for: 1)
        #expect(card.model == nil)
        card.choose(model: "opus", for: 2)
        #expect(card.model == "opus")
    }

    @Test func aChoiceInASheetIsForTheConversationItWasAskedOf() async throws {
        try agents()
        try part()
        var swap = true
        model.onBypass = { [model] _ in
            if swap {
                model.update(
                    try! decode(#"[{"id":"next","projectId":2,"hosted":true,"state":"idle","intake":true}]"#) as [Agent])
                model.update(intakes: try! decode(#"[{"project":2,"agent":"next"}]"#))
            }
            return true
        }
        model.choose(mode: Choices.bypass, on: .intake)
        await settle()
        #expect(model.agent?.id == "next" && backend.calls.isEmpty)
        swap = false
        model.choose(mode: Choices.bypass, on: .intake)
        await settle()
        #expect(backend.calls == ["mode next bypassPermissions confirmed"])
    }

    // MARK: Prompts that wait

    /// As the daemon has them: the prompts pass to the next conversation.
    private func next(unsent: String) throws {
        model.update(
            try decode(
                #"[{"id":"next","projectId":2,"hosted":true,"state":"idle","intake":true,"live":{"unsent":[\#(unsent)]}}]"#
            ) as [Agent])
        try part(agent: "next", blank: true)
    }

    @Test func whatWaitedComesBackFromTheNextConversation() async throws {
        model.update(
            try decode(
                #"[{"id":"in","projectId":2,"hosted":true,"state":"running","intake":true,"live":{"queued":[{"uuid":"1","text":"one","midTurn":true},{"uuid":"2","text":"two","midTurn":true}]}}]"#
            ) as [Agent])
        try part()
        model.draft = "typed"
        model.closeIntake()
        await settle()
        // The daemon keeps what waits.
        #expect(backend.calls == ["intake close 2"])
        backend.back = [
            UnsentPrompt(uuid: "1", text: "one"), UnsentPrompt(uuid: "2", text: "two", attachments: [Staged(id: "f")]),
        ]
        try next(unsent: #"{"uuid":"1"},{"uuid":"2"}"#)
        await settle()
        #expect(model.draft == "one\n\ntwo\n\ntyped")
        #expect(model.chips.map(\.id) == ["f"])
        #expect(model.error == "The orchestrator had not taken 2 replies: they are back in the box.")
    }

    @Test func anEditOutlivesItsConversation() async throws {
        model.update(
            try decode(
                #"[{"id":"in","projectId":2,"hosted":true,"state":"running","intake":true,"live":{"queued":[{"uuid":"1","text":"text 1","midTurn":true}]}}]"#
            ) as [Agent])
        try part()
        model.queue.edit("1")
        await settle()
        model.queue.type("better")
        backend.back = [UnsentPrompt(uuid: "1", text: "text 1", truncated: true)]
        // First it is gone, then there is another.
        model.update([Agent]())
        #expect(model.queue.edit == nil)
        try next(unsent: #"{"uuid":"1"}"#)
        await settle()
        #expect(model.draft == "better")
        #expect(model.error == "The orchestrator had not taken your reply: it is back in the box.")
    }

    @Test func oneThatEndedBeforeItGaveThemBackIsNoError() async throws {
        backend.unsentFailure = CallError(message: "no agent in", code: -32001)
        try part()
        model.update(
            try decode(
                #"[{"id":"in","projectId":2,"hosted":true,"state":"idle","intake":true,"live":{"unsent":[{"uuid":"1"}]}}]"#
            ) as [Agent])
        await settle()
        #expect(model.error == nil)
        backend.unsentFailure = nil
        backend.given = ["lost"]
        try next(unsent: #"{"uuid":"1"}"#)
        await settle()
        #expect(model.draft == "lost")
    }

    @Test func whatComesLateForAnEndedConversationIsShown() async throws {
        try agents()
        try part()
        backend.given = ["late"]
        model.update(
            try decode(
                #"[{"id":"in","projectId":2,"hosted":true,"state":"idle","intake":true,"live":{"unsent":[{"uuid":"1"}]}}]"#
            ) as [Agent])
        // It ends before the answer is here.
        try agents("next")
        try part(agent: "next", blank: true)
        await settle()
        #expect(model.draft == "late")
        model.queue.onError("too late", "in")
        #expect(model.error == "too late")
    }

    // MARK: The conversation

    @Test func aBriefFromIntakeIsFolded() async throws {
        try agents()
        backend.fromIntake = ["a"]
        let conversation = model.conversation(of: "a")
        conversation.list.frame = NSRect(x: 0, y: 0, width: 600, height: 400)
        conversation.list.layoutSubtreeIfNeeded()
        model.receive(
            .history(
                try decode(
                    #"{"agent":"a","items":[{"id":"1","at":1,"kind":"prompt","text":"Goal: x\n\nKnown: y"},{"id":"2","at":1,"kind":"prompt","text":"hi"}]}"#
                )))
        await settle()
        #expect(conversation.state.brief == "1")
        #expect(conversation.tally.text == "turn 2")
        let writer = RowWriter(style: RowStyle(Theme()))
        let row = conversation.state.rows[0]
        #expect(
            writer.content(of: row, .init(isBrief: true)).text.string
                == "brief · from project intake\nGoal: x\n… 1 more line")
        #expect(
            writer.content(of: row, .init(expanded: ["1"], isBrief: true)).text.string
                .hasSuffix("Known: y\nshow less"))
    }

    @Test func whatBecameOfACardIsALineUnderThePrompt() throws {
        let item: Item = try decode(
            #"{"id":"1","at":1,"kind":"prompt","text":"","receipts":[{"status":"proposal_started","ok":true,"text":"Started “T”","created":false,"agent":"a"},{"status":"proposal_closed","ok":true,"text":"Closed “U”","created":false}]}"#
        )
        let text = RowWriter(style: RowStyle(Theme())).content(of: item, .init()).text.string
        #expect(text == "✓ Started “T”\nClosed “U”")
    }

    // MARK: The protocol, as strata-agents writes it

    @Test func theDaemonsWordsAreRead() throws {
        let blank: [Intake] = try decode(
            """
        [{"agent":"claude-code:30b60a0d-f099-4a4a-8826-28bdd5a0c0a9","githubReceipt":null,"githubWrite":null,\
        "idea":null,"ideas":[],"ideasTotal":0,"lastActivity":1798607715222,"message":null,"messageReceipt":null,\
        "project":1,"prompts":0,"proposal":{"branch":"lock-footer","brief":"Goal: x","model":null,\
        "proposedAt":1798607715223,"title":"Lock footer"},"remote":false,"snapshot":{"branch":"main",\
        "commits":["init"],"ideas":[],"ideasTotal":0,"orphans":[],"orphansTotal":0,"projectName":"strata",\
        "sessions":[],"sessionsTotal":0,"sync":{"default":null,"fetchError":null,"outcome":{"behind":null,\
        "kind":"skipped","reason":{"why":"noOrigin"}}},"takenAt":1798607715204},"startedAt":null}]
        """)
        #expect(blank[0].project == 1 && blank[0].startedAt == nil)
        #expect(
            blank[0].proposal
                == Proposal(
                    title: "Lock footer", branch: "lock-footer", brief: "Goal: x", proposedAt: 1_798_607_715_223))
        #expect(blank[0].snapshot?.sessions == [])
        struct Resumed: Decodable { var intake: Intake }
        let resumed: Resumed = try decode(
            """
        {"intake":{"agent":"claude-code:8b424452-d365-4fc8-82d0-3493f586f80a","githubReceipt":null,\
        "githubWrite":null,"idea":1,"ideas":[{"brief":"search box","createdAt":1798607717171,"id":2,\
        "title":"search box","touchedAt":1798607717171}],"ideasTotal":1,"lastActivity":1798607717189,\
        "message":null,"messageReceipt":null,"project":1,"prompts":0,"proposal":null,"remote":false,\
        "snapshot":{"branch":"main","commits":["init"],"ideas":[{"brief":"search box","createdAt":1798607717171,\
        "id":2,"title":"search box","touchedAt":1798607717171}],"ideasTotal":1,"orphans":[],"orphansTotal":0,\
        "projectName":"strata","sessions":[{"agent":"claude-code:e7a25479-6769-4179-bb43-015a44b9c78f",\
        "branch":"group-the-drawer","brief":"Group the drawer","diff":{"deletions":0,"files":0,"insertions":0},\
        "lastActivity":1798607717065,"state":"running","title":"group-the-drawer"}],"sessionsTotal":1,\
        "sync":{"default":null,"fetchError":null,"outcome":{"behind":null,"kind":"skipped",\
        "reason":{"why":"noOrigin"}}},"takenAt":1798607717207},"startedAt":1798607716922},\
        "parked":{"brief":"search box","createdAt":1798607717171,"endedAt":null,"id":2,"project":1,\
        "session":"aff1bee5-79f4-4075-8b27-bc6279c5d951","status":"parked","title":"search box",\
        "touchedAt":1798607717171}}
        """)
        #expect(resumed.intake.startedAt != nil && resumed.intake.proposal == nil)
        #expect(resumed.intake.ideas?.map(\.id) == [2])
        #expect(resumed.intake.snapshot?.sessions.first?.title == "group-the-drawer")
        let proposer: Agent = try decode(
            """
        {"adapter":"claude-code","adapterLabel":"Claude Code","awaitingReview":false,"branch":"go",\
        "cwd":"/p/strata-wt/go","detail":"go","ended":false,"handedOffAt":null,"hosted":true,\
        "id":"claude-code:476fb4c5-6c51-4295-b633-4232bb6c10a0","intake":false,"limit":null,\
        "live":{"context":null,"costUsd":0.0,"held":[],"queued":[],"tasks":[],"todos":[],"tokens":0,"tool":null,\
        "turnEndedAt":null,"turnStartedAt":1798607716290,"unsent":[]},"model":null,"name":"go",\
        "permissionMode":null,"pid":null,"project":"1","projectId":1,"projectName":"strata",\
        "proposal":{"branch":"sound-volume","brief":"Goal: per-app volume","mode":"plan","model":null,\
        "proposedAt":1798607716404,"title":"Sounds: volume"},"pullRequest":null,"relay":false,"remote":false,\
        "resumeAt":null,"reviewedAt":null,"session":"476fb4c5-6c51-4295-b633-4232bb6c10a0","since":1798607716290,\
        "startedAt":1798607716290,"state":"running","suggestion":null,"title":"go","updatedAt":1798607716290,\
        "worktree":"/p/strata-wt/go"}
        """)
        #expect(proposer.proposal?.mode == "plan" && proposer.intake == false)
    }

    @Test func theCardIsSentAsEdited() throws {
        let card = Proposal(title: "T", branch: "b", brief: "x\n\"y\"", model: "opus", mode: "plan", proposedAt: 1)
        func sent(_ start: ProposalStart) throws -> NSDictionary? {
            try JSONSerialization.jsonObject(with: JSONEncoder().encode(start)) as? NSDictionary
        }
        let fields: [String: AnyHashable] = ["title": "T", "branch": "b", "brief": "x\n\"y\"", "model": "opus", "mode": "plan"]
        #expect(try sent(ProposalStart(card, project: 2)) == fields.merging(["project": 2]) { $1 } as NSDictionary)
        #expect(try sent(ProposalStart(card, agent: "a")) == fields.merging(["agent": "a"]) { $1 } as NSDictionary)
    }

    // MARK: Fields

    @Test func aFieldGivesTheCardItsKeys() throws {
        let view = CardTextView(usingTextLayoutManager: false)
        var keys: [CardField.Key] = []
        view.onKey = { keys.append($0) }
        func press(_ characters: String, _ code: UInt16, _ flags: NSEvent.ModifierFlags = [], held: Bool = false) throws {
            view.keyDown(
                with: try #require(
                    NSEvent.keyEvent(
                        with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0,
                        context: nil, characters: characters, charactersIgnoringModifiers: characters,
                        isARepeat: held, keyCode: code)))
        }
        try press("\r", 36, .command)
        try press("\r", 36, .command, held: true)
        try press("\r", 36, [.control, .shift])
        try press("\u{1B}", 53)
        try press("\u{1B}", 53, held: true)
        try press("\t", 48)
        try press("\u{19}", 48, .shift)
        try press("\r", 36)
        #expect(keys == [.submit, .submitInBackground, .escape, .next, .previous])
        #expect(view.string == "")
        // Enter is a line of its own in the brief.
        view.isLong = true
        let window = NSWindow(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = view
        window.makeFirstResponder(view)
        try press("\r", 36)
        #expect(view.string == "\n")
    }
}
