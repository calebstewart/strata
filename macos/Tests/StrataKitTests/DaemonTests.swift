import Foundation
import Testing

@testable import StrataKit

/// A daemon that answers each line it is sent with the next of `replies`.
private nonisolated final class FakeServer: Sendable {
    let path: String
    private let listener: Int32

    init() {
        path = "/tmp/strata-test-\(UUID().uuidString.prefix(8)).sock"
        listener = socket(AF_UNIX, SOCK_STREAM, 0)
        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &address.sun_path) { $0.copyBytes(from: path.utf8) }
        let bound = withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                bind(listener, $0, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        precondition(bound == 0 && listen(listener, 4) == 0)
    }

    /// Takes one client, and hangs up after the last reply.
    func serve(_ replies: [String]) {
        Thread.detachNewThread { [listener] in
            let client = accept(listener, nil, nil)
            var buffer = [UInt8](repeating: 0, count: 65536)
            for reply in replies {
                guard read(client, &buffer, buffer.count) > 0 else { break }
                _ = Array((reply + "\n").utf8).withUnsafeBytes { write(client, $0.baseAddress, $0.count) }
            }
            usleep(50_000)
            close(client)
        }
    }

    deinit {
        close(listener)
        unlink(path)
    }
}

private func until(_ done: () -> Bool) async -> Bool {
    for _ in 0..<300 {
        if done() { return true }
        try? await Task.sleep(for: .milliseconds(10))
    }
    return false
}

@Suite struct DaemonTests {
    private static func snapshot(_ id: Int, _ name: String) -> String {
        """
        {"jsonrpc":"2.0","id":\(id),"result":{"seq":1,"state":{"projects":[{"id":1,"name":"\(name)",\
        "path":"/a","open":true,"active":false,"windows":0,"home":false,"terminals":0,"more":[1]}]}}}
        """
    }

    @Test func linesAreJoinedAcrossReads() {
        var lines = Lines()
        #expect(lines.add(Data("ab".utf8)).isEmpty)
        #expect(lines.add(Data("c\nd\n\ne".utf8)).map { String(decoding: $0, as: UTF8.self) } == ["abc", "d", ""])
        #expect(lines.add(Data("f\n".utf8)) == [Data("ef".utf8)])
    }

    @Test func followsTheStateAnswersCallsAndConnectsAgain() async throws {
        let server = FakeServer()
        server.serve([
            Self.snapshot(1, "first") + "\n"
                + #"{"jsonrpc":"2.0","method":"state.update","params":{"seq":2,"part":"agents","value":[]}}"#
                + "\n"
                + #"{"jsonrpc":"2.0","method":"state.update","params":{"seq":3,"part":"aerospace","value":{"monitors":[{"id":1,"name":"M","focused":true}]}}}"#,
            #"{"jsonrpc":"2.0","id":2,"error":{"code":-32001,"message":"no project 9"}}"#,
        ])
        let daemon = Daemon(socket: server.path)
        var names: [String] = []
        var monitor: String?
        var connected: [Bool] = []
        daemon.onParts = {
            names += ($0.projects ?? []).map(\.name)
            monitor = $0.aerospace?.monitors.first?.name ?? monitor
        }
        daemon.onConnected = { connected.append($0) }
        daemon.connect()
        #expect(await until { monitor == "M" })
        #expect(names == ["first"])
        await #expect(throws: CallError(message: "no project 9", code: -32001)) {
            try await daemon.open(project: 9)
        }

