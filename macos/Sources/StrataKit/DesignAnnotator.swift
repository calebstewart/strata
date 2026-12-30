import AppKit
import ImageIO
import UniformTypeIdentifiers
import WebKit

/// What a note is pinned to, and what it says: `NoteInput` in
/// docs/protocol.md. All but `note` is from the page.
nonisolated struct NoteInput: Encodable, Equatable, Sendable {
    /// A place in the text of an element.
    nonisolated struct End: Codable, Equatable, Sendable {
        var selector: String
        var offset: Int

        init(selector: String, offset: Int) {
            self.selector = selector
            self.offset = offset
        }

        init(from decoder: any Decoder) throws {
            var pair = try decoder.unkeyedContainer()
            selector = try pair.decode(String.self)
            offset = Self.whole(try pair.decode(Double.self))
        }

        func encode(to encoder: any Encoder) throws {
            var pair = encoder.unkeyedContainer()
            try pair.encode(selector)
            try pair.encode(offset)
        }

        fileprivate static func whole(_ number: Double) -> Int {
            number.isFinite ? Int(max(-1e7, min(1e7, number.rounded()))) : 0
        }
    }

    var kind: String
    var note = ""
    // An element.
    var selector: String?
    var tag: String?
    var excerpt: String?
    var box: [Int]?
    // A stretch of text.
    var quote: String?
    var prefix: String?
    var suffix: String?
    var start: End?
    var end: End?

    /// What it is pinned to, on one line.
    var place: String {
        func flat(_ text: String?) -> String {
            (text ?? "").split(whereSeparator: \.isWhitespace).joined(separator: " ")
        }
        if kind == "text" { return "“\(flat(quote))”" }
        let text = flat(excerpt)
        return (text.isEmpty ? "" : "“\(text)”  ") + flat(selector)
    }
}

extension Design {
    /// A note or an answer that was not sent yet.
    nonisolated struct Note: Decodable, Equatable, Sendable, Identifiable {
        var id: Int
        var kind: String
        var note: String?
        var selector: String?
        var tag: String?
        var excerpt: String?
        var box: [Double]?
        var quote: String?
        var prefix: String?
        var suffix: String?
        var start: NoteInput.End?
        var end: NoteInput.End?
        /// Its picture, in the worktree.
        var shot: String?
        // An answer.
        var question: String?
        var label: String?
        var values: [String]?

        var isAnswer: Bool { kind == "answer" }

        /// To pin another where it is.
        var anchor: NoteInput {
            NoteInput(
                kind: kind, selector: selector, tag: tag, excerpt: excerpt,
                box: box?.map(NoteInput.End.whole), quote: quote, prefix: prefix, suffix: suffix, start: start,
                end: end)
        }
    }
}

/// The user's answer to a question in the page.
nonisolated struct DesignAnswer: Codable, Equatable, Sendable {
    var question: String
    var label: String
    var values: [String]
}

/// Where the notes are in the page as it is now.
nonisolated struct NotePlaces: Equatable, Sendable {
    /// In the view, by id.
    var rects: [String: CGRect] = [:]
    var unplaced: Set<String> = []
    /// The blocks marked with the revision shown.
    var changes = 0
}

