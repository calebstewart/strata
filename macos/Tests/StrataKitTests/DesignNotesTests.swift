import AppKit
import Testing
import WebKit

@testable import StrataKit

/// WebKit draws nothing, and tells its page of no frame, in a window that is
/// not seen. This one says that it is, and is not on the screen.
final class UnseenWindow: NSWindow {
    override var isVisible: Bool { true }
    override var occlusionState: NSWindow.OcclusionState { .visible }

    init() {
        super.init(
            contentRect: NSRect(x: -4000, y: 0, width: 800, height: 600), styleMask: [.borderless],
            backing: .buffered, defer: false)
        isReleasedWhenClosed = false
    }
}

private func settle(_ milliseconds: Int = 40) async { try? await Task.sleep(for: .milliseconds(milliseconds)) }

private func wait(_ what: () -> Bool) async {
    for _ in 0..<250 where !what() { await settle(20) }
}

extension WebKitTests {
/// The annotator on the pages that Linux tests it with, as
/// nix/tests/design-annotator.qml does, with the user's own clicks.
@Suite final class AnnotatorTests {
    private let tree: Tree
    private let window = UnseenWindow()
    private let design: DesignPage
    private var picks: [(anchor: NoteInput, rect: CGRect)] = []
    private var pins: [String] = []
    private var dismisses = 0
    private var answers: [DesignAnswer] = []
    private var places = NotePlaces()
    private var placed = 0

    init() async throws {
        tree = try Tree()
        design = DesignPage(rules: try await DesignPage.rules(), theme: Theme(), name: "design.html")
        design.view.frame = NSRect(x: 0, y: 0, width: 800, height: 600)
        window.contentView = design.view
        design.onMark = { [unowned self] in
            switch $0 {
            case .ready: break
            case .picked(let anchor, let rect): picks.append((anchor, rect))
            case .dismissed: dismisses += 1
            case .pin(let id): pins.append(id)
            case .placed(let now):
                places = now
                placed += 1
            case .answered(let answer): answers.append(answer)
            }
        }
    }

    private func show(_ name: String) async throws {
        placed = 0
        #expect(await design.show(try tree.read(name)) == .shown)
        await wait { placed > 0 }
        #expect(placed > 0, "\(name) is annotated")
    }

    /// Runs in the page's own world.
    private func js<Value: Sendable>(_ script: String) async -> Value? {
        await withCheckedContinuation { continuation in
            design.view.evaluateJavaScript(script, in: nil, in: .page) {
                continuation.resume(returning: (try? $0.get()) as? Value)
            }
        }
    }

    private func results() async throws -> [String: JSON] {
        for _ in 0..<200 {
            let text: String? = await js("window.results?.done ? JSON.stringify(results) : null")
            if let text { return try JSONDecoder().decode([String: JSON].self, from: Data(text.utf8)) }
            await settle(50)
        }
        throw CallError(message: "the page is not done")
    }

    private func rect(_ selector: String) async throws -> CGRect {
        let sides: [Double]? = await js(
            "(() => { const r = document.querySelector('\(selector)').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })()")
        let found = try #require(sides, "\(selector) is there")
        return CGRect(x: found[0], y: found[1], width: found[2], height: found[3])
    }

    /// The first and the last character of `part` in `selector`, and all of it.
    private func letters(_ selector: String, _ part: String) async throws -> [CGRect] {
        let sides: [[Double]]? = await js(
            """
            (() => {
                const w = document.createTreeWalker(document.querySelector('\(selector)'), NodeFilter.SHOW_TEXT);
                for (let n = w.nextNode(); n; n = w.nextNode()) {
                    const i = n.data.indexOf('\(part)');
                    if (i < 0) continue;
                    const rect = (a, b) => { const r = document.createRange(); r.setStart(n, a); r.setEnd(n, b);
                        const q = r.getBoundingClientRect(); return [q.left, q.top, q.width, q.height]; };
                    const end = i + \(part.count);
                    return [rect(i, i + 1), rect(end - 1, end), rect(i, end)];
                }
            })()
            """)
        return try #require(sides, "\(part) is there").map { CGRect(x: $0[0], y: $0[1], width: $0[2], height: $0[3]) }
    }

