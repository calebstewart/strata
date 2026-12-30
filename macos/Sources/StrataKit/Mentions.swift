import Foundation

/// What a prompt can point at, and how what is typed finds it
/// (shell/agents/Composer.qml).

public nonisolated struct SlashCommand: Decodable, Equatable, Sendable {
    var name: String
    var description: String?
    /// What its arguments look like.
    var hint: String?
    var kind: String?
}

public nonisolated struct SlashCommands: Decodable, Equatable, Sendable {
    /// Whose they are.
    var agent: String?
    var commands: [SlashCommand]
}

public nonisolated struct WorktreeFiles: Decodable, Equatable, Sendable {
    var files: [String]
    /// There are more.
    var truncated: Bool?
}

/// A closed session of a project.
public nonisolated struct EndedSession: Decodable, Equatable, Sendable {
    var agent: String
    var title: String?
    var branch: String?
    var closedAt: Double?
}

/// Where commands and files are asked for: an agent, or a project for the
/// agent it would start.
public nonisolated enum Place: Encodable, Equatable, Sendable {
    case agent(String)
    case project(Int)

    private enum Keys: CodingKey { case id, project }

    public func encode(to encoder: any Encoder) throws {
        var c = encoder.container(keyedBy: Keys.self)
        switch self {
        case .agent(let id): try c.encode(id, forKey: .id)
        case .project(let id): try c.encode(id, forKey: .project)
        }
    }
}

public protocol MentionBackend: AnyObject {
    func commands(at place: Place) async throws -> SlashCommands
    func files(at place: Place) async throws -> WorktreeFiles
    func ended(in project: Int) async throws -> [EndedSession]
}

extension Daemon: MentionBackend {
    private nonisolated struct Ended: Decodable, Sendable { var sessions: [EndedSession] }

    public func commands(at place: Place) async throws -> SlashCommands {
        try await call("agent.commands", place)
    }

    public func files(at place: Place) async throws -> WorktreeFiles {
        try await call("agent.files", place)
    }

    public func ended(in project: Int) async throws -> [EndedSession] {
        try await call("agent.closed.list", ["project": project], returning: Ended.self).sessions
    }
}

/// A session a prompt can refer to, by its branch.
nonisolated struct SessionRef: Equatable, Sendable {
    var agent: String
    var title: String
    var branch: String
    /// An agent's, or `ended`.
    var state: String
    var isReview = false
    var since: Double = 0
    /// It ended a short while ago, and is listed.
    var isRecent = false

    var hasEnded: Bool { state == "ended" }

    /// The project's other sessions: open ones, the one last active first,
    /// then ended ones, unless an open one has the branch again.
    static func all(open: [Agent], ended: [EndedSession], but shown: String?, now: Date) -> [SessionRef] {
        let open = open.filter { $0.id != shown && !($0.branch ?? "").isEmpty }
            .sorted { ($0.since ?? 0) > ($1.since ?? 0) }
            .map {
                SessionRef(
                    agent: $0.id ?? "", title: $0.title ?? $0.branch ?? "", branch: $0.branch ?? "",
                    state: $0.state, isReview: $0.isFinished, since: $0.since ?? 0)
            }
        let taken = Set(open.map(\.branch))
        let month = (now.timeIntervalSince1970 - 30 * 24 * 3600) * 1000
        return open
            + ended.filter { $0.agent != shown && !($0.branch ?? "").isEmpty && !taken.contains($0.branch ?? "") }
            .map {
                SessionRef(
                    agent: $0.agent, title: $0.title ?? $0.branch ?? "", branch: $0.branch ?? "",
                    state: "ended", since: $0.closedAt ?? 0, isRecent: ($0.closedAt ?? 0) >= month)
            }
    }

    /// `working · 5 m`
    func status(now: Date) -> String {
        let word =
            [
                "running": "working", "needs_permission": "needs you", "waiting_input": "needs you",
                "done": isReview ? "done · review" : "done", "failed": "failed", "idle": "idle",
                "ended": "ended",
            ][state] ?? ""
        guard since > 0 else { return word }
        let minutes = Int(max(0, now.timeIntervalSince1970 - since / 1000) / 60)
        let age =
            minutes < 1
            ? "now"
            : minutes < 60
                ? "\(minutes) m" : minutes < 60 * 24 ? "\(minutes / 60) h" : "\(minutes / (60 * 24)) d"
        return word.isEmpty ? age : word + " · " + age
    }
}

