import AppKit
import SwiftUI
import Testing
import WebKit

@testable import StrataKit

private func settle(_ milliseconds: Int = 40) async { try? await Task.sleep(for: .milliseconds(milliseconds)) }

private func wait(_ what: () -> Bool) async {
    for _ in 0..<250 where !what() { await settle(20) }
}

private func key(_ characters: String, _ flags: NSEvent.ModifierFlags = [], isRepeat: Bool = false) -> NSEvent {
    NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0, context: nil,
        characters: characters, charactersIgnoringModifiers: characters, isARepeat: isRepeat, keyCode: 0)!
}

/// A note as the daemon has it.
private func element(_ id: Int, _ note: String, at selector: String = "#target", more: String = "") -> String {
    ##"{"id":\##(id),"kind":"element","note":"\##(note)","createdAt":1,"selector":"\##(selector)","tag":"div","excerpt":"Target","box":[8.0,8.0,1.0,1.0]\##(more)}"##
}

private func answer(_ id: Int, _ question: String, _ values: String) -> String {
    #"{"id":\#(id),"kind":"answer","note":"","createdAt":1,"question":"\#(question)","label":"Which?","values":[\#(values)]}"#
}

extension WebKitTests {
/// Writing a note in the design's window. Its page says what is clicked, as
/// AnnotatorTests has it.
@Suite struct NoteCardTests {
    private let tree: Tree
    private let backend = FakeAgents()
    private let shown = ShownDesigns()
    private let windows: DesignWindows
    /// Has what is in the design's window, which is never shown: a page is
    /// told of its notes' places only where it is seen.
    private let seen = UnseenWindow()

    init() throws {
        tree = try Tree()
        windows = DesignWindows(backend: backend, designs: shown, theme: Theme())
        _ = NSApplication.shared
        windows.present = { [seen] in seen.contentView = $0.contentView }
        windows.update(connected: true)
        try tree.write("mock.html", "<body style='margin: 0'><div id=target style='height: 100px'>Target</div><p id=p>words</p>")
    }

    private func update(_ designs: [Design]) {
        shown.update(parts(designs))
        windows.update(parts(designs))
    }

    private func show(_ notes: [String] = [], rev: Int = 1, id: Int = 3) async throws -> DesignNotes {
        let one = try design(in: tree, rev: rev, opened: rev * 10, id: id, notes: notes)
        update([one])
        let notes = try #require(windows.windows["a"]).model.notes
        await wait { shown.isLoaded(one) && notes.isPlaced }
        #expect(shown.isLoaded(one) && notes.isPlaced)
        return notes
    }

    private var page: DesignPage? { windows.windows["a"]?.model.page }

    private let place = CGRect(x: 0, y: 0, width: 400, height: 100)

    /// The user clicks it in the page.
    private func pick(_ selector: String = "#target") {
        page?.onMark(
            .picked(
                NoteInput(kind: "element", selector: selector, tag: "div", excerpt: "Target", box: [0, 0, 400, 100]),
                place))
    }

    private func find<Found: NSView>(_ type: Found.Type) -> Found? {
        func search(_ view: NSView) -> Found? { view as? Found ?? view.subviews.lazy.compactMap(search).first }
        return seen.contentView.flatMap(search)
    }

    /// The card's text, once it has the keyboard.
    private func field() async throws -> CardTextView {
        await wait { find(CardTextView.self).map { $0.window?.firstResponder === $0 } ?? false }
        let field = try #require(find(CardTextView.self))
        #expect(field.window?.firstResponder === field)
        return field
    }

    @Test func aNoteIsPinnedAndSaved() async throws {
        let notes = try await show()
        #expect(notes.summary == "0 notes")
        pick()
        #expect(notes.draft?.anchor.selector == "#target" && notes.place == place)
        #expect(notes.summary == "0 notes, 1 being written")
        let field = try await field()
        field.keyDown(with: key("\r", .command))
        #expect(!notes.isSaving, "nothing is written")
        field.insertText("Smaller", replacementRange: field.selectedRange())
        field.insertText("\nand red ", replacementRange: field.selectedRange())
        #expect(shown.writing == ["a"])
        field.keyDown(with: key("\r", .command, isRepeat: true))
        #expect(!notes.isSaving)
        field.keyDown(with: key("\r", .command))
        await wait { notes.draft == nil }
        #expect(backend.notes.map(\.note.note) == ["Smaller\nand red"])
        #expect(backend.notes[0].note.selector == "#target" && backend.notes[0].shot == nil)
        #expect(shown.writing.isEmpty && notes.draft == nil)
        update([])
    }