    private func mouse(_ type: NSEvent.EventType, _ x: CGFloat, _ y: CGFloat, clicks: Int = 1) {
        let event = NSEvent.mouseEvent(
            with: type, location: NSPoint(x: x, y: 600 - y), modifierFlags: [],
            timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: clicks, pressure: type == .leftMouseUp ? 0 : 1)!
        switch type {
        case .leftMouseDown: design.view.mouseDown(with: event)
        case .leftMouseDragged: design.view.mouseDragged(with: event)
        default: design.view.mouseUp(with: event)
        }
    }

    private func click(_ x: CGFloat, _ y: CGFloat) async {
        mouse(.leftMouseDown, x, y)
        mouse(.leftMouseUp, x, y)
        await settle(60)
    }

    private func click(_ selector: String) async throws {
        let at = try await rect(selector)
        await click(at.midX, at.midY)
    }

    private func drag(_ from: String, _ part: String, to: String? = nil, _ toPart: String? = nil) async throws {
        let first = try await letters(from, part)[0], last = try await letters(to ?? from, toPart ?? part)[1]
        await drag(CGPoint(x: first.minX + 1, y: first.midY), CGPoint(x: last.maxX - 1, y: last.midY))
    }

    private func drag(_ a: CGPoint, _ b: CGPoint) async {
        mouse(.leftMouseDown, a.x, a.y)
        for step in 1...5 {
            let part = CGFloat(step) / 5
            mouse(.leftMouseDragged, a.x + (b.x - a.x) * part, a.y + (b.y - a.y) * part)
            await settle(10)
        }
        mouse(.leftMouseUp, b.x, b.y)
        await settle(80)
    }

    /// The anchor `act` picks, and only one.
    private func pick(_ what: String, _ act: () async throws -> Void) async throws -> NoteInput {
        let before = picks.count
        try await act()
        await wait { picks.count > before }
        #expect(picks.count == before + 1, "\(what) is picked once")
        return try #require(picks.last, "\(what)").anchor
    }

    private func draw(_ notes: [Marks.Note]) { design.marks.notes = notes }

