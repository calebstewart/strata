import Foundation

/// An agent's conversation as the daemon sends it (docs/protocol.md, "Agent
/// conversations"). Only the fields the app reads.

/// One entry of a conversation.
public nonisolated struct Item: Decodable, Equatable, Sendable, Identifiable {
    public nonisolated enum Kind: String, Decodable, Sendable {
        case prompt, reply, toolCall, toolResult, interrupted, notice, peerMessage, commandOutput
        case request, requestClosed, peerHeld, peerHeldClosed, result
    }

    nonisolated struct Code: Decodable, Equatable, Sendable {
        /// Where in the input it is, as `edits.0.new_string`.
        var field: String
        var lang: String?
        var spans: [Span]?
    }

    public nonisolated struct Request: Decodable, Equatable, Sendable {
        nonisolated struct Question: Decodable, Equatable, Sendable {
            nonisolated struct Option: Decodable, Equatable, Sendable {
                var label: String
                var description: String?
            }

            var question: String?
            var header: String?
            var options: [Option]?
            var multiSelect: Bool?
        }

        var id: Number
        var kind: String?
        var summary: String?
        var toolUseId: String?
        var tool: String?
        var input: JSON?
        /// The tool runs with more than `input` shows.
        var truncated: Bool?
        /// `input` has characters that do not show.
        var hiddenChars: Bool?
        /// The command, path or address it acts on.
        var target: String?
        var title: String?
        var description: String?
        var blockedPath: String?
        var decisionReason: String?
        var questions: [Question]?
        /// A helper agent in the session asks.
        var subagent: Bool?
        var canAlwaysAllow: Bool?
        /// The plan is the design the agent has open.
        var ownDesign: Bool?
        /// It was, until that was closed while the plan waits.
        var closedDesign: ClosedDesign?
        var agent: String?
        var agentName: String?
        var projectId: Int?
        var projectName: String?
        var askedAt: Double?
    }

    nonisolated struct Held: Decodable, Equatable, Sendable {
        var key: String
        var from: String?
        var cause: String?
        /// Claude Code drops it after a while.
        var expires: Bool?
        var canDeliver: Bool?
    }

    nonisolated struct Attachment: Decodable, Equatable, Sendable {
        var name: String?
    }

    /// The notes on a design that a prompt carried.
    nonisolated struct SentNotes: Decodable, Equatable, Sendable {
        nonisolated struct Note: Decodable, Equatable, Sendable {
            var kind: String
            /// The selector, the quoted text, or an answer's question.
            var target: String
            var excerpt: String?
            /// For an answer, what was picked.
            var note: String

            var place: String {
                if kind == "answer" { return "Answer · " + target.replacing("\n", with: " ") }
                return NoteInput(kind: kind, selector: target, excerpt: excerpt, quote: target).place
            }
        }

        var title: String?
        var file: String
        var rev: Int?
        var notes: [Note]

        var heading: String {
            let name = title.flatMap { $0.isEmpty ? nil : $0 } ?? (file as NSString).lastPathComponent
            return "◧ \(notes.count == 1 ? "1 note" : "\(notes.count) notes") on \(name)"
                + (rev.map { " · rev \($0)" } ?? "")
        }
    }

    /// How a card the user answered ended, as strata told the agent.
    nonisolated struct Receipt: Decodable, Equatable, Sendable {
        var status: String
        /// It went as asked.
        var ok: Bool
        var text: String
        /// The page on GitHub it is about.
        var url: String?
    }

    /// A number or a string, by where it comes from.
    /// A plan's design that is not shown any more.
    nonisolated struct ClosedDesign: Decodable, Equatable, Sendable {
        var design: Int
        var path: String
        var rev: Int
    }

    nonisolated struct Number: Codable, Hashable, Sendable {
        var text: String

        func encode(to encoder: any Encoder) throws {
            var value = encoder.singleValueContainer()
            if let number = Int(text) { try value.encode(number) } else { try value.encode(text) }
        }

        init(from decoder: any Decoder) throws {
            let value = try decoder.singleValueContainer()
            if let number = try? value.decode(Int.self) {
                text = String(number)
            } else {
                text = try value.decode(String.self)
            }
        }
    }

    public var id: String
    var kind: Kind
    var at: Double?
    var text: String?
    var truncated: Bool?
    var blocks: [Block]?
    var isError: Bool?

    // A prompt.
    var uuid: String?
    var via: String?
    var strata: String?
    var attachments: [Attachment]?
    var receipts: [Receipt]?
    var designNotes: SentNotes?
    var reviewNotes: SentReviewNotes?

    // A tool call and its result.
    var toolUseId: String?
    var tool: String?
    var input: JSON?
    var summary: String?
    var code: [Code]?
    var messageBlocks: [Block]?
    var output: String?
    var spans: [Span]?

    // A notice, a message from another session, a turn's end.
    var status: String?
    var detail: String?
    var from: String?
    var address: String?
    var midTurn: Bool?
    var numTurns: Int?
    var costUsd: Double?

    // Requests and held messages.
    var request: Request?
    var requestId: Number?
    var outcome: String?
    var held: Held?
    var key: String?
}

