import Foundation
import Network

/// The connection to strata's daemon: newline-delimited JSON-RPC over its
/// unix socket. It follows the state the app draws, answers calls, and
/// connects again by itself when the daemon restarts.
public final class Daemon {
    /// The daemon's state changed. A part that did not is `nil`.
    public var onParts: (Parts) -> Void = { _ in }
    public var onConnected: (Bool) -> Void = { _ in }
    /// From the conversations it was asked to follow.
    public var onMessages: (MessageEvent) -> Void = { _ in }
    /// Someone asks for a project's agent window, on a session or on any.
    public var onAgentWindow: (_ project: Int, _ agent: String?) -> Void = { _, _ in }

    private static let retry = Duration.milliseconds(500)

    private let socket: String
    private var connection: NWConnection?
    private var lines = Lines()
    private var nextID = 1
    /// The `state.subscribe` not answered yet.
    private var subscription: Int?
    private var waiting: [Int: CheckedContinuation<Data, any Error>] = [:]

    public init(socket: String) {
        self.socket = socket
    }

    /// `$STRATA_SOCKET`, or where the daemon listens by default (as the
    /// strata CLI decides).
    public static func defaultSocket(
        environment: [String: String] = ProcessInfo.processInfo.environment
    ) -> String {
        if let path = environment["STRATA_SOCKET"], !path.isEmpty {
            return path
        }
        return NSHomeDirectory() + "/Library/Application Support/strata/core.sock"
    }

    public func connect() {
        let connection = NWConnection(to: .unix(path: socket), using: .tcp)
        self.connection = connection
        lines = Lines()
        connection.stateUpdateHandler = { [weak self] state in
            MainActor.assumeIsolated { self?.changed(state, of: connection) }
        }
        connection.start(queue: .main)
    }

    public func call<Result: Decodable>(
        _ method: String, _ params: some Encodable, returning: Result.Type = Result.self
    ) async throws -> Result {
        let reply = try await send(method, params)
        let decoded = try JSONDecoder().decode(Reply<Result>.self, from: reply)
        if let error = decoded.error {
            throw error
        }
        guard let result = decoded.result else {
            throw CallError(message: "\(method) returned nothing")
        }
        return result
    }

    /// For a method whose result does not matter.
    public func run(_ method: String, _ params: some Encodable) async throws {
        let reply = try await send(method, params)
        if let error = try JSONDecoder().decode(Reply<Ignored>.self, from: reply).error {
            throw error
        }
    }

    private func send(_ method: String, _ params: some Encodable) async throws -> Data {
        guard let connection, connection.state == .ready else {
            throw CallError.disconnected
        }
        let id = try write(method, params, to: connection)
        return try await withCheckedThrowingContinuation { waiting[id] = $0 }
    }

    /// Sends a request and returns its id. A failed send ends the connection,
    /// which answers every call.
    /// The most the daemon reads as one request, with its newline
    /// (crates/strata-base/src/rpc/server.rs).
    nonisolated static let mostLine = 1 << 20

    nonisolated static func line(_ id: Int, _ method: String, _ params: some Encodable) throws -> Data {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .withoutEscapingSlashes
        return try encoder.encode(Request(id: id, method: method, params: params)) + [0x0A]
    }

    private func write(
        _ method: String, _ params: some Encodable, to connection: NWConnection
    ) throws -> Int {
        let id = nextID
        let line = try Self.line(id, method, params)
        // It would hang up, and every other call would fail with this one.
        guard line.count <= Self.mostLine else { throw CallError(message: "That is too much to send at once.") }
        nextID += 1
        connection.send(content: line, completion: .contentProcessed { _ in })
        return id
    }

    private func changed(_ state: NWConnection.State, of connection: NWConnection) {
        guard connection === self.connection else { return }
        switch state {
        case .ready:
            receive(on: connection)
            subscribe(on: connection)
        // `waiting` is a socket that is not there, which NWConnection does not
        // look for again.
        case .waiting, .failed:
            dropped(connection)
        default:
            break
        }
    }

    private func subscribe(on connection: NWConnection) {
        do {
            subscription = try write("state.subscribe", ["parts": Parts.names], to: connection)
        } catch {
            log("cannot follow the daemon's state: \(error)")
            dropped(connection)
        }
    }

    /// Read in line with the updates that follow it, which are newer.
    private func subscribed(_ line: Data) {
        do {
            let reply = try JSONDecoder().decode(Reply<Snapshot>.self, from: line)
            guard let snapshot = reply.result else {
                throw reply.error ?? CallError(message: "state.subscribe returned nothing")
            }
            onConnected(true)
            onParts(snapshot.state)
        } catch {
            log("cannot follow the daemon's state: \(error)")
            if let connection { dropped(connection) }
        }
    }