/// What the caret is in.
nonisolated enum Typed: Equatable {
    /// The `/token` a prompt starts with, without its slash.
    case command(String)
    /// An `@mention`: all of it, and what was typed of it before the caret.
    case mention(NSRange, String)

    // An opening quote, as a quoted path starts, is not part of it.
    private static let mention = try! NSRegularExpression(pattern: #"(?:^|\s)(@"?([^\s@"]*))$"#)
    private static let token = try! NSRegularExpression(pattern: #"^\S*"#)

    static func find(in text: String, caret: Int) -> Typed? {
        let whole = text as NSString
        guard caret <= whole.length else { return nil }
        if text.hasPrefix("/") {
            let length = tokenLength(text, from: 0)
            if caret <= length { return .command(whole.substring(with: NSRange(location: 1, length: length - 1))) }
        }
        let before = NSRange(location: 0, length: caret)
        guard let match = mention.firstMatch(in: text, range: before) else { return nil }
        let start = match.range(at: 1).location
        let end = caret + tokenLength(text, from: caret)
        return .mention(
            NSRange(location: start, length: end - start), whole.substring(with: match.range(at: 2)))
    }

    /// Up to the next space, in UTF-16 units.
    fileprivate static func tokenLength(_ text: String, from start: Int) -> Int {
        let rest = NSRange(location: start, length: (text as NSString).length - start)
        return token.firstMatch(in: text, options: .anchored, range: rest)?.range.length ?? 0
    }

    /// What Esc closed the list for: typing on opens it again.
    var key: String {
        switch self {
        case .command(let name): "/" + name
        case .mention(let range, let query): "@\(range.location):" + query
        }
    }

    var isMention: Bool { if case .mention = self { true } else { false } }
}

/// One change to the text, which undo takes back whole.
nonisolated struct TextEdit: Equatable {
    var range: NSRange
    var text: String
    var caret: Int
}

/// A row of the list above the reply box.
nonisolated enum Match: Equatable {
    case command(SlashCommand)
    case session(SessionRef)
    case file(String)

    var isSession: Bool { if case .session = self { true } else { false } }

    /// Puts it in place of what was typed, with a space after it.
    func completing(_ typed: Typed, in text: String) -> TextEdit? {
        let range: NSRange
        let word: String
        switch (self, typed) {
        case (.command(let command), .command(let name)):
            range = NSRange(location: 0, length: 1 + (name as NSString).length)
            word = "/" + command.name
        case (.session(let session), .mention(let mention, _)):
            range = mention
            word = "@session:" + session.branch
        case (.file(let path), .mention(let mention, _)):
            range = mention
            // As Claude Code writes one with a space, to read it as one path.
            word = "@" + (path.contains(where: \.isWhitespace) ? "\"\(path)\"" : path)
        default: return nil
        }
        let rest = (text as NSString).substring(from: NSMaxRange(range))
        let isSpaced = rest.hasPrefix(" ")
        return TextEdit(
            range: range, text: isSpaced ? word : word + " ",
            caret: range.location + (word as NSString).length + 1)
    }

    /// Names that start with what was typed, then names that have it.
    static func commands(_ all: [SlashCommand], _ query: String) -> [Match] {
        let query = query.lowercased()
        let starts = all.filter { $0.name.lowercased().hasPrefix(query) }
        let has =
            query.isEmpty
            ? []
            : all.filter {
                let name = $0.name.lowercased()
                return !name.hasPrefix(query) && name.contains(query)
            }
        return (starts + has).map(Match.command)
    }

    /// Sessions, then files. `session:` typed out asks for sessions alone.
    static func mentions(_ query: String, sessions: [SessionRef], files: FileIndex) -> [Match] {
        if query.hasPrefix("session:") {
            return self.sessions(sessions, String(query.dropFirst("session:".count)), isAsked: true)
                .map(Match.session)
        }
        return self.sessions(sessions, query, isAsked: false).map(Match.session)
            + files.matches(query).map(Match.file)
    }

    /// The most sessions listed.
    private static let most = 4

    /// Open ones before ended ones, which are listed only for something
    /// typed: a branch or a word of the title that starts with it, then one
    /// that has it. When asked for, a branch with its characters in order too.
    private static func sessions(_ all: [SessionRef], _ query: String, isAsked: Bool) -> [SessionRef] {
        let query = query.lowercased()
        var ranked: [(isEnded: Bool, rank: Int, session: SessionRef)] = []
        for session in all where !session.hasEnded || session.isRecent {
            guard session.isNameable else { continue }
            if query.isEmpty {
                if !session.hasEnded || isAsked { ranked.append((session.hasEnded, 0, session)) }
                continue
            }
            let branch = session.branch.lowercased(), title = session.title.lowercased()
            let words = title.split { !$0.isLetter && !$0.isNumber }
            let rank: Int
            if branch.hasPrefix(query) || words.contains(where: { $0.hasPrefix(query) }) {
                rank = 0
            } else if branch.contains(query) || title.contains(query) {
                rank = 1
            } else if isAsked, FileIndex.has(Array(branch.utf8), inOrder: Array(query.utf8)) {
                rank = 2
            } else {
                continue
            }
            ranked.append((session.hasEnded, rank, session))
        }
        // Their own order, within each.
        let order = ranked.enumerated().sorted {
            ($0.element.isEnded ? 1 : 0, $0.element.rank, $0.offset)
                < ($1.element.isEnded ? 1 : 0, $1.element.rank, $1.offset)
        }
        return order.prefix(most).map(\.element.session)
    }
}

/// A worktree's files, ready to be matched at each key.
nonisolated struct FileIndex: Equatable, Sendable {
    private(set) var paths: [String] = []
    private var lowered: [[UInt8]] = []
    private(set) var isTruncated = false

    init() {}

    init(_ files: WorktreeFiles) {
        paths = files.files
        lowered = paths.map { Array($0.lowercased().utf8) }
        isTruncated = files.truncated ?? false
    }

    static let most = 50

    /// File names that start with it, names that have it, paths that have
    /// it, then paths with its characters in order; short ones first.
    func matches(_ query: String) -> [String] {
        let query = Array(query.lowercased().utf8)
        if query.isEmpty { return Array(paths.prefix(Self.most)) }
        var ranked: [(rank: Int, index: Int)] = []
        for (index, path) in lowered.enumerated() {
            let name = path[((path.lastIndex(of: UInt8(ascii: "/")) ?? -1) + 1)...]
            if name.starts(with: query) {
                ranked.append((0, index))
            } else if Self.has(name, query) {
                ranked.append((1, index))
            } else if Self.has(path[...], query) {
                ranked.append((2, index))
            } else if Self.has(path, inOrder: query) {
                ranked.append((3, index))
            }
        }
        return ranked.sorted {
            ($0.rank, lowered[$0.index].count, paths[$0.index])
                < ($1.rank, lowered[$1.index].count, paths[$1.index])
        }
        .prefix(Self.most).map { paths[$0.index] }
    }

    private static func has(_ text: ArraySlice<UInt8>, _ part: [UInt8]) -> Bool {
        guard text.count >= part.count else { return false }
        for start in text.startIndex...(text.endIndex - part.count)
        where text[start] == part[0] && text[start...].starts(with: part) { return true }
        return false
    }

    static func has(_ text: [UInt8], inOrder part: [UInt8]) -> Bool {
        var next = part.startIndex
        for byte in text where next < part.endIndex && byte == part[next] { next += 1 }
        return next == part.endIndex
    }
}

extension SessionRef {
    /// A reference can name its branch whole.
    fileprivate nonisolated var isNameable: Bool {
        branch.wholeMatch(of: /[A-Za-z0-9._\/+-]*[A-Za-z0-9_\/+-]/) != nil
    }
}

/// An `@session:<branch>` in a prompt.
nonisolated struct Reference: Equatable {
    var range: NSRange
    var branch: String

    // At the start, or after a space or `(`.
    private static let pattern = try! NSRegularExpression(
        pattern: #"(?:^|(?<=[\s(]))@session:([A-Za-z0-9._/+-]+)"#)

    /// A command's arguments and a shell command are not words to the agent:
    /// nothing in them is one, nor in code.
    static func find(in text: String) -> [Reference] {
        guard text.firstMatch(of: /^\s*[\/!]/) == nil else { return [] }
        let all = NSRange(location: 0, length: (text as NSString).length)
        let matches = pattern.matches(in: text, range: all)
        guard !matches.isEmpty else { return [] }
        let code = MarkdownMark.find(in: text).filter { $0.kind == .code }
        return matches.compactMap { match in
            guard !code.contains(where: { NSIntersectionRange($0.range, match.range).length > 0 }) else {
                return nil
            }
            var branch = (text as NSString).substring(with: match.range(at: 1))
            var range = match.range
            // The sentence's.
            while branch.hasSuffix(".") {
                branch.removeLast()
                range.length -= 1
            }
            return branch.isEmpty ? nil : Reference(range: range, branch: branch)
        }
    }
}