/// What the annotator tells. It is made of the page's own text: only checked
/// and cut short does it get here.
nonisolated enum Marked: Equatable, Sendable {
    /// It is there, and waits for what to draw.
    case ready
    /// And where it is in the view.
    case picked(NoteInput, CGRect)
    case dismissed
    case pin(String)
    case placed(NotePlaces)
    case answered(DesignAnswer)

    /// The most that is read of a message.
    static let most = 1 << 20

    private struct Pick: Decodable {
        var kind: String
        var selector, tag, excerpt, quote, prefix, suffix: String?
        var box: [Double]?
        var start, end: NoteInput.End?
        var rect: [Double]
    }

    private struct Placed: Decodable {
        var rects: [String: [Double]]
        var unplaced: [String]
        var changes: Int
    }

    init?(_ body: Any) {
        guard let words = body as? [String], words.count == 2, words[1].utf8.count <= Self.most else { return nil }
        func read<Value: Decodable>() -> Value? {
            try? JSONDecoder().decode(Value.self, from: Data(words[1].utf8))
        }
        switch words[0] {
        case "ready": self = .ready
        case "dismiss": self = .dismissed
        case "pin": self = .pin(words[1])
        case "pick":
            guard let pick: Pick = read(), let anchor = Self.anchor(pick), let rect = Self.rect(pick.rect) else { return nil }
            self = .picked(anchor, rect)
        case "place":
            guard let placed: Placed = read() else { return nil }
            self = .placed(
                NotePlaces(
                    rects: placed.rects.compactMapValues(Self.rect), unplaced: Set(placed.unplaced),
                    changes: max(0, placed.changes)))
        case "answer":
            guard let answer: DesignAnswer = read(), !answer.question.allSatisfy(\.isWhitespace) else { return nil }
            self = .answered(
                DesignAnswer(
                    question: Self.head(answer.question, 200), label: Self.head(answer.label, 200),
                    values: answer.values.prefix(50).map { Self.head($0, 1000) }))
        default: return nil
        }
    }

    /// Cut to what the daemon takes (docs/protocol.md).
    private static func anchor(_ pick: Pick) -> NoteInput? {
        switch pick.kind {
        case "element":
            guard let selector = pick.selector, !selector.isEmpty, let box = pick.box, box.count == 4 else {
                return nil
            }
            let tag = (pick.tag ?? "").lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }
            let sides = box.map(NoteInput.End.whole)
            return NoteInput(
                kind: "element", selector: head(selector, 1024), tag: tag.isEmpty ? "element" : String(tag.prefix(64)),
                excerpt: head(pick.excerpt ?? "", 200), box: [sides[0], sides[1], max(0, sides[2]), max(0, sides[3])])
        case "text":
            guard let quote = pick.quote, !quote.allSatisfy(\.isWhitespace), let start = pick.start,
                let end = pick.end
            else { return nil }
            func cut(_ end: NoteInput.End) -> NoteInput.End {
                .init(selector: head(end.selector, 1024), offset: max(0, end.offset))
            }
            let before = (pick.prefix ?? "").unicodeScalars.suffix(40)
            return NoteInput(
                kind: "text", quote: head(quote, 1000), prefix: String(String.UnicodeScalarView(before)),
                suffix: head(pick.suffix ?? "", 40), start: cut(start), end: cut(end))
        default: return nil
        }
    }

    private static func head(_ text: String, _ count: Int) -> String {
        String(String.UnicodeScalarView(text.unicodeScalars.prefix(count)))
    }

    private static func rect(_ sides: [Double]) -> CGRect? {
        guard sides.count == 4, sides.allSatisfy(\.isFinite) else { return nil }
        let sides = sides.map { max(-1e7, min(1e7, $0)) }
        return CGRect(x: sides[0], y: sides[1], width: max(0, sides[2]), height: max(0, sides[3]))
    }
}

/// What the annotator draws and does: the properties it reads.
nonisolated struct Marks: Encodable, Equatable, Sendable {
    /// Only what it finds the place by. What the user wrote stays here.
    nonisolated struct Note: Encodable, Equatable, Sendable {
        var id: String
        /// Its number, or 0 for the one being written.
        var n: Int
        var kind: String
        var selector, tag, excerpt, quote, prefix, suffix: String?
        var start, end: NoteInput.End?
        var question: String?
        var values: [String]?

        init(id: String, n: Int, at anchor: NoteInput) {
            self.id = id
            self.n = n
            kind = anchor.kind
            (selector, tag, excerpt) = (anchor.selector, anchor.tag, anchor.excerpt)
            (quote, prefix, suffix) = (anchor.quote, anchor.prefix, anchor.suffix)
            (start, end) = (anchor.start, anchor.end)
        }

        init(id: String, n: Int, answer: DesignAnswer) {
            self.id = id
            self.n = n
            kind = "answer"
            question = answer.question
            values = answer.values
        }
    }

    var exploring = false
    var notes: [Note] = []
    var color = ""
    var ink = ""
    var rev = 0
    var changes = false

    private enum Keys: CodingKey { case exploring, notes, color, ink, rev, changes }

    func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        try c.encode(exploring, forKey: .exploring)
        // As text, which is how it comes from Qt.
        try c.encode(String(decoding: JSONEncoder().encode(notes), as: UTF8.self), forKey: .notes)
        try c.encode(color, forKey: .color)
        try c.encode(ink, forKey: .ink)
        try c.encode(rev, forKey: .rev)
        try c.encode(changes, forKey: .changes)
    }
}

