import AppKit
import Testing

@testable import StrataKit

/// Answers with what it was given, once it is let to.
final class FakeReviews {
    var calls: [String] = []
    var diff: Diff?
    var stat: Diff.Stat?
    var closed = ClosedSessions(sessions: [], total: 0)
    var refusal: CallError?
    /// Reading a diff fails.
    var unreadable: CallError?
    var transcriptOnly = false
    let notes = FakeReviewNotes()
    let pulls = FakePulls()
    /// Holds a read back until it is over.
    var onRead: () async -> Void = {}
    var onAct: () async -> Void = {}

    fileprivate func act(_ call: String) async throws {
        calls.append(call)
        await onAct()
        if let refusal { throw refusal }
    }

    fileprivate func read<Value>(_ value: Value?) async throws -> Value {
        await onRead()
        if let unreadable { throw unreadable }
        guard let value else { throw CallError(message: "no worktree") }
        return value
    }
}

extension FakeAgents: ReviewBackend {
    func diff(of agent: String) async throws -> Diff {
        let now = reviews.diff
        return try await reviews.read(now)
    }
    func diffStat(of agent: String) async throws -> Diff.Stat { try await reviews.read(reviews.stat) }
    func merge(agent: String) async throws -> Merged {
        try await reviews.act("merge \(agent)")
        return Merged(into: "main", upToDate: false, fastForward: true)
    }
    func rebase(agent: String) async throws -> Rebased {
        try await reviews.act("rebase \(agent)")
        return Rebased(onto: "main", upToDate: false)
    }
    func dismiss(reviewOf agent: String) async throws { try await reviews.act("dismiss \(agent)") }
    func discard(agent: String) async throws { try await reviews.act("discard \(agent)") }
    func closedSessions(of project: Int) async throws -> ClosedSessions { reviews.closed }
    func reopen(closed agent: String) async throws -> Reopened {
        try await reviews.act("reopen \(agent)")
        return Reopened(agent: agent, transcriptOnly: reviews.transcriptOnly)
    }
}

