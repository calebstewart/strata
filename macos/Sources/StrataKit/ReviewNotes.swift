import Foundation
import Observation

/// A note on lines of an agent's diff that was not sent yet: `ReviewNote` in
/// docs/protocol.md. The path and the lines are as the diff had them.
public nonisolated struct ReviewNote: Decodable, Equatable, Sendable, Identifiable {
    public var id: Int
    var path: String
    /// The first of its lines, each cut to `mostText`.
    var lines: [Diff.Line]
    /// How many more there are.
    var more: Int
    /// The first and last new number, unless all of them were removed.
    var new: [Int]?
    /// The first and last old number of the removed ones, if there are any.
    var removed: [Int]?
    /// `lines 19–20 (old 19)`
    var location: String
    var note: String

    /// What the daemon keeps and takes at most.
    static let mostLines = 20
    static let mostText = 200
    static let mostLinesIn = 10_000
    static let mostNote = 4096

    /// A line's text as a note keeps it.
    static func cut(_ text: String) -> String {
        guard text.utf8.count > mostText else { return text }
        return String(String.UnicodeScalarView(text.unicodeScalars.prefix(mostText)))
    }
}

/// What `review.note.add` takes.
public nonisolated struct ReviewNoteInput: Encodable, Equatable, Sendable {
    nonisolated struct Line: Encodable, Equatable, Sendable {
        var kind: String
        var old: Int?
        var new: Int?
        var text: String
    }

    var path: String
    var lines: [Line]
    var note: String

    /// The daemon keeps the start of the first lines and counts the rest, so
    /// no more of them goes: a request can only be so long.
    init(path: String, lines: [Diff.Line], note: String) {
        self.path = path
        self.note = note
        self.lines = lines.enumerated().map { index, line in
            Line(
                kind: line.kind, old: line.old, new: line.new,
                text: index < ReviewNote.mostLines ? ReviewNote.cut(line.text) : "")
        }
    }
}

public protocol ReviewNoteBackend: AnyObject {
    func add(reviewNote: ReviewNoteInput, to agent: String) async throws -> ReviewNote
    func update(reviewNote: Int, of agent: String, to text: String) async throws
    func remove(reviewNote: Int, of agent: String) async throws
    /// All that were not sent.
    func clearReviewNotes(of agent: String) async throws
}

extension Daemon: ReviewNoteBackend {
    private nonisolated struct AddReviewNote: Encodable {
        var agent: String
        var note: ReviewNoteInput
    }

    private nonisolated struct Change: Encodable {
        var agent: String
        var id: Int
        var note: String?
    }

    public func add(reviewNote: ReviewNoteInput, to agent: String) async throws -> ReviewNote {
        try await call("review.note.add", AddReviewNote(agent: agent, note: reviewNote))
    }

    public func update(reviewNote: Int, of agent: String, to text: String) async throws {
        try await run("review.note.update", Change(agent: agent, id: reviewNote, note: text))
    }

    public func remove(reviewNote: Int, of agent: String) async throws {
        try await run("review.note.remove", Change(agent: agent, id: reviewNote))
    }

    public func clearReviewNotes(of agent: String) async throws {
        try await run("review.note.clear", ["agent": agent])
    }
}

/// What does not reach the agent by itself.
struct UnsentNotes: Equatable {
    var notes: [ReviewNote] = []
    /// One is being written, and is not saved.
    var isWriting = false

    var isEmpty: Bool { notes.isEmpty && !isWriting }

    private var parts: [String] {
        [
            notes.isEmpty ? nil : "\(count(notes.count, "review note")) not sent",
            isWriting ? "1 being written" : nil,
        ].compactMap(\.self)
    }

    /// Before the agent's work is merged, rebased or put aside.
    func question(_ action: ReviewAction, canSend: Bool) -> String {
        let what = notes.isEmpty ? "The note you are writing is not saved" : parts.joined(separator: ", ")
        return "\(what). Press \(action.key) again to \(action.verb) anyway"
            + (canSend && !notes.isEmpty ? ", or s to send them." : ".")
    }

    /// Beside what is asked, which does not wait for them.
    var hints: [String] { notes.isEmpty && isWriting ? ["the note you are writing is not saved"] : parts }

    /// What goes with the agent, if anything.
    var loss: String? {
        let what = [
            notes.isEmpty ? nil : count(notes.count, "unsent review note"),
            isWriting ? "the note you are writing" : nil,
        ].compactMap(\.self)
        return what.isEmpty ? nil : "Lost too: \(what.joined(separator: " and "))."
    }
}

/// What a second press agrees to.
struct NotesAsk {
    var action: ReviewAction
    var unsent: UnsentNotes
    var at = ContinuousClock.now

    var key: ReviewModel.Key { .letter(Character(action.key)) }
}

/// The unsent notes of every agent, and what is being written.
@Observable
final class ReviewNotes {
    enum Writing { case words, saving }

