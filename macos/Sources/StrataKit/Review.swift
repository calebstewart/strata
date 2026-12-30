import Foundation

/// An agent's work against the commit its worktree was made from
/// (`agent.diff`), and what the daemon can do with it.
public nonisolated struct Diff: Decodable, Equatable, Sendable {
    public nonisolated struct Stat: Decodable, Equatable, Sendable {
        var files: Int
        var insertions: Int
        var deletions: Int
        /// Only `agent.diffStat` has it here.
        var canPullRequest: Bool?

        /// Whether it says the same of the work.
        func isSame(as other: Stat) -> Bool {
            files == other.files && insertions == other.insertions && deletions == other.deletions
        }

        /// `+48 −11 in 3 files`
        var text: String { "+\(insertions) −\(deletions) in \(count(files, "file"))" }
    }

    nonisolated struct File: Decodable, Equatable, Sendable {
        var path: String
        var oldPath: String?
        /// `added`, `deleted`, `modified`, `renamed`, `copied`,
        /// `typeChanged` or `untracked`.
        var status: String
        /// Not committed, or not all of it.
        var uncommitted: Bool?
        var binary: Bool?
        var insertions: Int
        var deletions: Int
        var hunks: [Hunk]?
        /// Lines are missing.
        var truncated: Bool?

        var isNew: Bool { status == "untracked" }

        var letter: String {
            ["added": "A", "deleted": "D", "renamed": "R", "copied": "C", "typeChanged": "T", "untracked": "?"][
                status] ?? "M"
        }
    }

    nonisolated struct Hunk: Decodable, Equatable, Sendable {
        var header: String
        var lines: [Line]
    }

    nonisolated struct Line: Decodable, Equatable, Sendable {
        /// `context`, `added`, `removed`, or `note`: no newline at the end.
        var kind: String
        /// Its number before and after.
        var old: Int?
        var new: Int?
        var text: String
        var spans: [Span]?

        /// Its colours aside.
        func isSame(as other: Line) -> Bool {
            kind == other.kind && old == other.old && new == other.new && text == other.text
        }
    }

    var branch: String
    var base: String
    /// The branch the project's checkout is on, if it is on one.
    var target: String?
    var commits: Int
    /// The commits a discard loses. The daemon sends none when it could not
    /// count them.
    var unmerged: Int?
    nonisolated struct CheckedOut: Decodable, Equatable, Sendable {
        /// None for a commit on no branch.
        var branch: String?
    }
    /// What the worktree is on instead of `branch`: then the files are that
    /// work, and the branch goes unseen.
    var checkedOut: CheckedOut?
    /// The agent's designs, which git ignores.
    var designs: Int?
    /// Commits of `target` that the branch does not have.
    var behind: Int
    var uncommitted: Bool
    var stat: Stat
    var files: [File]
    /// Files past the most the daemon lists.
    var omittedFiles: Int?
    /// `gh` is signed in, and origin is on GitHub.
    var canPullRequest: Bool?
    /// The one last opened from the branch.
    var pullRequest: PullRequest?

    /// The same work, going to the same branch.
    func isSameWork(as other: Diff) -> Bool {
        branch == other.branch && base == other.base && target == other.target && commits == other.commits
            && unmerged == other.unmerged && checkedOut == other.checkedOut && uncommitted == other.uncommitted && stat == other.stat
            && omittedFiles == other.omittedFiles && files.count == other.files.count
            && zip(files, other.files).allSatisfy(Self.isSame)
    }

    private static func isSame(_ a: File, _ b: File) -> Bool {
        let (hunks, others) = (a.hunks ?? [], b.hunks ?? [])
        var (a, b) = (a, b)
        (a.hunks, b.hunks) = (nil, nil)
        return a == b && hunks.count == others.count
            && zip(hunks, others).allSatisfy {
                $0.header == $1.header && $0.lines.count == $1.lines.count
                    && zip($0.lines, $1.lines).allSatisfy { $0.isSame(as: $1) }
            }
    }
}

/// `1 file`, `2 files`
nonisolated func count(_ n: Int, _ one: String, _ many: String? = nil) -> String {
    "\(n) \(n == 1 ? one : many ?? one + "s")"
}

public nonisolated struct Merged: Decodable, Equatable, Sendable {
    var into: String
    var upToDate: Bool?
    var fastForward: Bool?
}

public nonisolated struct Rebased: Decodable, Equatable, Sendable {
    var onto: String
    var upToDate: Bool?
}

public nonisolated struct ClosedSessions: Decodable, Equatable, Sendable {
    var sessions: [ClosedSession]
    /// More than are listed, maybe.
    var total: Int
}

public nonisolated struct Reopened: Decodable, Equatable, Sendable {
    var agent: String
    /// Its worktree and branch are gone.
    var transcriptOnly: Bool?
}

