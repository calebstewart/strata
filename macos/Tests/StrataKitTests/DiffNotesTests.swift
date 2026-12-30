import AppKit
import Testing

@testable import StrataKit

/// The daemon's side of the notes on lines: it keeps them, and tells of them
/// before it answers.
final class FakeReviewNotes {
    var all: [ReviewNote] = []
    var inputs: [ReviewNoteInput] = []
    var calls: [String] = []
    var refusal: CallError?
    /// Holds a call back, or fails after the note was kept.
    var onCall: () async throws -> Void = {}
    var onKept: () throws -> Void = {}
    var publish: ([ReviewNote]) -> Void = { _ in }
    private var last = 0

    func put(_ path: String, _ lines: [Diff.Line], _ note: String) -> ReviewNote {
        last += 1
        let news = lines.compactMap(\.new), olds = lines.filter { $0.kind == "removed" }.compactMap(\.old)
        let made = ReviewNote(
            id: last, path: path, lines: Array(lines.prefix(ReviewNote.mostLines)),
            more: max(0, lines.count - ReviewNote.mostLines),
            new: news.isEmpty ? nil : [news.first!, news.last!],
            removed: olds.isEmpty ? nil : [olds.first!, olds.last!],
            location: "line \(news.first ?? olds.first ?? 0)", note: note)
        all.append(made)
        publish(all)
        return made
    }

    fileprivate func call(_ name: String) async throws {
        calls.append(name)
        try await onCall()
        if let refusal { throw refusal }
    }

    func clear() {
        all = []
        publish(all)
    }
}

extension FakeAgents: ReviewNoteBackend {
    private var fake: FakeReviewNotes { reviews.notes }

    func add(reviewNote: ReviewNoteInput, to agent: String) async throws -> ReviewNote {
        try await fake.call("add \(agent) \(reviewNote.note)")
        fake.inputs.append(reviewNote)
        let lines = reviewNote.lines.map { Diff.Line(kind: $0.kind, old: $0.old, new: $0.new, text: $0.text, spans: nil) }
        let note = fake.put(reviewNote.path, lines, reviewNote.note)
        try fake.onKept()
        return note
    }
    func update(reviewNote: Int, of agent: String, to text: String) async throws {
        try await fake.call("update \(agent) \(reviewNote) \(text)")
        guard let index = fake.all.firstIndex(where: { $0.id == reviewNote }) else {
            throw CallError(message: "no unsent review note", code: -32001)
        }
        fake.all[index].note = text
        fake.publish(fake.all)
    }
    func remove(reviewNote: Int, of agent: String) async throws {
        try await fake.call("remove \(agent) \(reviewNote)")
        fake.all.removeAll { $0.id == reviewNote }
        fake.publish(fake.all)
    }
    func clearReviewNotes(of agent: String) async throws {
        try await fake.call("clear \(agent)")
        fake.clear()
    }
}

private func pause(_ milliseconds: Int = 30) async { try? await Task.sleep(for: .milliseconds(milliseconds)) }

private func until(_ line: Int = #line, _ isDone: () -> Bool) async {
    let start = ContinuousClock.now
    while !isDone(), .now - start < .seconds(10) { await pause(2) }
    #expect(isDone(), "line \(line)")
}

/// A hunk from its lines: ` context`, `+added`, `-removed`.
private nonisolated func hunk(_ old: Int, _ new: Int, _ lines: [String]) -> Diff.Hunk {
    var (old, new) = (old, new)
    return Diff.Hunk(
        header: "@@ -\(old) +\(new) @@",
        lines: lines.map { line in
            let text = String(line.dropFirst())
            defer {
                if line.first != "+" { old += 1 }
                if line.first != "-" { new += 1 }
            }
            switch line.first {
            case "+": return .init(kind: "added", old: nil, new: new, text: text, spans: nil)
            case "-": return .init(kind: "removed", old: old, new: nil, text: text, spans: nil)
            default: return .init(kind: "context", old: old, new: new, text: text, spans: nil)
            }
        })
}

private nonisolated func file(_ path: String, _ hunks: Diff.Hunk...) -> Diff.File {
    .init(
        path: path, oldPath: nil, status: "modified", uncommitted: false, binary: false, insertions: 1, deletions: 0,
        hunks: hunks, truncated: false)
}

private func diff(_ files: [Diff.File]) -> Diff {
    Diff(
        branch: "strata/fix", base: "0", target: "main", commits: 1, unmerged: 1, behind: 0, uncommitted: false,
        stat: .init(files: files.count, insertions: 1, deletions: 0), files: files, omittedFiles: 0)
}

private nonisolated let a = file(
    "src/a.rs", hunk(1, 1, [" fn a() {", "-    let d = 200;", "+    let d = 450;", "+    let e = 1;", " }"]),
    hunk(10, 11, [" x", "+y"]))
private nonisolated let b = file("src/b.rs", hunk(5, 5, [" use b;", "+use c;"]))

/// The same numbers in every run.
private nonisolated struct Seeded: RandomNumberGenerator {
    var state: UInt64 = 628

    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var z = state
        z = (z ^ (z >> 30)) &* 0xBF58_476D_1CE4_E5B9
        z = (z ^ (z >> 27)) &* 0x94D0_49BB_1331_11EB
        return z ^ (z >> 31)
    }
}

