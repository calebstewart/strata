import Foundation

/// A pull request on GitHub, as the daemon remembers it.
public nonisolated struct PullRequest: Decodable, Equatable, Sendable {
    var url: String
    var number: Int

    /// Its page, if the address is that of a pull request on github.com and
    /// nothing else.
    var page: URL? {
        guard let match = url.wholeMatch(of: /https:\/\/github\.com\/([\w.\-]+)\/([\w.\-]+)\/pull\/([0-9]+)/.asciiOnlyWordCharacters()),
            Int(match.3) == number,
            ![match.1, match.2].contains(where: { $0.allSatisfy { $0 == "." } })
        else { return nil }
        return URL(string: url)
    }
}

/// What `agent.pullRequest` would send (`agent.pullRequest.draft`).
public nonisolated struct PullRequestDraft: Decodable, Equatable, Sendable {
    /// Its number, with which it and no other is sent.
    var draft: Int
    var branch: String
    var base: String
    /// `owner/name`
    var repo: String
    /// Commits a new one has, or that the push adds to an open one.
    var commits: Int
    nonisolated struct Unseen: Decodable, Equatable, Sendable {
        var commits: Int
        /// The first ones'. Anyone may have written them.
        var subjects: [String]
    }
    /// Those of them that the changes do not show: the checkout's branch has
    /// them, and origin does not.
    var unseen: Unseen
    /// The open pull request that the push updates. It keeps its text.
    var existing: PullRequest?
    var title: String?
    var body: String?
    /// Not by a model: it is the session's title and brief.
    var written: Bool

    var question: String {
        if let existing {
            return "Push \(count(commits, "commit")) to \(branch)'s pull request #\(existing.number)?"
        }
        return "Push \(branch) to origin and open a pull request of \(count(commits, "commit")) into \(base)?"
    }

    /// What goes beside the changes, if anything.
    var warning: String? {
        guard unseen.commits > 0 else { return nil }
        let more = unseen.commits - unseen.subjects.count
        let named = unseen.subjects.map { "“\($0)”" } + (more > 0 ? ["\(more) more"] : [])
        return "Includes \(count(unseen.commits, "commit")) that Changes does not show, which origin's \(base) does not "
            + "have: \(named.joined(separator: ", "))"
    }

    var hint: String { hint(unsent: []) }

    /// `unsent`: what of the user's stays behind.
    func hint(unsent: [String]) -> String {
        let fallback =
            title != nil && !written ? "No text could be written: this is the session's title and brief" : nil
        let last = "press o again to \(existing == nil ? "open it on GitHub" : "push"), Esc to cancel"
        return ([fallback, repo].compactMap(\.self) + unsent + [last]).joined(separator: " · ")
    }
}

public nonisolated struct OpenedPullRequest: Decodable, Equatable, Sendable {
    var url: String
    var number: Int
    var base: String
    var pushed: Int
    /// It was open already.
    var existing: Bool
}

public protocol PullRequestBackend: AnyObject {
    /// Writes one, which changes nothing.
    func draftPullRequest(of agent: String) async throws -> PullRequestDraft
    /// Pushes the branch, and opens the pull request that `draft` showed.
    func sendPullRequest(_ draft: Int, of agent: String) async throws -> OpenedPullRequest
}

private nonisolated struct SendParams: Encodable {
    var id: String
    var draft: Int
}

extension Daemon: PullRequestBackend {
    public func draftPullRequest(of agent: String) async throws -> PullRequestDraft {
        try await call("agent.pullRequest.draft", ["id": agent])
    }
    public func sendPullRequest(_ draft: Int, of agent: String) async throws -> OpenedPullRequest {
        try await call("agent.pullRequest", SendParams(id: agent, draft: draft))
    }
}

extension Reviews {
    /// Sends a draft. `isChanged`: nothing went, as it is out of date.
    func send(_ draft: PullRequestDraft, of agent: String, _ backend: any PullRequestBackend) async -> (
        notice: ReviewNotice, isChanged: Bool
    ) {
        var isChanged = false
        let notice = await occupy(agent, with: .pullRequest) {
            do {
                let done = try await backend.sendPullRequest(draft.draft, of: agent)
                let commits = count(done.pushed, "commit")
                return ReviewNotice(
                    text: done.existing
                        ? "Pushed \(commits) to #\(done.number): \(done.url)"
                        : "Opened \(done.url) from \(draft.branch) into \(done.base) (\(commits) pushed).")
            } catch let error as CallError where error == .disconnected {
                return ReviewNotice(
                    text: "strata stopped before it answered. The pull request may be open: look on GitHub first.",
                    isError: true)
            } catch {
                isChanged = (error as? CallError)?.data?.reason == "changed"
                return ReviewNotice(text: text(of: error), isError: true)
            }
        }
        return (notice, isChanged)
    }
}

