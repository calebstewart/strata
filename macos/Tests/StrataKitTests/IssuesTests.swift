import AppKit
import Testing

@testable import StrataKit

/// GitHub, as the daemon tells of it.
final class FakeIssues {
    var queries: [IssueQuery] = []
    /// Answers the last query, unless one waits in `held`.
    var list: Result<IssueList, CallError> = .failure(CallError(message: "none"))
    var held: [CheckedContinuation<IssueList, any Error>] = []
    var holds = false
    var cards: [Int] = []
    var taken: GitHubIssue.Taken?
    var cardFails: CallError?
    var onCard: () async -> Void = {}
}

extension FakeAgents: IssueBackend {
    func issues(_ query: IssueQuery) async throws -> IssueList {
        github.queries.append(query)
        if github.holds { return try await withCheckedThrowingContinuation { github.held.append($0) } }
        return try github.list.get()
    }
    func card(ofIssue number: Int, of project: Int, in repo: String) async throws -> IssueCard {
        github.cards.append(number)
        await github.onCard()
        if let error = github.cardFails { throw error }
        return IssueCard(
            issue: number, title: "Issue \(number)", branch: "issue-\(number)", brief: "Goal: \(number)",
            url: "https://github.com/\(repo)/issues/\(number)", taken: github.taken)
    }
    func start(issue number: Int, of project: Int, _ card: Proposal, from intake: String?) async throws -> String {
        calls.append("start issue \(number)" + (intake.map { ", ending \($0)" } ?? ""))
        started.append(card)
        await onStart()
        if let refusal { throw refusal }
        return "new\(number)"
    }
}

@Suite struct IssuesTests {
    private let backend = FakeAgents()
    private let model: AgentModel
    private var github: FakeIssues { backend.github }
    private var issues: IssuesModel { model.issues }
    private final class Seen { var pages: [String] = [], focused = 0 }
    private let seen = Seen()

    init() throws {
        model = AgentModel(project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme())
        let seen = seen
        model.onBrowse = { seen.pages.append($0.absoluteString) }
        model.onFocus = { seen.focused += 1 }
        model.update(connected: true)
        try agents()
        try part()
    }

    private func settle() async { for _ in 0..<6 { try? await Task.sleep(for: .milliseconds(5)) } }