    @Test func wordsAreNotLostByAClick() async throws {
        let notes = try await show([element(1, "one")])
        pick()
        page?.onMark(.dismissed)
        #expect(notes.draft == nil, "an empty card closes")
        pick()
        pick("#p")
        #expect(notes.draft?.anchor.selector == "#p", "or goes where was clicked")
        notes.text = "typed"
        let card = notes.draft
        page?.onMark(.dismissed)
        pick()
        page?.onMark(.pin("1"))
        #expect(notes.draft == card && notes.status == DesignNotes.keepsDraft)
        // Nor by what the daemon or the file does.
        await wait { find(CardTextView.self)?.string == "typed" }
        let field = try await field()
        update([try design(in: tree, notes: [element(1, "one"), element(2, "two")])])
        #expect(notes.draft == card)
        try tree.write("mock.html", "<div id=other>Other</div>")
        await wait { notes.places.unplaced.contains("draft") }
        #expect(notes.places.unplaced.contains("draft") && notes.draft == card)
        // Without a page, and with another one.
        let model = try #require(windows.windows["a"]).model
        try FileManager.default.removeItem(atPath: tree.path("mock.html"))
        await wait { model.problem != nil }
        await settle()
        #expect(model.page == nil && find(CardTextView.self) === field)
        try tree.write("mock.html", "<div id=target>Target</div>")
        _ = try await show([element(1, "one")], rev: 2)
        #expect(notes.draft == card && find(CardTextView.self) === field)
        #expect(field.window?.firstResponder === field, "it keeps the keyboard")
        windows.update(connected: false)
        windows.update(connected: true)
        #expect(notes.draft == card)
        page?.view.window?.makeFirstResponder(nil)
        page?.onMark(.dismissed)
        #expect(field.window?.firstResponder === field)
        field.keyDown(with: key("\u{1B}"))
        #expect(notes.draft == nil && notes.status == nil && shown.writing.isEmpty)
        #expect(backend.notes.isEmpty)
        update([])
    }

