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
