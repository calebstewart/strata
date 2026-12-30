import Foundation
import Testing

@testable import StrataKit

/// Writes and sends pull requests, once it is let to.
final class FakePulls {
    /// Whose were asked for, and what was sent.
    var asked: [String] = []
    var sent: [Int] = []
    var refusal: CallError?
    var sendRefusal: CallError?
    var existing: PullRequest?
    var onDraft: () async -> Void = {}
    var onSend: () async -> Void = {}
}

extension FakeAgents: PullRequestBackend {
    func draftPullRequest(of agent: String) async throws -> PullRequestDraft {
        let pulls = reviews.pulls
        pulls.asked.append(agent)
        let number = pulls.asked.count
        await pulls.onDraft()
        if let refusal = pulls.refusal { throw refusal }
        return PullRequestDraft(
            draft: number, branch: "b", base: "main", repo: "o/r", commits: 1,
            unseen: .init(commits: 0, subjects: []), existing: pulls.existing,
            title: pulls.existing == nil ? "Draft \(number)" : nil, body: pulls.existing == nil ? "Why" : nil,
            written: true)
    }
    func sendPullRequest(_ draft: Int, of agent: String) async throws -> OpenedPullRequest {
        let pulls = reviews.pulls
        pulls.sent.append(draft)
        await pulls.onSend()
        if let refusal = pulls.sendRefusal { throw refusal }
        return OpenedPullRequest(
            url: "https://github.com/o/r/pull/7", number: 7, base: "main", pushed: 1,
            existing: pulls.existing != nil)
    }
}

private func diff(commits: Int = 1, offered: Bool = true) -> Diff {
    Diff(
        branch: "b", base: "0", target: "main", commits: commits, unmerged: commits, behind: 0, uncommitted: false,
        stat: .init(files: 0, insertions: 1, deletions: 0), files: [], omittedFiles: 0, canPullRequest: offered)
}

