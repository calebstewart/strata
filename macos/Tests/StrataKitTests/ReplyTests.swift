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
        let view = ReplyTextView.make(style: RowStyle(Theme()))
        view.onCycleMode = model.cycleMode
        view.keyDown(with: key("\u{19}", .shift))
        view.keyDown(with: key("\u{19}", .shift, isRepeat: true))
        #expect(model.chosenMode == "acceptEdits")
        await until { !backend.calls.isEmpty }
        #expect(backend.calls == ["mode a acceptEdits"])
        #expect(view.string == "")
    }

    /// Pressed again before the daemon answered.
    @Test func theLastModeAskedForWins() async throws {
        model.update([try hosted("a", "idle", #","permissionMode":"default""#)])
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
