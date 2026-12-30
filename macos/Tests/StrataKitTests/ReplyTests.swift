import AppKit
import Testing

@testable import StrataKit

private func settle() async { try? await Task.sleep(for: .milliseconds(40)) }

/// Waits for what takes a moment, for as long as a busy computer needs.
private func until(_ isDone: () -> Bool) async {
    for _ in 0..<200 where !isDone() { try? await Task.sleep(for: .milliseconds(10)) }
}

private func hosted(_ id: String, _ state: String = "idle", _ more: String = "") throws -> Agent {
    try decode(
        #"{"id":"\#(id)","title":"T\#(id)","projectId":2,"hosted":true,"state":"\#(state)"\#(more)}"#)
}

private func key(_ characters: String, _ flags: NSEvent.ModifierFlags = [], isRepeat: Bool = false) -> NSEvent {
    NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0, context: nil,
        characters: characters, charactersIgnoringModifiers: characters, isARepeat: isRepeat, keyCode: 0)!
}

@Suite struct ModeTests {
    private let backend = FakeAgents()
    private let model: AgentModel

    init() {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme())
    }

    @Test func theCycleStaysOutOfWhatDoesNotAsk() {
        #expect(Choices.mode(after: nil) == "acceptEdits")
        #expect(Choices.mode(after: "acceptEdits") == "plan")
        #expect(Choices.mode(after: "plan") == "default")
        for mode in ["auto", "dontAsk", "bypassPermissions", "new"] {
            #expect(Choices.mode(after: mode) == "default")
        }
        #expect(!Choices.projectModes.contains { $0.value == Choices.bypass })
    }

    @Test func shiftTabReachesTheAgent() async throws {
        model.update([try hosted("a", "idle", #","permissionMode":"default""#)])
        model.select(.agent("a"))
        let view = ReplyTextView.make(style: RowStyle(Theme()))
        view.onCycleMode = model.cycleMode
        view.keyDown(with: key("\u{19}", .shift))
        view.keyDown(with: key("\u{19}", .shift, isRepeat: true))
        #expect(model.chosenMode == "acceptEdits")
        await until { !backend.calls.isEmpty }
        #expect(backend.calls == ["mode a acceptEdits"])
        #expect(view.string == "")
    }

    @Test func bypassEndsWithTheWindow() async {
        model.select(.new)
        model.onBypass = { _ in true }
        model.choose(mode: Choices.bypass, on: .new)
        await until { model.newMode == Choices.bypass }
        #expect(model.newMode == Choices.bypass)
        model.close()
        #expect(model.newMode == nil)
        // Any other pick stays, as what was typed does.
        model.choose(mode: "plan", on: .new)
        model.close()
        #expect(model.newMode == "plan")
    }

    /// Pressed again before the daemon answered.
    @Test func theLastModeAskedForWins() async throws {
        model.update([try hosted("a", "idle", #","permissionMode":"default""#)])
        model.select(.agent("a"))
        backend.onMode = { [model, backend] in
            backend.onMode = {}
            model.cycleMode()
        }
        model.cycleMode()
        await until { model.askedModes.isEmpty }
        #expect(backend.calls == ["mode a acceptEdits", "mode a plan"])
        #expect(model.askedModes.isEmpty)
    }

    @Test func aRefusedModeGoesBack() async throws {
        model.update([try hosted("a", "idle", #","permissionMode":"plan""#)])
        model.select(.agent("a"))
        backend.refusal = CallError(message: "no host")
        model.choose(mode: "auto", on: .agent("a"))
        #expect(model.chosenMode == "auto")
        await until { model.error != nil }
        #expect(model.chosenMode == "plan")
        #expect(model.error == "no host")
    }

    @Test func bypassAsksFirst() async throws {
        model.update([try hosted("a")])
        var asked: [String?] = []
        var agrees = false
        model.onBypass = {
            asked.append($0)
            return agrees
        }
        model.choose(mode: Choices.bypass, on: .agent("a"))
        await until { !asked.isEmpty && !model.isConfirming }
        #expect(backend.calls.isEmpty)
        agrees = true
        model.choose(mode: Choices.bypass, on: .agent("a"))
        await until { !backend.calls.isEmpty }
        #expect(backend.calls == ["mode a bypassPermissions confirmed"])
        #expect(asked == ["Ta", "Ta"])
    }

    @Test func aNewAgentStartsWithWhatWasPicked() async throws {
        model.select(.new)
        model.update(
            try decode(
                #"{"id":2,"name":"p","path":"/p","open":true,"active":true,"windows":0,"home":false,"defaultModel":"sonnet","defaultPermissionMode":"plan"}"#
            ) as Project)
        #expect(model.chosenModel == "sonnet")
        #expect(model.chosenMode == "plan")
        #expect(model.defaultsText == "· the project's defaults · change")
        model.draft = "one"
        await model.send()
        model.choose(model: "default", on: .new)
        model.cycleMode()
        #expect(model.defaultsText == "· project defaults: Sonnet, Plan")
        model.draft = "two"
        await model.send()
        model.onBypass = { _ in true }
        model.choose(mode: Choices.bypass, on: .new)
        await until { model.newMode == Choices.bypass }
        model.draft = "three"
        await model.send()
        #expect(
            backend.starts == [
                AgentStart(cwd: "/p", prompt: "one"),
                AgentStart(cwd: "/p", prompt: "two", model: "default", permissionMode: "default"),
                AgentStart(
                    cwd: "/p", prompt: "three", model: "default", permissionMode: Choices.bypass,
                    confirm: true),
            ])
        // Not for the next one.
        #expect(model.newMode == nil)
        #expect(model.newModel == "default")
    }

    @Test func aChangeThatWaitsSaysSo() async throws {
        model.update([try hosted("a"), try hosted("b")])
        backend.applied = "nextStart"
        model.choose(model: "opus", on: .agent("a"))
        model.select(.agent("b"))
        await until { !backend.calls.isEmpty }
        await settle()
        #expect(model.note == nil)
        model.select(.agent("a"))
        #expect(model.note == "Opus from its next prompt")
    }

    @Test func aHandedOffOneHasNoMode() async throws {
        model.update([try decode(#"{"id":"c","projectId":2,"hosted":false,"handedOffAt":1,"state":"idle"}"#)])
        model.cycleMode()
        await settle()
        #expect(backend.calls.isEmpty)
    }
}

@Suite struct MentionTests {
    private func names(_ matches: [Match]) -> [String] {
        matches.map {
            switch $0 {
            case .command(let command): "/" + command.name
            case .session(let session): "s:" + session.branch
            case .file(let path): path
            }
        }
    }

    @Test func theCaretSaysWhatIsTyped() {
        #expect(Typed.find(in: "/com x", caret: 2) == .command("com"))
        #expect(Typed.find(in: "/com x", caret: 6) == nil)
        #expect(Typed.find(in: "a /com", caret: 6) == nil)
        #expect(Typed.find(in: "see @sr/f.x now", caret: 7) == .mention(NSRange(location: 4, length: 7), "sr"))
        #expect(Typed.find(in: "a\n@\"my", caret: 6) == .mention(NSRange(location: 2, length: 4), "my"))
        #expect(Typed.find(in: "mail@x", caret: 6) == nil)
        // In UTF-16 units, as the text box counts.
        #expect(Typed.find(in: "👍 @x", caret: 5) == .mention(NSRange(location: 3, length: 2), "x"))
    }

    @Test func aPickTakesThePlaceOfWhatWasTyped() throws {
        func text(_ match: Match, _ typed: String, _ caret: Int) throws -> String {
            let found = try #require(Typed.find(in: typed, caret: caret))
            let edit = try #require(match.completing(found, in: typed))
            let result = NSMutableString(string: typed)
            result.replaceCharacters(in: edit.range, with: edit.text)
            result.insert("|", at: edit.caret)
            return result as String
        }
        #expect(try text(.file("a/b.c"), "see @b", 6) == "see @a/b.c |")
        #expect(try text(.file("a/b.c"), "see @bx now", 6) == "see @a/b.c |now")
        #expect(try text(.file("my notes"), "@\"m", 3) == "@\"my notes\" |")
        let session = SessionRef(agent: "a", title: "t", branch: "fix-it", state: "idle")
        #expect(try text(.session(session), "@f", 2) == "@session:fix-it |")
        #expect(try text(.command(SlashCommand(name: "compact")), "/co", 3) == "/compact |")
    }

    @Test func filesByNameThenPath() {
        let index = FileIndex(
            WorktreeFiles(files: ["src/tile/other", "a/untile.c", "src/overlay/Tile.qml", "t/i/l/e", "tile", "x"]))
        #expect(index.matches("tile") == ["tile", "src/overlay/Tile.qml", "a/untile.c", "src/tile/other", "t/i/l/e"])
        #expect(index.matches("zz").isEmpty)
        #expect(index.matches("").count == 6)
    }

    @Test func sessionsComeBeforeFiles() throws {
        let now = Date()
        let ms = now.timeIntervalSince1970 * 1000
        let open = try ["one", "two", "me", "three", "four", "five"].enumerated().map {
            try hosted($1, "idle", #","branch":"b-\#($1)","since":\#($0)"#)
        }
        let ended = [
            EndedSession(agent: "x", title: "Gone", branch: "gone", closedAt: ms - 1000),
            EndedSession(agent: "y", title: "Old", branch: "old-gone", closedAt: ms - 40 * 24 * 3600 * 1000),
            // An open one has the branch again.
            EndedSession(agent: "z", title: "Again", branch: "b-one", closedAt: ms),
        ]
        let all = SessionRef.all(open: open, ended: ended, but: "me", now: now)
        #expect(all.map(\.branch) == ["b-five", "b-four", "b-three", "b-two", "b-one", "gone", "old-gone"])
        let files = FileIndex(WorktreeFiles(files: ["gone.txt"]))
        func found(_ query: String) -> [String] { names(Match.mentions(query, sessions: all, files: files)) }
        #expect(found("") == ["s:b-five", "s:b-four", "s:b-three", "s:b-two", "gone.txt"])
        // Closed ones once something is typed, or when asked for.
        #expect(found("gon") == ["s:gone", "gone.txt"])
        #expect(found("tone") == ["s:b-one"])
        #expect(found("session:gn") == ["s:gone"])
        #expect(found("session:") == ["s:b-five", "s:b-four", "s:b-three", "s:b-two"])
        #expect(all[5].status(now: now) == "ended · now")
    }

    @Test func referencesAreFound() {
        func found(_ text: String) -> [String] { Reference.find(in: text).map(\.branch) }
        #expect(found("ask @session:a/b. (@session:c) x@session:d @session:") == ["a/b", "c"])
        #expect(found("/compact @session:a").isEmpty)
        #expect(found("!ls @session:a").isEmpty)
        #expect(found("`@session:a` @session:b") == ["b"])
    }
}

@Suite struct CompletionTests {
    private let backend = FakeAgents()
    private let model: AgentModel
    private let view = ReplyTextView.make(style: RowStyle(Theme()))

    init() {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme())
        let completion = model.completion
        view.onKey = model.press
        completion.onEdit = { [view] in
            view.apply($0)
            completion.type(view.string, caret: view.selectedRange().location)
        }
    }

    private func type(_ text: String) {
        view.insertText(text, replacementRange: view.selectedRange())
        model.completion.type(view.string, caret: view.selectedRange().location)
    }

    @Test func aFileIsPickedByKey() async throws {
        backend.tree = WorktreeFiles(files: ["src/one", "src/two"])
        model.update([try hosted("a")])
        model.select(.agent("a"))
        type("see @")
        await until { model.completion.isOpen }
        #expect(backend.places == [.agent("a")])
        view.keyDown(with: key(String(UnicodeScalar(NSDownArrowFunctionKey)!)))
        view.keyDown(with: key("\r"))
        #expect(view.string == "see @src/two ")
        #expect(!model.completion.isOpen)
        #expect(backend.calls.isEmpty)
        type("@")
        // Listed again for each one.
        await until { backend.places.count == 2 }
        #expect(backend.places.count == 2)
        view.keyDown(with: key("\u{1B}"))
        #expect(!model.completion.isOpen)
        type("o")
        #expect(model.completion.isOpen)
    }

    @Test func anotherTabsListIsNotShown() async throws {
        backend.slashes = SlashCommands(agent: "b", commands: [SlashCommand(name: "one")])
        model.update([try hosted("a"), try hosted("b")])
        model.select(.agent("a"))
        type("/")
        model.select(.agent("b"))
        await until { !backend.places.isEmpty }
        await settle()
        #expect(model.completion.commands.isEmpty)
        #expect(!model.completion.isOpen)
        model.select(.agent("a"))
        type("")
        #expect(model.completion.isOpen)
        await until { !model.completion.commands.isEmpty }
        #expect(model.completion.lender == "Tb")
    }

    @Test func aReferenceToNoSessionIsNamed() async throws {
        backend.closed = [EndedSession(agent: "c", title: "C", branch: "closed", closedAt: 1)]
        model.update([try hosted("a"), try hosted("b", "idle", #","branch":"fix""#)])
        model.select(.agent("a"))
        await until { model.completion.sessions.count == 2 }
        type("ask @session:fix or @session:clos")
        #expect(model.completion.unresolved == "clos")
        type("ed")
        #expect(model.completion.unresolved == nil)
        view.branches = model.completion.branches
        view.highlight()
        let color = view.textStorage?.attribute(.foregroundColor, at: 5, effectiveRange: nil) as? NSColor
        #expect(color == NSColor(hex: Theme().accent))
    }
}

@Suite struct AttachmentTests {
    private let backend = FakeAgents()
    private let model: AgentModel

    init() throws {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme())
        model.update([try hosted("a"), try hosted("b")])
        model.select(.agent("a"))
    }

    private func attach(_ staged: Staged) async {
        backend.staged = [staged]
        let count = model.chips.count
        model.attach([URL(filePath: "/x")])
        await until { model.chips.count > count }
    }

    @Test func filesGoWithoutText() async throws {
        await attach(Staged(id: "1", kind: "text"))
        await model.send()
        #expect(backend.sentFiles == [["1"]])
        #expect(model.chips.isEmpty)
        await attach(Staged(id: "2"))
        backend.refusal = CallError(message: "no host")
        await model.send()
        #expect(model.chips.map(\.id) == ["2"])
    }

    @Test func filesStayWithTheirTab() async throws {
        backend.staged = [Staged(id: "1")]
        model.attach([URL(filePath: "/x")])
        // Nothing goes without it.
        model.draft = "see it"
        await model.send()
        #expect(backend.sentFiles.isEmpty)
        model.select(.agent("b"))
        await until { model.staging.isEmpty }
        #expect(model.chips.isEmpty)
        model.select(.agent("a"))
        #expect(model.chips.map(\.id) == ["1"])
        // Its agent went.
        backend.staged = [Staged(id: "2")]
        model.attach([URL(filePath: "/y")])
        _ = model.conversation(of: "a")
        model.update([try hosted("b")])
        await until { model.staging.isEmpty }
        #expect(model.attached.isEmpty)
    }

    @Test func anImageTooBigWaitsForAChoice() async throws {
        await attach(Staged(id: "1", name: "big.png", kind: "image", bytes: 6_500_000, oversize: true))
        #expect(model.error?.hasPrefix("big.png is over") == true)
        #expect(Chip.details(model.chips[0].staged) == "6.2 MiB · too big")
        model.draft = "look"
        await model.send()
        #expect(backend.sentFiles.isEmpty)
        model.scaleAll()
        await until { !model.chips[0].staged.isTooBig }
        #expect(backend.calls == ["fit 1 scaled"])
        await model.send()
        #expect(backend.sentFiles == [["1"]])
    }

    @Test func oneThatIsGoneDoesNotHoldPromptsBack() async throws {
        await attach(Staged(id: "1", oversize: true))
        backend.refusal = CallError(message: "big.png is gone: attach it again")
        model.fit(model.chips[0], .path)
        await until { model.chips.isEmpty }
        #expect(model.error == "big.png is gone: attach it again")
    }

    @Test func theyComeBackWithTheirPrompt() async throws {
        backend.back = [UnsentPrompt(text: "", attachments: [Staged(id: "9")], lost: ["a.txt"])]
        model.update([try hosted("a", "idle", #","live":{"unsent":[{"uuid":"1"}]}"#)])
        await until { !model.chips.isEmpty }
        #expect(model.draft == "")
        #expect(
            model.error
                == "The session ended before taking your reply: its attachments are back. a.txt is no longer attached.")
    }

    private let image = NSBitmapImageRep(
        bitmapDataPlanes: nil, pixelsWide: 2, pixelsHigh: 2, bitsPerSample: 8, samplesPerPixel: 4,
        hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
    )!.tiffRepresentation!

    @Test func aPastedImageIsAttached() async throws {
        backend.staged = [Staged(id: "1", kind: "image")]
        model.attach(image: image, type: "tiff")
        await until { !model.chips.isEmpty && model.staging.isEmpty }
        let path = try #require(backend.files.first)
        #expect(path.hasSuffix("/Pasted image.png"))
        // The daemon has its own copy.
        #expect(!FileManager.default.fileExists(atPath: path))
    }

    private func exists() -> Bool { backend.files.last.map(FileManager.default.fileExists) ?? false }

    /// Pastes an image that is too big, whose copy waits for a choice.
    private func pasteTooBig(_ id: String) async {
        backend.staged = [Staged(id: id, kind: "image", oversize: true)]
        model.attach(image: image, type: "tiff")
        await until { model.staging.isEmpty }
        #expect(exists())
    }

    @Test func theCopyOfAnImageTooBigGoesOnceItIsScaled() async throws {
        await pasteTooBig("1")
        model.scaleAll()
        await until { !model.chips[0].staged.isTooBig }
        #expect(Chip.details(model.chips[0].staged) == "0 B · scaled to 1568×980")
        #expect(!exists())
        #expect(model.pasted.isEmpty)
    }

    @Test func theCopyOfAnImageTooBigGoesWithItsChip() async throws {
        await pasteTooBig("1")
        model.remove(model.chips[0])
        #expect(!exists())
        await pasteTooBig("2")
        model.update([try hosted("b")])
        #expect(!exists())
        #expect(model.pasted.isEmpty)
    }

    @Test func whatGoesAsItsPathStaysThere() async throws {
        await pasteTooBig("1")
        model.fit(model.chips[0], .path)
        await until { !model.chips[0].staged.isTooBig }
        #expect(exists())
        await model.send()
        #expect(model.chips.isEmpty)
        #expect(exists())
        model.dropCopies(of: ["1"])
        #expect(!exists())
    }

    @Test func aReplyThatCannotBePutBackSaysSo() async throws {
        backend.unsentFails = true
        model.update([try hosted("a", "idle", #","live":{"unsent":[{"uuid":"1"}]}"#)])
        await until { model.error != nil }
        #expect(model.error?.hasSuffix("could not be put back: unreadable") == true)
    }

    /// The Nix build has no pasteboard server.
    private nonisolated static let hasPasteboard: Bool = {
        let environment = ProcessInfo.processInfo.environment
        return environment["NIX_BUILD_TOP"] == nil || environment["IN_NIX_SHELL"] != nil
    }()

    @Test(.enabled(if: hasPasteboard)) func pasteTakesImagesAndFiles() {
        let board = NSPasteboard(name: .init("strata-test-\(UUID().uuidString)"))
        defer { board.releaseGlobally() }
        let view = ReplyTextView.make(style: RowStyle(Theme()))
        view.board = board
        var images: [String] = []
        var files: [URL] = []
        view.onImage = { images.append($1) }
        view.onFiles = { files += $0 }
        board.clearContents()
        board.setData(image, forType: .tiff)
        view.paste(nil)
        #expect(images == ["tiff"])
        // A copied file, which also has its name as text.
        board.clearContents()
        board.writeObjects([URL(filePath: "/etc/hosts") as NSURL])
        view.paste(nil)
        #expect(files.map(\.lastPathComponent) == ["hosts"])
        #expect(images.count == 1)
        #expect(view.string == "")
    }
}

@Suite struct QueueTests {
    private let backend = FakeAgents()
    private let model: AgentModel
    private var queue: QueueModel { model.queue }

    init() throws {
        model = AgentModel(
            project: Project(id: 2, name: "p", path: "/p"), backend: backend, theme: Theme())
        try show(["1", "2", "3", "4"])
        model.select(.agent("a"))
    }

    /// `extra` are the session's, and not shown.
    private func show(_ prompts: [String], extra: [String] = [], more: String = "") throws {
        let queued =
            extra.map { #"{"uuid":"\#($0)","text":"","taken":false,"midTurn":false}"# }
            + prompts.map {
                // Sent again, `4'` is what `4` was.
                #"{"uuid":"\#($0)","text":"text \#($0)","taken":false,"midTurn":true,"sentAt":\#($0.prefix(1))}"#
            }
        model.update([
            try hosted("a", "running", #","live":{"queued":[\#(queued.joined(separator: ","))]\#(more)}"#),
            try hosted("b"),
        ])
    }

    private func calls(_ count: Int) async { await until { backend.calls.count >= count } }

    @Test func theNewestShow() throws {
        #expect(queue.shown.map(\.uuid) == ["2", "3", "4"])
        #expect(queue.hidden == 1)
        queue.toggle()
        #expect(queue.shown.count == 4)
        try show(["1"])
        #expect(!queue.isOpen)
        // The conversation has it already.
        _ = model.conversation(of: "a")
        model.receive(.message(agent: "a", try decode(#"{"id":"x","at":1,"kind":"prompt","text":"","uuid":"1"}"#)))
        #expect(queue.prompts.isEmpty)
    }

    @Test func upEditsTheNewest() async throws {
        #expect(model.press(.up, isRepeat: false))
        await until { queue.edit != nil }
        #expect(queue.edit?.text == "text 4")
        #expect(queue.takeFocus())
        #expect(!queue.takeFocus())
        queue.type("better")
        queue.save()
        await until { queue.edit == nil }
        #expect(backend.calls == ["hold a 4", "release a 4 better"])
        // Not changed: as it was.
        queue.edit("4")
        await until { queue.edit != nil }
        queue.save()
        await until { queue.edit == nil }
        #expect(backend.calls.last == "release a 4")
        model.draft = "typing"
        #expect(!model.press(.up, isRepeat: false))
    }

    @Test func aRefusedSaveKeepsWhatWasTyped() async throws {
        queue.edit("4")
        await until { queue.edit != nil }
        queue.type("better")
        backend.refusal = .disconnected
        queue.save()
        await until { !queue.isBusy }
        #expect(queue.edit?.text == "better")
        #expect(model.error == "strata is not running")
    }

    @Test func oneTakenMeanwhileSaysSo() async throws {
        backend.isTaken = true
        queue.edit("4")
        await until { model.error != nil }
        #expect(queue.edit == nil)
        #expect(model.error == "Too late to edit: the agent already took that reply.")
        queue.cancel("4")
        await until { model.error?.contains("cancel") == true }
        queue.place("4", at: 0, isDropped: true)
        await until { model.error?.contains("move") == true }
        #expect(queue.prompts.map(\.uuid) == ["1", "2", "3", "4"])
    }

    @Test func anEditStaysWithItsSession() async throws {
        var focused = 0
        queue.edit("4")
        model.select(.agent("b"))
        await until { !queue.edits.isEmpty }
        #expect(queue.edit == nil)
        #expect(!queue.takeFocus())
        model.select(.agent("a"))
        #expect(queue.edit?.uuid == "4")
        // It left the queue some other way.
        queue.isEditorFocused = true
        model.onFocus = { focused += 1 }
        try show(["1"])
        #expect(queue.edit == nil)
        #expect(focused == 1)
    }

    @Test func anotherTabsEditorTakesNoFocus() async throws {
        queue.toggle()
        queue.edit("4")
        await until { queue.edit != nil }
        #expect(queue.takeFocus())
        queue.isEditorFocused = true
        model.select(.agent("b"))
        model.select(.agent("a"))
        #expect(queue.edit?.uuid == "4")
        #expect(!queue.takeFocus())
    }

    @Test func theEditorTakesTheKeyboardOnceInAWindow() async {
        let view = ReplyTextView.make(style: RowStyle(Theme()))
        view.takesFocus = true
        await settle()
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 100, height: 100), styleMask: [], backing: .buffered,
            defer: true)
        window.isReleasedWhenClosed = false
        window.contentView?.addSubview(view)
        await until { window.firstResponder === view }
        #expect(window.firstResponder === view)
        #expect(!view.takesFocus)
    }

    @Test func anEditComesBackAsTyped() async throws {
        queue.edit("4")
        await until { queue.edit != nil }
        queue.type("better")
        backend.back = [UnsentPrompt(uuid: "3", text: "three"), UnsentPrompt(uuid: "4", text: "text 4")]
        try show([], more: #","unsent":[{"uuid":"3"},{"uuid":"4"}]"#)
        await until { !model.draft.isEmpty }
        #expect(model.draft == "three\n\nbetter")
        #expect(queue.edit == nil)
    }

    @Test func keysMoveAPromptOnce() async throws {
        #expect(model.press(.leave, isRepeat: false))
        #expect(queue.current == 3)
        _ = model.press(.raise, isRepeat: false)
        _ = model.press(.raise, isRepeat: true)
        #expect(queue.prompts.map(\.uuid) == ["1", "4", "2", "3"])
        #expect(queue.current == 1)
        await calls(1)
        #expect(backend.calls == ["move a 4 1"])
        // Typing is not for the reply box meanwhile.
        #expect(model.press(.letter("x"), isRepeat: false))
        #expect(model.press(.escape, isRepeat: false))
        #expect(!model.press(.letter("x"), isRepeat: false))
    }

    @Test func theKeysStayOnTheirPrompt() async throws {
        _ = model.press(.leave, isRepeat: false)
        _ = model.press(.up, isRepeat: false)
        #expect(queue.focus?.uuid == "3")
        // The agent took the first.
        try show(["2", "3", "4"])
        #expect(queue.current == 1)
        _ = model.press(.delete, isRepeat: false)
        // Again, before it is gone.
        _ = model.press(.delete, isRepeat: false)
        await calls(1)
        await settle()
        #expect(backend.calls == ["cancel a 3"])
    }

    @Test func theKeysFollowAPromptThatIsSentAgain() async throws {
        _ = model.press(.leave, isRepeat: false)
        _ = model.press(.raise, isRepeat: false)
        await calls(1)
        try show(["1", "2", "4'", "3'"])
        #expect(queue.focus == .init(uuid: "4'", place: 2))
        // Another client moved it meanwhile.
        try show(["4+", "1'", "2'", "3+"])
        #expect(queue.focus == .init(uuid: "4+", place: 0))
    }

    @Test func aKeyDoesNotReachTheNeighbourOfOneThatLeft() async throws {
        _ = model.press(.leave, isRepeat: false)
        _ = model.press(.up, isRepeat: false)
        try show(["1", "2", "4"])
        #expect(queue.hasKeys)
        #expect(queue.current == nil)
        for key in [ReplyKey.delete, .enter, .letter("e"), .space, .raise, .lower] {
            #expect(model.press(key, isRepeat: false))
        }
        await settle()
        #expect(backend.calls.isEmpty)
        #expect(queue.move == nil)
        #expect(queue.expanded.isEmpty)
        // The one now at its place.
        _ = model.press(.down, isRepeat: false)
        #expect(queue.focus?.uuid == "4")
        try show(["1", "2"])
        _ = model.press(.up, isRepeat: false)
        #expect(queue.focus?.uuid == "2")
    }

    @Test func aKeyForTheLastPromptIsNotTheReplyBoxs() async throws {
        _ = model.press(.leave, isRepeat: false)
        try show([])
        #expect(!queue.hasKeys)
        #expect(model.press(.enter, isRepeat: false))
        #expect(model.press(.escape, isRepeat: false))
        #expect(!model.press(.letter("x"), isRepeat: false))
        try? await Task.sleep(for: QueueModel.grace + .milliseconds(50))
        #expect(!model.press(.enter, isRepeat: false))
    }

    @Test func theEditorDeclinesFiles() async throws {
        queue.edit("4")
        await until { queue.edit != nil }
        queue.declineFiles()
        #expect(model.error?.contains("attach this to your next one") == true)
        #expect(queue.edit?.text == "text 4")
        #expect(backend.files.isEmpty)
    }

    @Test func aMoveGoesBeforeTheTabChanges() async throws {
        _ = model.press(.leave, isRepeat: false)
        _ = model.press(.raise, isRepeat: false)
        model.select(.agent("b"))
        await calls(1)
        #expect(backend.calls == ["move a 4 2"])
    }

    @Test func aHeldKeyWithdrawsOne() async throws {
        _ = model.press(.leave, isRepeat: false)
        _ = model.press(.delete, isRepeat: false)
        _ = model.press(.delete, isRepeat: true)
        await calls(1)
        await settle()
        #expect(backend.calls == ["cancel a 4"])
    }

    @Test func aPlaceIsAmongAllThatWait() {
        func place(_ uuid: String, _ to: Int) -> Int? {
            QueueModel.place(of: .init(uuid: uuid, to: to), among: ["1", "2", "3"], in: ["0", "1", "x", "2", "3"])
        }
        #expect(place("3", 0) == 1)
        #expect(place("3", 1) == 2)
        #expect(place("1", 2) == 4)
        #expect(QueueModel.place(of: .init(uuid: "1", to: 0), among: ["1"], in: ["1"]) == nil)
    }
}
