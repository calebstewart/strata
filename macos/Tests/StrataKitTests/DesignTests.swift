import AppKit
import Testing
import WebKit

@testable import StrataKit

/// As `DesignInfo` is written by the daemon (crates/strata-agents/src/design.rs).
func design(
    of agent: String = "a", _ name: String = "mock.html", in tree: Tree? = nil, rev: Int = 1, opened: Int = 10,
    remote: Bool = false, project: Int? = 2, plan: Int? = nil, id: Int = 3, notes: [String] = []
) throws -> Design {
    let worktree = tree?.worktree ?? "/w"
    let revisions = (1...rev).reversed().map {
        #"{"rev":\#($0),"summary":"change \#($0)","openedAt":\#($0 * 60000)}"#
    }
    return try decode(
        #"""
        {"design":\#(id),"designTitle":"Mock","agent":"\#(agent)","title":"fix it","project":\#(project.map(String.init) ?? "null"),
        "worktree":"\#(worktree)","file":"\#(worktree)/.strata/design/\#(name)","path":".strata/design/\#(name)",
        "rev":\#(rev),"revSummary":"change \#(rev)","revisions":[\#(revisions.joined(separator: ","))],
        "openedAt":5,"lastOpenedAt":\#(opened),"remote":\#(remote),"approved":false,"planRequest":\#(plan.map(String.init) ?? "null"),"notes":[\#(notes.joined(separator: ","))]}
        """#)
}

func parts(_ designs: [Design]) -> Parts {
    var parts = Parts()
    parts.designs = Dictionary(uniqueKeysWithValues: designs.map { ($0.agent, $0) })
    return parts
}

private func settle(_ milliseconds: Int = 40) async { try? await Task.sleep(for: .milliseconds(milliseconds)) }

private func wait(_ what: () -> Bool) async {
    for _ in 0..<200 where !what() { await settle(20) }
}

@Suite struct DesignStateTests {
    @Test func theStateIsReadAsTheDaemonSendsIt() throws {
        let update: Update = try decode(
            ##"{"params":{"part":"designs","value":{"a":{"design":7,"designTitle":"T","agent":"a","title":"s","project":null,"worktree":"/w","file":"/w/x.html","path":"x.html","rev":2,"revSummary":"","revisions":[{"rev":2,"summary":"","openedAt":2},{"rev":1,"summary":"first","openedAt":1}],"openedAt":1,"lastOpenedAt":2,"remote":false,"approved":false,"notes":[{"id":4,"kind":"element","selector":"#a","tag":"p","excerpt":"x","note":"n","box":[0.0,0.0,1.5,1.0],"createdAt":1,"sentAt":null}]}}}}"##)
        let design = try #require(update.parts.designs?["a"])
        #expect(design.rev == 2 && design.project == nil && design.notes.map(\.id) == [4])
        #expect(design.notes[0].anchor == NoteInput(kind: "element", selector: "#a", tag: "p", excerpt: "x", box: [0, 0, 2, 1]))
        let record: DesignRecord = try decode(
            #"{"id":1,"agent":"a","session":"s","project":2,"title":"","path":"x.html","file":"/w/x.html","rev":1,"createdAt":1,"lastOpenedAt":2,"shown":true,"missing":false}"#)
        #expect(record.name == "x.html")
        #expect(Parts.names.contains("designs"))
    }

    @Test func revisionsReadAsOnLinux() throws {
        let now = Date(timeIntervalSince1970: 60 * 5)
        let revisions = try design(rev: 2).revisions
        #expect(
            revisions.map { DesignModel.line(of: $0, now: now) }
                == ["rev 2  ·  change 2  ·  3 min ago", "rev 1  ·  change 1  ·  4 min ago"])
    }

    /// The names an agent is told of are the ones a page gets.
    @Test func everyThemeVariableIsThere() throws {
        let file = URL(filePath: #filePath).deletingLastPathComponent()
            .appending(path: "../../../sidecar/strata_sidecar/design.py").standardized
        let source = try String(contentsOf: file, encoding: .utf8)
        let start = try #require(source.range(of: "THEME_VARIABLES"))
        let names = source[start.lowerBound...].prefix(4000).matches(of: /--strata-[a-z0-9-]+[a-z0-9]/)
        #expect(Set(names.map { String($0.output) }).isSubset(of: Set(DesignPage.variables(of: Theme()).keys)))
        #expect(names.count > 10)
    }

    @Test func theSessionInFrontIsReported() async throws {
        let backend = FakeAgents()
        let focus = SessionFocus(backend: backend)
        focus.look(at: "a")
        await settle()
        #expect(backend.calls == [])
        focus.update(connected: true)
        await settle()
        focus.look(at: "b")
        // Only where it ends up counts.
        focus.look(at: "c")
        await settle()
        focus.look(at: nil)
        await settle()
        #expect(backend.calls == ["focus a true", "focus c true", "focus c false"])
        // The daemon forgets it with the connection.
        focus.look(at: "a")
        await settle()
        focus.update(connected: false)
        focus.update(connected: true)
        await settle()
        #expect(backend.calls.suffix(2) == ["focus a true", "focus a true"])
        // A refusal is not asked again and again.
        backend.refusal = CallError(message: "no")
        focus.look(at: "b")
        await settle()
        #expect(backend.calls.count { $0 == "focus b true" } == 1)
    }
}

@Suite(.serialized, .enabled("WebKit does not run in this build") { await WebKitProbe.runs() }) struct DesignWindowTests {
    private let tree: Tree
    private let backend = FakeAgents()
    private let shown = ShownDesigns()
    private let windows: DesignWindows

    init() throws {
        DesignWindows.retry = .milliseconds(5)
        tree = try Tree()
        windows = DesignWindows(backend: backend, designs: shown, theme: Theme())
        _ = NSApplication.shared
        windows.present = { _ in }
        windows.update(connected: true)
        try tree.write("mock.html", "<p>one</p>")
    }

    private func update(_ designs: [Design]) {
        shown.update(parts(designs))
        windows.update(parts(designs))
    }

    /// Ends the test without its windows.
    private func end() { update([]) }

    private func text(_ window: DesignWindow) async -> String? {
        await window.model.page?.run("document.body.textContent.trim()")
    }

    @Test func aWindowComesAndGoesWithItsDesign() async throws {
        let before = NSApp.keyWindow
        let one = try design(in: tree)
        update([one, try design(of: "b", in: tree)])
        #expect(windows.windows.keys.sorted() == ["a", "b"])
        let window = try #require(windows.windows["a"])
        #expect(!window.isKeyWindow && NSApp.keyWindow === before)
        #expect(window.title == "Design · ? · fix it")
        await wait { shown.isLoaded(one) }
        #expect(shown.isLoaded(one))
        #expect(shown.windows == ["a", "b"])
        #expect(await text(window) == "one")
        #expect(!window.isKeyWindow)
        // The agent closed it: that is not said to the daemon again.
        update([try design(of: "b", in: tree)])
        #expect(windows.windows.keys.sorted() == ["b"])
        await settle()
        #expect(!backend.calls.contains("close a"))
        end()
        #expect(shown.loaded.isEmpty && shown.windows.isEmpty)
    }

    @Test func aMinimizedPageIsNotSeen() async throws {
        let one = try design(in: tree)
        update([one])
        let window = try #require(windows.windows["a"])
        await wait { shown.isSeen(one) }
        #expect(shown.isSeen(one))
        // As AppKit says it: the tests put no window in the user's Dock.
        window.windowDidMiniaturize(Notification(name: NSWindow.didMiniaturizeNotification))
        #expect(shown.isLoaded(one) && !shown.isSeen(one))
        // Opened again there, it is loaded, and still not seen.
        let two = try design(in: tree, rev: 2, opened: 20)
        update([two])
        await wait { shown.isLoaded(two) }
        #expect(shown.isLoaded(two) && !shown.isSeen(two))
        window.windowDidDeminiaturize(Notification(name: NSWindow.didDeminiaturizeNotification))
        #expect(shown.isSeen(two))
        end()
    }

    @Test func withoutTheSwitchesAPageWaitsToBeAllowed() async throws {
        let switches = DesignPage.switches
        defer { DesignPage.switches = switches }
        #expect(DesignPage.cannotConfine == nil)
        DesignPage.switches.append(("_setGoneSinceThen:", "goneSinceThen"))
        let one = try design(in: tree)
        update([one])
        let model = try #require(windows.windows["a"]).model
        await wait { model.problem != nil }
        #expect(
            model.problem == "Cannot show .strata/design/mock.html: this version of WebKit can't keep it off the "
                + "network. Press Allow to show it anyway.")
        #expect(model.page == nil && !shown.isSeen(one))
        let allowed = try design(in: tree, opened: 11, remote: true)
        update([allowed])
        await wait { shown.isSeen(allowed) }
        #expect(model.problem == nil && model.page?.isRemote == true)
        end()
    }

    @Test func itGoesToItsProjectsWorkspace() async throws {
        var left = 3
        backend.onPlace = {
            left -= 1
            if left > 0 { throw CallError(message: "no window", code: -32001) }
        }
        update([try design(in: tree), try design(of: "b", in: tree, project: nil)])
        await wait { backend.calls.contains("place 2") }
        #expect(backend.calls.filter { $0.hasPrefix("place") } == ["place 2"])
        end()
    }

    @Test func closingItClosesTheDesign() async throws {
        update([try design(in: tree)])
        windows.windows["a"]?.performClose(nil)
        #expect(windows.windows.isEmpty)
        // Before the daemon has said so.
        update([try design(in: tree)])
        #expect(windows.windows.isEmpty)
        await settle()
        #expect(backend.calls.filter { $0 == "close a" }.count == 1)
        // The agent opens it again.
        update([try design(in: tree, rev: 2, opened: 20)])
        #expect(windows.windows.count == 1)

        // Closed without a daemon, it is closed when that is back, unless it
        // was opened again.
        backend.calls = []
        windows.update(connected: false)
        #expect(windows.windows.count == 1)
        windows.windows["a"]?.performClose(nil)
        await settle()
        #expect(backend.calls.isEmpty)
        windows.update(connected: true)
        #expect(backend.calls.isEmpty)
        update([try design(in: tree, rev: 2, opened: 20)])
        await settle()
        #expect(backend.calls == ["close a"] && windows.windows.isEmpty)
        windows.update(connected: false)
        windows.update(connected: true)
        backend.calls = []
        update([try design(in: tree, rev: 3, opened: 30)])
        await settle()
        #expect(!backend.calls.contains("close a") && windows.windows.count == 1)
        end()
    }

    @Test func itsKeysAreBeforeThePages() async throws {
        update([try design(in: tree)])
        let window = try #require(windows.windows["a"])
        // Only of the window in front.
        let close = try #require(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: .command, timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: "w", charactersIgnoringModifiers: "w",
                isARepeat: false, keyCode: 13))
        _ = window.performKeyEquivalent(with: close)
        #expect(windows.windows.count == 1)
        end()
    }

    @Test func aChangeIsShownInPlace() async throws {
        let tall = "<div style='height: 5000px'>%</div><p data-strata-revision=2>x</p>"
        try tree.write("mock.html", tall.replacing("%", with: "one"))
        let first = try design(in: tree)
        update([first])
        let window = try #require(windows.windows["a"])
        let model = window.model
        await wait { shown.isLoaded(first) }
        #expect(model.notes.places.changes == 0)
        let _: Bool? = await model.page?.run("scrollTo(0, 1200), true")
        let page = model.page

        // The file alone, by a new one in its place.
        try tree.write("mock.html", tall.replacing("%", with: "two"))
        await wait { !shown.isLoaded(first) }
        #expect(!shown.isLoaded(first))
        await wait { shown.isLoaded(first) }
        #expect(await text(window)?.hasPrefix("two") == true)
        #expect(await model.page?.scrolled()?.y == 1200)
        // The same file, written to again.
        let file = try FileHandle(forWritingTo: tree.designs.appending(path: "mock.html"))
        try file.write(contentsOf: Data(tall.replacing("%", with: "six").utf8))
        await wait { !shown.isLoaded(first) }
        await wait { shown.isLoaded(first) }
        #expect(await text(window)?.hasPrefix("six") == true)

        // Opened again: a revision, which is not the one that was seen.
        let second = try design(in: tree, rev: 2, opened: 20)
        update([second])
        #expect(!shown.isLoaded(second))
        await wait { shown.isLoaded(second) }
        #expect(await model.page?.scrolled()?.y == 1200)
        await wait { model.notes.places.changes == 1 }
        #expect(model.notes.places.changes == 1)
        #expect(model.page === page)
        #expect(!window.isKeyWindow)

        // Allowing remote loads takes another page, at the same place.
        model.allowRemote()
        await settle()
        #expect(backend.calls.contains("allow a"))
        let third = try design(in: tree, rev: 2, opened: 21, remote: true)
        update([third])
        await wait { shown.isLoaded(third) }
        #expect(model.page !== page && model.page?.isRemote == true)
        #expect(await model.page?.scrolled()?.y == 1200)
        end()
    }

    @Test func aPageThatIsGoneSaysSoUntilItIsBack() async throws {
        let first = try design(in: tree)
        update([first])
        let model = try #require(windows.windows["a"]).model
        await wait { shown.isLoaded(first) }
        try FileManager.default.removeItem(atPath: tree.path("mock.html"))
        try FileManager.default.createSymbolicLink(
            atPath: tree.path("mock.html"), withDestinationPath: tree.root.appending(path: "secret.txt").path)
        await wait { model.problem != nil }
        #expect(
            model.problem
                == "Cannot show .strata/design/mock.html: it is not an .html file inside the worktree (any more).")
        #expect(model.page == nil && !shown.isLoaded(first))
        try FileManager.default.removeItem(atPath: tree.path("mock.html"))
        try tree.write("mock.html", "back")
        await wait { shown.isLoaded(first) }
        #expect(model.problem == nil)
        end()
    }

    @Test func aPageWhoseProcessDiedIsReloaded() async throws {
        let first = try design(in: tree)
        update([first])
        let model = try #require(windows.windows["a"]).model
        await wait { shown.isLoaded(first) }
        let process = try #require(model.page?.view.value(forKey: "_webProcessIdentifier") as? Int32)
        #expect(process > 0)
        kill(process, SIGKILL)
        await wait { model.problem != nil }
        #expect(model.problem == "The page's renderer stopped.")
        #expect(!shown.isLoaded(first))
        model.reload()
        await wait { shown.isLoaded(first) }
        #expect(model.problem == nil && model.page != nil)
        end()
    }
}

/// Plan mode with a design, from the first one to the approval.
@Suite(.serialized) struct DesignRoundTests {
    private let backend = FakeAgents()
    private let designs = ShownDesigns()
    private let model: AgentModel
    private let conversation: ConversationModel

    init() throws {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme(), designs: designs)
        model.update([try Self.agent("plan")])
        model.select(.agent("a"))
        conversation = model.conversation(of: "a")
    }

    private static func agent(_ mode: String, _ state: String = "running") throws -> Agent {
        try decode(
            #"{"id":"a","projectId":2,"hosted":true,"state":"\#(state)","permissionMode":"\#(mode)","worktree":"/w"}"#)
    }

    /// The request as the conversation has it, from when it was asked.
    private func ask(
        _ id: Int, target: String? = nil, own: Bool = false, input: String = ##"{"plan":"# Do it"}"##,
        more: String = ""
    ) throws -> RequestModel {
        let request = Self.request(id, target: target, own: own, input: input, more: more)
        model.receive(
            .message(
                agent: "a", try decode(#"{"id":"request:\#(id)","at":1,"kind":"request","request":\#(request)}"#)))
        return try #require(conversation.requests["request:\(id)"])
    }

    private static func request(
        _ id: Int, target: String?, own: Bool, input: String = "{}", more: String = ""
    ) -> String {
        #"{"id":\#(id),"kind":"plan","agent":"a","toolUseId":"t\#(id)","tool":"ExitPlanMode","summary":"Do it","input":\#(input)"#
            + (target.map { #","target":"\#($0)""# } ?? "") + (own ? #","ownDesign":true"# : "") + more + "}"
    }

    /// The request as the daemon's state has it now.
    private func waits(_ id: Int, target: String?, own: Bool, more: String = "") throws {
        var parts = Parts()
        parts.agentRequests = try decode("[\(Self.request(id, target: target, own: own, more: more))]")
        designs.update(parts)
    }

    private func close(_ id: Int, _ outcome: String) throws {
        model.receive(
            .message(
                agent: "a",
                try decode(
                    #"{"id":"request:\#(id):closed","at":2,"kind":"requestClosed","requestId":\#(id),"outcome":"\#(outcome)"}"#
                )))
        var parts = Parts()
        parts.agentRequests = []
        designs.update(parts)
    }

    private func show(_ design: Design) {
        designs.update(parts([design]))
        designs.set(loaded: design.lastOpenedAt, for: design.agent)
        designs.set(window: true, for: design.agent)
    }

    /// Its window closes with it.
    private func hide() {
        designs.set(window: false, for: "a")
        designs.update(parts([]))
    }

    private let path = ".strata/design/mock.html"

    @Test func aDesignIsRevisedAndApproved() async throws {
        // The agent opens one, and asks to have it approved.
        #expect(model.chosenMode == "plan")
        show(try design())
        let first = try ask(1, target: path, own: true)
        await settle()
        #expect(first.isOwnDesign && first.canApprove && !first.isTextOpen)
        #expect(model.plan === first)

        // Enter keeps designing, with what was typed.
        model.draft = "bigger buttons"
        await model.send()
        #expect(backend.answers == [RequestAnswer(id: first.request.id, decision: .deny, reason: "bigger buttons")])
        try close(1, "keptPlanning")
        #expect(model.plan == nil)

        // It revises, and asks before that revision is loaded.
        let second = try design(rev: 2, opened: 20)
        designs.update(parts([second]))
        let plan = try ask(2, target: path, own: true)
        await settle()
        #expect(plan.shownPlan?.rev == 2 && !plan.canApprove)
        model.draft = "and tests"
        await model.answer(plan, approve: true)
        #expect(backend.answers.count == 1)
        #expect(model.error == "See the design before approving.")
        #expect(model.draft == "and tests")

        designs.set(loaded: 20, for: "a")
        #expect(plan.canApprove)
        await model.answer(plan, approve: true)
        #expect(
            backend.answers.last
                == RequestAnswer(
                    id: plan.request.id, decision: .approvePlan, text: "and tests", pullRequest: true,
                    codeReview: false, notes: []))
        #expect(model.draft == "")

        // It builds: the mode follows, and the agent closes the design.
        try close(2, "approved")
        model.update([try Self.agent("acceptEdits")])
        designs.update(parts([]))
        #expect(model.chosenMode == "acceptEdits")
        #expect(designs.all.isEmpty && designs.loaded.isEmpty && model.plan == nil)
    }

    @Test func aRevisionOpenedWhileItWaitsMustBeSeen() async throws {
        show(try design())
        let plan = try ask(1, target: path, own: true)
        #expect(plan.canApprove)
        // The daemon opens what the agent changed since.
        designs.update(parts([try design(rev: 2, opened: 20)]))
        #expect(!plan.canApprove)
        designs.set(loaded: 10, for: "a")
        #expect(!plan.canApprove)
        designs.set(loaded: 20, for: "a")
        #expect(plan.canApprove)
        // The file changes: what is loaded is not it.
        designs.set(loaded: nil, for: "a")
        #expect(!plan.canApprove)
        // Another design of the agent's that is opened is what it is about
        // then, as an approval would name it.
        designs.set(loaded: 20, for: "a")
        let other = ".strata/design/other.html"
        try waits(1, target: other, own: true)
        designs.update(parts([try design("other.html", rev: 1, opened: 30)]))
        #expect(plan.planPath == other && plan.shownPlan != nil && !plan.canApprove)
        designs.set(loaded: 30, for: "a")
        #expect(plan.canApprove)
    }

    private let page = ".strata/design/plan.html"

    @Test(arguments: [##"{"plan":"# Do it"}"##, "{}"])
    func aDesignClosedWhileItsPlanWaitsMustBeShownAgain(input: String) async throws {
        show(try design(rev: 2))
        let plan = try ask(1, target: path, own: true, input: input)
        #expect(plan.canApprove && plan.whyNot == nil)
        // The daemon names the plan's own page again, if it has text.
        hide()
        let closed = #","closedDesign":{"design":3,"path":"\#(path)","rev":2}"#
        try waits(1, target: input == "{}" ? nil : page, own: false, more: closed)
        #expect(plan.isOwnDesign && plan.planPath == path && plan.hidesPage)
        #expect(!plan.canApprove && !plan.isTextOpen)
        #expect(plan.whyNot == "The design was closed. Show it again before approving it.")
        // Neither its text nor an old page of a plan will do.
        plan.toggleText()
        #expect(!plan.canApprove)
        await model.answer(plan, approve: true)
        #expect(backend.answers.isEmpty && model.error == "See the design before approving.")

        // The same design comes back, not a page.
        plan.showPlan()
        await settle()
        #expect(backend.calls.last == "open a 3")
        backend.refusal = CallError(message: "gone")
        plan.showPlan()
        await settle()
        #expect(plan.error == "gone")

        try waits(1, target: path, own: true)
        designs.update(parts([try design(rev: 3, opened: 20)]))
        #expect(!plan.canApprove)
        show(try design(rev: 3, opened: 20))
        #expect(plan.canApprove)
    }

    /// The app, or the daemon, does not know of a design that was closed.
    @Test func withNothingKnownOnlyWhatIsShownIsApproved() async throws {
        let bare = try ask(1, input: "{}")
        #expect(!bare.canApprove && !bare.hidesPage)
        #expect(bare.whyNot?.hasPrefix("It has no text and no design is open") == true)
        try waits(1, target: path, own: true)
        show(try design())
        #expect(bare.canApprove)
        // Of one with a text, the text.
        hide()
        let plan = try ask(2, target: page)
        #expect(!plan.canApprove && !plan.isOwnDesign && plan.hidesPage)
        plan.toggleText()
        #expect(plan.canApprove)
        // Blank is not a text.
        #expect(try !ask(3, input: #"{"plan":" \n"}"#).canApprove)
    }

    @Test func anotherPlansPageIsNotThisOnes() async throws {
        let first = try ask(1, target: page)
        show(try design("plan.html", plan: 1))
        #expect(first.canApprove)
        // Kept planning: its page stays while the next plan is written.
        try close(1, "keptPlanning")
        let second = try ask(2, target: page)
        await settle()
        #expect(second.shownPlan == nil && second.hidesPage && !second.canApprove)
        // It can't be written: that is said, and the text will do.
        backend.refusal = CallError(message: "cannot write")
        second.showPlan()
        await settle()
        #expect(backend.calls.last == "open a \(page)")
        #expect(second.error == "cannot write" && !second.canApprove)
        second.toggleText()
        #expect(second.canApprove)
        second.toggleText()
        // Written and opened, but not loaded yet.
        designs.update(parts([try design("plan.html", rev: 2, opened: 20, plan: 2)]))
        #expect(!second.canApprove && second.whyNot == "The plan's page is not loaded yet.")
        designs.set(loaded: 20, for: "a")
        #expect(second.canApprove)
        // From before the daemon restarted: whose it is, is not known.
        show(try design("plan.html", rev: 2, opened: 20))
        #expect(!second.canApprove && second.hidesPage)
    }

    @Test func aPageInTheDockIsBroughtBack() async throws {
        show(try design())
        let plan = try ask(1, target: path, own: true)
        designs.set(window: false, for: "a")
        #expect(!plan.canApprove && plan.hidesPage && plan.whyNot == "See the design before approving it.")
        var went: [String] = []
        model.onDesign = {
            went.append($0)
            return went.count == 1
        }
        plan.showPlan()
        await settle()
        #expect(went == ["a"] && backend.calls.allSatisfy { !$0.hasPrefix("open") })
        // Its window is gone, though the daemon has it open: it opens again.
        plan.showPlan()
        await settle()
        #expect(backend.calls.last == "open a \(path)")
    }

    @Test func aPlanWithoutADesignIsShownAsOne() async throws {
        // Its page is written after it is asked, which only the state says.
        let plan = try ask(1)
        #expect(!plan.isOwnDesign && plan.isTextOpen && plan.canApprove)
        try waits(1, target: page, own: false)
        #expect(!plan.isTextOpen && !plan.canApprove && plan.planPath == page)
        show(try design("plan.html", plan: 1))
        #expect(plan.canApprove)
        // Read as text, it needs no page.
        designs.update(parts([]))
        #expect(!plan.canApprove)
        plan.toggleText()
        #expect(plan.isTextOpen && plan.canApprove)
        // A design that the agent opens then is what it is about.
        try waits(1, target: path, own: true)
        #expect(plan.isOwnDesign && !plan.canApprove)
        show(try design())
        #expect(plan.canApprove)
    }

    @Test func aPlanCutShortIsNotApprovedByItsPage() async throws {
        backend.whole = try decode(#"{"input":{},"truncated":false}"#)
        show(try design("plan.html", plan: 1))
        let plan = try ask(1, target: ".strata/design/plan.html", more: #","truncated":true"#)
        await settle()
        #expect(plan.isTextOpen && !plan.canApprove)
        backend.whole = try decode(##"{"input":{"plan":"# Do it all"},"truncated":false}"##)
        plan.fetch()
        await settle()
        #expect(plan.canApprove)
        plan.toggleText()
        #expect(!plan.canApprove)
    }

    @Test func whatElseItAllowsIsSaid() throws {
        let plan = try ask(
            1, target: path, own: true, input: #"{"allowedPrompts":[{"tool":"Bash","prompt":"run tests"}]}"#)
        #expect(plan.planExtra?.contains("run tests") == true)
        #expect(!plan.hasPlanText)
    }

    @Test func aDesignThatIsAskedForIsOpenedOrNot() async throws {
        model.receive(
            .message(
                agent: "a",
                try decode(
                    #"{"id":"request:1","at":1,"kind":"request","request":{"id":1,"kind":"design","agent":"a","tool":"design_open","summary":"wants to show mock.html","target":"\#(path)","title":"The agent wants to show a design"}}"#
                )))
        let request = try #require(conversation.requests["request:1"])
        #expect(model.asked == nil)
        request.open()
        await settle()
        request.deny()
        await settle()
        #expect(backend.answers.map(\.decision) == [.allow, .deny])
    }

    @Test func theChipGoesToTheWindow() throws {
        var went: [String] = []
        model.onDesign = {
            went.append($0)
            return went.count > 1
        }
        model.focusDesign()
        #expect(model.error == "The design window is not open yet.")
        model.say(nil, on: .agent("a"))
        model.focusDesign()
        #expect(went == ["a", "a"] && model.error == nil)
    }

    @Test func theModeFollowsTheAgentAfterItWasChanged() async throws {
        model.choose(mode: "default", on: .agent("a"))
        #expect(model.chosenMode == "default")
        await settle()
        model.update([try Self.agent("default")])
        #expect(model.chosenMode == "default")
        // It enters plan mode by itself, to design.
        model.update([try Self.agent("plan")])
        #expect(model.chosenMode == "plan")
    }

    @Test func cardsDraw() async throws {
        let list = conversation.list
        list.frame = NSRect(x: 0, y: 0, width: 600, height: 500)
        list.layoutSubtreeIfNeeded()
        show(try design())
        _ = try ask(1, target: path, own: true)
        await settle(100)
        let table = (list.subviews[0] as! NSScrollView).documentView as! NSTableView
        let closed = table.rect(ofRow: 1).height
        #expect(closed > 100 && closed < 260)
        conversation.requests["request:1"]?.toggleText()
        await wait { table.rect(ofRow: 1).height > closed }
        #expect(table.rect(ofRow: 1).height > closed)
    }
}

@Suite struct DesignMenuTests {
    private func record(_ id: Int, _ more: String = "") throws -> DesignRecord {
        try decode(
            #"{"id":\#(id),"agent":"a","session":"fix it","project":2,"title":"Mock \#(id)","path":"\#(id).html","lastOpenedAt":0,"shown":\#(id == 1),"missing":\#(id == 2)}"#)
    }

    @Test func aSessionsDesignsAreListed() throws {
        let menu = DesignMenu.menu(
            [try record(1), try record(2)], for: "fix it", now: Date(timeIntervalSince1970: 7200), onPick: { _ in },
            onOther: {})
        #expect(menu.items.map(\.title) == ["Open a design for fix it", "Mock 1", "Mock 2", "Other file…"])
        #expect(menu.items[1].subtitle == "Shown · 1.html · 2 h")
        #expect(menu.items[2].subtitle == "File gone · 2.html · 2 h")
        #expect(menu.items[1].isEnabled && !menu.items[2].isEnabled)
    }

    @Test func thePalettesRowsReadAsOnLinux() throws {
        let rows = Entry.designs(
            [try record(1), try record(2)], [Project(id: 2, name: "p", path: "/p")],
            now: Date(timeIntervalSince1970: 7200))
        #expect(rows.map(\.hint) == ["shown · fix it · p · 2 h", "file gone · fix it · p · 2 h"])
        #expect(rows.map(\.extra) == ["fix it p 1.html", "fix it p 2.html"])
    }
}