/// Runs shell/design/annotator.js, the same on both systems, in WebKit.
enum Annotator {
    /// Where the app has it. The tests take the one in the tree.
    static var file = Bundle.main.url(forResource: "annotator", withExtension: "js")

    /// `nil` when the app was built without it.
    static func script() -> String? {
        guard let file, let source = try? String(contentsOf: file, encoding: .utf8) else { return nil }
        return shim + source
    }

    /// Takes the place of Qt's channel: `strata`, with the properties
    /// `strataSet` gives it, and calls that go to the app's message handler,
    /// which only this world has.
    ///
    /// It also holds back answers the user did not give. A control that a
    /// script clicks tells of its change with an event that is trusted, so
    /// that alone, which the annotator goes by, does not tell who changed it.
    private static let shim = #"""
        (() => {
            "use strict";
            const handler = webkit.messageHandlers.strata;
            const post = (name, text) => handler.postMessage([name, text]);
            // Half a character at an end, where the annotator cut it, is no text.
            const text = (s, most) => String(s ?? "").slice(0, most)
                .replace(/^[\udc00-\udfff]|[\ud800-\udbff]$/g, "").toWellFormed();
            const end = e => [text(e[0], 2048), e[1]];

            const questionOf = e => e instanceof Element ? e.closest("[data-strata-question]") : null;
            const isChoice = e => e instanceof HTMLInputElement && (e.type === "radio" || e.type === "checkbox");
            // The questions the user was in, and the controls a script clicked.
            const touched = new WeakSet(), scripted = new WeakSet();
            let forged = null;
            const listen = (type, run) => addEventListener(type, run, { capture: true, passive: true });
            for (const type of ["mousedown", "mouseup", "keydown", "keyup"])
                listen(type, e => {
                    if (!e.isTrusted) return;
                    forged = null;
                    const question = questionOf(e.target);
                    if (question) touched.add(question);
                });
            listen("click", e => {
                const hit = e.target instanceof Element ? e.target : null;
                const control = isChoice(hit) ? hit : hit?.closest("label")?.control;
                if (!control) return;
                if (!e.isTrusted) {
                    scripted.add(control);
                    forged = control;
                } else if (forged !== control) {
                    // Else a label that a script clicked passed it on.
                    scripted.delete(control);
                }
            });
            listen("input", e => {
                // `execCommand` types as the user does.
                const question = questionOf(e.target);
                if (question && !isChoice(e.target) && !touched.has(question)) e.stopImmediatePropagation();
            });
            const isUsers = e => e?.type !== "change"
                || (isChoice(e.target) ? !scripted.has(e.target) : touched.has(questionOf(e.target)));

            const strata = {
                pick(json) {
                    const a = JSON.parse(json);
                    post("pick", JSON.stringify(a.kind === "text"
                        ? { kind: a.kind, quote: text(a.quote, 2000), prefix: text(a.prefix, 80),
                            suffix: text(a.suffix, 80), start: end(a.start), end: end(a.end), rect: a.rect }
                        : { kind: a.kind, selector: text(a.selector, 2048), tag: text(a.tag, 128),
                            excerpt: text(a.excerpt, 400), box: a.box, rect: a.rect }));
                },
                dismiss() { post("dismiss", ""); },
                pin(id) { post("pin", String(id)); },
                place(json) { post("place", json); },
                answer(json) {
                    if (!isUsers(window.event)) return;
                    const a = JSON.parse(json);
                    post("answer", JSON.stringify({ question: text(a.question, 400), label: text(a.label, 400),
                        values: a.values.map(v => text(v, 2000)) }));
                },
            };
            const heard = {};
            for (const name of ["exploring", "notes", "color", "ink", "rev", "changes"]) {
                heard[name] = [];
                strata[name + "Changed"] = { connect: run => heard[name].push(run) };
            }
            let begin = null;
            globalThis.qt = { webChannelTransport: {} };
            globalThis.QWebChannel = function (_, ready) {
                begin = ready;
                post("ready", "");
            };
            globalThis.strataSet = state => {
                const changed = Object.keys(state).filter(name => strata[name] !== state[name]);
                Object.assign(strata, state);
                if (begin) {
                    const ready = begin;
                    begin = null;
                    ready({ objects: { strata } });
                } else {
                    for (const name of changed) for (const run of heard[name]) run();
                }
            };
            // The annotator sends what is typed in a field when its window
            // is left: before another page takes this one's place too.
            globalThis.strataFlush = () => dispatchEvent(new Event("blur"));
        })();