    @Test func aSavedNoteIsEditedOrRemoved() async throws {
        let notes = try await show([element(1, "one"), element(4, "two"), answer(5, "q", #""x""#)])
        #expect(notes.summary == "2 notes, 1 answer" && notes.number(of: 4) == 2)
        page?.onMark(.pin("5"))
        #expect(notes.draft == nil, "an answer is in the page")
        page?.onMark(.pin("4"))
        #expect(notes.draft?.id == 4 && notes.text == "two")
        notes.save()
        #expect(notes.draft == nil && !notes.isSaving, "nothing was changed")
        page?.onMark(.pin("4"))
        notes.text = "two!"
        page?.onMark(.pin("4"))
        #expect(notes.text == "two!", "its pin again is no other note")
        notes.save()
        await wait { backend.calls.contains("remove a 4") }
        #expect(backend.calls.filter { !$0.hasPrefix("place") } == ["note a two!", "remove a 4"])

        notes.open(note: 1)
        notes.remove()
        await wait { backend.calls.contains("remove a 1") }
        #expect(notes.draft == nil && backend.calls.last == "remove a 1")

        // Sent while it is open: gone if it is as it was, a new one if not.
        notes.open(note: 1)
        update([try design(in: tree, notes: [element(4, "two")])])
        #expect(notes.draft == nil)
        notes.open(note: 4)
        notes.text = "three"
        update([try design(in: tree)])
        #expect(notes.draft?.id == nil && notes.text == "three" && notes.status?.contains("a new one") == true)
        backend.calls = []
        notes.save()
        await wait { notes.draft == nil }
        #expect(backend.calls == ["note a three"])
        update([])
    }

    @Test func aFailedSaveKeepsTheWords() async throws {
        let notes = try await show()
        pick()
        notes.text = "typed"
        backend.refusal = .disconnected
        notes.save()
        notes.text = "typed on"
        #expect(notes.text == "typed", "not while it is saved")
        // Clicked meanwhile, but that one stays.
        pick("#p")
        await wait { !notes.isSaving }
        #expect(notes.error != nil && notes.text == "typed" && notes.draft?.anchor.selector == "#target")
        backend.refusal = nil
        notes.save()
        pick("#p")
        await wait { notes.draft?.anchor.selector == "#p" }
        #expect(backend.notes.map(\.note.note) == ["typed"])
        #expect(notes.draft?.anchor.selector == "#p" && notes.text == "" && notes.error == nil)

        // As long as the daemon takes, and no longer.
        notes.text = String(repeating: "😀", count: DesignNotes.most)
        #expect(notes.canSave)
        notes.text += "x"
        #expect(!notes.canSave)
        notes.cancel()
        update([])
    }

    @Test func whatIsWrittenComesBackWithItsDesign() async throws {
        var notes = try await show()
        pick()
        notes.text = "typed"
        // The agent shows another.
        try tree.write("other.html", "<p>other")
        update([try design("other.html", in: tree, opened: 20, id: 9)])
        #expect(notes.draft == nil && shown.kept[3]?.draft.text == "typed" && shown.writing.isEmpty)
        #expect(shown.kept[3]?.path == ".strata/design/mock.html")
        notes = try await show(rev: 3)
        #expect(notes.text == "typed" && shown.kept.isEmpty && shown.writing == ["a"])
        // Or none, and its window goes.
        update([])
        #expect(shown.kept[3]?.draft.text == "typed" && shown.writing.isEmpty)
        notes = try await show(rev: 4)
        #expect(notes.text == "typed" && shown.kept.isEmpty)

        // Saved after all, it is not there twice; failed, it still is.
        for isSaved in [false, true] {
            var isWaiting = true
            backend.onNote = {
                while isWaiting { await settle(5) }
                if !isSaved { throw CallError(message: "no") }
            }
            notes.save()
            await settle()
            update([])
            #expect(shown.kept.count == 1)
            isWaiting = false
            await settle()
            #expect(shown.kept.isEmpty == isSaved)
            notes = try await show(rev: isSaved ? 6 : 5)
            #expect(notes.text == (isSaved ? "" : "typed"))
        }
        update([])
    }

    @Test func closingAsksBeforeItLosesANote() async throws {
        var notes = try await show()
        pick()
        #expect(notes.loss == nil)
        notes.text = "typed"
        #expect(notes.loss == "The note you are writing is not saved, and will be lost.")
        let window = try #require(windows.windows["a"])
        #expect(!window.windowShouldClose(window))
        let sheet = try #require(window.attachedSheet)
        #expect(!window.windowShouldClose(window) && window.attachedSheet === sheet)
        window.endSheet(sheet, returnCode: .alertFirstButtonReturn)
        await wait { window.attachedSheet == nil }
        #expect(windows.windows["a"] === window && notes.text == "typed")
        notes.cancel()

        notes = try await show([element(1, "one"), answer(2, "q", #""x""#)])
        #expect(notes.loss == "It has 1 note and 1 answer that you did not send, which will be lost.")
        notes.open(note: 1)
        notes.text = "changed"
        #expect(!window.windowShouldClose(window))
        window.endSheet(try #require(window.attachedSheet), returnCode: .alertSecondButtonReturn)
        await wait { windows.windows.isEmpty }
        #expect(windows.windows.isEmpty && shown.kept.isEmpty)
        await wait { backend.calls.contains("close a") }
        #expect(backend.calls.contains("close a"))
        update([])
    }

    @Test func aPictureGoesWithANote() async throws {
        let notes = try await show()
        notes.takesShots = true
        pick()
        #expect(notes.shotPlace == CGRect(x: 0, y: 0, width: 416, height: 116))
        notes.text = "look"
        notes.save()
        await wait { notes.draft == nil }
        let shot = try #require(backend.notes.last?.shot)
        #expect(Data(base64Encoded: shot)?.starts(with: [0x89, 0x50, 0x4E, 0x47]) == true)
        #expect(notes.takesShots, "it holds for the window")

        // One out of view has none, and the edited note says so.
        notes.takesShots = false
        let more = #","shot":"/w/.strata/design/.shots/1.png""#
        _ = try await show([element(1, "one", more: more), element(2, "two", at: "#gone", more: more).replacing("Target", with: "Nowhere")], rev: 2)
        await wait { notes.places.rects["1"] != nil }
        notes.open(note: 1)
        notes.text = "one!"
        notes.save()
        await wait { notes.draft == nil }
        #expect(backend.notes.last?.shot != nil && notes.status == nil)
        #expect(notes.unplaced.map(\.id) == [2])
        notes.open(note: 2)
        #expect(notes.draft?.id == 2 && notes.place == nil)
        notes.text = "two!"
        notes.save()
        await wait { notes.draft == nil }
        #expect(backend.notes.last?.shot == nil && notes.status?.contains("without its picture") == true)
        update([])
    }

    @Test func answersAreKeptInTurn() async throws {
        let notes = try await show()
        func give(_ values: String...) {
            page?.onMark(.answered(DesignAnswer(question: "q", label: "Which?", values: values)))
        }
        give("a")
        give("b")
        give("c")
        await wait { backend.calls.last == "answer a q=c" }
        #expect(backend.calls.filter { $0.hasPrefix("answer") }.last == "answer a q=c")
        // They are drawn until the daemon's state has them.
        #expect(page?.marks.notes.map(\.values) == [["c"]])
        update([try design(in: tree, notes: [answer(1, "q", #""c""#)])])
        #expect(page?.marks.notes.map(\.id) == ["1"])

        backend.calls = []
        backend.refusal = .disconnected
        give("d")
        await wait { notes.status != nil }
        #expect(notes.status?.hasPrefix("Could not keep the answer") == true)
        #expect(page?.marks.notes.map(\.values) == [["d"]])
        await settle()
        #expect(backend.calls.count == 1, "it waits for the daemon")
        backend.refusal = nil
        windows.update(connected: false)
        windows.update(connected: true)
        await settle()
        #expect(backend.calls.count == 1, "which design is shown is not known yet")
        update([try design(in: tree, notes: [answer(1, "q", #""c""#)])])
        await wait { backend.calls.count == 2 && notes.status == nil }
        #expect(backend.calls == ["answer a q=d", "answer a q=d"] && notes.status == nil)
        // One that is refused is not asked again, and the page is not told of it.
        backend.refusal = CallError(message: "no")
        give("e")
        await wait { notes.status != nil }
        await settle()
        #expect(backend.calls.count == 3)
        #expect(page?.marks.notes.map(\.values) == [["c"]])
        update([])
    }

    /// The daemon would keep it for the design it shows then.
    @Test func anAnswerIsNotTheNextDesigns() async throws {
        try tree.write("mock.html", "<input id=t style='width: 300px; height: 40px' data-strata-question=q aria-label='Name it'>")
        try tree.write("other.html", "<p>other")
        let notes = try await show()
        let view = try #require(page?.view)
        func type() async {
            let _: Bool? = await withCheckedContinuation { continuation in
                view.evaluateJavaScript("document.getElementById('t').focus(), true", in: nil, in: .page) {
                    continuation.resume(returning: (try? $0.get()) as? Bool)
                }
            }
            for kind in [NSEvent.EventType.keyDown, .keyUp] {
                let event = NSEvent.keyEvent(
                    with: kind, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: seen.windowNumber, context: nil, characters: "x", charactersIgnoringModifiers: "x",
                    isARepeat: false, keyCode: 7)!
                if kind == .keyDown { view.keyDown(with: event) } else { view.keyUp(with: event) }
            }
            await settle(100)
        }
        func answers() -> [String] { backend.calls.filter { $0.hasPrefix("answer") } }
        // Another revision of the same one: it is kept.
        await type()
        _ = try await show(rev: 2)
        await wait { !answers().isEmpty }
        #expect(answers() == ["answer a q=x"] && notes.status == nil)

        backend.calls = []
        await type()
        let other = try design("other.html", in: tree, opened: 30, id: 9)
        update([other])
        #expect(page?.design == 3 && notes.design.design == 9)
        await wait { shown.isLoaded(other) }
        await settle(600)
        #expect(page?.design == 9 && answers().isEmpty)
        #expect(notes.status?.contains("“Name it”") == true, "\(notes.status ?? "")")

        // Nor is a click on the old page a note on the new one.
        let back = try design(in: tree, opened: 40)
        update([back])
        pick()
        #expect(notes.draft == nil && page?.design == 9)
        await wait { shown.isLoaded(back) }

        // One that waits for the daemon, which then shows another.
        backend.refusal = .disconnected
        page?.onMark(.answered(DesignAnswer(question: "q", label: "Name it", values: ["y"])))
        await wait { notes.status != nil }
        backend.refusal = nil
        backend.calls = []
        windows.update(connected: false)
        windows.update(connected: true)
        update([try design("other.html", in: tree, opened: 50, id: 9)])
        await settle()
        #expect(answers().isEmpty && notes.status?.contains("“Name it”") == true)
        update([])
    }

    @Test func aPictureIsNotOfAnotherDesign() async throws {
        let notes = try await show()
        notes.takesShots = true
        pick()
        notes.text = "typed"
        notes.save()
        // While it is taken.
        await Task.yield()
        #expect(notes.isSaving && backend.notes.isEmpty)
        try tree.write("other.html", "<p>other")
        update([try design("other.html", in: tree, opened: 20, id: 9)])
        await settle(300)
        #expect(backend.notes.isEmpty)
        #expect(shown.kept[3]?.draft.text == "typed", "and the words are still there")
        update([])
    }

    /// A note in the making is not the page's to know.
    @Test func thePageIsNotGivenTheWords() async throws {
        let notes = try await show([element(1, "a secret")])
        pick()
        notes.text = "another secret"
        let marks = String(decoding: try JSONEncoder().encode(try #require(page?.marks)), as: UTF8.self)
        #expect(!marks.contains("secret") && marks.contains("#target"))
        notes.cancel()
        update([])
    }

    @Test func undoAndInputMethodsWorkInTheCard() async throws {
        let notes = try await show()
        pick()
        let field = try await field()
        field.setMarkedText("か", selectedRange: NSRange(location: 1, length: 0), replacementRange: field.selectedRange())
        // Its keys are the input method's, though the state is updated.
        update([try design(in: tree, notes: [element(1, "one")])])
        await settle()
        #expect(field.hasMarkedText() && notes.draft != nil)
        #expect(notes.text == "か" && notes.canSave, "a button acts on all of it")
        field.keyDown(with: key("\r", .command))
        #expect(!notes.isSaving)
        field.insertText("蚊", replacementRange: field.markedRange())
        await settle()
        #expect(notes.text == "蚊" && !field.hasMarkedText())
        field.breakUndoCoalescing()
        field.insertText(" more", replacementRange: field.selectedRange())
        await settle()
        field.undoManager?.undo()
        #expect(notes.text == "蚊")
        // Another text takes its place, and what is composed with it.
        field.setMarkedText("x", selectedRange: NSRange(location: 1, length: 0), replacementRange: field.selectedRange())
        notes.text = "before " + notes.text
        await wait { field.string == "before 蚊x" }
        #expect(field.string == "before 蚊x" && !field.hasMarkedText() && notes.text == "before 蚊x")
        // Saved in the middle of a word, it is all there.
        field.insertText("안", replacementRange: field.selectedRange())
        field.setMarkedText("녕", selectedRange: NSRange(location: 1, length: 0), replacementRange: field.selectedRange())
        notes.save()
        await wait { notes.draft == nil }
        #expect(backend.notes.last?.note.note == "before 蚊x안녕")
        await wait { find(CardTextView.self) == nil }
        page?.onMark(.pin("1"))
        let next = try await self.field()
        #expect(next !== field && next.string == "one" && next.undoManager?.canUndo == false)
        #expect(next.selectedRange() == NSRange(location: 3, length: 0))
        notes.cancel()
        update([])
    }

    @Test func aCardIsAllInView() {
        let room = CGSize(width: 800, height: 600), card = CGSize(width: 360, height: 150)
        func at(_ x: CGFloat, _ y: CGFloat, _ width: CGFloat = 50, _ height: CGFloat = 20) -> CGPoint {
            BesideLayout.origin(of: card, at: CGRect(x: x, y: y, width: width, height: height), in: room)
        }
        #expect(at(100, 100) == CGPoint(x: 100, y: 128))
        #expect(at(700, 100) == CGPoint(x: 428, y: 128))
        #expect(at(100, 550) == CGPoint(x: 100, y: 392))
        #expect(at(-40, 0, 900, 600).x == 12 && at(-40, 0, 900, 600).y == 12)
        #expect(at(100, 5000).y == 438 && at(100, -5000).y == 12)
        #expect(BesideLayout.origin(of: card, at: nil, in: room) == CGPoint(x: 220, y: 12))
        #expect(BesideLayout.origin(of: card, at: nil, in: CGSize(width: 100, height: 50)) == CGPoint(x: 12, y: 12))
    }
}
}

/// The notes above the reply box, and how they go to the agent.
@Suite struct NotesBarTests {
    private let backend = FakeAgents()
    private let designs = ShownDesigns()
    private let model: AgentModel

    init() throws {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme(), designs: designs)
        model.update([
            try decode(#"{"id":"a","projectId":2,"hosted":true,"state":"idle","permissionMode":"plan","worktree":"/w"}"#),
            try decode(#"{"id":"b","projectId":2,"hosted":true,"state":"idle","worktree":"/b"}"#),
        ])
        model.select(.agent("a"))
        _ = model.conversation(of: "a")
    }

    private func show(_ notes: [String]) throws {
        let one = try design(notes: notes)
        designs.update(parts([one]))
        designs.set(loaded: one.lastOpenedAt, for: "a")
        designs.set(window: true, for: "a")
    }

    private var calls: [String] { backend.calls.filter { !$0.hasPrefix("focus") } }

    @Test func notesAreListedAndRemovedById() async throws {
        #expect(model.noteGroups.isEmpty)
        try show([
            element(4, "Smaller\\nplease"),
            #"{"id":6,"kind":"text","note":"Say it","createdAt":1,"quote":"old\nwords","prefix":"","suffix":"","start":["p",0],"end":["p",9]}"#,
            answer(7, "q", #""tabs","wide""#),
        ])
        let group = try #require(model.noteGroups.first)
        #expect(group.title == "◧ 3 notes on mock.html" && model.noteCount == 3)
        #expect(group.rows.map(\.lead) == ["#target", "", "?"])
        #expect(group.rows.map(\.quoted) == ["“Target”", "“old\nwords”", "Which?"])
        #expect(group.rows.map(\.line) == ["Smaller …", "Say it", "tabs, wide"])
        group.onRemove(6)
        await wait { !calls.isEmpty }
        backend.refusal = CallError(message: "no")
        model.clearNotes()
        await wait { model.error != nil }
        #expect(calls == ["remove a 6", "clear a"] && model.error == "no")
        // Another session has its own.
        model.select(.agent("b"))
        #expect(model.noteGroups.isEmpty && !model.sendsNotesAlone)
    }

    @Test func theyGoWithThePromptOrAlone() async throws {
        await model.send()
        #expect(calls.isEmpty)
        try show([element(1, "one")])
        #expect(model.sendsNotesAlone)
        await model.send()
        #expect(calls.count == 1 && calls[0].hasPrefix("prompt a"))
        model.draft = "and this"
        await model.send()
        #expect(calls.count == 2 && calls[1].contains("and this"))
        #expect(model.draft == "")
    }

    private func ask() throws -> RequestModel {
        let path = ".strata/design/mock.html"
        model.receive(
            .message(
                agent: "a",
                try decode(
                    ##"{"id":"request:1","at":1,"kind":"request","request":{"id":1,"kind":"plan","agent":"a","toolUseId":"t","tool":"ExitPlanMode","summary":"s","input":{"plan":"# Do it"},"target":"\##(path)","ownDesign":true}}"##
                )))
        return try #require(model.conversation(of: "a").requests["request:1"])
    }

    @Test func aPlanTakesThemAlong() async throws {
        try show([element(1, "one"), element(5, "two")])
        let plan = try ask()
        #expect(plan.notes.map(\.id) == [1, 5] && plan.canApprove && model.sendsNotesAlone)
        // Keep designing needs no words with them.
        await model.send()
        #expect(backend.answers == [RequestAnswer(id: plan.request.id, decision: .deny)])
        // One that came since is named too: it is in the bar.
        try show([element(5, "two"), element(8, "three")])
        await model.answer(plan, approve: true)
        #expect(backend.answers.last?.decision == .approvePlan && backend.answers.last?.notes == [5, 8])
        // Not a page that is not the one seen.
        designs.set(loaded: nil, for: "a")
        await model.answer(plan, approve: true)
        #expect(backend.answers.count == 2)
    }

    @Test func theyDoNotAnswerAQuestion() async throws {
        try show([element(1, "one")])
        model.receive(
            .message(
                agent: "a",
                try decode(
                    #"{"id":"request:2","at":1,"kind":"request","request":{"id":2,"kind":"question","agent":"a","tool":"AskUserQuestion","summary":"s","questions":[{"question":"Which?","options":[{"label":"A"},{"label":"B"}]}]}}"#
                )))
        #expect(model.asked?.kind == .question)
        #expect(!model.sendsNotesAlone)
        await model.send()
        #expect(calls.isEmpty && backend.answers.isEmpty)
    }

    @Test func anUpdateLeavesAnInputMethodAlone() async throws {
        let window = UnseenWindow(), theme = Theme()
        window.contentView = NSHostingView(
            rootView: AgentView(model: model, theme: theme, onReply: { _ in }, buttons: WindowButtons()))
        func find(_ view: NSView) -> ReplyTextView? {
            view as? ReplyTextView ?? view.subviews.lazy.compactMap(find).first
        }
        await wait { window.contentView.flatMap(find) != nil }
        let box = try #require(window.contentView.flatMap(find))
        window.makeFirstResponder(box)
        box.setMarkedText("か", selectedRange: NSRange(location: 1, length: 0), replacementRange: box.selectedRange())
        try show([element(1, "one")])
        await settle(200)
        #expect(box.hasMarkedText() && box.string == "か")
        // What is put in the box meanwhile stays, and so does that.
        var draft = NoteDraft(at: NoteInput(kind: "element", selector: "#a", tag: "p", excerpt: "x"))
        draft.text = "typed"
        let note = KeptNote(agent: "a", design: 9, path: "mock.html", draft: draft)
        designs.keep(note)
        model.take(note)
        let both = "か\n\nOn “x”  #a in mock.html: typed"
        await wait { box.string == both }
        #expect(box.string == both && model.draft == both && !box.hasMarkedText())
        box.insertText("!", replacementRange: NSRange(location: (both as NSString).length, length: 0))
        #expect(model.draft == both + "!")
        box.setMarkedText("か", selectedRange: NSRange(location: 1, length: 0), replacementRange: box.selectedRange())
        let prompts: [UnsentPrompt] = try decode(#"[{"text":"given back"}]"#)
        model.giveBack(prompts, editedAs: nil, to: .agent("a"))
        await wait { box.string.hasPrefix("given back") }
        #expect(box.string == "given back\n\n" + both + "!か" && model.draft == box.string)
        // Send sends all of it, and leaves nothing behind.
        model.draft = "hello "
        await wait { box.string == "hello " }
        box.setMarkedText("か", selectedRange: NSRange(location: 1, length: 0), replacementRange: box.selectedRange())
        await model.send()
        #expect(calls.last?.contains("hello か") == true)
        await wait { box.string.isEmpty }
        #expect(box.string.isEmpty && model.draft.isEmpty && !box.hasMarkedText())
        // Nor does it go to another session's box.
        box.setMarkedText("か", selectedRange: NSRange(location: 1, length: 0), replacementRange: box.selectedRange())
        model.select(.agent("b"))
        await wait { box.string.isEmpty }
        #expect(model.draft.isEmpty && box.string.isEmpty)
        model.select(.agent("a"))
        #expect(model.draft == "か")
        window.contentView = nil
    }

    /// The changes of the session take the place of the box and of the bar.
    @Test func theyOutliveALookAtTheChanges() async throws {
        let window = UnseenWindow()
        window.contentView = NSHostingView(
            rootView: AgentView(model: model, theme: Theme(), onReply: { _ in }, buttons: WindowButtons()))
        func box() -> ReplyTextView? {
            func find(_ view: NSView) -> ReplyTextView? {
                view as? ReplyTextView ?? view.subviews.lazy.compactMap(find).first
            }
            return window.contentView.flatMap(find)
        }
        try show([element(1, "one"), element(2, "two")])
        designs.set(writing: true, for: "a")
        var draft = NoteDraft(at: NoteInput(kind: "element", selector: "#a", tag: "p", excerpt: "x"))
        draft.text = "typed"
        let kept = KeptNote(agent: "a", design: 9, path: "mock.html", draft: draft)
        designs.keep(kept)
        await wait { box() != nil }
        let first = try #require(box())
        first.insertText("half ", replacementRange: first.selectedRange())
        first.setMarkedText("か", selectedRange: NSRange(location: 1, length: 0), replacementRange: first.selectedRange())

        model.showChanges(of: "a")
        await wait { box() == nil }
        #expect(box() == nil && model.review != nil)
        // One comes while they show.
        try show([element(1, "one"), element(2, "two"), element(3, "three")])
        model.show("a")
        await wait { box() != nil }
        let second = try #require(box())
        #expect(second.string == "half か" && !second.hasMarkedText() && model.draft == "half か")
        #expect(model.noteCount == 3 && model.isWritingNote && model.keptNotes == [kept])
        await model.send()
        #expect(calls.contains { $0.contains("half か") })
        await wait { second.string.isEmpty }
        second.keyDown(with: key("\u{7F}", .control))
        await wait { calls.contains("clear a") }
        #expect(calls.contains("clear a"))
        window.contentView = nil
    }

    @Test func ctrlBackspaceClearsThemFromAnEmptyBox() {
        var cleared = 0
        let view = ReplyTextView.make(style: RowStyle(Theme()))
        view.onClearNotes = { cleared += 1 }
        view.keyDown(with: key("\u{7F}", .control, isRepeat: true))
        #expect(cleared == 0)
        view.keyDown(with: key("\u{7F}", .control))
        #expect(cleared == 1)
        view.keyDown(with: key("\u{7F}"))
        view.string = "x"
        view.keyDown(with: key("\u{7F}", .control))
        #expect(cleared == 1)
        view.string = ""
        view.isEditable = false
        view.keyDown(with: key("\u{7F}", .control))
        #expect(cleared == 1)
    }

    @Test func whatWasNotSavedCanGoInTheReply() throws {
        var draft = NoteDraft(at: NoteInput(kind: "element", selector: "#a", tag: "p", excerpt: "x"))
        draft.text = " typed "
        let note = KeptNote(agent: "a", design: 3, path: "mock.html", draft: draft)
        designs.keep(note)
        #expect(model.keptNotes == [note])
        model.draft = "before"
        model.take(note)
        #expect(model.draft == "before\n\nOn “x”  #a in mock.html: typed" && model.keptNotes.isEmpty)
        // Twice clicked, it is there once.
        model.take(note)
        #expect(model.draft.components(separatedBy: "typed").count == 2)
        designs.keep(note)
        model.select(.agent("b"))
        #expect(model.keptNotes.isEmpty)
        model.drop(note)
        #expect(designs.kept.isEmpty)
    }

    @Test func longNotesDoNotHideAPrompt() async throws {
        let list = model.conversation(of: "a").list
        list.frame = NSRect(x: 0, y: 0, width: 500, height: 500)
        list.layoutSubtreeIfNeeded()
        let place = String(repeating: "div > ", count: 60) + "p"
        let notes = (1...12).map { #"{"kind":"element","target":"\#(place)","excerpt":"e","note":"note \#($0)"}"# }
        func show(_ id: String, _ text: String) throws {
            model.receive(
                .message(
                    agent: "a",
                    try decode(
                        #"{"id":"\#(id)","at":1,"kind":"prompt","text":"\#(text)","designNotes":{"title":"Mock","file":"m.html","rev":2,"notes":[\#(notes.joined(separator: ","))]}}"#)))
        }
        try show("1", "Short")
        try show("2", (1...40).map { "line \($0)" }.joined(separator: "\\n"))
        await wait { list.texts.count == 2 }
        let texts = list.texts
        #expect(texts.count == 2 && !texts[0].contains("Show") && texts[0].contains("note 12"))
        // The prompt folds, and its notes are after that.
        let long = try #require(texts.last)
        let fold = try #require(long.range(of: "Show 28 more lines\n◧ 12 notes"))
        #expect(long[..<fold.lowerBound].hasSuffix("line 12\n") && !long.contains("line 13"))
        #expect(long.contains("note 1\n") && long.contains("note 12"))
        // Each place is on one line.
        let item: Item = try decode(
            #"{"id":"3","at":1,"kind":"prompt","text":"","designNotes":{"file":"m.html","notes":[\#(notes[0])]}}"#)
        let text = RowWriter(style: RowStyle(Theme())).content(of: item, .init()).text
        #expect(Ruler(text, width: 300).lineEnds.count == 3)
    }

    @Test func aPromptShowsTheNotesItCarried() throws {
        let item: Item = try decode(
            ##"{"id":"1","at":1,"kind":"prompt","text":"","designNotes":{"design":3,"title":"Mock","file":".strata/design/mock.html","rev":2,"notes":[{"kind":"element","target":"#save","excerpt":"Save","note":"Smaller"},{"kind":"text","target":"old words","note":"New *words*"},{"kind":"answer","target":"Which?","note":"tabs"}]}}"##)
        let content = RowWriter(style: RowStyle(Theme())).content(of: item, .init())
        let text = content.text.string
        #expect(text.contains("◧ 3 notes on Mock · rev 2"))
        for part in ["1  “Save”  #save", "Smaller", "2  “old words”", "New *words*", "3  Answer · Which?", "tabs"] {
            #expect(text.contains(part), "\(part) in \(text)")
        }
        #expect(content.copy?.contains("Smaller") == true)
    }
}