private func agent(_ id: String = "a", _ state: String = "done", updated: Int = 0) throws -> Agent {
    try decode(
        #"{"id":"\#(id)","title":"T","projectId":2,"hosted":true,"state":"\#(state)","awaitingReview":\#(state == "done"),"updatedAt":\#(updated),"worktree":"/w","branch":"b"}"#)
}

private func pause(_ milliseconds: Int = 30) async { try? await Task.sleep(for: .milliseconds(milliseconds)) }

private func until(_ line: Int = #line, _ isDone: () -> Bool) async {
    let start = ContinuousClock.now
    while !isDone(), .now - start < .seconds(20) { await pause(2) }
    #expect(isDone(), "line \(line)")
}

private let settling = Duration.milliseconds(300)
private func settle() async { await pause(320) }

@Suite struct PullRequestTests {
    @Test func theDaemonsAnswersAreRead() throws {
        // As the daemon sent them for a scratch repository.
        let draft: PullRequestDraft = try decode(
            #"{"base":"main","body":"Why:\n\n- it overlapped","branch":"lock-footer","commits":1,"draft":1798616328966,"existing":null,"repo":"o/r","title":"Move the lock footer up","unseen":{"commits":0,"subjects":[]},"written":true}"#)
        #expect(draft.draft == 1_798_616_328_966)
        #expect(draft.question == "Push lock-footer to origin and open a pull request of 1 commit into main?")
        #expect(draft.warning == nil)
        #expect(draft.hint == "o/r · press o again to open it on GitHub, Esc to cancel")
        let update: PullRequestDraft = try decode(
            #"{"base":"main","body":null,"branch":"lock-footer","commits":2,"draft":2,"existing":{"number":7,"url":"https://github.com/o/r/pull/7"},"repo":"o/r","title":null,"unseen":{"commits":2,"subjects":["Mine"]},"written":false}"#)
        #expect(update.question == "Push 2 commits to lock-footer's pull request #7?")
        #expect(
            update.warning
                == "Includes 2 commits that Changes does not show, which origin's main does not have: “Mine”, 1 more")
        #expect(update.hint == "o/r · press o again to push, Esc to cancel")
        let opened: OpenedPullRequest = try decode(
            #"{"base":"main","existing":false,"number":7,"pushed":1,"url":"https://github.com/o/r/pull/7"}"#)
        #expect(opened.number == 7)
        let error: CallError = try decode(#"{"code":-32005,"message":"m","data":{"reason":"changed"}}"#)
        #expect(error.data?.reason == "changed")
        let stat: Diff.Stat = try decode(#"{"canPullRequest":true,"deletions":0,"files":1,"insertions":1}"#)
        #expect(stat.canPullRequest == true)
    }

    @Test func onlyAPullRequestsPageOpens() {
        func page(_ url: String, _ number: Int = 7) -> URL? { PullRequest(url: url, number: number).page }
        #expect(page("https://github.com/o/r.x-y_z/pull/7")?.absoluteString == "https://github.com/o/r.x-y_z/pull/7")
        #expect(page("https://github.com/o/r/pull/7", 8) == nil)
        for url in [
            "http://github.com/o/r/pull/7", "https://github.com.example/o/r/pull/7",
            "https://github.com@example.com/o/r/pull/7", "https://me@github.com/o/r/pull/7",
            "https://github.com:8443/o/r/pull/7", "https://github.com/o/r/issues/7", "https://github.com/o/r/pull/7/files",
            "https://github.com/o/r/pull/7?x=1", "https://github.com/o/r/pull/7#x", "https://github.com/../r/pull/7",
            "https://github.com/o/%2e%2e/pull/7", "https://github.com/о/r/pull/7", "file:///o/r/pull/7",
            "https://github.com/o/r/pull/7\n", "",
        ] { #expect(page(url) == nil, "\(url)") }
    }
}

@Suite struct ReviewPullRequestTests {
    private let backend = FakeAgents()
    private var fake: FakeReviews { backend.reviews }
    private var pulls: FakePulls { backend.reviews.pulls }
    private let review: ReviewModel

    init() throws {
        review = ReviewModel(
            try agent(), id: "a", backend: backend, reviews: Reviews(), theme: Theme(), settling: settling)
    }

    private func shown() async {
        fake.diff = diff()
        review.show()
        await until { review.diff != nil }
        await settle()
    }

    private func drafted() async {
        #expect(review.press(.letter("o")))
        await until { review.ask.shown != nil }
        await settle()
    }

    @Test func theSecondPressSendsWhatIsShown() async {
        await shown()
        #expect(review.press(.letter("o")))
        #expect(review.ask.isWriting)
        // While it is written, and before the card was there for a moment.
        _ = review.press(.letter("o"))
        await until { review.ask.shown != nil }
        _ = review.press(.letter("o"))
        await settle()
        _ = review.press(.letter("o"), isRepeat: true)
        await pause()
        #expect(pulls.asked == ["a"])
        #expect(pulls.sent.isEmpty)
        #expect(review.ask.shown?.draft.title == "Draft 1")
        _ = review.press(.letter("o"))
        await until { review.message?.text.hasPrefix("Opened https://github.com/o/r/pull/7 from b into main") == true }
        #expect(pulls.sent == [1])
        #expect(!review.ask.isOpen)
    }

    @Test func itIsOfferedOnlyWhenItCanBe() async throws {
        fake.diff = diff(offered: false)
        review.show()
        await until { review.diff != nil }
        await settle()
        #expect(!review.press(.letter("o")))
        fake.diff = diff()
        review.update(try agent("a", "running", updated: 1))
        await until { review.canPullRequest }
        await settle()
        #expect(review.press(.letter("o")))
        await pause()
        #expect(pulls.asked.isEmpty)
    }

    @Test func otherKeysCloseTheCard() async {
        await shown()
        var left = 0
        review.onLeave = { left += 1 }
        for key in [ReviewModel.Key.escape, .letter("j"), .letter("q"), .letter("x")] {
            await drafted()
            _ = review.press(key)
            #expect(!review.ask.isOpen)
            await until { !review.isActing }
        }
        #expect(left == 0)
        // Reading on does not.
        await drafted()
        #expect(review.press(.pageDown))
        #expect(review.ask.isOpen)
        #expect(review.ask.pages == 0)
        review.ask.isLong = true
        #expect(review.press(.pageDown))
        #expect(review.ask.pages == 1)
        #expect(pulls.sent.isEmpty)
    }

    @Test func aLateDraftIsDropped() async throws {
        await shown()
        for drop in [{ _ = $0.press(.escape) }, { $0.hide() }, { $0.forgetAsk() }] as [(ReviewModel) -> Void] {
            var isHeld = true
            let before = pulls.asked.count
            pulls.onDraft = { await until { !isHeld } }
            _ = review.press(.letter("o"))
            await until { pulls.asked.count == before + 1 }
            drop(review)
            isHeld = false
            await pause()
            #expect(!review.ask.isOpen)
            #expect(review.message == nil)
            review.show()
            await settle()
        }
        // Nor does a slow one take the place of the next.
        var isHeld = true
        pulls.onDraft = { await until { !isHeld } }
        let before = pulls.asked.count
        _ = review.press(.letter("o"))
        await until { pulls.asked.count == before + 1 }
        _ = review.press(.escape)
        pulls.onDraft = {}
        await drafted()
        let number = review.ask.shown?.draft.draft
        isHeld = false
        await pause()
        #expect(review.ask.shown?.draft.draft == number)
        #expect(number == before + 2)
    }

    @Test func newWorkIsWrittenAnew() async throws {
        await shown()
        await drafted()
        fake.diff = diff(commits: 2)
        _ = review.press(.letter("o"))
        await until { review.ask.shown?.draft.draft == 2 }
        #expect(review.ask.shown?.note == PullRequestAsk.again)
        #expect(review.diff?.commits == 2)
        #expect(pulls.sent.isEmpty)
        await settle()
        // The daemon finds what the changes don't tell, such as other words.
        pulls.sendRefusal = try decode(#"{"code":-32005,"message":"m","data":{"reason":"changed"}}"#)
        _ = review.press(.letter("o"))
        await until { review.ask.shown?.draft.draft == 3 }
        #expect(pulls.sent == [2])
        pulls.sendRefusal = nil
        await settle()
        _ = review.press(.letter("o"))
        await until { pulls.sent == [2, 3] }
        // It shows while the card is up: that is not what was written.
        await until { !review.isActing }
        await settle()
        await drafted()
        fake.diff = diff(commits: 3)
        review.update(try agent("a", updated: 9))
        await until { !review.ask.isOpen }
        #expect(review.message?.text.contains("Press o again to write the pull request") == true)
    }

    @Test func aCheckThatIsStoppedSendsNothing() async {
        await shown()
        await drafted()
        var (reads, isHeld) = (0, true)
        fake.onRead = {
            reads += 1
            await until { !isHeld }
        }
        _ = review.press(.letter("o"))
        await until { reads == 1 }
        #expect(review.isActing)
        _ = review.press(.escape)
        #expect(!review.isActing)
        isHeld = false
        await pause(80)
        #expect(pulls.sent.isEmpty)
    }

    @Test func refusalsAreSaid() async {
        await shown()
        pulls.refusal = CallError(message: "uncommitted changes (f)", code: -32005)
        _ = review.press(.letter("o"))
        await until { review.message == ReviewNotice(text: "uncommitted changes (f)", isError: true) }
        pulls.refusal = nil
        await drafted()
        #expect(review.message == nil)
        // One that comes once the changes are out of sight.
        var late: [String] = []
        review.onLateError = { late.append($0) }
        var isHeld = true
        pulls.onSend = { await until { !isHeld } }
        pulls.sendRefusal = .disconnected
        _ = review.press(.letter("o"))
        await until { !pulls.sent.isEmpty }
        review.hide()
        isHeld = false
        await until { late.first?.contains("may be open: look on GitHub") == true }
        #expect(pulls.asked.count == 2)
    }

    @Test func theLastOneIsNamedAndOpened() async {
        fake.diff = diff()
        fake.diff?.pullRequest = PullRequest(url: "https://github.com/o/r/pull/7", number: 7)
        review.show()
        await until { review.diff != nil }
        #expect(review.summary.hasSuffix(" · PR #7"))
        var opened: [String] = []
        review.onBrowse = { opened.append($0.absoluteString) }
        review.openPullRequest()
        #expect(opened == ["https://github.com/o/r/pull/7"])
    }
}

@Suite struct InboxPullRequestTests {
    private let backend = FakeAgents()
    private var fake: FakeReviews { backend.reviews }
    private var pulls: FakePulls { backend.reviews.pulls }
    private let model: InboxModel
    private var ask: PullRequestAsk { model.review.pullRequest }

    init() {
        model = InboxModel(backend: backend, theme: Theme(), settling: settling)
        model.update(connected: true)
        backend.reviews.stat = .init(files: 3, insertions: 48, deletions: 11, canPullRequest: true)
    }

    private func update(_ agents: [Agent]) {
        var parts = Parts()
        parts.agents = agents
        model.update(parts)
    }

    private func open(_ agents: [Agent]) async {
        update(agents)
        model.open()
        for agent in agents { await until { model.review.canPullRequest(agent.id) } }
        await settle()
    }

    private func drafted() async {
        #expect(model.press(.letter("o")))
        await until { ask.shown != nil }
        await settle()
    }

    @Test func aDoneAgentsBranchBecomesOne() async throws {
        await open([try agent()])
        await drafted()
        #expect(ask.shown?.draft.title == "Draft 1")
        model.press(.letter("o"), isRepeat: true)
        await pause()
        #expect(pulls.sent.isEmpty)
        #expect(model.press(.space))
        #expect(ask.isOpen)
        model.press(.letter("o"))
        await until { model.review.message?.text.hasPrefix("Opened") == true }
        #expect(pulls.sent == [1])
    }

    @Test func itIsOfferedOnlyWhenItCanBe() async throws {
        fake.stat = .init(files: 3, insertions: 48, deletions: 11, canPullRequest: false)
        update([try agent()])
        model.open()
        await until { model.review.stat(of: "a") != nil }
        await settle()
        #expect(!model.press(.letter("o")))
        #expect(pulls.asked.isEmpty)
    }

    @Test func itIsForOneRow() async throws {
        let agents = [try agent("a"), try agent("c")]
        await open(agents)
        await drafted()
        model.press(.down)
        #expect(!ask.isOpen)
        await settle()
        model.press(.up)
        // Esc closes the card, then the inbox.
        await drafted()
        model.press(.escape)
        #expect(!ask.isOpen)
        #expect(model.isOpen)
        // A row that moved is a moment longer on screen before it counts.
        await drafted()
        var first = try agent("b")
        first.since = 9
        update([first] + agents)
        model.press(.letter("o"))
        await pause()
        #expect(ask.shown != nil)
        #expect(pulls.sent.isEmpty)
        // It does something.
        update([first, try agent("a", updated: 4), agents[1]])
        #expect(!ask.isOpen)
        #expect(model.review.message?.text.contains("was not sent") == true)
        await settle()
        await drafted()
        model.update(connected: false)
        #expect(!ask.isOpen)
        #expect(pulls.sent.isEmpty)
    }

    @Test func otherFiguresAreShownFirst() async throws {
        await open([try agent()])
        fake.stat = .init(files: 4, insertions: 50, deletions: 11, canPullRequest: true)
        model.press(.letter("o"))
        await until {
            model.review.message?.text == "b has +50 −11 in 4 files now. Press o again to write the pull request."
        }
        #expect(pulls.asked.isEmpty)
        await settle()
        await drafted()
        fake.stat = .init(files: 5, insertions: 51, deletions: 11, canPullRequest: true)
        model.press(.letter("o"))
        await until { ask.shown?.draft.draft == 2 }
        #expect(ask.shown?.note != nil)
        #expect(pulls.sent.isEmpty)
        #expect(model.review.stat(of: "a")?.files == 5)
    }

    @Test func aRefusalIsKeptForWhoLookedAway() async throws {
        await open([try agent("a"), try agent("c")])
        await drafted()
        var isHeld = true
        pulls.onSend = { await until { !isHeld } }
        pulls.sendRefusal = CallError(message: "the branch moved on origin", code: -32005)
        model.press(.letter("o"))
        await until { !pulls.sent.isEmpty }
        model.press(.down)
        isHeld = false
        await until {
            model.review.message == ReviewNotice(text: "“T”: the branch moved on origin", isError: true)
        }
    }
}