        """#

    /// Tells `page` what its annotator says. WebKit keeps the handler, which
    /// must not keep the page.
    final class Handler: NSObject, WKScriptMessageHandler {
        weak var page: DesignPage?

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            guard let page, message.webView === page.view, message.frameInfo.isMainFrame,
                message.world == DesignPage.world, let marked = Marked(message.body)
            else { return }
            page.receive(marked)
        }
    }
}

// MARK: Pictures

extension DesignPage {
    /// The most the daemon takes: bytes, and pixels a side.
    nonisolated static let mostShot = (bytes: 4 << 20, side: 8192)

    /// A picture of `rect` of the view, as PNG, or `nil` if there is none to
    /// have. It has only the page: what is drawn over it is another view.
    func crop(_ rect: CGRect) async -> Data? {
        let rect = rect.intersection(view.bounds)
        guard !rect.isNull, rect.width >= 1, rect.height >= 1 else { return nil }
        let configuration = WKSnapshotConfiguration()
        configuration.rect = rect
        let image: CGImage? = await withCheckedContinuation { continuation in
            var isOver = false
            func end(_ image: CGImage?) {
                guard !isOver else { return }
                isOver = true
                continuation.resume(returning: image)
            }
            view.takeSnapshot(with: configuration) { image, _ in
                end(image?.cgImage(forProposedRect: nil, context: nil, hints: nil))
            }
            Task {
                try? await Task.sleep(for: Self.patience)
                end(nil)
            }
        }
        guard let image else { return nil }
        return await Self.png(image, over: background.cgColor)
    }

    /// `image` as PNG, smaller where it would be too much.
    @concurrent nonisolated static func png(
        _ image: CGImage, over background: CGColor, most: (bytes: Int, side: Int) = mostShot
    ) async -> Data? {
        var scale = min(1, Double(most.side) / Double(max(image.width, image.height)))
        for _ in 0..<12 {
            let width = max(1, Int(Double(image.width) * scale)), height = max(1, Int(Double(image.height) * scale))
            guard
                let context = CGContext(
                    data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                    space: CGColorSpace(name: CGColorSpace.sRGB)!,
                    bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue)
            else { return nil }
            let all = CGRect(x: 0, y: 0, width: width, height: height)
            context.setFillColor(background)
            context.fill(all)
            context.interpolationQuality = .high
            context.draw(image, in: all)
            let data = NSMutableData()
            guard let drawn = context.makeImage(),
                let file = CGImageDestinationCreateWithData(data, UTType.png.identifier as CFString, 1, nil)
            else { return nil }
            CGImageDestinationAddImage(file, drawn, nil)
            guard CGImageDestinationFinalize(file) else { return nil }
            if data.length <= most.bytes { return data as Data }
            scale *= 0.7
        }
        return nil
    }
}