public protocol ReviewBackend: PullRequestBackend, ReviewNoteBackend {
    func diff(of agent: String) async throws -> Diff
    func diffStat(of agent: String) async throws -> Diff.Stat
    func merge(agent: String) async throws -> Merged
    func rebase(agent: String) async throws -> Rebased
    func dismiss(reviewOf agent: String) async throws
    /// Removes its worktree and branch, and the agent.
    func discard(agent: String) async throws
    func closedSessions(of project: Int) async throws -> ClosedSessions
    func reopen(closed agent: String) async throws -> Reopened
}

extension Daemon: ReviewBackend {
    public func diff(of agent: String) async throws -> Diff { try await call("agent.diff", ["id": agent]) }
    public func diffStat(of agent: String) async throws -> Diff.Stat {
        try await call("agent.diffStat", ["id": agent])
    }
    public func merge(agent: String) async throws -> Merged { try await call("agent.merge", ["id": agent]) }
    public func rebase(agent: String) async throws -> Rebased { try await call("agent.rebase", ["id": agent]) }
    public func dismiss(reviewOf agent: String) async throws { try await run("agent.dismiss", ["id": agent]) }
    public func discard(agent: String) async throws { try await run("agent.discard", ["id": agent]) }
    public func closedSessions(of project: Int) async throws -> ClosedSessions {
        try await call("agent.closed.list", ["project": project])
    }
    public func reopen(closed agent: String) async throws -> Reopened {
        try await call("agent.reopen", ["id": agent])
    }
}

/// What can be done with a finished agent's branch.
enum ReviewAction: String {
    case merge, rebase, pullRequest, dismiss, discard

    var key: String {
        switch self {
        case .merge: "m"
        case .rebase: "r"
        case .pullRequest: "o"
        case .dismiss: "z"
        case .discard: "x"
        }
    }

    init?(key: Character) {
        switch key {
        case "m": self = .merge
        case "r": self = .rebase
        case "o": self = .pullRequest
        case "z": self = .dismiss
        case "x": self = .discard
        default: return nil
        }
    }

    var verb: String {
        switch self {
        case .dismiss: "dismiss the review"
        case .pullRequest: "write the pull request"
        default: rawValue
        }
    }
}

/// What came of an action, or why there was none.
struct ReviewNotice: Equatable {
    var text: String
    var isError = false
}

/// The actions on their way, one at a time for an agent, from its window and
/// the inbox alike (shell/agents/Reviews.qml).
@Observable
public final class Reviews {
    private(set) var running: [String: ReviewAction] = [:]
    /// On the lines of the agents' diffs.
    let notes = ReviewNotes()

    public init() {}

    public func update(_ parts: Parts) { notes.update(parts) }

    func isBusy(_ agent: String) -> Bool { running[agent] != nil }

    /// Nothing else is done with the agent's branch during `work`.
    func occupy(_ agent: String, with action: ReviewAction, _ work: () async -> ReviewNotice) async -> ReviewNotice {
        guard running[agent] == nil else { return ReviewNotice(text: "Working…") }
        running[agent] = action
        defer { running[agent] = nil }
        return await work()
    }

    /// Does it, and says what happened. A pull request is sent with
    /// [`send`], which takes what was shown.
    func run(_ action: ReviewAction, on agent: String, branch: String, _ backend: any ReviewBackend) async
        -> ReviewNotice
    {
        await occupy(agent, with: action) { await perform(action, on: agent, branch: branch, backend) }
    }

    private func perform(_ action: ReviewAction, on agent: String, branch: String, _ backend: any ReviewBackend) async
        -> ReviewNotice
    {
        do {
            switch action {
            case .merge:
                let done = try await backend.merge(agent: agent)
                return ReviewNotice(
                    text: done.upToDate == true
                        ? "\(done.into) has everything on \(branch) already."
                        : "Merged \(branch) into \(done.into)" + (done.fastForward == true ? " (fast-forward)." : "."))
            case .rebase:
                let done = try await backend.rebase(agent: agent)
                return ReviewNotice(
                    text: done.upToDate == true
                        ? "\(branch) is on \(done.onto) already." : "Rebased \(branch) onto \(done.onto).")
            case .pullRequest:
                return ReviewNotice(text: "The pull request was not shown.", isError: true)
            case .dismiss:
                try await backend.dismiss(reviewOf: agent)
                return ReviewNotice(text: "Review closed. \(branch) and its worktree stay.")
            case .discard:
                try await backend.discard(agent: agent)
                return ReviewNotice(text: "Discarded \(branch) and its worktree.")
            }
        } catch {
            return ReviewNotice(text: text(of: error), isError: true)
        }
    }
}

// MARK: What would be lost

