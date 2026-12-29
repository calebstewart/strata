import CoreGraphics
import Foundation
import ImageIO
import Synchronization
import Testing

@testable import StrataKit

/// A pasteboard of our own: the Nix build has no pasteboard server.
nonisolated final class FakeBoard: Board {
    private struct State {
        var count = 1
        var held: [String: Data] = [:]
        var files: [URL] = []
        var read: [String] = []
        var barred = false
        var markOnRead = false
        var steps: [[String: Data]] = []
    }
    private let state = Mutex(State())

    var changeCount: Int { state.withLock { $0.count } }
    var isBarred: Bool { state.withLock { $0.barred } }
    /// The types whose content was read.
    var read: [String] { state.withLock { $0.read } }

    func types() -> [String] {
        state.withLock {
            defer { if !$0.steps.isEmpty { $0.held.merge($0.steps.removeFirst()) { $1 } } }
            return Array($0.held.keys)
        }
    }
    func data(_ type: String) -> Data? {
        state.withLock {
            $0.read.append(type)
            defer {
                if $0.markOnRead { $0.held["org.nspasteboard.ConcealedType"] = Data() }
            }
            return $0.held[type]
        }
    }
    /// Marks it as a secret only once its text was read.
    var markOnRead: Bool {
        get { state.withLock { $0.markOnRead } }
        set { state.withLock { $0.markOnRead = newValue } }
    }
    /// Puts more on it without a change, one step after each look at its types.
    func add(inSteps steps: [[String: Data]]) {
        state.withLock { $0.steps = steps }
    }
    func files() -> [URL] { state.withLock { $0.files } }

    func bar(_ barred: Bool) { state.withLock { $0.barred = barred } }
    /// As another app copies.
    func hold(_ held: [String: Data], files: [URL] = []) {
        state.withLock {
            $0.count += 1
            $0.held = held
            $0.files = files
        }
    }
    func hold(_ text: String, and marks: [String: String] = [:]) {
        hold(marks.mapValues { Data($0.utf8) }.merging([ClipReader.text: Data(text.utf8)]) { $1 })
    }
    func write(_ content: Clip.Content?) -> Int {
        switch content {
        case .text(let text): hold(text)
        case .image(let data, let type, _, _): hold([type: data])
        case .files(let files): hold([ClipReader.file: Data()], files: files)
        case nil: hold([:])
        }
        return changeCount
    }
}

@Suite struct ClipboardTests {
    let board = FakeBoard()
    let clipboard: Clipboard
    private let front = Front()

    final class Front { var app: String? = "com.example.editor" }

    init() {
        var rules = ClipRules()
        rules.excludeApps = ["com.example.Vault"]
        rules.excludeSources = ["chrome-extension://vault/"]
        rules.maxTextBytes = 100
        clipboard = Clipboard(board: board, rules: rules) { [front] in front.app }
    }

    private func look() async {
        clipboard.look()
        await clipboard.reading?.value
    }
    private var texts: [String] {
        clipboard.clips.compactMap { if case .text(let text) = $0.content { text } else { nil } }
    }

    @Test func keepsWhatIsCopiedNewestFirst() async {
        for text in ["one", "two", "one"] {
            board.hold(text)
            await look()
            await look()
        }
        #expect(texts == ["one", "two"])
    }

    @Test func whatWasThereBeforeIsNotKept() async {
        board.hold("old")
        let later = Clipboard(board: board, rules: ClipRules()) { "a" }
        later.look()
        await later.reading?.value
        #expect(later.clips.isEmpty)
    }

    @Test func secretsAreNeverRead() async {
        for mark in ClipReader.secret {
            board.hold("hunter2", and: [mark: ""])
            await look()
        }
        board.hold("from the phone", and: [ClipReader.remote: ""])
        await look()
        #expect(clipboard.clips.isEmpty)
        #expect(board.read.isEmpty)
    }

    @Test func excludedAppsAndPagesAreNotKept() async {
        // Hidden again by the time of the look.
        clipboard.activated("com.example.vault")
        board.hold("a")
        await look()
        front.app = nil
        board.hold("b")
        await look()
        front.app = "com.example.editor"
        await look()
        board.hold("c", and: [ClipReader.app: "com.example.vault"])
        await look()
        board.hold("d", and: [ClipReader.page: "chrome-extension://vault/popup.html"])
        await look()
        #expect(clipboard.clips.isEmpty)
        #expect(!board.read.contains(ClipReader.text))
        board.hold("e", and: [ClipReader.page: "https://example.com/"])
        await look()
        #expect(texts == ["e"])
    }

    @Test func lockingDropsEverythingAndWhatIsCopiedMeanwhile() async {
        board.hold("a")
        await look()
        board.hold("b")
        clipboard.look()
        // Locked while "b" is still being read.
        clipboard.set(locked: true)
        await clipboard.reading?.value
        #expect(clipboard.clips.isEmpty)
        board.hold("c")
        await look()
        clipboard.set(locked: false)
        await look()
        #expect(clipboard.clips.isEmpty)
        board.hold("d")
        await look()
        #expect(texts == ["d"])
    }

    @Test func aChosenClipGoesBackAndToTheTop() async {
        for text in ["one", "two"] {
            board.hold(text)
            await look()
        }
        let one = clipboard.clips[1]
        clipboard.copy(one.id)
        #expect(String(decoding: board.data(ClipReader.text)!, as: UTF8.self) == "one")
        #expect(clipboard.clips.map(\.id) == [one.id, 1 + one.id])
        // Its own copy is no news.
        await look()
        #expect(texts == ["one", "two"])
    }