    private func near(_ a: CGRect?, _ b: CGRect, _ what: String) {
        guard let a else { return #expect(Bool(false), "\(what) is placed") }
        let off = max(abs(a.minX - b.minX), abs(a.minY - b.minY), abs(a.width - b.width), abs(a.height - b.height))
        #expect(off <= 1, "\(what): \(a) and \(b)")
    }

    private func literal(_ text: String) -> String {
        String(decoding: (try? JSONEncoder().encode(text)) ?? Data(), as: UTF8.self)
    }

    private func selects(_ selector: String?, _ name: String) async -> Bool {
        await js(
            "(() => { const all = document.querySelectorAll(\(literal(selector ?? ""))); return all.length === 1 && all[0] === document.querySelector('[data-t=\(name)]'); })()"
        ) ?? false
    }

    @Test func thePageMakesNoNotes() async throws {
        draw([Marks.Note(id: "1", n: 1, at: NoteInput(kind: "element", selector: "#target", tag: "div", excerpt: "Target"))])
        try await show("hostile.html")
        let read = try await results()
        let forged: Int? = await js("window.forge()")
        await settle(500)
        #expect(picks.isEmpty && pins.isEmpty && answers.isEmpty && dismisses == 0)
        #expect(read["qt"] == .string("undefined") && read["channel"] == .string("undefined"))
        #expect(read["fakeChannel"] == nil && read["sent"] == .array([]))
        #expect(read["layerShadow"] == .string("closed"))
        #expect((forged ?? 0) > 0)
        #expect(places.rects["1"] != nil && places.unplaced.isEmpty)
        // Nor is there anything to call the app with, in it or in a frame.
        let handlers: String? = await js(
            """
            (() => {
                const f = document.createElement("iframe");
                document.body.append(f);
                const all = [window, f.contentWindow].map(w => {
                    try { w.webkit.messageHandlers.strata.postMessage(["dismiss", ""]); return "reached"; } catch { return "none"; }
                });
                f.remove();
                return all.join() + typeof strataSet + typeof strataFlush;
            })()
            """)
        #expect(handlers == "none,noneundefinedundefined")
        await settle(100)
        #expect(dismisses == 0)

        // The user's own click is one, and the page does not see it.
        let before: Int? = await js("results.pageClicks")
        let target = try await pick("target") { try await click("#target") }
        #expect(target.selector == "#target" && target.tag == "div" && target.excerpt == "Target")
        #expect(await js("results.pageClicks") == before)
        // A pin too, though the page takes them away again and again.
        let at = try #require(places.rects["1"])
        // When that is between the press and the release there is no click,
        // and the user tries again.
        for _ in 0..<10 where pins.isEmpty {
            await click(at.maxX, at.minY)
            await settle(100)
        }
        #expect(pins == ["1"] && picks.count == 1)

        design.marks.exploring = true
        await settle(100)
        try await click("#target")
        #expect(await js("results.pageClicks") ?? 0 > before ?? 0)
        #expect(picks.count == 1)
    }

    @Test func notesFindTheirPlaceInARevision() async throws {
        try await show("anchors.html")
        var picked: [String: NoteInput] = [:]
        for name in ["b1", "b2", "b3", "h"] {
            let anchor = try await pick(name) { try await click("[data-t=\(name)]") }
            #expect(await selects(anchor.selector, name), "\(name): \(anchor.selector ?? "")")
            picked[name] = anchor
        }
        #expect(picked["b1"]?.excerpt == "Save" && picked["b2"]?.tag == "button")

        // Its box is the page's, wherever that is scrolled to.
        let _: Bool? = await js("scrollTo(0, 1500), true")
        await settle(200)
        let low = try await rect("[data-t=lowb]")
        let lowb = try await pick("lowb") { try await click("[data-t=lowb]") }
        #expect(lowb.box?[1] == Int((low.minY + 1500).rounded()))
        near(picks.last?.rect, low, "lowb")
        picked["lowb"] = lowb
        let _: Bool? = await js("scrollTo(0, 0), true")
        await settle(200)

        // The click that ends a drag is not one on an element.
        let long = try await pick("the text") { try await drag("[data-t=p]", "how we reach you when a deploy fails") }
        await settle(200)
        #expect(long.quote == "how we reach you when a deploy fails")
        #expect(long.prefix?.hasSuffix("Notifications Choose ") == true)
        #expect(long.suffix?.hasPrefix(" or a teammate mentions you.") == true)
        #expect(long.start?.offset == 7 && long.end?.offset == 43)
        #expect(await selects(long.start?.selector, "p"))
        picked["long"] = long
        picked["short"] = try await pick("less text") { try await drag("[data-t=p]", "how we reach you") }
        #expect(try await pick("h again") { try await click("[data-t=h]") }.kind == "element")

        let names = ["b1", "b2", "b3", "h", "lowb", "long", "short"]
        let gone = NoteInput(
            kind: "text", quote: "words nobody wrote", prefix: "", suffix: "",
            start: .init(selector: "#intro > p", offset: 0), end: .init(selector: "#intro > p", offset: 18))
        draw(names.enumerated().map { Marks.Note(id: $1, n: $0 + 1, at: picked[$1]!) } + [Marks.Note(id: "gone", n: 8, at: gone)])
        await wait { names.allSatisfy { places.rects[$0] != nil } }
        #expect(places.unplaced == ["gone"])

        try await show("moved.html")
        for name in ["b1", "b2", "h", "lowb"] { near(places.rects[name], try await rect("[data-t=\(name)]"), name) }
        near(places.rects["long"], try await letters("[data-t=p]", "how we reach you when a deploy fails")[2], "long")
        near(places.rects["short"], try await letters("[data-t=p]", "how we reach you")[2], "short")
        #expect(places.unplaced == ["b3", "gone"])

        // The page moves something itself.
        let _: Bool? = await js("document.body.prepend(document.querySelector('[data-t=h]')), true")
        let top = try await rect("[data-t=h]")
        await wait { abs((places.rects["h"]?.minY ?? 1e6) - top.minY) <= 1 }
        near(places.rects["h"], top, "h")
    }

    @Test func quotesReadAsThePageDoes() async throws {
        try await show("joined.html")
        let blocks = try await pick("blocks") { try await drag("[data-t=label]", "Other", to: "[data-t=hint]", "Misc") }
        #expect(blocks.quote == "Other stuff Misc")
        let select = try await pick("select") { try await drag("[data-t=rule]", "Alert", to: "[data-t=notify]", "Notify") }
        #expect(select.quote == "Alert rule When A deploy fails Notify")
        let hidden = try await pick("hidden") { try await drag("[data-t=shown]", "Shown", to: "[data-t=after]", "that") }
        #expect(hidden.quote == "Shown cell one cell two After that")

        // Those quoted before there were spaces are placed by their ends.
        func old(_ anchor: NoteInput, _ quote: String) -> NoteInput {
            var anchor = anchor
            (anchor.quote, anchor.prefix, anchor.suffix) = (quote, "", "")
            return anchor
        }
        let notes: [(String, NoteInput)] = [
            ("blocks", blocks), ("select", select), ("hidden", hidden),
            ("old blocks", old(blocks, "Other stuffMisc")),
            ("old select", old(select, "Alert ruleWhenA deploy failsA deploy succeedsAny deploy eventNotify")),
            ("old hidden", old(hidden, "Shownsecrethiddenghostcell onecell twoAfterthat")),
            ("changed", old(blocks, "Other stuffMore")),
        ]
        draw(notes.enumerated().map { Marks.Note(id: $1.0, n: $0 + 1, at: $1.1) })
        await wait { places.rects.count == 6 }
        for name in ["blocks", "select", "hidden"] {
            near(places.rects["old " + name], places.rects[name] ?? .zero, name)
        }
        #expect(places.unplaced == ["changed"])

        // Another option is shown, which changes no node.
        func choose(_ index: Int) async {
            let _: Bool? = await js(
                "(() => { const s = document.querySelector('select'); s.selectedIndex = \(index); s.dispatchEvent(new Event('change', { bubbles: true })); return true; })()")
        }
        await choose(2)
        await wait { places.unplaced.contains("select") }
        #expect(places.unplaced.contains("select"))
        await choose(0)
        await wait { places.rects["select"] != nil }
        #expect(places.rects["select"] != nil)
    }

    @Test func textAtTheEdgesIsFound() async throws {
        try await show("edges.html")
        let _: Bool? = await js(
            "(() => { let el = document.body; for (let i = 0; i < 500; i++) { const c = document.createElement('i'); c.style.display = 'contents'; el.appendChild(c); el = c; } return true; })()")
        let closed = try await pick("closed") { try await drag("[data-t=summary]", "Summary", to: "[data-t=tail]", "Tail") }
        #expect(closed.quote == "Summary Open summary Inside open Tail")
        var spans = try await pick("spans") { try await drag("[data-t=before]", "Before", to: "[data-t=after]", "After") }
        #expect(spans.quote == "Before After")
        (spans.quote, spans.prefix, spans.suffix) = ("BeforeAfter", "", "")
        var other = spans
        other.quote = "BeforeMore"
        draw([Marks.Note(id: "spans", n: 1, at: spans), Marks.Note(id: "other", n: 2, at: other)])
        await wait { places.rects["spans"] != nil }
        #expect(places.rects["spans"] != nil && places.unplaced == ["other"])
    }

    @Test func theBackgroundIsNoPlace() async throws {
        try await show("background.html")
        for (name, y) in [("html", 340.0), ("body", 200.0)] {
            #expect(await js("document.elementFromPoint(700, \(y)).localName") == name)
            let before = dismisses
            await click(700, y)
            await wait { dismisses > before }
            #expect(dismisses == before + 1)
        }
        #expect(picks.isEmpty)
        #expect(try await pick("the wrapper") { try await click("#wrap") }.selector == "#wrap")
        // A drag may begin there.
        let first = try await letters("#box", "Box text")[0]
        let text = try await pick("text") {
            await drag(CGPoint(x: 700, y: first.midY), CGPoint(x: first.minX + 1, y: first.midY))
        }
        #expect(text.quote == "Box text" && dismisses == 2)
        // Notes that are on it all the same are placed, and their pins work.
        draw(["html", "body"].enumerated().map {
            Marks.Note(id: $1, n: $0 + 1, at: NoteInput(kind: "element", selector: $1, tag: $1, excerpt: ""))
        })
        await wait { places.rects.count == 2 }
        for name in ["html", "body"] {
            let at = try #require(places.rects[name])
            await click(min(at.maxX, 790), at.minY + 3)
            await wait { pins.last == name }
            #expect(pins.last == name)
        }
        #expect(picks.count == 2 && dismisses == 2)
    }

    private func type(_ text: String) {
        for letter in text {
            for kind in [NSEvent.EventType.keyDown, .keyUp] {
                let event = NSEvent.keyEvent(
                    with: kind, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                    windowNumber: window.windowNumber, context: nil, characters: String(letter),
                    charactersIgnoringModifiers: String(letter), isARepeat: false, keyCode: 0)!
                if kind == .keyDown { design.view.keyDown(with: event) } else { design.view.keyUp(with: event) }
            }
        }
    }

    @Test func questionsAreAnswered() async throws {
        try await show("questions.html")
        try await click("#tabs")
        await wait { answers.count == 1 }
        #expect(answers == [DesignAnswer(question: "layout", label: "Which layout?", values: ["tabs"])])
        #expect(await js("window.pageClicks") == 1)
        try await click("#l-one")
        await wait { answers.count == 2 }
        #expect(answers.last?.values == ["one page"] && picks.isEmpty)
        // What is said of it is no control.
        #expect(try await pick("legend") { try await click("#legend") }.selector == "#legend")
        try await click("#dark")
        try await click("#wide")
        await wait { answers.count == 4 }
        #expect(answers.last == DesignAnswer(question: "extras", label: "Extras", values: ["Dark mode", "wide"]))

        // The unsent ones are put back in the page.
        draw([
            Marks.Note(id: "1", n: 1, answer: DesignAnswer(question: "layout", label: "", values: ["tabs"])),
            Marks.Note(id: "2", n: 2, answer: DesignAnswer(question: "extras", label: "", values: ["wide"])),
            Marks.Note(id: "3", n: 3, answer: DesignAnswer(question: "naming", label: "", values: ["Delete account"])),
            Marks.Note(id: "4", n: 4, answer: DesignAnswer(question: "gone", label: "", values: ["x"])),
        ])
        try await show("questions.html")
        #expect(
            await js("['tabs', 'one', 'wide', 'dark'].map(i => document.getElementById(i).checked).join() + document.getElementById('name').value")
                == "true,false,true,falseDelete account")
        #expect(places.unplaced == ["4"] && places.rects.isEmpty)
    }