    private(set) var all: [String: [ReviewNote]] = [:]
    private(set) var writing: [String: Writing] = [:]
    /// What was being written on a session that went, for when it is back.
    @ObservationIgnored private var kept: [String: DiffDraft] = [:]
    /// Told when the notes of its agent change.
    @ObservationIgnored var onChange: [String: () -> Void] = [:]

    func update(_ parts: Parts) {
        guard let new = parts.reviewNotes, new != all else { return }
        let changed = Set(all.keys).union(new.keys).filter { all[$0] != new[$0] }
        all = new
        for agent in changed { onChange[agent]?() }
    }

    func of(_ agent: String) -> [ReviewNote] { all[agent] ?? [] }

    func unsent(of agent: String) -> UnsentNotes {
        UnsentNotes(notes: of(agent), isWriting: writing[agent] != nil)
    }

    func set(writing new: Writing?, for agent: String) {
        if writing[agent] != new { writing[agent] = new }
    }

    func keep(_ draft: DiffDraft, of agent: String) { kept[agent] = draft }
    func takeKept(of agent: String) -> DiffDraft? { kept.removeValue(forKey: agent) }
}

// MARK: Above the reply box

extension NoteGroup.Row {
    init(_ note: ReviewNote) {
        id = note.id
        func span(_ range: [Int]) -> String {
            guard let first = range.first, let last = range.last else { return "" }
            return first == last ? "\(first)" : "\(first)–\(last)"
        }
        let place = note.new.map(span) ?? note.removed.map { "−" + span($0) } ?? ""
        let text = note.lines.first?.text.trimmingCharacters(in: .whitespaces) ?? ""
        lead = PlainLine.shown((note.path as NSString).lastPathComponent + (place.isEmpty ? "" : ":\(place)"))
        quoted = text.isEmpty ? "" : "“\(PlainLine.shown(text))”"
        self.note = PlainLine.shown(note.note)
    }
}

extension AgentModel {
    /// The notes on lines of the agent's diff. Only a prompt takes them: what
    /// answers a plan or a question does not.
    func reviewGroup(of agent: Agent, _ id: String) -> NoteGroup? {
        let notes = reviews.notes.of(id)
        guard !notes.isEmpty else { return nil }
        let tab = selected
        let goes = asked == nil
        return NoteGroup(
            id: "review",
            title: "◧ \(count(notes.count, "review note"))"
                + (agent.branch.map { " on \(PlainLine.shown($0))" } ?? "")
                + (goes ? "" : " · for your next prompt, not with this answer"),
            rows: notes.map(NoteGroup.Row.init), goes: goes,
            onRemove: { [weak self] note in
                self?.attempt(on: tab) { try await $0.remove(reviewNote: note, of: id) }
            },
            onClear: { [weak self] in self?.attempt(on: tab) { try await $0.clearReviewNotes(of: id) } })
    }

    /// One on the diff is being written, and does not go.
    var isWritingReview: Bool { agent?.id.map { reviews.notes.writing[$0] != nil } ?? false }

    /// The changes, with the keyboard in the note that is being written.
    func showReviewDraft() {
        showChanges(true)
        review?.notes.showDraft()
    }

    /// The notes can go as a prompt of their own.
    func canSendNotes(of id: String) -> Bool {
        guard selected == .agent(id), let agent, agent.isHosted, !isReadOnly else { return false }
        // It waits for the user, and it is not known yet whether for an answer.
        if agent.needsYou, !knowsRequests(of: id) { return false }
        return asked?.kind != .question && reviews.notes.writing[id] != .saving && !reviews.notes.of(id).isEmpty
    }
}

// MARK: In the conversation

extension Item {
    nonisolated var hasNotes: Bool { designNotes != nil || reviewNotes != nil }

    /// The notes on lines that a prompt carried.
    nonisolated struct SentReviewNotes: Decodable, Equatable, Sendable {
        nonisolated struct Line: Decodable, Equatable, Sendable {
            var kind: String
            var text: String

            var shown: String {
                (kind == "added" ? "+ " : kind == "removed" ? "− " : "  ") + PlainLine.shown(text)
            }
        }

        nonisolated struct Note: Decodable, Equatable, Sendable {
            var path: String
            var location: String
            var lines: [Line]
            var more: Int?
            var note: String

            /// Lines on its card. The rest are counted.
            static let most = 3

            var place: String { PlainLine.shown("\(path) · \(location)") }
            var hidden: Int { max(0, lines.count - Self.most) + (more ?? 0) }
        }

        var branch: String
        var notes: [Note]

        var heading: String {
            "◧ \(count(notes.count, "review note"))" + (branch.isEmpty ? "" : " on \(PlainLine.shown(branch))")
        }

        /// As text, for the copy button.
        var copied: [String] {
            [heading]
                + notes.map { note in
                    ([note.place] + note.lines.map(\.shown) + (note.more ?? 0 > 0 ? ["+\(note.more ?? 0) more"] : [])
                        + [PlainLine.shown(note.note)]).joined(separator: "\n")
                }
        }
    }
}