    private func receive(on connection: NWConnection) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 1 << 20) {
            [weak self] data, _, done, error in
            MainActor.assumeIsolated {
                guard let self, connection === self.connection else { return }
                for line in self.lines.add(data ?? Data()) {
                    self.read(line)
                }
                if done || error != nil {
                    self.dropped(connection)
                } else {
                    self.receive(on: connection)
                }
            }
        }
    }

    private func read(_ line: Data) {
        guard let header = try? JSONDecoder().decode(Header.self, from: line) else {
            return log("unreadable line from the daemon")
        }
        if header.method == "state.update" {
            do {
                onParts(try JSONDecoder().decode(Update.self, from: line).parts)
            } catch {
                log("cannot read a state update: \(error)")
            }
        } else if header.method == "state.snapshot" {
            // The daemon dropped updates this app was too slow to read.
            do {
                onParts(try JSONDecoder().decode(Resync.self, from: line).params.state)
            } catch {
                log("cannot read a state snapshot: \(error)")
            }
        } else if let method = header.method {
            do {
                try notified(of: method, line)
            } catch {
                log("cannot read \(method): \(error)")
            }
        } else if let id = header.id {
            if id == subscription {
                subscription = nil
                return subscribed(line)
            }
            waiting.removeValue(forKey: id)?.resume(returning: line)
        }
    }

    private func notified(of method: String, _ line: Data) throws {
        func params<Params: Decodable>() throws -> Params {
            try JSONDecoder().decode(Notification<Params>.self, from: line).params
        }
        switch method {
        case "agent.messages.history":
            onMessages(.history(try params()))
        case "agent.message":
            // One of a kind this app does not know is skipped.
            let message: Message = try params()
            if let item = message.item { onMessages(.message(agent: message.agent, item)) }
        case "agent.messages.ended":
            let message: Message = try params()
            onMessages(.ended(agent: message.agent))
        case "agent.window.open":
            let wanted: AgentWindowParams = try params()
            onAgentWindow(wanted.project, wanted.agent)
        default:
            break
        }
    }

    private func dropped(_ connection: NWConnection) {
        guard connection === self.connection else { return }
        self.connection = nil
        subscription = nil
        connection.cancel()
        let calls = waiting.values
        waiting = [:]
        for call in calls {
            call.resume(throwing: CallError.disconnected)
        }
        onConnected(false)
        Task {
            try? await Task.sleep(for: Self.retry)
            connect()
        }
    }
}

nonisolated struct Header: Decodable {
    var id: Int?
    var method: String?
}

private nonisolated struct Request<Params: Encodable>: Encodable {
    var jsonrpc = "2.0"
    var id: Int
    var method: String
    var params: Params
}

private nonisolated struct Reply<Result: Decodable>: Decodable {
    var result: Result?
    var error: CallError?
}

private nonisolated struct Ignored: Decodable {
    init(from decoder: any Decoder) {}
}

private nonisolated struct Notification<Params: Decodable>: Decodable {
    var params: Params
}

private nonisolated struct Message: Decodable {
    var agent: String
    var item: Item?

    private enum Keys: CodingKey { case agent, item }

    init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        agent = try c.decode(String.self, forKey: .agent)
        item = try? c.decode(Item.self, forKey: .item)
    }
}

private nonisolated struct AgentWindowParams: Decodable {
    var project: Int
    var agent: String?
}

private nonisolated struct Snapshot: Decodable, Sendable {
    var state: Parts
}

private nonisolated struct Resync: Decodable {
    var params: Snapshot
}

/// A `state.update`: one part's new value, as [`Parts`] with only that.
nonisolated struct Update: Decodable {
    var parts = Parts()

    private enum Keys: CodingKey { case params, part, value }

    init(from decoder: any Decoder) throws {
        let params = try decoder.container(keyedBy: Keys.self)
            .nestedContainer(keyedBy: Keys.self, forKey: .params)
        switch try params.decode(String.self, forKey: .part) {
        case "projects": parts.projects = try params.decode([Project].self, forKey: .value)
        case "aerospace": parts.aerospace = try params.decode(AeroSpace.self, forKey: .value)
        case "timers": parts.timers = try params.decode([RunningTimer].self, forKey: .value)
        case "ringing": parts.ringing = try params.decode([RungTimer].self, forKey: .value)
        case "agents": parts.agents = try params.decode([Agent].self, forKey: .value)
        case "agentRequests":
            parts.agentRequests = try params.decode([Item.Request].self, forKey: .value)
        case "intake": parts.intake = try params.decode([Intake].self, forKey: .value)
        case "awake": parts.awake = try params.decode(Awake.self, forKey: .value)
        case "designs": parts.designs = try params.decode([String: Design].self, forKey: .value)
        case "reviewNotes": parts.reviewNotes = try params.decode([String: [ReviewNote]].self, forKey: .value)
        case "spend": parts.spend = try params.decode(Spend.self, forKey: .value)
        case "limits": parts.limits = try params.decode(Limits.self, forKey: .value)
        default: break
        }
    }
}

/// To stderr, which launchd keeps in ~/Library/Logs/strata-app.log.
public nonisolated func log(_ message: String) {
    FileHandle.standardError.write(Data("Strata: \(message)\n".utf8))
}