    @Test func thePageAnswersNothing() async throws {
        try tree.write(
            "forge.html",
            """
            <div data-strata-question=a>
              <input id=x type=checkbox><label id=lx for=x>x</label> <input id=y type=checkbox><label id=ly for=y>y</label>
            </div>
            <input id=t data-strata-question=t>
            """)
        try await show("forge.html")
        // Each tells of a change with an event that is trusted.
        for script in [
            "x.click()", "lx.click()", "x.dispatchEvent(new MouseEvent('click', { bubbles: true }))",
            "t.focus(), document.execCommand('insertText', false, 'forged'), t.blur()",
            // Outside of the page until its own handler puts it there.
            """
            (() => { const c = document.createElement('input'); c.type = 'checkbox'; c.value = 'detached';
                c.onclick = () => document.querySelector('[data-strata-question=a]').append(c); c.click(); })()
            """,
            """
            (() => { const l = document.createElement('label'); l.htmlFor = 'x';
                l.onclick = () => document.body.append(l); l.click(); })()
            """,
            // With none of its own script waiting.
            "setTimeout(x.click.bind(x), 0)", "Promise.resolve().then(lx.click.bind(lx))",
            "setTimeout(() => { 'use strict'; return x.click(); }, 0)",
            "t.focus(), setTimeout(document.execCommand.bind(document, 'insertText', false, 'more'), 0)",
            "setTimeout(t.blur.bind(t), 0)",
        ] {
            let _: Bool? = await js("window.heard = 0, onchange = oninput = e => heard += e.isTrusted, \(script), true")
            await settle(650)
            #expect(await js("heard > 0") == true, "\(script) is heard")
            #expect(answers.isEmpty, "\(script)")
        }
        // The user's own on the same control counts.
        try await click("#x")
        await wait { answers.count == 1 }
        #expect(answers.map(\.question) == ["a"])
        try await click("#ly")
        await wait { answers.count == 2 }
        #expect(answers.count == 2)
        // What a script typed is not the user's when they leave the field.
        let _: Bool? = await js("t.focus(), document.execCommand('insertText', false, 'forged'), true")
        await settle(650)
        await click(700, 500)
        await settle(200)
        #expect(await js("document.activeElement === document.body") == true)
        #expect(answers.count == 2)
        // Nor is another control the user's from their press on nothing.
        let _: Bool? = await js("onmouseup = x.click.bind(x), onkeydown = x.click.bind(x), true")
        await click(700, 500)
        type("k")
        await settle(200)
        #expect(answers.count == 2)
        let _: Bool? = await js("onmouseup = onkeydown = null, true")
        // From within the user's click as well.
        let _: Bool? = await js("lx.onclick = e => { if (e.isTrusted) y.click(); }, true")
        try await click("#lx")
        await settle(200)
        #expect(answers.count == 3)
    }