        // The server hung up: every call fails until it is back.
        #expect(await until { connected == [true, false] })
        await #expect(throws: CallError.disconnected) { try await daemon.open(project: 1) }
        server.serve([Self.snapshot(3, "second")])
        #expect(await until { names == ["first", "second"] })
    }

    /// The replies as crates/strata-agents writes them: attachment.rs
    /// (Staged, Sent), host.rs (take_unsent, hold_prompt, move_prompt),
    /// model.rs, commands.rs, files.rs, reopen.rs and rpc.rs.
    @Test func readsTheReplyBoxsReplies() async throws {
        let big = #"""
            "id":"a1","name":"big.png","kind":"image","mediaType":"image/png","bytes":6500000,"path":"/p/big.png"
            """#
        let small = #"""
            {"id":"a1","name":"big.png","kind":"image","mediaType":"image/jpeg","bytes":400000,\#
            "preview":"/run/a1","pixels":{"width":1568,"height":980},"scaledFrom":{"width":6000,"height":3750}}
            """#
        let results = [
            #"{"attachment":{\#(big),"preview":"/run/a1","oversize":true,"pixels":{"width":6000,"height":3750}}}"#,
            #"{"attachment":\#(small)}"#,
            #"{"attachment":{"id":"a1","name":"big.png","kind":"file","bytes":6500000,"path":"/p/big.png"}}"#,
            #"{}"#,
            #"""
            {"prompts":[{"uuid":"u1","text":"look","truncated":false,"attachments":[\#(small)],"lost":["b.txt"]},\#
            {"uuid":"u2","text":"kept","truncated":true,"attachments":[{"id":7,"name":"new.bin"}],"lost":[]}]}
            """#,
            #"{"agent":null,"commands":[]}"#,
            #"""
            {"agent":"a","commands":[{"name":"compact","description":"Compacts","hint":"[focus]","kind":"builtin"},\#
            {"name":"x","description":"","hint":"","kind":null}]}
            """#,
            #"{"files":["a b.txt","src/main.rs"],"truncated":true}"#,
            #"""
            {"sessions":[{"agent":"c","project":2,"projectName":"p","title":"C","branch":"fix","worktree":"/w",\#
            "createdAt":1,"closedAt":null,"left":"worktree","commits":null,"unmerged":null,"uncommitted":false}],\#
            "total":1}
            """#,
            #"{"cancelled":true}"#,
            #"{"held":true,"text":"all of it","truncated":false}"#,
            #"{"held":false}"#,
            #"{}"#,
            #"{"moved":true}"#,
            #"{"model":null,"applied":"nextStart"}"#,
            #"{"mode":"plan","applied":"session"}"#,
        ]
        let server = FakeServer()
        server.serve(
            [Self.snapshot(1, "p")]
                + results.enumerated().map {
                    #"{"jsonrpc":"2.0","id":\#($0 + 2),"result":\#($1.replacing("\n", with: ""))}"#
                })
        let daemon = Daemon(socket: server.path)
        var isConnected = false
        daemon.onConnected = { isConnected = $0 }
        daemon.connect()
        #expect(await until { isConnected })

        let added = try await daemon.attach("/p/big.png")
        #expect(added.isTooBig)
        #expect(added.pixels == .init(width: 6000, height: 3750))
        let scaled = try await daemon.fit("a1", .scaled)
        #expect(!scaled.isTooBig)
        #expect(scaled.scaledFrom == .init(width: 6000, height: 3750))
        #expect(Chip.details(scaled) == "391 KiB · scaled to 1568×980")
        #expect(try await daemon.fit("a1", .path).kind == "file")
        try await daemon.unstage("a1")
        let back = try await daemon.unsent(of: "a")
        #expect(back.map(\.text) == ["look", "kept"])
        #expect(back[0].attachments == [scaled])
        #expect(back[0].lost == ["b.txt"])
        // One that cannot be read does not take its prompt with it.
        #expect(back[1].truncated == true)
        #expect(back[1].attachments == [])
        #expect(back[1].lost == ["new.bin"])
        #expect(try await daemon.commands(at: .project(2)).commands.isEmpty)
        let commands = try await daemon.commands(at: .agent("a"))
        #expect(commands.agent == "a")
        #expect(commands.commands.map(\.kind) == ["builtin", nil])
        #expect(
            try await daemon.files(at: .agent("a"))
                == WorktreeFiles(files: ["a b.txt", "src/main.rs"], truncated: true))
        #expect(
            try await daemon.ended(in: 2) == [EndedSession(agent: "c", title: "C", branch: "fix")])
        #expect(try await daemon.cancel(prompt: "u", of: "a"))
        #expect(
            try await daemon.hold(prompt: "u", of: "a")
                == HeldPrompt(held: true, text: "all of it", truncated: false))
        #expect(try await daemon.hold(prompt: "u", of: "a") == HeldPrompt(held: false))
        try await daemon.release(prompt: "u", of: "a", text: "new")
        #expect(try await daemon.move(prompt: "u", of: "a", to: 0))
        #expect(try await daemon.set(model: "default", of: "a").waits)
        #expect(
            try await daemon.set(mode: "plan", of: "a", confirmed: false)
                == Applied(mode: "plan", applied: "session"))
    }

    /// live.rs (Queued), with what it carries (attachment.rs, Sent).
    @Test func readsAQueue() throws {
        let agent = try JSONDecoder().decode(
            Agent.self,
            from: Data(
                #"""
                {"id":"a","state":"running","live":{"queued":[{"uuid":"u","text":"t","truncated":false,\#
                "sentAt":1767000000123,"taken":false,"midTurn":true,"held":true,"attachments":\#
                [{"id":"a1","name":"big.png","kind":"image","bytes":2048,"scaled":true}]}],"unsent":[]}}
                """#.utf8))
        let queued = try #require(agent.live?.queued?.first)
        #expect(queued.sentAt == 1_767_000_000_123)
        #expect(queued.held == true)
        #expect(queued.attachments.map { Chip.details($0[0]) } == "2 KiB · scaled")
    }

    @Test func updatesReadWithTheSnapshotAreNewer() async {
        let update = """
            {"jsonrpc":"2.0","method":"state.update","params":{"seq":2,"part":"projects","value":\
            [{"id":1,"name":"new","path":"/a","open":true,"active":false,"windows":0,"home":false}]}}
            """
        let resync = """
            {"jsonrpc":"2.0","method":"state.snapshot","params":{"seq":9,"state":{"projects":\
            [{"id":1,"name":"resynced","path":"/a","open":true,"active":false,"windows":0,"home":false}]}}}
            """
        let server = FakeServer()
        server.serve([Self.snapshot(1, "old") + "\n" + update + "\n" + resync])
        let daemon = Daemon(socket: server.path)
        var names: [String] = []
        daemon.onParts = { names += ($0.projects ?? []).map(\.name) }
        daemon.connect()
        #expect(await until { names.count >= 3 })
        #expect(names == ["old", "new", "resynced"])
    }

    @Test func waitsForADaemonThatIsNotThere() async {
        let daemon = Daemon(socket: "/tmp/strata-test-nothing.sock")
        var connected: [Bool] = []
        daemon.onConnected = { connected.append($0) }
        daemon.connect()
        #expect(await until { connected.count >= 2 })
        #expect(!connected.contains(true))
    }
}

@Suite struct ConfigTests {
    @Test func readsWhatTheModuleWrites() throws {
        let json = #"{"binds":[{"app":"palette","key":"space","mods":["ALT"]}],"clipboard":{"enabled":false,"maxEntries":9,"maxTextBytes":1,"maxImageBytes":2,"maxTotalBytes":3,"excludeApps":["a"],"excludeSources":["b"]}}"#
        let config = try JSONDecoder().decode(Config.self, from: Data(json.utf8))
        #expect(config.binds == [Config.Bind(app: .palette, key: "space", mods: ["ALT"])])
        #expect(config.theme == Theme())
        #expect(!config.clipboard.enabled && config.clipboard.maxEntries == 9)
        #expect(config.clipboard.excludes(app: "A"))
    }

    @Test func keysAreNamedAsAeroSpaceNamesThem() {
        #expect(Hotkey.code(of: "space") == 49)
        #expect(Hotkey.code(of: "D") == Hotkey.code(of: "d"))
        #expect(Hotkey.code(of: "f5") == 96)
        #expect(Hotkey.code(of: "nope") == nil)
        #expect(Hotkey.modifiers(["ALT", "shift"]) == 0x0A00)
        #expect(Hotkey.modifiers(["HYPER"]) == nil)
    }
}