/// As the daemon sent it for a scratch repository, but for the ids.
private let served = #"""
    {"agent":"claude-code:a","base":"3af2bee9d1843ab415e529595b039b742a47b504","behind":1,"branch":"fix-login","canPullRequest":false,"commits":2,"files":[{"binary":false,"deletions":0,"hunks":[{"header":"@@ -1 +1,2 @@","lines":[{"kind":"context","new":1,"old":1,"text":"hello"},{"kind":"added","new":2,"old":null,"text":"world"},{"kind":"note","new":null,"old":null,"text":"No newline at end of file"}]}],"insertions":1,"oldPath":null,"path":"README","status":"modified","truncated":false,"uncommitted":true},{"binary":false,"deletions":0,"hunks":[],"insertions":0,"oldPath":"docs/old name.md","path":"docs/new name.md","status":"renamed","truncated":false,"uncommitted":false},{"binary":false,"deletions":1,"hunks":[{"header":"@@ -11,7 +11,7 @@ pub fn f2(x: u32) -> u32 {","lines":[{"kind":"removed","new":null,"old":14,"spans":[[8,""],[1,"constant"],[1,""],[9,"comment"]],"text":"    x + 3 // plus 3"},{"kind":"added","new":14,"old":null,"spans":[[8,""],[2,"constant"],[1,""],[9,"comment"]],"text":"    x + 33 // plus 3"}]}],"insertions":1,"oldPath":null,"path":"src/lib.rs","status":"modified","truncated":true,"uncommitted":false},{"binary":true,"deletions":0,"hunks":[],"insertions":0,"oldPath":null,"path":"blob.bin","status":"untracked","truncated":false,"uncommitted":true}],"omittedFiles":0,"pullRequest":null,"stat":{"deletions":1,"files":4,"insertions":2},"target":"main","uncommitted":true,"unmerged":2}
    """#

private let servedClosed = #"""
    {"sessions":[{"agent":"claude-code:t","branch":"gone","closedAt":1798612493772,"commits":null,"createdAt":1798612493626,"left":"transcriptOnly","project":1,"projectName":"demo","title":"Gone","uncommitted":false,"unmerged":null,"worktree":"/w/gone"},{"agent":"claude-code:b","branch":"kept","closedAt":null,"commits":2,"createdAt":1798612493626,"left":"branch","project":1,"projectName":"demo","title":"Kept","uncommitted":false,"unmerged":1,"worktree":"/w/kept"},{"agent":"claude-code:w","branch":"work","closedAt":1798612493772,"commits":1,"createdAt":1798612493626,"left":"worktree","project":1,"projectName":"demo","title":"Work","uncommitted":true,"unmerged":0,"worktree":"/w/work"}],"total":60}
    """#

/// A diff of one committed file.
private func diff(_ text: String = "a", commits: Int = 1, uncommitted: Bool = false) -> Diff {
    Diff(
        branch: "b", base: "0", target: "main", commits: commits, unmerged: commits, behind: 0,
        uncommitted: uncommitted, stat: .init(files: 1, insertions: 1, deletions: 0),
        files: [
            .init(
                path: "f", oldPath: nil, status: "added", uncommitted: uncommitted, binary: false, insertions: 1,
                deletions: 0,
                hunks: [
                    .init(header: "@@", lines: [.init(kind: "added", old: nil, new: 1, text: text, spans: nil)])
                ], truncated: false)
        ], omittedFiles: 0)
}

private func agent(_ id: String = "a", _ state: String = "done", updated: Int = 0) throws -> Agent {
    try decode(
        #"{"id":"\#(id)","title":"T","projectId":2,"hosted":true,"state":"\#(state)","awaitingReview":\#(state == "done"),"updatedAt":\#(updated),"worktree":"/w","branch":"b"}"#)
}

/// Time for something that must not happen.
private func pause(_ milliseconds: Int = 30) async { try? await Task.sleep(for: .milliseconds(milliseconds)) }

/// Waits for what must.
private func until(_ line: Int = #line, _ isDone: () -> Bool) async {
    let start = ContinuousClock.now
    while !isDone(), .now - start < .seconds(20) { await pause(2) }
    #expect(isDone(), "line \(line)")
}

/// How long something is on screen before it can be agreed to, here.
private let settling = Duration.milliseconds(300)
private func settle() async { await pause(320) }

@Suite struct DiffTests {
    @Test func theDaemonsDiffIsRead() throws {
        let diff: Diff = try decode(served)
        #expect(diff.files.map(\.letter) == ["M", "R", "M", "?"])
        #expect(diff.files[2].hunks?[0].lines[1].spans?[1] == Span(length: 2, role: "constant"))
        #expect(
            Losses.work(diff).lines == [
                "1 file with uncommitted changes", "1 new file never committed", "2 commits not merged into main",
            ])
        let closed: ClosedSessions = try decode(servedClosed)
        #expect(
            closed.sessions.map(\.leftText) == [
                "transcript only", "worktree missing · 1 unmerged commit", "merged · uncommitted changes",
            ])
        #expect(closed.sessions[1].age(at: Date(timeIntervalSince1970: 1_798_612_493 + 7200)) == "started 2h ago")
    }

    @Test func rowsSayWhatIsMissing() throws {
        let diff: Diff = try decode(served)
        func last(_ index: Int, omitted: Int = 0) -> DiffRow? {
            DiffRow.rows(of: diff.files[index], in: "/w", omitted: omitted).last
        }
        #expect(last(1) == .info("Renamed from docs/old name.md, unchanged."))
        #expect(last(2) == .info("Cut short: the rest is in /w/src/lib.rs."))
        #expect(last(3) == .info("A binary file: its contents are not shown."))
        #expect(last(0, omitted: 2) == .info("2 more files not listed: too many to show."))
        #expect(DiffRow.rows(of: diff.files[1], in: "/w", omitted: 0).first == .title("docs/old name.md → docs/new name.md"))
    }

    @Test func sameWorkIsWhatIsShown() {
        #expect(diff().isSameWork(as: diff()))
        #expect(!diff().isSameWork(as: diff("b")))
        #expect(!diff().isSameWork(as: diff(commits: 2)))
        var other = diff()
        other.target = "release"
        #expect(!diff().isSameWork(as: other))
        // Neither colours nor what `main` did since is the agent's work.
        other = diff()
        other.behind = 3
        other.files[0].hunks?[0].lines[0].spans = [Span(length: 1, role: "keyword")]
        #expect(diff().isSameWork(as: other))
    }

    @Test func whatIsNotKnownIsNotNothing() throws {
        #expect(Losses.unknown("x").lines == nil)
        #expect(Losses.unknown("no answer").question("b").contains("with whatever is in them"))
        #expect(Losses.unknown("no answer").text.contains("could not find out"))
        // No file differs from the start, yet something is not committed.
        var undone = diff(uncommitted: true)
        undone.files = []
        #expect(Losses.work(undone).lines == ["uncommitted changes", "1 commit not merged into main"])
        #expect(Losses.work(diff(commits: 0)).text.hasPrefix("Nothing is uncommitted"))
        var row = (try decode(servedClosed) as ClosedSessions).sessions[1]
        #expect(Losses.closed(row).lines == ["1 commit not merged into the checkout's branch"])
        row.unmerged = nil
        #expect(Losses.closed(row).lines == nil)
        #expect(Losses.closed(row).text.contains("could not count"))
    }

    @Test func whatTheBranchLosesIsSaid() throws {
        // Not counted is not none, and no other figure stands in for it.
        var work = diff(commits: 0)
        work.unmerged = nil
        #expect(Losses.work(work).text.contains("could not count"))
        #expect(!Losses.work(work).text.contains("every commit"))
        work = diff(commits: 0)
        work.unmerged = 2
        work.checkedOut = .init(branch: "other")
        work.designs = 1
        let text = Losses.work(work).text
        for part in ["on the branch other", "2 commits not", "1 design in .strata/", "Files git ignores"] {
            #expect(text.contains(part), "\(part)")
            #expect(Losses.work(work).question("b").contains(part), "\(part)")
        }
        #expect(!work.isSameWork(as: diff(commits: 0)))
        #expect(Losses.work(diff(commits: 0)).question("b").contains("Files git ignores"))
        let sent: Diff.CheckedOut = try decode(#"{"branch":null}"#)
        #expect(sent.branch == nil)
        var row = (try decode(servedClosed) as ClosedSessions).sessions[2]
        row.unmerged = nil
        #expect(row.leftText == "commits not counted · uncommitted changes")
    }

    @Test func spaceScrollsBothWays() throws {
        func key(_ text: String, _ flags: NSEvent.ModifierFlags = []) throws -> ReviewModel.Key? {
            ReviewModel.Key(
                try #require(
                    NSEvent.keyEvent(
                        with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0,
                        context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false,
                        keyCode: 0)))
        }
        #expect(try key(" ") == .pageDown)
        #expect(try key(" ", .shift) == .pageUp)
        #expect(try key(" ", [.shift, .command]) == nil)
        #expect(try key("x") == .letter("x"))
        #expect(try key("x", .command) == nil)
        #expect(try key("X", .shift) == nil)
        #expect(try key("\u{1B}") == .escape)
        #expect(try key("\u{F701}") == .next)
    }

    @Test func whatDrawsAsNothingShows() {
        #expect(PlainLine("let a = 1").edits.isEmpty)
        #expect(PlainLine("a\tb").text == "a   b")
        #expect(PlainLine("\t\tb").text == "        b")
        #expect(PlainLine("a\u{200B}b\u{202E}").text == "a‹U+200B›b‹U+202E›")
        #expect(PlainLine("a\u{E0041}").text == "a‹U+E0041›")
        // An emoji keeps what joins it.
        #expect(PlainLine("👩‍💻 ❤️").edits.isEmpty)
        #expect(PlainLine("👩\u{200D}\u{200D}💻").text.contains("‹U+200D›"))
        #expect(PlainLine.shown("a\nb\u{FEFF}") == "a\nb‹U+FEFF›")
        #expect(PlainLine("é日").isASCII == false)
    }

    @Test func linesBreakWhereTheWidthEnds() {
        let wrap = DiffWrap(font: .monospacedSystemFont(ofSize: 12, weight: .regular))
        let width = wrap.advance * 10
        for text in ["", "short", "0123456789", "0123456789a", String(repeating: "x y", count: 40), "日本語日本語日本語", "e\u{301}éa\u{200B}"] {
            let line = PlainLine(text)
            let ranges = wrap.ranges(of: line, width: width)
            #expect(ranges.count == wrap.count(of: line, width: width), "\(text)")
            #expect(ranges.map(\.length).reduce(0, +) == line.text.utf16.count)
        }
        #expect(wrap.count(of: PlainLine("0123456789a"), width: width) == 2)
        #expect(wrap.count(of: PlainLine("日本語日本語日本語"), width: width) > 1)
    }

    @Test func aLongDiffIsQuickAndKeepsItsPlace() {
        let list = DiffList(style: RowStyle(Theme()))
        list.frame = NSRect(x: 0, y: 0, width: 600, height: 400)
        let lines = (0..<50_000).map {
            DiffRow.line(.init(kind: "added", old: nil, new: $0, text: "\tline \($0) of many", spans: nil))
        }
        let clock = ContinuousClock()
        let time = clock.measure {
            list.show(lines, fromTop: true)
            list.layoutSubtreeIfNeeded()
        }
        #expect(time < .seconds(2))
        let table = list.table
        let clip = table.enclosingScrollView!.contentView
        for _ in 0..<5 { list.page(1) }
        let row = table.row(at: NSPoint(x: 1, y: clip.bounds.minY + 1))
        #expect(row > 50)
        let offset = table.rect(ofRow: row).minY - clip.bounds.minY
        list.show([.title("x"), .hunk("@@")] + lines, fromTop: false)
        #expect(abs(table.rect(ofRow: row + 2).minY - clip.bounds.minY - offset) < 1)
        list.show(lines, fromTop: true)
        #expect(clip.bounds.minY <= 0)
    }
}

@Suite struct ReviewModelTests {
    private let backend = FakeAgents()
    private var fake: FakeReviews { backend.reviews }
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

    @Test func itActsOnWhatIsShown() async {
        await shown()
        #expect(review.press(.letter("m")))
        await until { review.message?.text == "Merged b into main (fast-forward)." }
        #expect(fake.calls == ["merge a"])
        fake.refusal = CallError(message: "main has uncommitted changes")
        _ = review.press(.letter("r"))
        await until { review.message == ReviewNotice(text: "main has uncommitted changes", isError: true) }
    }

    @Test func changedWorkIsShownFirst() async {
        await shown()
        for (key, call) in [("m", "merge a"), ("r", "rebase a"), ("z", "dismiss a")] {
            fake.calls = []
            fake.diff = diff("more for \(key)")
            _ = review.press(.letter(Character(key)))
            await until { review.message?.text.contains("Press \(key) again") == true }
            #expect(fake.calls.isEmpty)
            #expect(review.diff == fake.diff)
            // Neither held, nor before it could be read.
            _ = review.press(.letter(Character(key)), isRepeat: true)
            _ = review.press(.letter(Character(key)))
            await settle()
            #expect(fake.calls.isEmpty)
            _ = review.press(.letter(Character(key)))
            await until { fake.calls == [call] }
        }
    }

    @Test func aKeyPressedAtOnceSaysWhy() async {
        fake.diff = diff()
        review.show()
        await until { review.diff != nil }
        _ = review.press(.letter("m"))
        #expect(review.message?.text == "The changes have only just come up. Press m again to merge.")
    }

    @Test func whatCameUpMeanwhileIsNotMerged() async throws {
        await shown()
        // The check is answered with what the key was pressed on, but only
        // after something newer came up.
        var isHeld = true
        fake.onRead = { await until { !isHeld } }
        _ = review.press(.letter("m"))
        await pause()
        fake.onRead = {}
        fake.diff = diff("newer")
        review.update(try agent("a", updated: 5))
        await until { review.diff == diff("newer") }
        isHeld = false
        await until { review.message?.text.contains("again") == true }
        #expect(fake.calls.isEmpty)
        #expect(review.diff == diff("newer"))
    }

    @Test func nothingShownIsNotMerged() async {
        fake.unreadable = CallError(message: "the worktree is gone")
        review.show()
        await until { review.error == "the worktree is gone" }
        await settle()
        _ = review.press(.letter("m"))
        await pause()
        #expect(fake.calls.isEmpty)
        #expect(review.message?.text == "the worktree is gone")
        _ = review.press(.letter("z"))
        await until { fake.calls == ["dismiss a"] }
    }

    @Test func discardTakesTwoPresses() async {
        await shown()
        _ = review.press(.letter("x"))
        // Before it says what is lost.
        _ = review.press(.letter("x"))
        await until { review.message?.text.contains("1 commit not merged into main") == true }
        _ = review.press(.letter("x"), isRepeat: true)
        _ = review.press(.letter("x"))
        await settle()
        _ = review.press(.letter("x"), isRepeat: true)
        await pause()
        #expect(fake.calls.isEmpty)
        _ = review.press(.letter("x"))
        await until { fake.calls == ["discard a"] }
    }

    @Test func whatHappensBetweenStartsOver() async throws {
        await shown()
        func ask() async {
            _ = review.press(.letter("x"))
            await until { review.losses != nil }
            await settle()
        }
        await ask()
        _ = review.press(.letter("j"))
        #expect(review.losses == nil)
        await ask()
        review.hide()
        review.show()
        await settle()
        #expect(review.losses == nil)
        await ask()
        review.update(try agent("a", "running", updated: 1))
        #expect(review.losses == nil)
        await settle()
        await ask()
        // New work that only the second press finds.
        fake.diff = diff(commits: 2)
        _ = review.press(.letter("x"))
        await until { review.message?.text.contains("2 commits") == true }
        await settle()
        #expect(fake.calls.isEmpty)
        // It leaves the screen while the second press looks.
        var (reads, isHeld) = (0, true)
        fake.onRead = {
            reads += 1
            await until { !isHeld }
        }
        _ = review.press(.letter("x"))
        await until { reads == 1 }
        review.hide()
        isHeld = false
        await pause(80)
        #expect(fake.calls.isEmpty)
    }

    @Test func unknownLossesAreSaid() async {
        await shown()
        fake.unreadable = CallError(message: "git failed")
        _ = review.press(.letter("x"))
        await until { review.message?.text.contains("could not find out what would be lost (git failed)") == true }
        await settle()
        // It can be read now: that is not what was agreed to.
        fake.unreadable = nil
        _ = review.press(.letter("x"))
        await until { review.losses?.isSame(as: .work(diff())) == true }
        #expect(fake.calls.isEmpty)
    }

    @Test func aLateReadIsNotShownOverANewerOne() async throws {
        await shown()
        var (reads, isHeld) = (0, true)
        fake.onRead = {
            reads += 1
            await until { !isHeld }
        }
        review.update(try agent("a", updated: 5))
        await until { reads == 1 }
        fake.onRead = {}
        fake.diff = diff("newer")
        _ = review.press(.letter("m"))
        await until { review.diff == diff("newer") }
        isHeld = false
        await pause(80)
        #expect(review.diff == diff("newer"))
        #expect(fake.calls.isEmpty)
    }

    @Test func aFailureOutOfSightIsTold() async {
        await shown()
        var late: [String] = []
        review.onLateError = { late.append($0) }
        fake.refusal = CallError(message: "conflict")
        var isHeld = true
        fake.onAct = { await until { !isHeld } }
        _ = review.press(.letter("m"))
        await until { !fake.calls.isEmpty }
        review.hide()
        isHeld = false
        await until { late == ["conflict"] }
    }

    @Test func theFileStaysChosen() async throws {
        fake.diff = try decode(served)
        review.show()
        await until { review.diff != nil }
        _ = review.press(.next)
        _ = review.press(.letter("j"), isRepeat: true)
        #expect(review.selected?.path == "src/lib.rs")
        var fewer = try #require(fake.diff)
        fewer.files.removeFirst()
        fake.diff = fewer
        review.update(try agent("a", updated: 2))
        await until { review.diff == fewer }
        #expect(review.selected?.path == "src/lib.rs")
        // Two paths the daemon made the same are two files.
        fewer.files = [fewer.files[0], fewer.files[0]]
        fake.diff = fewer
        review.update(try agent("a", updated: 3))
        await until { review.diff == fewer }
        _ = review.press(.next)
        #expect(review.index == 1)
    }

    @Test func keysAreTheReviews() async {
        await shown()
        var left = 0
        review.onLeave = { left += 1 }
        #expect(review.press(.escape))
        #expect(review.press(.escape, isRepeat: true))
        #expect(left == 1)
        #expect(!review.press(.letter("o")))
        #expect(!review.press(.letter("c")))
    }
}

@Suite struct ReviewTabTests {
    private let backend = FakeAgents()
    private var fake: FakeReviews { backend.reviews }
    private let model: AgentModel

    init() {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme())
        backend.reviews.diff = diff()
        model.update(connected: true)
    }

    @Test func theConversationKeepsWhatWasTyped() async throws {
        model.update([try agent("a"), try agent("c")])
        model.select(.agent("a"))
        model.draft = "half"
        model.showChanges(true)
        #expect(model.review?.agent == "a")
        #expect(!model.takesFiles)
        model.select(.agent("c"))
        #expect(model.review == nil)
        model.select(.agent("a"))
        #expect(model.review != nil)
        _ = model.review?.press(.escape)
        #expect(model.review == nil)
        #expect(model.draft == "half")
    }

    @Test func aSessionIsShownOnItsChanges() async throws {
        model.showChanges(of: "a")
        #expect(model.review == nil)
        model.update([try agent("a")])
        #expect(model.review?.agent == "a")
        await until { model.review?.diff == diff() }
        // Opened for its conversation, that is what shows.
        model.show("a")
        #expect(model.review == nil)
        model.showChanges(true)
        model.update([])
        #expect(model.review == nil)
    }

    @Test func closedSessionsAreChosenByTheirId() async throws {
        fake.closed = try decode(servedClosed)
        model.select(.new)
        await until { model.closed.total == 60 }
        #expect(!model.press(.up, isRepeat: false))
        #expect(!model.press(.delete, isRepeat: false))
        #expect(model.press(.down, isRepeat: false))
        #expect(model.press(.down, isRepeat: false))
        #expect(model.closed.row?.title == "Kept")
        // Another is closed meanwhile, and takes its row.
        fake.closed.sessions.insert(fake.closed.sessions[2], at: 0)
        fake.closed.sessions[0].agent = "claude-code:n"
        fake.closed.total = 61
        model.update([try agent("z")])
        await until { model.closed.total == 61 }
        #expect(model.closed.row?.title == "Kept")
        // Held, or with something typed, Enter is not for the list.
        #expect(model.press(.enter, isRepeat: true))
        model.draft = "x"
        #expect(!model.press(.enter, isRepeat: false))
        model.draft = ""
        #expect(fake.calls.isEmpty)
        fake.transcriptOnly = true
        #expect(model.press(.enter, isRepeat: false))
        await until { fake.calls == ["reopen claude-code:b"] }
        model.update([try agent("z"), try agent("claude-code:b", "idle")])
        #expect(model.selected == .agent("claude-code:b"))
        #expect(model.note?.contains("only the conversation is back") == true)
    }

    @Test func deleteAsksWithWhatIsLost() async throws {
        let info = try agent()
        let deletion = try #require(Deletion(.session(info), in: 2, backend: backend))
        #expect(!deletion.isReady)
        #expect(try await deletion.confirm() == false)
        await until { deletion.isReady }
        #expect(deletion.text.contains("• 1 commit not merged into main"))
        fake.diff = diff(commits: 3)
        #expect(try await deletion.confirm() == false)
        #expect(fake.calls.isEmpty)
        #expect(deletion.text.contains("It has changed"))
        #expect(deletion.text.contains("3 commits"))
        #expect(try await deletion.confirm())
        #expect(fake.calls == ["discard a"])
        // One in a terminal, or without a worktree, is not strata's to delete.
        var other = info
        other.worktree = nil
        #expect(Deletion(.session(other), in: 2, backend: backend) == nil)
    }

    @Test func cancelStopsADeleteThatStillLooks() async throws {
        let deletion = try #require(Deletion(.session(try agent()), in: 2, backend: backend))
        await until { deletion.isReady }
        var (reads, isHeld) = (0, true)
        fake.onRead = {
            reads += 1
            await until { !isHeld }
        }
        let deleting = Task { try await deletion.confirm() }
        await until { reads == 1 }
        #expect(!deletion.isSent)
        deletion.cancel()
        isHeld = false
        #expect(try await deleting.value == false)
        #expect(fake.calls.isEmpty)
        // Nor can it be agreed to later.
        #expect(try await deletion.confirm() == false)
        #expect(fake.calls.isEmpty)
    }

    @Test func aDeleteThatIsSentSaysSo() async throws {
        let deletion = try #require(Deletion(.session(try agent()), in: 2, backend: backend))
        await until { deletion.isReady }
        var isHeld = true
        fake.onAct = { await until { !isHeld } }
        let deleting = Task { try await deletion.confirm() }
        await until { deletion.isSent }
        #expect(deletion.text.contains("can't be stopped any more"))
        isHeld = false
        #expect(try await deleting.value)
    }

    @Test func aCardBehindTheChangesComesUpAnew() async throws {
        let info: Agent = try decode(
            #"{"id":"a","title":"T","projectId":2,"hosted":true,"state":"idle","worktree":"/w","branch":"b","proposal":{"id":1,"title":"T","branch":"t","brief":"B","proposedAt":1}}"#
        )
        model.update([info])
        model.select(.agent("a"))
        let card = try #require(model.card)
        model.showChanges(true)
        card.arrived = .now - .seconds(5)
        model.update([info])
        #expect(.now - card.arrived >= .seconds(5))
        model.showChanges(false)
        #expect(.now - card.arrived < ProposalModel.grace)
    }

    @Test func aClosedSessionWithoutItsWorktreeIsCounted() async throws {
        fake.closed = try decode(servedClosed)
        fake.unreadable = CallError(message: "the worktree is gone")
        let deletion = try #require(Deletion(.closed(fake.closed.sessions[1]), in: 2, backend: backend))
        await until { deletion.isReady }
        #expect(deletion.losses?.lines == ["1 commit not merged into the checkout's branch"])
        // Its worktree is there, so why it cannot be read is said.
        let work = try #require(Deletion(.closed(fake.closed.sessions[2]), in: 2, backend: backend))
        await until { work.isReady }
        #expect(work.losses == .unknown("the worktree is gone"))
    }

    @Test func aDaemonThatDoesNotAnswerIsSaid() async throws {
        fake.onRead = { await pause(3000) }
        let losses = await Losses.read("a", backend, most: .milliseconds(20))
        #expect(losses.lines == nil)
        #expect(losses.text.contains("no answer"))
    }
}

@Suite struct InboxReviewTests {
    private let backend = FakeAgents()
    private var fake: FakeReviews { backend.reviews }
    private let model: InboxModel

    init() {
        model = InboxModel(backend: backend, theme: Theme(), settling: settling)
        model.update(connected: true)
        backend.reviews.diff = diff()
        backend.reviews.stat = .init(files: 3, insertions: 48, deletions: 11)
    }

    private func update(_ agents: [Agent]) {
        var parts = Parts()
        parts.agents = agents
        model.update(parts)
    }

    private func open(_ agents: [Agent]) async {
        update(agents)
        model.open()
        for id in agents.filter({ $0.awaitingReview == true }).compactMap(\.id) {
            await until { model.review.stat(of: id) != nil }
        }
        await settle()
    }

    @Test func aDoneAgentIsReviewedFromItsRow() async throws {
        await open([try agent()])
        #expect(model.review.stat(of: "a")?.text == "+48 −11 in 3 files")
        for (key, call) in [("m", "merge a"), ("r", "rebase a"), ("z", "dismiss a")] {
            #expect(model.press(.letter(Character(key))))
            await until { fake.calls.last == call }
        }
        await until { model.review.message?.text == "Review closed. b and its worktree stay." }
        var opened: String?
        model.onOpenChanges = { opened = $1 }
        #expect(model.press(.letter("d")))
        #expect(opened == "a")
        #expect(!model.isOpen)
    }

    @Test func aRowThatIsOldIsShownAgain() async throws {
        await open([try agent()])
        fake.stat = .init(files: 4, insertions: 50, deletions: 11)
        model.press(.letter("m"))
        await until { model.review.message?.text.contains("again") == true }
        #expect(fake.calls.isEmpty)
        #expect(model.review.stat(of: "a") == fake.stat)
        #expect(model.review.message?.text == "b has +50 −11 in 4 files now. Press m again to merge.")
        model.press(.letter("m"), isRepeat: true)
        await settle()
        model.press(.letter("m"))
        await until { fake.calls == ["merge a"] }
    }

    @Test func discardIsForOneRow() async throws {
        let agents = [try agent("a"), try agent("c")]
        await open(agents)
        func ask() async {
            model.press(.letter("x"))
            await until { model.review.isAsking("a") }
            await settle()
        }
        await ask()
        #expect(model.review.message?.text.contains("1 commit not merged into main") == true)
        // To another row and back.
        model.press(.down)
        #expect(!model.review.isAsking("a"))
        model.press(.letter("x"))
        await pause(10)
        model.press(.up)
        await settle()
        #expect(model.review.message == nil)
        await ask()
        // Its row moves.
        var first = try agent("b")
        first.since = 9
        update([first] + agents)
        #expect(!model.review.isAsking("a"))
        await settle()
        await ask()
        // It does something.
        update([first, try agent("a", updated: 4), agents[1]])
        #expect(!model.review.isAsking("a"))
        await settle()
        await ask()
        model.press(.letter("x"), isRepeat: true)
        await pause()
        #expect(fake.calls.isEmpty)
        model.press(.letter("x"))
        await until { fake.calls == ["discard a"] }
    }

    @Test func aRefusalIsShownAndKept() async throws {
        await open([try agent("a"), try agent("c")])
        fake.refusal = CallError(message: "would conflict")
        var isHeld = true
        fake.onAct = { await until { !isHeld } }
        model.press(.letter("m"))
        await until { fake.calls.count == 1 }
        model.press(.down)
        isHeld = false
        await until { model.review.message == ReviewNotice(text: "“T”: would conflict", isError: true) }
        model.press(.up)
        #expect(model.review.message == nil)
        await settle()
        isHeld = true
        model.press(.letter("m"))
        await until { fake.calls.count == 2 }
        model.close()
        isHeld = false
        await pause(80)
        model.open()
        #expect(model.review.message?.text == "“T”: would conflict")
    }

    @Test func onlyDoneAgentsAreReviewed() async throws {
        await open([try agent("a", "running")])
        for key in "dmrxz" { #expect(!model.press(.letter(key))) }
        #expect(fake.calls.isEmpty)
    }
}