    @Test func forgettingEmptiesTheClipboardOnlyIfItIsStillThere() async {
        for text in ["one", "two"] {
            board.hold(text)
            await look()
        }
        clipboard.forget(clipboard.clips[1].id)
        #expect(!board.types().isEmpty)
        clipboard.forget(clipboard.clips[0].id)
        #expect(board.types().isEmpty)
        #expect(clipboard.clips.isEmpty)

        board.hold("three")
        await look()
        clipboard.clear()
        #expect(board.types().isEmpty)
        await look()
        #expect(clipboard.clips.isEmpty)
    }

    @Test func aCopyMadeInStepsIsReadOnceItIsDone() async {
        board.hold([:])
        // Same change, more on it.
        board.add(inSteps: [["public.html": Data()], [ClipReader.text: Data("late".utf8)]])
        await look()
        #expect(texts == ["late"])

        board.markOnRead = true
        board.hold("hunter2")
        await look()
        #expect(texts == ["late"])
    }

    @Test func nothingIsReadWhenMacOSWouldAsk() async {
        board.bar(true)
        board.hold("a")
        await look()
        #expect(clipboard.clips.isEmpty)
        #expect(board.read.isEmpty)
        #expect(clipboard.problem != nil)
    }

    @Test func tooLargeIsSkippedWhole() async {
        board.hold(String(repeating: "x", count: 101))
        await look()
        board.hold("  \n ")
        await look()
        #expect(clipboard.clips.isEmpty)
    }

    @Test func filesComeBeforeTextAndTextBeforeImages() {
        let files = [URL(filePath: "/tmp/a b.txt")]
        board.hold(
            [ClipReader.file: Data(), ClipReader.text: Data("a b.txt".utf8), ClipReader.tiff: Data()],
            files: files)
        #expect(ClipReader.read(board, ClipRules()) == .files(files))
        board.hold([ClipReader.text: Data("cells".utf8), "public.png": Data()])
        #expect(ClipReader.read(board, ClipRules()) == .text("cells"))
        board.hold(["public.html": Data("<b>".utf8)])
        #expect(ClipReader.read(board, ClipRules()) == nil)
    }

    @Test func aTiffIsKeptAsAPng() throws {
        let context = CGContext(
            data: nil, width: 40, height: 20, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        let tiff = NSMutableData()
        let out = try #require(
            CGImageDestinationCreateWithData(tiff, ClipReader.tiff as CFString, 1, nil))
        CGImageDestinationAddImage(out, try #require(context?.makeImage()), nil)
        #expect(CGImageDestinationFinalize(out))
        board.hold([ClipReader.tiff: tiff as Data])
        guard case .image(let data, let type, let width, let height)? = ClipReader.read(
            board, ClipRules())
        else { throw CallError(message: "not an image") }
        #expect(data.starts(with: [0x89, 0x50, 0x4E, 0x47]))
        #expect(type == "public.png" && width == 40 && height == 20)
        var small = ClipRules()
        small.maxImageBytes = 10
        #expect(ClipReader.read(board, small) == nil)
    }

    @Test func theOldestFallOff() {
        var history = ClipHistory(maxEntries: 3, maxTotalBytes: 10)
        for text in ["a", "b", "c", "d"] { history.add(.text(text), at: .now) }
        #expect(history.clips.map(\.label) == ["d", "c", "b"])
        history.add(.text("12345678"), at: .now)
        #expect(history.clips.map(\.label) == ["12345678", "d", "c"])
        history.add(.text("longer than all of it"), at: .now)
        #expect(history.clips.count == 1)
    }

    @Test func whatAClipSaysOfItself() {
        let now = Date(timeIntervalSince1970: 10_000)
        func clip(_ content: Clip.Content, ago: Double = 0) -> Clip {
            Clip(id: 1, at: now.addingTimeInterval(-ago), content: content)
        }
        let text = clip(.text("\n  one\t two\r\n\nthree\nfour\n"), ago: 500)
        #expect(text.label == "one two ↵ three")
        #expect(text.hint(now: now) == "8 min · 5 lines")
        #expect(text.more == "")
        let long = clip(.text((1...20).map(String.init).joined(separator: "\n")), ago: 8000)
        #expect(long.preview == "1\n2\n3\n4\n5\n6\n7\n8")
        #expect(long.more == "▾ 12 more lines")
        #expect(long.info == "20 lines · 50 B")
        #expect(clip(.text("x")).hint(now: now) == "just now")
        #expect(clip(.text("a\r\nb\r\n")).info == "2 lines · 6 B")
        let wide = clip(.text(String(repeating: "あ", count: 5000)))
        #expect(wide.search.utf8.count == 4095 && !wide.search.contains("\u{FFFD}"))
        #expect(clip(.text("a\u{0}b\tc")).search == "a b c")
        let many = clip(.files((0..<3000).map { URL(filePath: "/tmp/file\($0)") }))
        #expect(many.label.count == 400 && many.search.utf8.count <= 4096)
        #expect(Clip.Content.text("\u{E9}") != .text("e\u{301}"))
        let files = clip(.files([URL(filePath: "/tmp/a b.txt"), URL(filePath: "/tmp/c")]))
        #expect(files.label == "a b.txt, c")
        #expect(files.preview == "/tmp/a b.txt\n/tmp/c")
        let image = clip(.image(Data(count: 2048), type: "public.png", width: 4, height: 2))
        #expect(image.label == "Image · 4×2 PNG")
        #expect(image.hint(now: now) == "just now · 2.0 KiB")
    }
}
