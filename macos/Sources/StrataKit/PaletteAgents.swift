import Foundation

/// The palette's rows about agents, and its search of what was said in them
/// (shell/palette/entries.js and conversations.js).

/// A session the palette goes to.
public nonisolated struct Session: Equatable, Sendable {
    public enum Tone: Sendable { case attention, accent, ok, error, quiet }

    var id: String
    var project: Int
    /// It has a tab in its project's agent window. One in a terminal has none.
    var isHosted: Bool
    var tone: Tone
}

/// A session that was closed, and can be reopened.
public nonisolated struct ClosedSession: Decodable, Equatable, Sendable {
    var agent: String
    var projectName: String?
    var title: String
    var branch: String?
    /// `worktree`, `branch` (without its worktree) or `transcriptOnly`.
    var left: String?
    var createdAt: Double?
    var closedAt: Double?
    var commits: Int?
    /// Commits the checkout's branch does not have.
    var unmerged: Int?
    var uncommitted: Bool?
}

/// A session found by what was said in it, or the last ones active.
public nonisolated struct Hit: Decodable, Equatable, Sendable {
    /// `session`, or `idea`, a parked one.
    var kind: String
    var agent: String?
    var idea: Int?
    var project: Int?
    var projectName: String?
    var title: String?
    /// Where the words were found.
    var matched: String?
    var excerpt: String?
    /// Where the words are in the excerpt: start and length, in UTF-16.
    var marks: [[Int]]?
    /// When it was last active.
    var at: Double
    /// `open`, `closed`, or `gone`: discarded, or handed off.
    var state: String?
}

/// The project a search is limited to, and whether it is.
struct SearchScope: Equatable {
    var id: Int?
    var name = ""
    var isAll = true

    /// Home has no sessions of its own.
    init(_ project: Project?) {
        guard let project, !project.home else { return }
        id = project.id
        name = project.name
        isAll = false
    }

    var project: Int? { isAll ? nil : id }
    var label: String { isAll ? "all" : name }
    /// What Tab switches to.
    var next: String? { id.map { _ in isAll ? "Tab \(name)" : "Tab all projects" } }

    mutating func toggle() {
        if id != nil { isAll.toggle() }
    }

    func nothing(for query: String) -> String {
        if query.isEmpty { return "No sessions yet" }
        return isAll
            ? "No session said that" : "No session in \(name) said that. Tab searches all projects."
    }
}

/// A new agent being written: its prompt, and the name of its branch.
struct NewAgent: Equatable {
    enum Field { case prompt, name }

    /// Another one's answer is not this one's.
    let id = UUID()
    let project: Project
    var field = Field.prompt
    var prompt = ""
    /// `nil` until it is changed: the daemon then makes it from the prompt.
    var name: String?
    var isStarting = false

    init(in project: Project) { self.project = project }

    var branch: String { name ?? Self.slug(prompt) }

    /// What the palette's field holds.
    var text: String {
        get { field == .prompt ? prompt : branch }
        set {
            if field == .prompt { return prompt = newValue }
            let typed = newValue.trimmingCharacters(in: .whitespaces)
            name = typed.isEmpty || typed == Self.slug(prompt) ? nil : typed
        }
    }

    /// The name the daemon makes of a prompt (worktree.rs `slug`), to show.
    /// It adds a number to one that is taken.
    static func slug(_ prompt: String) -> String {
        let line =
            prompt.split(whereSeparator: \.isNewline)
            .first { !$0.trimmingCharacters(in: .whitespaces).isEmpty } ?? ""
        var out = ""
        for part in line.split(whereSeparator: { !($0.isASCII && ($0.isLetter || $0.isNumber)) }) {
            let word = part.lowercased()
            if out.count + word.count + (out.isEmpty ? 0 : 1) > 32 {
                if out.isEmpty { out = String(word.prefix(32)) }
                break
            }
            out += (out.isEmpty ? "" : "-") + word
        }
        return out.isEmpty ? "agent" : out
    }
}

extension Daemon {
    private nonisolated struct Closed: Decodable, Sendable { var sessions: [ClosedSession] }
    private nonisolated struct Hits: Decodable, Sendable { var hits: [Hit] }
    private nonisolated struct Reopened: Decodable, Sendable { var project: Int? }
    private nonisolated struct Spawned: Decodable, Sendable { var agent: String }
    private nonisolated struct None: Encodable {}

    private nonisolated struct Search: Encodable {
        var query: String
        var project: Int?
        var limit = 50
    }

    private nonisolated struct Spawn: Encodable {
        var cwd: String
        var prompt: String
        var name: String?
    }

    public func closedSessions() async throws -> [ClosedSession] {
        try await call("agent.closed.list", None(), returning: Closed.self).sessions
    }

    public func conversations(_ query: String, in project: Int?) async throws -> [Hit] {
        try await call(
            "agent.history.search", Search(query: query, project: project), returning: Hits.self
        ).hits
    }

    public func reopen(agent: String) async throws -> Int? {
        try await call("agent.reopen", ["id": agent], returning: Reopened.self).project
    }

    public func spawn(in directory: String, prompt: String, name: String?) async throws -> String {
        try await call(
            "agent.spawn", Spawn(cwd: directory, prompt: prompt, name: name), returning: Spawned.self
        ).agent
    }
}