/// Not on the main thread, for which other tests wait.
@Suite nonisolated struct DiffLinesTests {
    private func lines(_ text: [String]) -> DiffLines { DiffLines(file("f", hunk(1, 1, text))) }

    @Test func aNoteIsFoundByItsNumbersOrBySayingSomething() {
        let here = DiffLines(a)
        #expect(here.lines.count == 7 && here.hunks == [0, 0, 0, 0, 0, 1, 1])
        #expect(here.find(Array(here.lines[1...2])) == 1...2)
        // Moved: only what says something, and only once.
        let moved = lines([" new", " fn a() {", " }", "+    let d = 450;", " }"])
        #expect(moved.find([here.lines[2]]) == 3...3)
        #expect(moved.find([here.lines[4]]) == nil)
        #expect(lines([" new", " }"]).find([here.lines[4]]) == nil, "a brace says nothing")
        // Not across hunks, and not when the kind is another.
        #expect(here.find([here.lines[4], here.lines[5]]) == nil)
        #expect(lines(["+fn a() {"]).find([here.lines[0]]) == nil)
        #expect(here.find([]) == nil)
        // Lines past those a note keeps belong to it.
        #expect(here.find([here.lines[1]], more: 2) == 1...3)
        #expect(here.find([here.lines[3]], more: 9) == 3...4)
        // A long line is kept in part.
        let long = String(repeating: "é", count: 300)
        var kept = lines([" " + long]).lines[0]
        kept.text = ReviewNote.cut(kept.text)
        #expect(kept.text.unicodeScalars.count == 200)
        #expect(lines([" " + long]).find([kept]) == 0...0)
    }

    @Test func aLineIsFollowedNotItsLikeness() {
        let old = lines([" a {", " one", " }", " b {", " two", " }", " end"])
        // Three more above: each brace is still its own.
        let more = lines(["+n1", "+n2", " a {", " one", " }", " b {", " two", " }", " end"])
        #expect(old.follow(2...2, to: more) == 4...4 && old.follow(5...5, to: more) == 7...7)
        // Its block went, and the other brace is not it.
        let fewer = lines([" b {", " two", " }", " end"])
        #expect(old.follow(1...2, to: fewer) == nil && old.follow(5...5, to: fewer) == 2...2)
        // Something came between.
        #expect(old.follow(0...1, to: lines([" a {", "+x", " one", " }"])) == nil)
        #expect(old.follow(0...6, to: old) == 0...6)
        #expect(old.follow(0...0, to: lines([])) == nil)
    }

    @Test func linesFarFromTheChangesStay() {
        // Repeated text between two edits far apart.
        let text = (0..<2000).map { [" fn f\($0 / 4)() {", " let a = 1;", " done();", " }"][$0 % 4] }
        var edited = text
        (edited[5], edited[1900]) = ("+changed", "+changed too")
        let (old, new) = (lines(text), lines(edited))
        for range in [1001...1004, 1003...1003, 4...4, 1901...1999] {
            #expect(old.follow(range, to: new) == range, "\(range)")
        }
        #expect(old.follow(5...5, to: new) == nil && old.follow(4...6, to: new) == nil)
        edited.insert(contentsOf: ["+x", "+y", "+z"], at: 1000)
        #expect(old.follow(1003...1003, to: lines(edited)) == 1006...1006)
        #expect(old.follow(998...1001, to: lines(edited)) == nil)
    }

    @Test func whatMayBeAnotherLineIsNotFollowed() {
        // One of two that are the same went: no one can say which.
        let two = lines([" start here", " }", " }", " the end"]), one = lines([" start here", " }", " the end"])
        #expect(two.follow(1...1, to: one) == nil && two.follow(2...2, to: one) == nil)
        // Beside a line that is known, it is known.
        #expect(two.follow(0...1, to: one) == 0...1 && two.follow(2...3, to: one) == 1...2)
        // A brace alone among changed lines may be any.
        let old = lines([" same line", " alpha {", " }", " beta", " last line"])
        #expect(old.follow(2...2, to: lines([" same line", " gamma {", " }", " delta", " last line"])) == nil)
        // The same block once more, somewhere in a text that repeats itself.
        let period = (0..<3000).map { " line \($0 % 100)" }
        let more = lines(Array(period[..<1500]) + Array(period[..<100]) + Array(period[1500...]))
        #expect(lines(period).follow(2000...2000, to: more) == nil)
    }

    /// Against lines that carry their own number, which is not compared.
    @Test func noLineIsTakenForAnother() {
        var random = Seeded()
        var (right, wrong) = (0, 0)
        for round in 0..<60 {
            // Blocks with a name of their own, and the same lines in each.
            var next = 0
            func block() -> [(id: Int, text: String)] {
                next += 1
                return ([" fn block\(next)() {"] + (0..<Int.random(in: 1...4, using: &random)).map { " step \($0);" } + [" }"])
                    .enumerated().map { (next * 10 + $0.offset, $0.element) }
            }
            let blocks = (0..<(round % 2 == 0 ? 30 : 900)).map { _ in block() }
            var after = blocks
            // Apart, from the end: one that takes another's place may be it.
            for part in (0..<5).reversed() {
                let at = part * blocks.count / 5 + Int.random(in: 0..<4, using: &random)
                switch Int.random(in: 0..<4, using: &random) {
                case 0: after.remove(at: at)
                case 1: after.insert(block(), at: at)
                case 2: after[at].insert((-1, " changed \(at)"), at: 1)
                default: break
                }
            }
            let (old, new) = (blocks.flatMap(\.self), after.flatMap(\.self))
            let (from, to) = (lines(old.map(\.text)), lines(new.map(\.text)))
            for index in old.indices {
                guard let place = from.follow(index...index, to: to)?.lowerBound else { continue }
                if new[place].id == old[index].id { right += 1 } else { wrong += 1 }
            }
        }
        #expect(wrong == 0 && right > 50_000, "\(right) right, \(wrong) wrong")
    }

    @Test func manyOldVersionsAreQuick() {
        let text = (0..<50_000).map { " line \($0 % 100) of many" }
        let olds = (0..<20).map { version in
            var text = text
            (text[5], text[49_000]) = ("+version \(version)", "+other \(version)")
            return lines(text)
        }
        let new = lines(text)
        let places = stride(from: 1000, to: 48_000, by: 1000).map { $0...($0 + 2) }
        let time = ContinuousClock().measure {
            for old in olds { for place in places { #expect(old.follow(place, to: new) == place) } }
        }
        #expect(time < .seconds(2), "\(time)")
    }

    @Test func aBigRewriteIsQuick() {
        let old = lines((0..<20_000).map { " old \($0)" } + ["+mine", " }"])
        let new = lines((0..<20_000).map { " new \($0)" } + ["+mine", " }", " x"])
        let time = ContinuousClock().measure { #expect(old.follow(20_000...20_000, to: new) == 20_000...20_000) }
        #expect(time < .seconds(1))
    }

    /// As crates/strata-agents/src/review_notes.rs writes them.
    @Test @MainActor func theDaemonsNotesAreRead() throws {
        let part: [String: [ReviewNote]] = try decode(
            ##"{"a":[{"id":7,"path":"src/lib.rs","lines":[{"kind":"context","old":18,"new":18,"text":"\tlet a = \"x\";"},{"kind":"removed","old":19,"new":null,"text":"let d = 200;"},{"kind":"added","old":null,"new":19,"text":"let d = 450;"}],"more":0,"new":[18,19],"removed":[19,19],"note":"Use the\ntheme","location":"lines 18–19 (old 19)","createdAt":1700000000000},{"id":8,"path":"src/lib.rs","lines":[{"kind":"removed","old":19,"new":null,"text":"let d = 200;"}],"more":0,"new":null,"removed":[19,19],"note":"Why?","location":"old line 19, removed","createdAt":1700000000000}]}"##)
        let notes = try #require(part["a"])
        #expect(notes.map(\.id) == [7, 8] && notes[0].lines[1] == .init(kind: "removed", old: 19, new: nil, text: "let d = 200;", spans: nil))
        #expect(notes[0].new == [18, 19] && notes[1].new == nil && notes[1].location == "old line 19, removed")
        #expect(NoteGroup.Row(notes[1]).lead == "lib.rs:−19")
    }

    @Test @MainActor func whatIsSentFitsInARequest() throws {
        let quotes = String(repeating: "\"", count: 300)
        let lines = (1...ReviewNote.mostLinesIn).map {
            Diff.Line(kind: "context", old: 1_000_000 + $0, new: 1_000_000 + $0, text: quotes, spans: [])
        }
        let input = ReviewNoteInput(path: "f", lines: lines, note: String(repeating: "😀", count: ReviewNote.mostNote))
        let line = try Daemon.line(1, "review.note.add", input)
        #expect(line.count < Daemon.mostLine)
        #expect(input.lines[19].text.count == 200 && input.lines[20].text.isEmpty && input.lines.count == 10_000)
        // No key the daemon does not know.
        #expect(!String(decoding: line, as: UTF8.self).contains("spans"))
    }
}

/// Real key events and clicks, in a real window that is never shown.
@Suite(.serialized) struct DiffNotesTests {
    private let backend = FakeAgents()
    private var fake: FakeReviewNotes { backend.reviews.notes }
    private let reviews = Reviews()
    private let model: AgentModel
    private let window: AgentWindow

    init() throws {
        _ = NSApplication.shared
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme(), reviews: reviews)
        window = AgentWindow(model: model, theme: Theme())
        fake.publish = { [reviews] notes in
            var parts = Parts()
            parts.reviewNotes = notes.isEmpty ? [:] : ["a": notes]
            reviews.update(parts)
        }
        backend.reviews.diff = diff([a, b])
        model.update(connected: true)
        try update()
    }

    private func update(_ at: Int = 0, state: String = "done", hosted: Bool = true, others: Bool = true) throws {
        model.update(
            try ["a", "b"].filter { $0 == "a" || others }.map {
                try decode(
                    #"{"id":"\#($0)","title":"T","projectId":2,"hosted":\#(hosted),"handedOffAt":1,"state":"\#(state)","updatedAt":\#(at),"worktree":"/w","branch":"strata/fix"}"#)
            })
    }

    private func open() async throws -> ReviewModel {
        model.showChanges(of: "a")
        let review = try #require(model.review)
        await until { review.diff != nil && review.list.window === window && window.firstResponder === review.list }
        return review
    }

    private func change(_ review: ReviewModel, _ files: [Diff.File], at: Int) async throws {
        let new = diff(files)
        backend.reviews.diff = new
        try update(at)
        await until { review.diff == new }
    }

    private func key(_ text: String, _ flags: NSEvent.ModifierFlags = [], code: UInt16? = nil, isRepeat: Bool = false) {
        window.sendEvent(
            NSEvent.keyEvent(
                with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0,
                windowNumber: window.windowNumber, context: nil, characters: text, charactersIgnoringModifiers: text,
                isARepeat: isRepeat, keyCode: code ?? UInt16(text.unicodeScalars.first!.value & 0xFF))!)
    }

    private func type(_ keys: String) { for key in keys { self.key(String(key)) } }

    private func click(_ list: DiffList, row: Int, x: CGFloat = 200, shift: Bool = false, clicks: Int = 1) {
        let rect = list.table.rect(ofRow: row)
        let at = list.table.convert(NSPoint(x: x, y: rect.minY + 10), to: nil)
        for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
            let event = NSEvent.mouseEvent(
                with: type, location: at, modifierFlags: shift ? .shift : [], timestamp: 0,
                windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: clicks, pressure: 1)!
            type == .leftMouseDown ? list.table.mouseDown(with: event) : list.table.mouseUp(with: event)
        }
    }

    private var field: CardTextView? { window.firstResponder as? CardTextView }

    private func note(_ review: ReviewModel) -> Int? {
        review.list.rows.firstIndex { if case .note = $0 { true } else { false } }
    }

    @Test func aNoteOnARangeByKeyboard() async throws {
        let review = try await open()
        let notes = review.notes
        type("j")
        #expect(review.selected?.path == "src/b.rs" && !notes.isInDiff)
        type("k")
        key("\t")
        #expect(notes.isInDiff && notes.cursor == 0)
        type("j")
        key("J", .shift)
        #expect(notes.range == 1...2 && review.selected?.path == "src/a.rs")
        #expect(review.list.marks.range == 1...2 && review.list.marks.cursor == 2)
        // It stays in its hunk.
        for _ in 0..<5 { key("\u{F701}", .shift) }
        #expect(notes.range == 1...4)
        for _ in 0..<2 { key("K", .shift) }
        type("c")
        #expect(field != nil, "at once: the next key is a word's")
        #expect(notes.draft?.lines.map(\.text) == ["    let d = 200;", "    let d = 450;"])
        #expect(review.list.rows[review.list.rowOf[2] + 1] == .editor)
        // None of the view's keys is one here.
        type("jkmrzxsoedc [n")
        #expect(backend.reviews.calls.isEmpty && notes.text == "jkmrzxsoedc [n" && notes.range == 1...2)
        key("\r", .shift)
        type("two")
        #expect(notes.text == "jkmrzxsoedc [n\ntwo")
        #expect(reviews.notes.writing == ["a": .words])
        key("\r")
        await until { notes.draft == nil }
        #expect(fake.inputs.count == 1 && fake.inputs[0].path == "src/a.rs")
        #expect(fake.inputs[0].lines == [
            .init(kind: "removed", old: 2, new: nil, text: "    let d = 200;"),
            .init(kind: "added", old: nil, new: 2, text: "    let d = 450;"),
        ])
        #expect(window.firstResponder === review.list && reviews.notes.writing.isEmpty)
        #expect(note(review) == review.list.rowOf[2] + 1 && review.list.marks.pinned == IndexSet(1...2))
        #expect(notes.count(in: review.files[0]) == 1 && notes.count(in: review.files[1]) == 0)
        // Back out, a step at a time.
        key("K", .shift)
        key("\u{1B}")
        #expect(notes.isInDiff && notes.anchor == nil)
        key("\u{1B}")
        #expect(!notes.isInDiff && model.review != nil)
        key("\u{1B}")
        #expect(model.review == nil)
    }

    @Test func aHeldKeyTypesNothing() async throws {
        let review = try await open()
        key("\t")
        type("c")
        for _ in 0..<3 { key("c", isRepeat: true) }
        #expect(review.notes.text == "")
        type("oo")
        key("o", isRepeat: true)
        #expect(review.notes.text == "ooo")
        key("\r")
        key("\r", isRepeat: true)
        await until { !fake.all.isEmpty && review.notes.draft == nil }
        key("\r", isRepeat: true)
        #expect(review.notes.draft == nil && fake.calls.count == 1)
        type("s")
        for _ in 0..<10 {
            key("s", isRepeat: true)
            await pause(5)
        }
        await until { window.firstResponder is ReplyTextView }
        for _ in 0..<3 { key("s", isRepeat: true) }
        await pause()
        #expect(backend.calls.filter { $0.hasPrefix("prompt") } == ["prompt a "])
        #expect(model.draft == "" && model.review == nil)
    }

    @Test func notesAreEditedDeletedAndGoneTo() async throws {
        let lines = DiffLines(a).lines
        let one = fake.put("src/a.rs", [lines[3]], "Drop e")
        let gone = fake.put("src/a.rs", [.init(kind: "added", old: nil, new: 2, text: "gone;", spans: nil)], "stale")
        let three = fake.put("src/b.rs", [DiffLines(b).lines[1]], "Why c?")
        let lost = fake.put("src/none.rs", [lines[0]], "its file went")
        let review = try await open()
        let notes = review.notes
        // Those with no place are above the file, each saying where it was.
        #expect(review.list.rows[1] == .heading("No longer in the diff (still sent as written):"))
        #expect(review.list.rows[2] == .note(.init(note: gone, number: 2, isGone: true)))
        #expect(review.list.rows[3] == .note(.init(note: lost, number: 4, isGone: true)))
        var seen: [String] = []
        for _ in 0..<5 {
            type("]")
            type("n")
            seen.append("\(review.selected?.path ?? "") \(notes.cursor ?? -1)")
        }
        #expect(seen == ["src/a.rs 3", "src/a.rs 3", "src/b.rs 1", "src/b.rs 1", "src/a.rs 3"])
        type("[")
        key("[", isRepeat: true)
        type("n")
        type("[")
        type("n")
        #expect(review.selected?.path == "src/b.rs" && notes.cursor == 1)
        // Without the bracket, or after another key, it is nothing.
        type("]kn")
        #expect(review.selected?.path == "src/b.rs" && notes.cursor == 0)
        type("j")
        type("e")
        #expect(notes.draft?.id == three.id && notes.text == "Why c?" && field?.selectedRange().location == 6)
        #expect(note(review) != nil && !review.list.rows.contains(.note(.init(note: three, number: 3, isGone: false))))
        type("!")
        key("\r")
        await until { notes.draft == nil }
        #expect(fake.calls == ["update a 3 Why c?!"])
        // Nothing changed is nothing sent.
        type("c")
        key("\r")
        #expect(notes.draft == nil && fake.calls.count == 1)
        type("d")
        key("d", isRepeat: true)
        await until { fake.all.count == 3 }
        #expect(fake.calls == ["update a 3 Why c?!", "remove a 3"] && fake.all.contains(one))
        type("d")
        await pause()
        #expect(fake.calls.count == 2, "no note is there")
    }

    @Test func theMouseDoesTheSame() async throws {
        let review = try await open()
        let (notes, list) = (review.notes, review.list)
        click(list, row: list.rowOf[1])
        #expect(notes.isInDiff && notes.range == 1...1)
        click(list, row: list.rowOf[3], shift: true)
        #expect(notes.range == 1...3)
        // Not into another hunk, nor by a click on what is no line.
        click(list, row: list.rowOf[5], shift: true)
        #expect(notes.range == 5...5)
        click(list, row: 0)
        #expect(notes.range == 5...5)
        click(list, row: list.rowOf[1])
        click(list, row: list.rowOf[2], shift: true)
        list.onClick(.plus(1))
        #expect(notes.draft?.lines.count == 2 && field != nil, "in the range, it is on the range")
        // An empty one goes where the click is.
        click(list, row: list.rowOf[0])
        #expect(notes.draft == nil && notes.cursor == 0 && window.firstResponder === list)
        #expect(!list.rows.contains(.editor))
        list.onClick(.plus(4))
        type("words")
        click(list, row: list.rowOf[0])
        #expect(notes.text == "words" && notes.cursor == 4 && field != nil)
        key("\r")
        await until { notes.draft == nil && note(review) != nil }
        let row = try #require(note(review))
        window.contentView?.layoutSubtreeIfNeeded()
        let close = list.table.bounds.width - 10
        click(list, row: row, x: close, clicks: 2)
        click(list, row: row, x: 200)
        #expect(fake.calls.count == 1)
        // Its card is back when an editor that changed nothing goes.
        let before = list.rows
        type("e")
        #expect(notes.draft?.id != nil && note(review) == nil)
        click(list, row: list.rowOf[5])
        #expect(notes.draft == nil && notes.cursor == 5 && list.rows == before)
        #expect(window.firstResponder === list)
        window.contentView?.layoutSubtreeIfNeeded()
        click(list, row: row, x: close)
        await until { fake.all.isEmpty }
    }

    @Test func wordsStayWithTheirLines() async throws {
        let review = try await open()
        let notes = review.notes
        key("\t")
        type("jjjj")
        #expect(notes.cursor == 4)
        type("c")
        type("why")
        let editor = try #require(field)
        editor.setMarkedText("か", selectedRange: NSRange(location: 1, length: 0), replacementRange: editor.selectedRange())
        #expect(notes.text == "whyか")
        // More above it, and another brace.
        let more = file(
            "src/a.rs",
            hunk(1, 1, ["+fn z() {", "+}", " fn a() {", "-    let d = 200;", "+    let d = 450;", "+    let e = 1;", " }"]))
        try await change(review, [more, b], at: 1)
        #expect(notes.draftPlace?.range == 6...6 && notes.cursor == 6)
        #expect(review.list.rows[review.list.rowOf[6] + 1] == .editor)
        #expect(field === editor && editor.hasMarkedText() && notes.text == "whyか")
        // Its brace goes; the other one is not it.
        let without = file("src/a.rs", hunk(1, 1, ["+fn z() {", "+}"]))
        try await change(review, [without, b], at: 2)
        #expect(notes.draftPlace == nil && review.list.rows[1] == .editor && field === editor)
        // Nor when the file goes.
        try await change(review, [b], at: 3)
        #expect(review.list.rows[1] == .editor && field === editor && editor.hasMarkedText())
        try await change(review, [], at: 4)
        #expect(review.list.rows == [.editor] && field === editor)
        // It is back where it was.
        try await change(review, [b, more], at: 5)
        #expect(review.selected?.path == "src/a.rs" && notes.draftPlace?.range == 6...6 && field === editor)
        try await change(review, [without, b], at: 6)
        editor.unmarkText()
        key("\r")
        await until { notes.draft == nil }
        // Saved as it was seen, and listed as gone.
        #expect(fake.inputs[0].lines == [.init(kind: "context", old: 3, new: 4, text: "}")])
        #expect(fake.inputs[0].note == "whyか")
        #expect(review.list.rows[2] == .note(.init(note: fake.all[0], number: 1, isGone: true)))
        try await change(review, [more, b], at: 7)
        #expect(notes.places[1]?.range == 6...6)
    }

    @Test func wordsOutliveWhatHappens() async throws {
        var review = try await open()
        key("\t")
        type("c")
        type("half")
        let card = review.notes.draft?.card
        // Another file, where a second note may not begin.
        review.select(review.files[1])
        #expect(!review.notes.isWritingHere && !review.list.rows.contains(.editor))
        review.list.focus()
        #expect(review.notes.isInDiff)
        type("c")
        #expect(review.selected?.path == "src/a.rs" && review.notes.draft?.card == card)
        #expect(review.message?.text == DiffNotes.keepsDraft && field != nil)
        // The conversation, another session, the daemon, the window.
        model.showChanges(false)
        #expect(model.isWritingReview)
        await until { window.firstResponder is ReplyTextView }
        model.select(.agent("b"))
        #expect(!model.isWritingReview)
        model.update(connected: false)
        model.update(connected: true)
        model.close()
        try update(3)
        review = try await reopen()
        #expect(review.notes.text == "half" && review.notes.draft?.card == card)
        type(" done")
        #expect(review.notes.text == "half done")
        // The session goes, and comes back.
        model.update([])
        #expect(reviews.notes.writing.isEmpty)
        await until { window.firstResponder is ReplyTextView }
        try update(4)
        review = try await reopen()
        #expect(review.notes.text == "half done" && reviews.notes.writing == ["a": .words])
        key("\u{1B}")
        #expect(review.notes.draft == nil && reviews.notes.writing.isEmpty)
    }

    /// The changes again, with a note in them.
    private func reopen() async throws -> ReviewModel {
        model.showChanges(of: "a")
        let review = try #require(model.review)
        await until { review.diff != nil && review.list.window === window && window.firstResponder === review.list }
        #expect(review.list.rows.contains(.editor))
        type("c")
        #expect(review.list.editorHasKeyboard)
        return review
    }

    /// The list has the keyboard, and its keys, beside a note half written.
    @Test func onlyTheEditorTakesTheKeys() async throws {
        let review = try await open()
        let notes = review.notes
        key("\t")
        type("jc")
        type("half")
        // As a click on the file does.
        notes.leaveDiff()
        review.select(review.files[1])
        review.list.takeKeyboard()
        type("k")
        #expect(review.selected?.path == "src/a.rs" && review.list.rows.contains(.editor))
        #expect(window.firstResponder === review.list)
        type("jk")
        key("\t")
        type("jjjm")
        #expect(notes.cursor == 3 && notes.text == "half" && review.message?.text.contains("not saved") == true)
        // Another line's `c` goes to the one there is, and says so.
        type("c")
        #expect(field != nil && review.message?.text == DiffNotes.keepsDraft)
        type("!")
        #expect(notes.text == "half!")
        review.list.takeKeyboard()
        key("\u{1B}")
        key("\u{1B}")
        #expect(model.review == nil && notes.text == "half!" && reviews.notes.writing == ["a": .words])
        // The bar's link goes to it.
        model.showReviewDraft()
        await until { review.list.editorHasKeyboard }
        key("\u{1B}")
        #expect(notes.draft == nil && window.firstResponder === review.list)
        // One with nothing in it does not wait in its file.
        key("\t")
        type("c")
        #expect(notes.draft != nil)
        review.select(review.files[1])
        #expect(notes.draft == nil && window.firstResponder === review.list)
        review.select(review.files[0])
        #expect(!review.list.rows.contains(.editor))
    }

    @Test func aKeptNoteLocksNothing() async throws {
        let first = try await open()
        key("\t")
        type("c")
        type("half")
        model.update([])
        model.update(connected: true)
        backend.reviews.unreadable = CallError(message: "no worktree")
        try update(4)
        model.showChanges(of: "a")
        let review = try #require(model.review)
        #expect(review !== first)
        await until { review.error != nil && review.list.window === window && window.firstResponder === review.list }
        #expect(review.notes.text == "half" && !review.notes.isWritingHere)
        #expect(NotesStrip.away(review.notes)?.contains("src/a.rs line 1") == true)
        key("\u{1B}")
        #expect(model.review == nil && review.notes.text == "half")
        backend.reviews.unreadable = nil
        #expect(try await reopen().notes.text == "half")
    }

    /// The editor holds on to the notes, and they to the lines.
    @Test func aSessionThatGoesLeavesNoEditor() async throws {
        let review = try await open()
        key("\t")
        type("c")
        type("half")
        weak var host = review.list.editor?.host
        #expect(host != nil)
        model.update([])
        #expect(review.list.editor == nil && review.notes.draft == nil)
        await until { host == nil }
    }

    private static let question = ##"{"id":"request:1","at":1,"kind":"request","request":{"id":1,"kind":"question","agent":"a","toolUseId":"t","tool":"AskUserQuestion","summary":"s","questions":[{"question":"Which?","options":[{"label":"x"},{"label":"y"}]}]}}"##

    @Test func aQuestionIsKnownInAWindowOpenedOnTheChanges() async throws {
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "x")
        try update(1, state: "waiting_input")
        let review = try await open()
        // What it asks is not known yet.
        #expect(!model.canSendNotes(of: "a"))
        type("s")
        await pause()
        #expect(!backend.calls.contains { $0.hasPrefix("prompt") } && model.review === review)
        // The window asks for it though only the changes are shown.
        await until { backend.calls.contains("follow a") }
        model.receive(.history(try decode(##"{"agent":"a","omitted":0,"items":[\##(Self.question)]}"##)))
        #expect(model.asked?.kind == .question && !model.canSendNotes(of: "a"))
        #expect(NotesStrip.what(1, design: 2, goNext: review.notes.goNext()) == "◧ 1 review note for your next prompt, not with your answer")
        // Closed and opened again.
        model.close()
        model.showChanges(of: "a")
        #expect(model.asked == nil && !model.canSendNotes(of: "a"))
        // It waits, but for no answer.
        _ = model.conversation(of: "a")
        model.receive(.history(try decode(#"{"agent":"a","omitted":0,"items":[]}"#)))
        #expect(model.canSendNotes(of: "a"))
        #expect(NotesStrip.what(1, design: 2, goNext: review.notes.goNext()) == "◧ 1 review note and 2 design notes go with your next reply")
    }

    @Test func aNoteBeingSavedIsWaitedFor() async throws {
        let review = try await open()
        key("\t")
        type("c")
        type("x")
        var isHeld = true
        fake.onCall = { await until { !isHeld } }
        key("\r")
        model.showChanges(false)
        model.draft = "go"
        await model.send()
        #expect(model.error == "A note is still being saved. Try again in a moment." && model.draft == "go")
        #expect(!backend.calls.contains { $0.hasPrefix("prompt") })
        isHeld = false
        await until { review.notes.draft == nil }
        await model.send()
        #expect(backend.calls.contains("prompt a go"))
    }

    @Test func aNoteThatCameMeanwhileIsAskedAbout() async throws {
        let review = try await open()
        await pause(520)
        var isHeld = true
        backend.reviews.onRead = { await until { !isHeld } }
        type("m")
        await until { review.checking == .merge }
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "Why c?")
        isHeld = false
        await until { review.checking == nil }
        #expect(review.message?.text.hasPrefix("1 review note not sent. Press m again") == true)
        await pause()
        #expect(backend.reviews.calls.isEmpty)
    }

    @Test func theInboxLooksAtTheNotesAgain() async throws {
        let inbox = InboxModel(backend: backend, theme: Theme(), reviews: reviews, settling: .milliseconds(100))
        backend.reviews.stat = .init(files: 1, insertions: 1, deletions: 0)
        inbox.update(connected: true)
        var parts = Parts()
        parts.agents = [
            try decode(
                #"{"id":"a","title":"T","projectId":2,"hosted":true,"state":"done","awaitingReview":true,"updatedAt":0,"worktree":"/w","branch":"b"}"#)
        ]
        inbox.update(parts)
        inbox.open()
        await until { inbox.review.stat(of: "a") != nil }
        await pause(120)
        var isHeld = true
        backend.reviews.onRead = { await until { !isHeld } }
        inbox.press(.letter("m"))
        await until { inbox.review.isBusy("a") }
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "Why c?")
        isHeld = false
        await until { !inbox.review.isBusy("a") }
        #expect(inbox.review.message?.text.contains("1 review note not sent. Press m again") == true)
        await pause()
        #expect(backend.reviews.calls.isEmpty)
    }

    private func offered(_ files: [Diff.File]) -> Diff {
        var diff = diff(files)
        diff.canPullRequest = true
        return diff
    }

    @Test func aPullRequestsCardAndTheNotesQuestionAreTwoThings() async throws {
        backend.reviews.diff = offered([a, b])
        let pulls = backend.reviews.pulls
        let review = try await open()
        await pause(520)
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "Why c?")
        // The question, then `o`: it is not agreed to, and gone.
        type("m")
        #expect(review.message?.text.hasPrefix("1 review note not sent. Press m") == true)
        await pause(520)
        type("o")
        await until { review.ask.shown != nil }
        #expect(review.message == nil && backend.reviews.calls.isEmpty)
        #expect(review.ask.shown?.draft.hint(unsent: review.notes.unsent.hints)
            == "o/r · 1 review note not sent · press o again to open it on GitHub, Esc to cancel")
        // The card, then `m`: it closes, and the question starts over.
        await pause(520)
        type("m")
        #expect(!review.ask.isOpen && review.message?.text.hasPrefix("1 review note not sent. Press m") == true)
        await pause(520)
        type("o")
        await until { review.ask.shown != nil }
        type("m")
        await pause()
        #expect(pulls.sent.isEmpty && backend.reviews.calls.isEmpty && !review.ask.isOpen)
        type("k")
        // What clears one clears the other. Send now can't, here.
        var sending: Set<Int> = []
        review.notes.canSend = { sending.isEmpty }
        let clearing: [(String, () throws -> Void)] = [
            ("a key", { type("j") }), ("a file", { review.select(review.files.first { $0 != review.selected }!) }),
            ("a line", { review.list.onClick(.line(0, extends: false)) }),
            ("a note's key", { key("\t") }), ("a bracket", { type("]") }),
            ("the daemon", { model.update(connected: false); model.update(connected: true) }),
            ("the conversation", { model.showChanges(false); model.showChanges(true) }),
            ("work", { try update(1, state: "running"); try update(1) }),
            ("Send now", { sending.insert(1); review.notes.send() }),
        ]
        for (what, clear) in clearing {
            await until { !review.isLoading && window.firstResponder === review.list }
            await pause(520)
            type("m")
            #expect(review.message?.text.contains("not sent") == true, "\(what)")
            try clear()
            #expect(review.message?.text.contains("not sent") != true, "\(what)")
            await until { !review.isLoading && window.firstResponder === review.list }
            await pause(520)
            type("o")
            await until { review.ask.shown != nil }
            try clear()
            #expect(!review.ask.isOpen, "\(what)")
        }
        #expect(pulls.sent.isEmpty && backend.reviews.calls.isEmpty)
        // It goes with notes unsent, which stay. The card counts along.
        await until { !review.isLoading && window.firstResponder === review.list }
        await pause(520)
        type("o")
        await until { review.ask.shown != nil }
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "another")
        #expect(review.ask.isOpen && review.notes.unsent.hints == ["2 review notes not sent"])
        await pause(520)
        type("o")
        await until { pulls.sent.count == 1 }
        #expect(fake.all.count == 2)
    }

    @Test func aPullRequestAskedForAtOnceIsNoQuestionOfTheNotes() async throws {
        backend.reviews.diff = offered([a])
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "Why c?")
        let review = try await open()
        backend.reviews.diff = offered([a, b])
        try update(1)
        await until { review.files.count == 2 }
        type("o")
        #expect(review.message?.text == "The changes have only just come up. Press o again to write the pull request.")
        // One being written in Changes is counted too.
        await pause(520)
        key("\t")
        type("c")
        type("half")
        #expect(review.notes.unsent.hints == ["1 review note not sent", "1 being written"])
        // `o` in the note is a letter.
        type("o")
        #expect(!review.ask.isOpen && review.notes.text == "halfo")
        review.list.takeKeyboard()
        type("o")
        await until { review.ask.shown != nil }
        // Going on with the note closes the card.
        type("c")
        #expect(!review.ask.isOpen && field != nil)
    }

    @Test func theInboxKeepsThemApartToo() async throws {
        let inbox = InboxModel(backend: backend, theme: Theme(), reviews: reviews, settling: .milliseconds(100))
        backend.reviews.stat = .init(files: 1, insertions: 1, deletions: 0, canPullRequest: true)
        inbox.update(connected: true)
        var parts = Parts()
        parts.agents = [
            try decode(
                #"{"id":"a","title":"T","projectId":2,"hosted":true,"state":"done","awaitingReview":true,"updatedAt":0,"worktree":"/w","branch":"b"}"#)
        ]
        inbox.update(parts)
        inbox.open()
        await until { inbox.review.stat(of: "a") != nil }
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "Why c?")
        let card = inbox.review.pullRequest
        inbox.press(.letter("o"))
        #expect(inbox.review.message?.text.contains("not sent") != true)
        for _ in 0..<2 {
            await pause(120)
            inbox.press(.letter("m"))
            #expect(!card.isOpen && inbox.review.message?.text.hasPrefix("1 review note not sent. Press m") == true)
            await pause(120)
            inbox.press(.letter("o"))
            await until { card.shown != nil }
            #expect(inbox.review.message == nil && inbox.review.unsent.hints == ["1 review note not sent"])
        }
        #expect(backend.reviews.calls.isEmpty && backend.reviews.pulls.sent.isEmpty)
        await pause(120)
        inbox.press(.letter("o"))
        await until { backend.reviews.pulls.sent.count == 1 }
    }

    @Test func deletingSaysThatNotesGo() async throws {
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "Why c?")
        model.select(.agent("a"))
        model.onDelete = { _, _ in }
        model.delete(.session(try #require(model.agent)))
        #expect(model.deletion?.lostNotes() == "Lost too: 1 unsent review note.")
    }

    @Test func aFailedSaveKeepsTheWords() async throws {
        let review = try await open()
        let notes = review.notes
        key("\t")
        type("c")
        type("words")
        fake.refusal = CallError(message: "a has 50 unsent review notes; send or remove some first")
        key("\r")
        #expect(notes.isSaving && !model.canSendNotes(of: "a"))
        await until { notes.problem?.contains("50 unsent") == true }
        #expect(notes.text == "words" && field != nil)
        // Out of sight, it is said in the conversation.
        var isHeld = true
        fake.onCall = { await until { !isHeld } }
        key("\r")
        model.showChanges(false)
        isHeld = false
        await until { model.error?.hasPrefix("The note on src/a.rs was not saved: a has 50") == true }
        await until { window.firstResponder is ReplyTextView }
        fake.refusal = nil
        fake.onCall = {}
        // Kept by a daemon that went before it could say so.
        _ = try await reopen()
        let publish = fake.publish
        fake.publish = { _ in }
        fake.onKept = { throw CallError.disconnected }
        key("\r")
        await until { notes.problem != nil && !notes.isSaving }
        #expect(notes.text == "words")
        fake.onKept = {}
        fake.publish = publish
        fake.publish(fake.all)
        #expect(notes.draft == nil && fake.all.count == 1)
        // The one being changed is sent meanwhile.
        type("e")
        type("!")
        fake.clear()
        #expect(notes.draft?.id == nil && notes.text == "words!" && notes.problem?.contains("a new one") == true)
        key("\r")
        await until { notes.draft == nil }
        #expect(fake.all.map(\.note) == ["words!"])
        type("e")
        fake.clear()
        #expect(notes.draft == nil, "nothing of it was changed")
        type("c")
        notes.text = String(repeating: "x", count: ReviewNote.mostNote + 1)
        key("\r")
        #expect(!notes.isSaving && notes.draft != nil)
    }

    @Test func mergingAsksOnceWhileNotesWait() async throws {
        let review = try await open()
        await pause(520)
        let note = fake.put("src/b.rs", [DiffLines(b).lines[1]], "Why c?")
        for (key, call) in [("m", "merge a"), ("r", "rebase a"), ("z", "dismiss a")] {
            backend.reviews.calls = []
            type(key)
            #expect(review.message?.text.hasPrefix("1 review note not sent. Press \(key) again to ") == true)
            #expect(review.message?.text.hasSuffix(" anyway, or s to send them.") == true)
            // Neither held nor at once.
            self.key(key, isRepeat: true)
            type(key)
            await pause(520)
            self.key(key, isRepeat: true)
            await pause()
            #expect(backend.reviews.calls.isEmpty)
            type(key)
            await until { backend.reviews.calls == [call] }
            await until { !review.isActing }
            await pause()
        }
        backend.reviews.calls = []
        // Another key, or another note, starts over.
        type("m")
        type("j")
        #expect(review.message?.text.contains("not sent") != true)
        await pause(520)
        type("m")
        await pause(520)
        _ = fake.put("src/b.rs", note.lines, "another")
        type("m")
        #expect(review.message?.text.hasPrefix("2 review notes not sent.") == true)
        await pause(520)
        // The work changed since: that is shown, and one more press will do.
        backend.reviews.diff = diff([a])
        type("m")
        await until { review.message?.text.contains("They are shown now. 2 review notes not sent.") == true }
        #expect(backend.reviews.calls.isEmpty)
        await pause(520)
        type("m")
        await until { backend.reviews.calls == ["merge a"] }
        await until { !review.isActing }
        // A discard says that they go, in its own two presses.
        await pause(520)
        type("x")
        await until { review.message?.text.hasSuffix("Lost too: 2 unsent review notes.") == true }
        await pause(520)
        fake.clear()
        type("x")
        await until { review.losses != nil && review.message?.text.contains("Lost too") != true }
        #expect(backend.reviews.calls == ["merge a"])
        await pause(520)
        type("x")
        await until { backend.reviews.calls.last == "discard a" }
    }

    @Test func aHalfWrittenOneIsAskedAboutToo() async throws {
        let review = try await open()
        await pause(520)
        key("\t")
        type("c")
        type("half")
        review.select(review.files[1])
        review.list.focus()
        type("m")
        #expect(review.message?.text == "The note you are writing is not saved. Press m again to merge anyway.")
        #expect(backend.reviews.calls.isEmpty)
    }

    @Test func theInboxAsksToo() async throws {
        let inbox = InboxModel(backend: backend, theme: Theme(), reviews: reviews, settling: .milliseconds(300))
        backend.reviews.stat = .init(files: 1, insertions: 1, deletions: 0)
        inbox.update(connected: true)
        var parts = Parts()
        parts.agents = [
            try decode(
                #"{"id":"a","title":"T","projectId":2,"hosted":true,"state":"done","awaitingReview":true,"updatedAt":0,"worktree":"/w","branch":"b"}"#)
        ]
        inbox.update(parts)
        inbox.open()
        await until { inbox.review.stat(of: "a") != nil }
        await pause(320)
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "Why c?")
        inbox.press(.letter("m"))
        #expect(inbox.review.message?.text == "1 review note not sent. Press m again to merge anyway.")
        inbox.press(.letter("m"))
        await pause(320)
        #expect(backend.reviews.calls.isEmpty)
        inbox.press(.letter("j"))
        #expect(inbox.review.message == nil)
        inbox.press(.letter("m"))
        await pause(320)
        inbox.press(.letter("m"))
        await until { backend.reviews.calls == ["merge a"] }
        await until { !inbox.review.isBusy("a") }
        await pause(320)
        inbox.press(.letter("x"))
        await until { inbox.review.message?.text.hasSuffix("Lost too: 1 unsent review note.") == true }
    }

    @Test func theyGoWithThePromptOnce() async throws {
        _ = fake.put("src/lib/b.rs", DiffLines(a).lines.dropFirst().prefix(2).map(\.self), "Use the\ntheme")
        model.select(.agent("a"))
        let group = try #require(model.noteGroups.first)
        #expect(group.title == "◧ 1 review note on strata/fix" && group.rows.count == 1)
        #expect(group.rows[0].lead == "b.rs:2" && group.rows[0].quoted == "“let d = 200;”")
        #expect(group.rows[0].line == "Use the …")
        #expect(model.noteCount == 1 && model.sendsNotesAlone)
        model.draft = "typed "
        // Sent from Changes, what is typed stays, and it goes once.
        let review = try await open()
        type("ss")
        #expect(model.review == nil && model.sending == [.agent("a")])
        await until { model.sending.isEmpty }
        #expect(backend.calls.filter { $0.hasPrefix("prompt") } == ["prompt a "] && model.draft == "typed ")
        // Not to another session, once that one shows.
        model.select(.agent("b"))
        #expect(model.noteGroups.isEmpty)
        review.notes.send()
        await pause()
        #expect(backend.calls.filter { $0.hasPrefix("prompt") }.count == 1)
        model.select(.agent("a"))
        group.onRemove(1)
        await until { fake.all.isEmpty }
        // A session in a terminal takes none.
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "x")
        try update(9, hosted: false)
        #expect(model.noteGroups.isEmpty && !model.canSendNotes(of: "a"))
        _ = try await open()
        await until { model.review?.info.isHosted == false }
        key("\t")
        type("c")
        #expect(model.review?.notes.draft == nil)
    }

    @Test func anAnswerDoesNotTakeThem() async throws {
        _ = fake.put("src/b.rs", [DiffLines(b).lines[1]], "x")
        model.select(.agent("a"))
        _ = model.conversation(of: "a")
        model.receive(
            .message(
                agent: "a",
                try decode(
                    ##"{"id":"request:1","at":1,"kind":"request","request":{"id":1,"kind":"plan","agent":"a","toolUseId":"t","tool":"ExitPlanMode","summary":"s","input":{"plan":"# Do it"}}}"##
                )))
        #expect(model.asked?.kind == .plan)
        // The daemon sends them with a prompt only.
        #expect(model.noteCount == 0 && !model.sendsNotesAlone)
        #expect(model.noteGroups.first?.title.hasSuffix("not with this answer") == true)
        await model.send()
        #expect(backend.answers.isEmpty)
    }

    @Test func aLongDiffStaysQuick() async throws {
        let lines = (0..<50_000).map { "+line \($0 % 100) of many" }
        backend.reviews.diff = diff([file("big", hunk(1, 1, lines))])
        let review = try await open()
        let all = DiffLines(review.file).lines
        // At once: other tests wait for the same thread.
        let publish = fake.publish
        fake.publish = { _ in }
        for line in stride(from: 0, to: 50_000, by: 1000) { _ = fake.put("big", [all[line]], "note \(line)") }
        fake.publish = publish
        publish(fake.all)
        #expect(review.notes.places.count == 50)
        key("\t")
        let clock = ContinuousClock()
        var time = clock.measure { type("jjjjjjjjjj") }
        #expect(time < .milliseconds(200), "\(time)")
        time = clock.measure { type("c") }
        #expect(field != nil && time < .milliseconds(500), "\(time)")
        time = clock.measure { type("words words") }
        #expect(time < .milliseconds(500), "\(time)")
        key("\r")
        await until { review.notes.draft == nil }
        time = clock.measure { fake.clear() }
        #expect(time < .milliseconds(500), "\(time)")
    }

    @Test func whatCannotBeSeenShows() async throws {
        let note = fake.put("a\u{200B}.rs", [.init(kind: "added", old: nil, new: 1, text: "x\u{202E}y", spans: nil)], "z\u{FEFF}")
        let row = NoteGroup.Row(note)
        #expect(row.lead == "a‹U+200B›.rs:1" && row.quoted == "“x‹U+202E›y”" && row.note == "z‹U+FEFF›")
        #expect(DiffNoteRow(note: note, number: 1, isGone: true).text == "a‹U+200B›.rs · line 1: z‹U+FEFF›")
        let item: Item = try decode(
            ##"{"id":"1","at":1,"kind":"prompt","text":"","reviewNotes":{"base":"0","branch":"strata/fix","notes":[{"path":"a​.rs","location":"lines 19–23 (old 19)","lines":[{"kind":"removed","text":"\tlet d = 200;"},{"kind":"added","text":"let d = 450;"},{"kind":"context","text":"}"},{"kind":"context","text":"unseen"}],"more":2,"note":"Use *it*"}]}}"##)
        let content = RowWriter(style: RowStyle(Theme())).content(of: item, .init())
        let text = content.text.string
        for part in ["◧ 1 review note on strata/fix", "1  a‹U+200B›.rs · lines 19–23 (old 19)", "−     let d", "+ let d = 450;", "  }", "+3 more", "Use *it*"] {
            #expect(text.contains(part), "\(part) in \(text)")
        }
        #expect(!text.contains("unseen") && content.copy?.contains("Use *it*") == true && content.folds != nil)
    }
}