    /// Nothing that puts a page's fields back says that the user did.
    @Test func resettingAnswersNothing() async throws {
        try tree.write(
            "reset.html",
            """
            <form id=f><div data-strata-question=a><input id=x type=checkbox checked></div>
            <select id=s data-strata-question=s><option>one<option>two</select>
            <input id=t data-strata-question=t></form>
            """)
        try await show("reset.html")
        let _: Bool? = await js(
            """
            f.reset(), s.selectedIndex = 1, s.options[0].click(), t.value = "x",
            s.dispatchEvent(new Event("change", { bubbles: true })), f.reset(),
            t.focus(), document.execCommand("insertText", false, "x"), document.execCommand("undo"), true
            """)
        await settle(650)
        #expect(answers.isEmpty)
    }

    /// A key is as good as a click, and the arrows pick the next one.
    @Test func keysAnswerToo() async throws {
        try await show("questions.html")
        let _: Bool? = await js("document.getElementById('dark').focus(), true")
        press(" ", 49)
        await wait { answers.count == 1 }
        #expect(answers.last?.values == ["Dark mode"])
        let _: Bool? = await js("document.getElementById('tabs').focus(), true")
        press(String(UnicodeScalar(NSDownArrowFunctionKey)!), 125)
        await wait { answers.count == 2 }
        #expect(answers.last?.question == "layout" && answers.count == 2)
    }