/// A pull request in the making, in the window or the inbox: the first `o`
/// writes and shows it, the second sends exactly that
/// (shell/agents/DiffReview.qml).
@Observable
final class PullRequestAsk {
    /// Where it is asked.
    struct Surface {
        /// Whether the work is still what is shown. If not, it returns what
        /// shows the new work, and says so.
        var check: () async throws -> (() -> String)?
        var say: (ReviewNotice?) -> Void
        /// It went, or was refused.
        var onSent: () -> Void
    }

    struct Shown: Equatable {
        var draft: PullRequestDraft
        /// Why it is not the one that was agreed to.
        var note: String?
    }

    static let again = "Something changed since you were asked, so it was written again. Nothing was sent."

    /// Whose branch it is about, while it is written or shown.
    private(set) var agent: String?
    private(set) var shown: Shown?
    /// The second `o` came, and the work is looked at once more.
    private(set) var isChecking = false
    /// Its text does not fit the card, which tells.
    var isLong = false
    /// Counts the pages that Space has turned.
    private(set) var pages = 0
    @ObservationIgnored private(set) var step = 1
    /// Changes with all that makes an answer too old.
    @ObservationIgnored private var ticket = 0
    @ObservationIgnored private var shownAt = ContinuousClock.now
    @ObservationIgnored private let backend: any PullRequestBackend
    private let reviews: Reviews
    @ObservationIgnored private let settling: Duration

    init(backend: any PullRequestBackend, reviews: Reviews, settling: Duration) {
        self.backend = backend
        self.reviews = reviews
        self.settling = settling
    }

    var isOpen: Bool { agent != nil }
    var isWriting: Bool { isOpen && shown == nil }

    /// Closes the card. What is still on its way is dropped.
    func cancel() {
        ticket += 1
        agent = nil
        shown = nil
        isChecking = false
        isLong = false
    }

    /// It is somewhere else on screen now.
    func moved() { shownAt = .now }

    /// Whether there is more text to turn to.
    func page(_ step: Int) -> Bool {
        guard shown != nil, isLong else { return false }
        self.step = step
        pages += 1
        return true
    }

    /// An `o`, pressed anew.
    func press(_ agent: String, on surface: Surface) {
        guard agent == self.agent else { return write(agent, on: surface) }
        guard let shown, !isChecking, shownAt.duration(to: .now) >= settling else { return }
        isChecking = true
        let mine = ticket
        Task {
            do {
                let change = try await surface.check()
                guard mine == ticket else { return }
                if let change {
                    _ = change()
                    return write(agent, on: surface, because: Self.again)
                }
            } catch {
                return fail(error, mine, surface)
            }
            cancel()
            surface.say(nil)
            let closed = ticket
            let sent = await reviews.send(shown.draft, of: agent, backend)
            // Unless something else was done meanwhile.
            if sent.isChanged, closed == ticket { return write(agent, on: surface, because: Self.again) }
            surface.say(sent.notice)
            surface.onSent()
        }
    }

    private func write(_ agent: String, on surface: Surface, because note: String? = nil) {
        cancel()
        self.agent = agent
        surface.say(nil)
        let mine = ticket
        Task {
            do {
                // The new work is on screen already.
                if note == nil, let change = try await surface.check() {
                    guard mine == ticket else { return }
                    let what = change()
                    cancel()
                    return surface.say(
                        ReviewNotice(
                            text: "\(what) Press o again to \(ReviewAction.pullRequest.verb).", isError: true))
                }
                guard mine == ticket else { return }
                let draft = try await backend.draftPullRequest(of: agent)
                guard mine == ticket else { return }
                shown = Shown(draft: draft, note: note)
                shownAt = .now
            } catch {
                fail(error, mine, surface)
            }
        }
    }

    private func fail(_ error: any Error, _ mine: Int, _ surface: Surface) {
        guard mine == ticket else { return }
        cancel()
        surface.say(ReviewNotice(text: text(of: error), isError: true))
    }
}