/// What discarding an agent's work loses, from the daemon's own figures.
nonisolated enum Losses: Equatable, Sendable {
    case work(Diff)
    /// A closed session whose worktree cannot be looked into.
    case closed(ClosedSession)
    case unknown(String)

    /// Whether what was agreed to lose is still all that is lost.
    func isSame(as other: Losses) -> Bool {
        switch (self, other) {
        case (.work(let a), .work(let b)): a.isSameWork(as: b) && a.designs == b.designs
        case (.closed(let a), .closed(let b)): a == b
        // Neither said what it is.
        case (.unknown, .unknown): true
        default: false
        }
    }

    private var target: String {
        if case .work(let diff) = self { diff.target ?? "the checkout's branch" } else { "the checkout's branch" }
    }

    /// One line each; `nil` when it is not known.
    var lines: [String]? {
        switch self {
        case .unknown: return nil
        case .closed(let session):
            guard session.left == "branch" else { return [] }
            guard let unmerged = session.unmerged else { return nil }
            return unmerged > 0 ? ["\(count(unmerged, "commit")) not merged into \(target)"] : []
        case .work(let diff):
            var lines: [String] = []
            let added = diff.files.count(where: \.isNew)
            let changed = diff.files.count { $0.uncommitted == true && !$0.isNew }
            let omitted = diff.omittedFiles ?? 0
            if changed > 0 {
                lines.append(count(changed, "file with uncommitted changes", "files with uncommitted changes"))
            }
            if added > 0 {
                lines.append(count(added, "new file never committed", "new files never committed"))
            }
            if omitted > 0 { lines.append(count(omitted, "more changed file")) }
            // Such as one that takes back what was committed.
            if diff.uncommitted, changed + added + omitted == 0 { lines.append("uncommitted changes") }
            if let unmerged = diff.unmerged {
                if unmerged > 0 { lines.append("\(count(unmerged, "commit")) not merged into \(target)") }
            } else {
                lines.append("commits, if there are any: strata could not count them")
            }
            if let designs = diff.designs, designs > 0 { lines.append("\(count(designs, "design")) in .strata/") }
            return lines
        }
    }

    /// The branch that goes is not what the changes show.
    private var elsewhere: String? {
        guard case .work(let diff) = self, let at = diff.checkedOut else { return nil }
        guard let other = at.branch else { return "Its worktree is on no branch." }
        return "Its worktree is on the branch \(other), which stays with its commits."
    }

    /// What no figure of the daemon's counts.
    private static let ignored = "Files git ignores go with the worktree too."

    /// For a card, a line for each.
    var text: String {
        if case .unknown(let why) = self {
            return "strata could not find out what would be lost (\(why)). Whatever is in the worktree and on "
                + "the branch is lost for good."
        }
        if case .closed(let session) = self, session.left == "transcriptOnly" {
            return "Its worktree and branch are gone already. It goes from this list, and can't be reopened."
        }
        guard let lines else {
            return "strata could not count its commits. Whatever is on the branch is lost for good."
        }
        guard lines.isEmpty else {
            let lost = "Lost for good:\n" + lines.map { "• " + $0 }.joined(separator: "\n")
            guard case .work = self else { return lost }
            return [elsewhere, lost, Self.ignored].compactMap(\.self).joined(separator: "\n\n")
        }
        if case .closed = self { return "Its worktree is gone already, and every commit is in \(target)." }
        return [elsewhere, safe, Self.ignored].compactMap(\.self).joined(separator: " ")
    }

    private var safe: String {
        "Nothing is uncommitted, and every commit is in \(target) or on another branch."
    }

    /// What a second `x` does.
    func question(_ branch: String) -> String {
        let what = "Press x again to discard \(branch) and its worktree"
        if case .unknown(let why) = self {
            return "strata could not find out what would be lost (\(why)). \(what), with whatever is in them."
        }
        guard let lines else { return "\(what). \(text)" }
        let lost = lines.isEmpty ? safe : "Lost for good: \(lines.joined(separator: ", "))."
        return [what + ".", elsewhere, lost, Self.ignored].compactMap(\.self).joined(separator: " ")
    }

    /// Reads them now. The daemon runs git in the worktree, which can take a
    /// while, or for good.
    @MainActor static func read(
        _ agent: String, closedIn project: Int? = nil, _ backend: any ReviewBackend,
        most: Duration = .seconds(10)
    ) async -> Losses {
        await withCheckedContinuation { continuation in
            var isOver = false
            func finish(_ losses: Losses) {
                guard !isOver else { return }
                isOver = true
                continuation.resume(returning: losses)
            }
            Task {
                do {
                    finish(.work(try await backend.diff(of: agent)))
                } catch {
                    let why = StrataKit.text(of: error)
                    guard let project else { return finish(.unknown(why)) }
                    // Without its worktree, the list knows what is left.
                    let row = try? await backend.closedSessions(of: project).sessions.first { $0.agent == agent }
                    finish(row.flatMap { $0.left == "worktree" ? nil : .closed($0) } ?? .unknown(why))
                }
            }
            Task {
                try? await Task.sleep(for: most)
                finish(.unknown("no answer after \(most.components.seconds) seconds"))
            }
        }
    }
}