    private func press(_ characters: String, _ code: UInt16) {
        for kind in [NSEvent.EventType.keyDown, .keyUp] {
            let event = NSEvent.keyEvent(
                with: kind, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                windowNumber: window.windowNumber, context: nil, characters: characters,
                charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code)!
            if kind == .keyDown { design.view.keyDown(with: event) } else { design.view.keyUp(with: event) }
        }
    }

    /// The page that is about to go does not say where the next one's notes are.
    @Test func onlyThePageThatIsThereSaysWhereNotesAre() async throws {
        try await show("questions.html")
        #expect(design.design == nil)
        let text = try tree.read("questions.html")
        async let next = design.show(text, of: 7)
        await Task.yield()
        placed = 0
        design.receive(.placed(NotePlaces(rects: ["1": .zero])))
        #expect(placed == 0 && design.design == nil)
        #expect(await next == .shown && design.design == 7)
        await wait { placed > 0 }
        #expect(placed > 0 && places.rects["1"] == nil)
    }

    @Test func whatIsTypedIsAnAnswerAfterAPause() async throws {
        try await show("questions.html")
        try await click("#name")
        #expect(await js("document.activeElement.id") == "name")
        type("Del")
        await wait { !answers.isEmpty }
        #expect(answers == [DesignAnswer(question: "naming", label: "Rename it", values: ["Del"])])
        // At once when the page is about to be loaded again.
        type("ete")
        await settle(100)
        #expect(answers.count == 1)
        await design.flush()
        await wait { answers.count == 2 }
        #expect(answers.last?.values == ["Delete"])
    }