    private func agents(_ more: String = "") throws {
        model.update(
            try decode(#"[{"id":"in","projectId":2,"hosted":true,"state":"idle","intake":true}\#(more)]"#) as [Agent])
    }

    private func part(started: Bool = false) throws {
        model.update(
            intakes: try decode(
                #"[{"project":2,"agent":"in","startedAt":\#(started ? "5" : "null"),"snapshot":{"sessions":[]},"ideas":[]}]"#))
    }

    private func issue(_ number: Int, _ labels: [String] = [], taken: GitHubIssue.Taken? = nil) -> GitHubIssue {
        GitHubIssue(
            number: number, title: "Issue \(number)", url: "https://github.com/o/r/issues/\(number)",
            labels: labels.map { .init(name: $0, color: "0052cc") }, comments: 0, plusOne: 0, taken: taken)
    }

    private func list(_ all: GitHubIssue..., total: Int? = nil, repo: String = "o/r") -> IssueList {
        IssueList(repo: repo, issues: all, total: total ?? all.count, fetchedAt: 1)
    }

    /// The list, which has been there a while.
    private func show(_ list: IssueList) async {
        github.list = .success(list)
        issues.fetch()
        await settle()
        issues.settledAt = .now - .seconds(1)
    }

    private func card(_ number: Int) async throws -> ProposalModel {
        model.open(issue(number))
        await settle()
        let card = try #require(model.card)
        #expect(card.issue?.number == number)
        card.arrived = .now - .seconds(1)
        return card
    }

    // MARK: The list

    @Test func onlyTheLastAnswerCounts() async throws {
        github.holds = true
        issues.fetch(refresh: true)
        issues.choose(sort: "newest")
        issues.choose(sort: "newest")
        issues.choose(label: "bug")
        await settle()
        // One that was to be fresh still is.
        #expect(
            github.queries == [
                IssueQuery(project: 2, sort: "updated", refresh: true),
                IssueQuery(project: 2, sort: "newest", refresh: true),
                IssueQuery(project: 2, sort: "newest", label: "bug", refresh: true),
            ])
        github.held[2].resume(returning: list(issue(3)))
        await settle()
        github.held[0].resume(returning: list(issue(1)))
        github.held[1].resume(throwing: CallError(message: "late"))
        await settle()
        #expect(issues.list?.issues.map(\.number) == [3] && !issues.isLoading)
        #expect(issues.sort == "newest" && issues.label == "bug" && model.error == nil)
    }

    @Test func anotherOrderThatFailsLeavesTheList() async throws {
        await show(list(issue(1)))
        github.list = .failure(try decode(#"{"code":-32006,"message":"m","data":{"reason":"unreachable"}}"#))
        issues.choose(label: "bug")
        await settle()
        #expect(issues.list != nil && issues.label == nil)
        #expect(model.error == "Can't reach GitHub; showing the list from before.")
        // The one it has cannot be read again: that is the list's own.
        issues.fetch(refresh: true)
        await settle()
        #expect(issues.list == nil && issues.failure?.reason == "unreachable")
    }

    @Test func theDaemonGoingAwayLeavesTheList() async throws {
        await show(list(issue(1)))
        github.list = .failure(.disconnected)
        issues.fetch()
        await settle()
        #expect(issues.list != nil && issues.failure == nil && !issues.isLoading && model.error == nil)
    }

    @Test func noGitHubIsSaidOnce() async throws {
        github.list = .failure(try decode(#"{"code":-32006,"message":"m","data":{"reason":"not_github"}}"#))
        issues.appear()
        issues.fetch()
        await settle()
        #expect(issues.isVisible)
        // A session came or went.
        issues.fetch()
        await settle()
        #expect(issues.isVisible)
        issues.appear()
        issues.fetch()
        #expect(!issues.isVisible)
        await settle()
        #expect(!issues.isVisible)
        await show(list(issue(1)))
        #expect(issues.isVisible)
    }

    @Test func itSaysWhyThereIsNoList() throws {
        func failure(_ json: String) throws -> IssuesModel.Failure { .init(try decode(json) as CallError) }
        let now = Date(timeIntervalSince1970: 1000)
        func says(_ reason: String) throws -> (String, Bool) {
            let failure = try failure(#"{"code":-32006,"message":"M","data":{"reason":"\#(reason)"}}"#)
            return (IssueListView.text(of: failure), IssueListView.canRetry(failure, now: now))
        }
        #expect(try says("no_origin").0.contains("isn't on github.com") && says("no_origin").1 == false)
        #expect(try says("no_token").0.contains("gh auth login") && says("no_token").1)
        #expect(try says("unreachable") == ("Can't reach GitHub.", true))
        #expect(try says("no_access").1 == false)
        #expect(try says("other") == ("M", true))
        #expect(try says("rate_limited") == ("GitHub's rate limit is used up.", true))
        let limited = try failure(#"{"code":-32006,"message":"M","data":{"reason":"rate_limited","until":1001000}}"#)
        #expect(!IssueListView.canRetry(limited, now: now))
        #expect(IssueListView.canRetry(limited, now: now + 2))
        #expect(try failure(#"{"code":-32601,"message":"M"}"#).reason == "old_core")
        // Another error's data is not GitHub's.
        #expect(try failure(#"{"code":-32005,"message":"M","data":["x"]}"#) == failure(#"{"code":1,"message":"M"}"#))
    }

    @Test func labelsOnNearlyEveryIssueAreLeftOut() async throws {
        await show(
            list(
                issue(1, ["all", "area: a"]), issue(2, ["all", "area: b"]), issue(3, ["all", "area: b"]),
                issue(4, ["all"]), issue(5, ["all", #"area: "x""#])))
        #expect(issues.chips.map(\.label.name) == ["area: b", "area: a"])
        #expect(issues.name(ofChip: "area: b") == "b")
        #expect(issues.commonLabels == ["all"])
        // The filter's own list says nothing of the others.
        github.list = .success(list(issue(1, ["all", "area: a"])))
        issues.choose(label: "area: a")
        await settle()
        #expect(issues.chips.count == 2 && issues.commonLabels.isEmpty)
        #expect(!issues.hasPriorities)
        await show(list(issue(1, ["Priority: high"])))
        #expect(issues.hasPriorities)
    }

    @Test func aLabelsColourIsSeen() throws {
        let dark = Theme()
        func visible(_ hex: String, on background: String, _ text: String) throws -> Theme.Parts {
            try #require(Theme.visible(hex, on: background, towards: text))
        }
        #expect(try visible("ff0000", on: dark.background, dark.foreground) == (1, 0, 0))
        #expect(try visible("1e1e2e", on: dark.background, dark.foreground).0 > 0.3)
        #expect(try visible("ffffff", on: "ffffff", "000000").0 < 0.7)
        #expect(Theme.visible("", on: "000000", towards: "ffffff") == nil)
        #expect(Theme.visible("+12345", on: "000000", towards: "ffffff") == nil)
    }

    // MARK: Pages

    @Test func onlyTheRepositorysPagesOpen() async throws {
        await show(list(issue(1), total: 9))
        model.browse("https://github.com/o/r/pull/3")
        model.browse("https://github.com/o/r2/pull/3")
        model.browse("https://github.com/o/r/../../evil")
        model.browse("file:///etc/passwd")
        model.browseAllIssues()
        #expect(seen.pages == ["https://github.com/o/r/pull/3", "https://github.com/o/r/issues/"])
    }

    // MARK: The card

    @Test func anIssueStartsInTwoClicks() async throws {
        await show(list(issue(1), issue(2)))
        let card = try await card(1)
        #expect(card.title == "Issue 1" && card.branch == "issue-1" && card.brief == "Goal: 1" && card.model == nil)
        card.title = "Mine"
        card.isPlan = true
        async let first: Void = model.start(card, inBackground: false)
        async let second: Void = model.start(card, inBackground: false)
        _ = await (first, second)
        #expect(backend.calls == ["start issue 1"])
        #expect(backend.started.map(\.title) == ["Mine"] && backend.started.map(\.mode) == ["plan"])
        #expect(model.card == nil)
        try agents(#",{"id":"new1","projectId":2,"hosted":true,"state":"running"}"#)
        #expect(model.selected == .agent("new1"))
        #expect(model.conversation(of: "new1").state.startsWithBrief)
    }

    @Test func inTheBackgroundTheNextIsAtHand() async throws {
        await show(list(issue(1), issue(2)))
        let card = try await card(1)
        github.holds = true
        await model.start(card, inBackground: true)
        // Before the daemon has told of it.
        #expect(issues.list?.issues.first?.taken?.agent == "new1")
        #expect(model.selected == .intake && model.card == nil)
        #expect(model.note == "Started “Issue 1” in the background.")
        #expect(github.queries.last?.refresh == nil)
        _ = try await self.card(2)
        // Nothing waits in a conversation that goes on.
        #expect(backend.calls == ["start issue 1"])
    }

    @Test func aFailedStartKeepsTheCard() async throws {
        await show(list(issue(1)))
        let card = try await card(1)
        card.brief = "mine"
        backend.refusal = CallError(message: "taken")
        await model.start(card, inBackground: false)
        #expect(model.card === card && card.error == "taken" && card.brief == "mine")
        #expect(model.error == nil && issues.starting.isEmpty)
        // Out of sight, the tab says it.
        backend.onStart = { [self] in try? part(started: true) }
        await model.start(card, inBackground: false)
        #expect(model.card == nil && model.error == "taken")
    }

    @Test func whatWasEditedWaitsForItsRow() async throws {
        await show(list(issue(1), issue(2)))
        let one = try await card(1)
        one.brief = "mine"
        one.hasKeyboard = true
        let before = seen.focused
        _ = try await card(2)
        #expect(seen.focused == before + 1)
        #expect(issues.hasEdits(1) && !issues.hasEdits(2))
        // Start on its row shows what it would start.
        model.quickStart(issue(1))
        await settle()
        #expect(model.card === one && one.brief == "mine" && backend.calls.isEmpty)
        // At once, the key was meant for the other.
        #expect(.now - one.arrived < .milliseconds(400))
        #expect(!issues.hasEdits(2) && github.cards == [1, 2])
        model.close(one)
        #expect(model.card == nil && !issues.hasEdits(1))
    }

    @Test func aConversationPutsTheCardAside() async throws {
        await show(list(issue(1), issue(2)))
        let card = try await card(1)
        try part(started: true)
        #expect(model.card == nil)
        try part()
        // It was as the issue had it.
        #expect(model.card == nil)
        let edited = try await self.card(2)
        edited.title = "mine"
        try part(started: true)
        #expect(model.card == nil)
        edited.arrived = .now - .seconds(1)
        try part()
        #expect(model.card === edited && card !== edited)
        #expect(.now - edited.arrived < .milliseconds(400))
    }

    @Test func aCardThatComesTooLateIsNotShown() async throws {
        await show(list(issue(1)))
        github.onCard = { [self] in try? part(started: true) }
        model.open(issue(1))
        model.open(issue(1))
        await settle()
        try part()
        #expect(github.cards == [1] && model.card == nil && issues.opening == nil)
        github.onCard = {}
        github.cardFails = CallError(message: "gone")
        model.open(issue(1))
        await settle()
        #expect(model.error == "gone" && issues.opening == nil)
    }

    @Test func itIsTalkedThrough() async throws {
        await show(list(issue(7)))
        model.draft = "typed "
        let card = try await card(7)
        backend.refusal = CallError(message: "no")
        model.talk(through: card)
        await settle()
        #expect(model.error == "no" && model.card === card && card.isIdle)
        backend.refusal = nil
        backend.calls = []
        model.talk(through: card)
        model.talk(through: card)
        await model.start(card, inBackground: false)
        await settle()
        #expect(backend.calls == ["prompt in Let's scope issue #7 before starting it."])
        #expect(model.card == nil && model.draft == "typed ")
    }

    @Test func escapeClosesTheCard() async throws {
        await show(list(issue(1)))
        let card = try await card(1)
        card.title = "mine"
        model.escape(from: card)
        #expect(model.card === card)
        model.escape()
        #expect(model.card == nil && backend.calls.isEmpty)
    }

    @Test func anotherRepositorysCardGoes() async throws {
        await show(list(issue(1)))
        try await card(1).title = "mine"
        model.card?.hasKeyboard = true
        seen.focused = 0
        await show(list(issue(1), repo: "o/s"))
        #expect(model.card == nil && seen.focused == 1)
        #expect(model.error?.contains("o/s now: what you edited for #1") == true)
        // Nothing is said of one that was not edited.
        model.say(nil, on: .intake)
        _ = try await card(1)
        await show(list(issue(1)))
        #expect(model.card == nil && model.error == nil)
    }

    // MARK: Where the keyboard is

    @Test func aSlowStartLeavesTheKeyboardWhereItIs() async throws {
        await show(list(issue(1), issue(2)))
        let one = try await card(1)
        one.hasKeyboard = true
        backend.onStart = { [self] in
            model.open(issue(2))
            await settle()
            model.card?.hasKeyboard = true
            seen.focused = 0
        }
        await model.start(one, inBackground: false)
        #expect(seen.focused == 0 && !one.hasKeyboard)
        #expect(model.card?.issue?.number == 2 && model.note?.contains("in the background") == true)
        try agents(#",{"id":"new1","projectId":2,"hosted":true,"state":"running"}"#)
        #expect(model.selected == .intake && seen.focused == 0)
    }

    @Test func aCardOnAnotherTabGoesQuietly() async throws {
        let proposal = #","proposal":{"title":"T","branch":"b","brief":"x","model":null,"proposedAt":1}"#
        try agents(#",{"id":"a","projectId":2,"hosted":true,"state":"idle"\#(proposal)}"#)
        model.select(.agent("a"))
        let card = try #require(model.card)
        card.hasKeyboard = true
        model.select(.intake)
        seen.focused = 0
        try agents(#",{"id":"a","projectId":2,"hosted":true,"state":"idle","proposal":null}"#)
        #expect(seen.focused == 0 && !card.hasKeyboard)
    }

    @Test func aReopenedCardGivesTheReplyBoxTheKeyboard() async throws {
        await show(list(issue(1), issue(2)))
        try await card(1).title = "mine"
        let two = try await card(2)
        two.title = "too"
        for isQuick in [false, true] {
            model.reopen(2)
            two.hasKeyboard = true
            seen.focused = 0
            if isQuick { model.quickStart(issue(1)) } else { model.open(issue(1)) }
            #expect(model.card?.issue?.number == 1 && seen.focused == 1 && !two.hasKeyboard)
        }
    }

    @Test func aFieldThatIsTakenAwayHasNoKeyboard() {
        let window = NSWindow(contentRect: .zero, styleMask: .borderless, backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        let view = CardTextView(usingTextLayoutManager: false)
        var focus: [Bool] = []
        view.onFocusChange = { focus.append($0) }
        window.contentView?.addSubview(view)
        window.makeFirstResponder(view)
        #expect(focus == [true])
        view.removeFromSuperview()
        #expect(focus.last == false)
    }

    // MARK: The way back to what was edited

    @Test func anEditedCardWithoutARowIsStillThere() async throws {
        await show(list(issue(1), issue(2), issue(3)))
        try await card(1).title = "mine"
        try await card(3).title = "too"
        model.close(try await card(2))
        #expect(issues.strays.isEmpty)
        let taken = GitHubIssue.Taken(kind: "pull", number: 9, url: "https://github.com/o/r/pull/9")
        await show(list(issue(2), issue(3, taken: taken)))
        #expect(issues.strays == [1] && issues.hasEdits(3))
        model.reopen(1)
        #expect(model.card?.title == "mine" && issues.strays.isEmpty)
        model.reopen(3)
        #expect(model.card?.title == "too" && issues.strays == [1])
        // Without any list too.
        github.list = .failure(try decode(#"{"code":-32006,"message":"m","data":{"reason":"no_origin"}}"#))
        issues.fetch()
        await settle()
        issues.appear()
        #expect(issues.isVisible && issues.strays == [1])
    }

    // MARK: Its own session

    @Test func aStartingCardIsNotTakenByItself() async throws {
        await show(list(issue(1)))
        let card = try await card(1)
        let own = GitHubIssue.Taken(kind: "session", agent: "new1", title: "T", state: "running")
        var isQuiet = false
        backend.refusal = CallError(message: "no")
        backend.onStart = { [self] in
            await show(list(issue(1, taken: own)))
            isQuiet = issues.taker(of: card) == nil
        }
        await model.start(card, inBackground: false)
        #expect(isQuiet && issues.taker(of: card) == own)
    }

    @Test func aSessionOpenedBeforeItsStartIsAnsweredIsFolded() async throws {
        await show(list(issue(1)))
        let card = try await card(1)
        var wasFolded = true
        backend.onStart = { [self] in
            try? agents(#",{"id":"new1","projectId":2,"hosted":true,"state":"running"}"#)
            model.select(.agent("new1"))
            _ = model.conversation(of: "new1")
            await settle()
            wasFolded = model.conversation(of: "new1").state.startsWithBrief
        }
        await model.start(card, inBackground: false)
        #expect(!wasFolded && model.conversation(of: "new1").state.startsWithBrief)
    }

    // MARK: Start on a row

    @Test func aRowStartsOnce() async throws {
        await show(list(issue(1), issue(2)))
        model.quickStart(issue(1))
        model.quickStart(issue(1))
        await settle()
        model.quickStart(issues.list!.issues[0])
        await settle()
        #expect(backend.calls == ["start issue 1"] && github.cards == [1] && model.card == nil)
    }

    @Test func aRowThatJustMovedDoesNotStart() async throws {
        github.list = .success(list(issue(1), issue(2)))
        issues.fetch()
        await settle()
        issues.settledAt = .now
        model.quickStart(issue(1))
        await settle()
        #expect(github.cards.isEmpty)
    }

    @Test func anIssueSomeoneTookIsGoneTo() async throws {
        try agents(#",{"id":"a","projectId":2,"hosted":true,"state":"idle"}"#)
        await show(list(issue(1)))
        github.taken = GitHubIssue.Taken(kind: "session", agent: "a")
        model.quickStart(issue(1))
        await settle()
        #expect(backend.calls.isEmpty && model.selected == .agent("a"))
        model.select(.intake)
        model.open(issue(1, taken: github.taken))
        #expect(model.selected == .agent("a"))
        model.open(issue(2, taken: GitHubIssue.Taken(kind: "pull", number: 9, url: "https://github.com/o/r/pull/9")))
        #expect(seen.pages == ["https://github.com/o/r/pull/9"])
    }

    @Test func aFailedStartOnARowIsSaid() async throws {
        await show(list(issue(1)))
        backend.refusal = .disconnected
        model.quickStart(issue(1))
        await settle()
        #expect(model.error?.contains("may have started") == true && model.card == nil)
    }

    // MARK: The protocol, as strata-agents writes it

    @Test func theDaemonsWordsAreRead() throws {
        let list: IssueList = try decode(
            """
            {"fetchedAt":1798609391761,"issues":[{"comments":0,"createdAt":1797724800000,"labels":[{"color":"0052cc",\
            "name":"area: agents"}],"number":12,"plusOne":0,"pulls":[],"taken":{"agent":"claude-code:4f3d",\
            "kind":"session","state":"running","title":"Drawer: group by project"},"title":"Drawer: group by project",\
            "updatedAt":1797811200000,"url":"https://github.com/o/r/issues/12"},{"comments":0,"createdAt":null,\
            "labels":[],"number":13,"plusOne":2,"pulls":[{"number":20,"url":"https://github.com/o/r/pull/20"}],\
            "taken":{"kind":"pull","number":20,"url":"https://github.com/o/r/pull/20"},"title":"Overlay: night light",\
            "updatedAt":null,"url":"https://github.com/o/r/issues/13"},{"comments":1,"createdAt":null,"labels":[],\
            "number":14,"plusOne":0,"pulls":[],"taken":null,"title":"x","updatedAt":1,"url":"u"}],"repo":"o/r",\
            "stale":{"message":"GitHub's rate limit for strata's token is used up.","reason":"rate_limited",\
            "until":4102444800000},"total":3}
            """)
        #expect(list.issues.map(\.taken?.kind) == ["session", "pull", nil])
        #expect(list.stale?.until == 4_102_444_800_000)
        let now = Date(timeIntervalSince1970: 1_798_609_391 + 120)
        #expect(IssueListView.freshness(list, now: now).hasPrefix("rate limited until "))
        var fresh = list
        fresh.stale = nil
        #expect(IssueListView.freshness(fresh, now: now) == "2m ago")
        fresh.stale = .init(reason: "unreachable")
        #expect(IssueListView.freshness(fresh, now: now) == "offline · from 2m ago")
        let card: IssueCard = try decode(
            """
            {"branch":"issue-12-drawer","brief":"Goal: Resolve\\n\\nKnown:","issue":12,"taken":null,\
            "title":"Drawer: group by project","url":"https://github.com/o/r/issues/12"}
            """)
        #expect(card.issue == 12 && card.taken == nil)
    }

    @Test func theDaemonIsAskedInItsWords() throws {
        func sent(_ value: some Encodable) throws -> NSDictionary? {
            try JSONSerialization.jsonObject(with: JSONEncoder().encode(value)) as? NSDictionary
        }
        #expect(try sent(IssueQuery(project: 2, sort: "updated")) == ["project": 2, "sort": "updated"])
        let card = Proposal(title: "T", branch: "b", brief: "x", proposedAt: 1)
        #expect(
            try sent(ProposalStart(card, project: 2, issue: 7))
                == ["project": 2, "issue": 7, "title": "T", "branch": "b", "brief": "x"])
        #expect(try sent(ProposalStart(card, project: 2, issue: 7, intake: "in"))?["intake"] as? String == "in")
    }
}