extension Entry {
    /// "Go to" every session, those that wait for the user first. One in no
    /// project has nowhere to go to, and intake conversations have rows of
    /// their own.
    static func sessions(_ agents: [Agent]) -> [Entry] {
        let listed = agents.filter { !($0.intake ?? false) }
        return (listed.filter(\.needsYou) + listed.filter { !$0.needsYou }).compactMap { agent in
            guard let id = agent.id, let project = agent.projectId else { return nil }
            let state =
                agent.needsYou ? "needs you" : agent.state.replacing("_", with: " ", maxReplacements: 1)
            let name = [agent.title, agent.name, agent.projectName].lazy.compactMap(\.self)
                .first { !$0.isEmpty } ?? "agent"
            let session = Session(
                id: id, project: project, isHosted: agent.isHosted, tone: tone(of: agent))
            return Entry(
                .session(session), "Go to \(name)",
                extra: join(
                    [agent.name, agent.projectName, agent.detail, state, "session agent tab switch"], " "),
                hint: join([agent.projectName, state], " · "))
        }
    }

    static func tone(of agent: Agent) -> Session.Tone {
        if agent.needsYou { return .attention }
        return switch agent.state {
        case "running": .accent
        case "done": .ok
        case "failed": .error
        default: .quiet
        }
    }

    /// Home has no repository to make a worktree of.
    static func newAgents(_ projects: [Project]) -> [Entry] {
        let projects = projects.filter { !$0.home }
        return (projects.filter(\.active) + projects.filter { !$0.active }).map {
            Entry(
                .newAgent($0), "New agent in \($0.name)", extra: "spawn start claude \($0.path)",
                hint: "agent")
        }
    }

    /// Each project's own tab.
    static func intakes(_ projects: [Project]) -> [Entry] {
        let projects = projects.filter { !$0.home }
        return (projects.filter(\.active) + projects.filter { !$0.active }).map {
            Entry(
                .intake($0), "Project intake in \($0.name)",
                extra: "intake orchestrator propose idea plan \($0.path)", hint: "agent")
        }
    }

    init(_ closed: ClosedSession) {
        self.init(
            .reopen(closed),
            "Reopen \(closed.title)" + (closed.left == "transcriptOnly" ? " (transcript only)" : ""),
            extra: Self.join(
                [closed.branch, closed.projectName, "closed session resume restore history"], " "),
            hint: Self.join([closed.projectName, "closed"], " · "))
    }

    static let conversations = Entry(
        .conversations, "Search conversations…",
        extra: "search conversations history sessions transcripts said find past ideas", hint: "agents")

    /// `isAll`: found in every project.
    init(_ hit: Hit, tone: Session.Tone?, isAll: Bool, now: Date) {
        let title = hit.title ?? ""
        self.init(
            .hit(hit, tone), title.isEmpty ? "(untitled)" : title, extra: "",
            hint: Self.join(
                [
                    isAll ? hit.projectName : nil, hit.matched == "recent" ? nil : hit.matched,
                    Self.age(hit.at, now: now),
                ], " · "))
    }

    static func age(_ at: Double, now: Date) -> String {
        let seconds = Int(max(0, now.timeIntervalSince1970 - at / 1000))
        return switch seconds {
        case ..<60: "just now"
        case ..<3600: "\(seconds / 60) min"
        case ..<86400: "\(seconds / 3600) h"
        default: "\(seconds / 86400) d"
        }
    }

    private static func join(_ parts: [String?], _ separator: String) -> String {
        parts.compactMap(\.self).filter { !$0.isEmpty }.joined(separator: separator)
    }
}

extension Hit {
    /// The characters of the title, as Unicode scalars, that the query's
    /// words are at.
    static func positions(of query: String, in title: String) -> Set<Int> {
        let fold = { (text: String) in text.unicodeScalars.map(\.properties.lowercaseMapping) }
        let title = fold(title)
        // Split about as the daemon does.
        let words = query.unicodeScalars.split {
            $0.properties.isWhitespace || $0.isASCII && !$0.properties.isAlphabetic && $0.properties.numericType == nil
        }
        var found: Set<Int> = []
        for word in words.map({ fold(String($0)) }) where word.count <= title.count {
            for at in 0...(title.count - word.count) where title[at...].starts(with: word) {
                found.formUnion(at..<(at + word.count))
            }
        }
        return found
    }

    /// The excerpt in pieces, and whether each is one of the words.
    var pieces: [(text: String, isMarked: Bool)] {
        let text = (excerpt ?? "") as NSString
        var pieces: [(String, Bool)] = []
        var at = 0
        for mark in (marks ?? []).filter({ $0.count == 2 }).sorted(by: { $0[0] < $1[0] }) {
            guard mark[0] >= at, mark[1] > 0, mark[1] <= text.length - mark[0] else { continue }
            pieces.append((text.substring(with: NSRange(location: at, length: mark[0] - at)), false))
            pieces.append((text.substring(with: NSRange(location: mark[0], length: mark[1])), true))
            at = mark[0] + mark[1]
        }
        pieces.append((text.substring(from: at), false))
        return pieces.filter { !$0.0.isEmpty }
    }
}