    @Test func changedBlocksAreCounted() async throws {
        design.marks.rev = 3
        design.marks.changes = true
        try await show("questions.html")
        #expect(places.changes == 1)
        design.marks.rev = 4
        await wait { places.changes == 0 }
        #expect(places.changes == 0)
        design.marks.rev = 2
        await wait { places.changes == 1 }
        #expect(places.changes == 1)
    }

    @Test func aPictureIsOfItsPlace() async throws {
        try await show("questions.html")
        let data = try #require(await design.crop(CGRect(x: 10, y: 10, width: 60, height: 30)))
        #expect(data.starts(with: [0x89, 0x50, 0x4E, 0x47]))
        let image = try #require(NSBitmapImageRep(data: data))
        #expect(image.pixelsWide >= 60 && image.pixelsWide == 2 * image.pixelsHigh && !image.hasAlpha)
        #expect(await design.crop(CGRect(x: -200, y: -200, width: 50, height: 50)) == nil)
        // Only what is in view.
        let edge = try #require(await design.crop(CGRect(x: 790, y: 590, width: 100, height: 100)))
        #expect(try #require(NSBitmapImageRep(data: edge)).size.width == NSBitmapImageRep(data: edge)?.size.height)
    }
}
}

@Suite struct ShotTests {
    @Test func aPictureFitsWhatTheDaemonTakes() async throws {
        let side = 700
        var noise = [UInt32](repeating: 0, count: side * side)
        for index in noise.indices { noise[index] = .random(in: 0...(.max)) }
        let image = try #require(
            noise.withUnsafeMutableBytes {
                CGContext(
                    data: $0.baseAddress, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 4 * side,
                    space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)?
                    .makeImage()
            })
        // With the longest note there can be, escaped as it is on its way.
        let shot = try #require(await DesignPage.png(image, over: .black, width: CGFloat(side) / 2))
        #expect(NSBitmapImageRep(data: shot)?.pixelsWide == side / 2, "as on Linux first")
        let big = try #require(await DesignPage.png(image, over: .black, width: CGFloat(side)))
        #expect(big.count > 200_000)
        let long = String(repeating: "\u{1}", count: DesignNotes.most)
        func cut(_ count: Int) -> String { String(long.prefix(count)) }
        let note = NoteInput(
            kind: "text", note: long, quote: cut(1000), prefix: cut(40), suffix: cut(40),
            start: .init(selector: cut(1024), offset: 1), end: .init(selector: cut(1024), offset: 2))
        for picture in [shot, big, Data(repeating: 0xFF, count: DesignPage.mostShot.bytes)] {
            let line = try Daemon.line(
                1_000_000, "design.note.add",
                Daemon.Add(agent: UUID().uuidString, note: note, shot: picture.base64EncodedString()))
            #expect(line.count <= Daemon.mostLine && line.last == 0x0A)
        }
        let small = try #require(await DesignPage.png(image, over: .black, most: (200_000, 8192)))
        #expect(small.count <= 200_000)
        let narrow = try #require(await DesignPage.png(image, over: .black, most: (4 << 20, 300)))
        #expect(NSBitmapImageRep(data: narrow)?.pixelsWide == 300)
    }
}