/// A run of code with one colour: its length in UTF-16 units, and its role.
nonisolated struct Span: Decodable, Equatable, Sendable {
    var length: Int
    var role: String

    init(length: Int, role: String) {
        self.length = length
        self.role = role
    }

    init(from decoder: any Decoder) throws {
        var pair = try decoder.unkeyedContainer()
        length = try pair.decode(Int.self)
        role = try pair.decode(String.self)
    }
}

/// One block of markdown, made safe to draw by the daemon.
nonisolated struct Block: Decodable, Equatable, Sendable {
    var type: String
    var markup: String?
    var level: Int?
    var lang: String?
    var text: String?
    var spans: [Span]?
    var align: [String?]?
    var header: [String]?
    var rows: [[String]]?
    /// How many lists, and how many quotes, it is in.
    var indent: Int?
    var quote: Int?
    var marker: String?
}

/// A tool's input, which has any shape.
nonisolated enum JSON: Decodable, Equatable, Sendable {
    case null
    case bool(Bool)
    /// Exact: a `Double` would show another number for a long one.
    case number(Decimal)
    case string(String)
    case array([JSON])
    case object([String: JSON])

    init(from decoder: any Decoder) throws {
        let value = try decoder.singleValueContainer()
        if value.decodeNil() {
            self = .null
        } else if let bool = try? value.decode(Bool.self) {
            self = .bool(bool)
        } else if let number = try? value.decode(Decimal.self) {
            self = .number(number)
        } else if let string = try? value.decode(String.self) {
            self = .string(string)
        } else if let array = try? value.decode([JSON].self) {
            self = .array(array)
        } else {
            self = .object(try value.decode([String: JSON].self))
        }
    }

    /// The string at `field` (`edits.0.new_string`).
    func string(at field: String) -> String? {
        var value = self
        for key in field.split(separator: ".") {
            switch value {
            case .object(let fields):
                guard let next = fields[String(key)] else { return nil }
                value = next
            case .array(let items):
                guard let index = Int(key), items.indices.contains(index) else { return nil }
                value = items[index]
            default: return nil
            }
        }
        if case .string(let text) = value { return text }
        return nil
    }

    /// It without the values at `fields`, which are shown on their own.
    /// `nil` once nothing is left.
    func without(_ fields: Set<String>, at path: String = "") -> JSON? {
        if fields.contains(path) { return nil }
        let prefix = path.isEmpty ? "" : path + "."
        switch self {
        case .object(let object) where !object.isEmpty:
            let left = object.reduce(into: [String: JSON]()) { left, field in
                left[field.key] = field.value.without(fields, at: prefix + field.key)
            }
            return left.isEmpty ? nil : .object(left)
        case .array(let items) where !items.isEmpty:
            let left = items.enumerated().map { $1.without(fields, at: prefix + String($0)) }
            return left.allSatisfy { $0 == nil } ? nil : .array(left.map { $0 ?? .object([:]) })
        default:
            return self
        }
    }

    /// As it is read: indented, with its keys sorted, a string as itself.
    var pretty: String {
        switch self {
        case .null: ""
        case .string(let text): text
        default: written(indent: "")
        }
    }

    private func written(indent: String) -> String {
        let inner = indent + "  "
        switch self {
        case .null: return "null"
        case .bool(let value): return value ? "true" : "false"
        case .number(let value):
            return "\(value)"
        case .string(let text): return Self.quoted(text)
        case .array(let items):
            if items.isEmpty { return "[]" }
            return "[\n" + items.map { inner + $0.written(indent: inner) }.joined(separator: ",\n")
                + "\n\(indent)]"
        case .object(let fields):
            if fields.isEmpty { return "{}" }
            return "{\n"
                + fields.sorted { $0.key < $1.key }
                .map { inner + Self.quoted($0.key) + ": " + $0.value.written(indent: inner) }
                .joined(separator: ",\n") + "\n\(indent)}"
        }
    }

    private static func quoted(_ text: String) -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .withoutEscapingSlashes
        return (try? encoder.encode(text)).map { String(decoding: $0, as: UTF8.self) } ?? "\"\""
    }
}

/// The conversation so far. An item of a kind this app does not know is left
/// out, as the protocol asks.
public nonisolated struct History: Decodable, Equatable, Sendable {
    public var agent: String
    public var items: [Item]
    /// How many came before them.
    public var omitted: Int

    private enum Keys: CodingKey { case agent, items, omitted }

    private nonisolated struct Known: Decodable {
        var item: Item?
        init(from decoder: any Decoder) { item = try? Item(from: decoder) }
    }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        agent = try c.decode(String.self, forKey: .agent)
        items = try c.decode([Known].self, forKey: .items).compactMap(\.item)
        omitted = try c.decodeIfPresent(Int.self, forKey: .omitted) ?? 0
    }
}

/// What the daemon tells about a conversation it was asked to follow.
public nonisolated enum MessageEvent: Equatable, Sendable {
    /// All of it: replaces what is shown.
    case history(History)
    case message(agent: String, Item)
    /// The agent was forgotten.
    case ended(agent: String)

    public var agent: String {
        switch self {
        case .history(let history): history.agent
        case .message(let agent, _), .ended(let agent): agent
        }
    }
}

/// One tool call whole, as `agent.messages.full` gives it.
public nonisolated struct FullCall: Decodable, Equatable, Sendable {
    var input: JSON?
    var output: String?
    var isError: Bool?
    var truncated: Bool?
    var hiddenChars: Bool?
    var code: [Item.Code]?
    var spans: [Span]?
}