@Suite struct MarkedTests {
    private func read(_ name: String, _ json: String) -> Marked? { Marked([name, json]) }

    /// As the page's own text can be anything, all of it is cut.
    @Test func whatThePageSaysIsBounded() throws {
        let long = String(repeating: "x", count: 3000)
        let faces = String(repeating: "😀", count: 500)
        guard
            case .picked(let element, let rect) = read(
                "pick",
                #"{"kind":"element","selector":"\#(long)","tag":"Foo:Bär","excerpt":"\#(faces)","box":[1.6,3e9,-5,7.6],"rect":[1,2,-3,4]}"#)
        else { throw CallError(message: "not read") }
        #expect(element.selector?.count == 1024 && element.tag == "foobr")
        #expect(element.excerpt?.unicodeScalars.count == 200)
        #expect(element.box == [2, 10_000_000, 0, 8] && rect == CGRect(x: 1, y: 2, width: 0, height: 4))
        guard
            case .picked(let text, _) = read(
                "pick",
                #"{"kind":"text","quote":"\#(long)","prefix":"a\#(long)","suffix":"\#(long)b","start":["\#(long)",-3],"end":["p",12.4],"rect":[0,0,1,1]}"#)
        else { throw CallError(message: "not read") }
        #expect(text.quote?.count == 1000 && text.prefix?.count == 40 && text.suffix?.count == 40)
        #expect(text.start == .init(selector: String(long.prefix(1024)), offset: 0) && text.end?.offset == 12)
        guard
            case .answered(let answer) = read(
                "answer", #"{"question":"\#(long)","label":"","values":[\#(Array(repeating: "\"\(long)\"", count: 60).joined(separator: ","))]}"#)
        else { throw CallError(message: "not read") }
        #expect(answer.question.count == 200 && answer.values.count == 50 && answer.values[0].count == 1000)
    }

    @Test func whatDoesNotFitIsNothing() {
        for (name, json) in [
            ("pick", "{}"), ("pick", "null"), ("pick", #"{"kind":"element","selector":"","box":[0,0,0,0],"rect":[0,0,0,0]}"#),
            ("pick", #"{"kind":"element","selector":"a","box":[0,0,0],"rect":[0,0,0,0]}"#),
            ("pick", #"{"kind":"element","selector":"a","box":[0,0,0,0],"rect":[0]}"#),
            ("pick", #"{"kind":"text","quote":" ","start":["a",0],"end":["a",0],"rect":[0,0,0,0]}"#),
            ("pick", #"{"kind":"answer","rect":[0,0,0,0]}"#), ("answer", #"{"question":" ","label":"","values":[]}"#),
            ("place", "[]"), ("save", "{}"),
        ] {
            #expect(read(name, json) == nil, "\(name) \(json)")
        }
        #expect(Marked("dismiss") == nil && Marked(["dismiss"]) == nil && Marked(["a": 1]) == nil)
        #expect(Marked(["pin", String(repeating: "1", count: Marked.most + 1)]) == nil)
    }

    /// `NoteInput` refuses fields it does not know (crates/strata-agents/src/design.rs).
    @Test func aNoteIsSentAsTheDaemonReadsIt() throws {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        let element = NoteInput(kind: "element", note: "n", selector: "#a", tag: "p", excerpt: "x", box: [1, 2, 3, 4])
        #expect(
            String(decoding: try encoder.encode(element), as: UTF8.self)
                == ##"{"box":[1,2,3,4],"excerpt":"x","kind":"element","note":"n","selector":"#a","tag":"p"}"##)
        let text = NoteInput(
            kind: "text", note: "n", quote: "q", prefix: "a", suffix: "b", start: .init(selector: "p", offset: 1),
            end: .init(selector: "p", offset: 2))
        #expect(
            String(decoding: try encoder.encode(text), as: UTF8.self)
                == #"{"end":["p",2],"kind":"text","note":"n","prefix":"a","quote":"q","start":["p",1],"suffix":"b"}"#)
    }
}
