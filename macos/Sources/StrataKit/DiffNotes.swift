import AppKit
import SwiftUI

/// A note that is being written, or a saved one that is being edited. It
/// keeps the lines as they were when it was begun.
struct DiffDraft {
    /// The editor it is in.
    let card = UUID()
    var path: String
    var lines: [Diff.Line]
    /// Where they were seen last, if they were.
    var pin: DiffNotes.Pin?
    /// The saved note.
    var id: Int?
    /// What was saved.
    var original = ""
    var text = ""
    /// Saving it was cut off, and it may have been saved: what was sent, and
    /// the notes there were.
    var tried: (text: String, before: Set<Int>)?

    var said: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// Closing the editor would lose something.
    var hasWords: Bool { id == nil ? !said.isEmpty : text != original }

    /// `lines 19–24`
    var location: String {
        func number(_ line: Diff.Line?) -> String { (line?.new ?? line?.old).map(String.init) ?? "" }
        let (first, last) = (number(lines.first), number(lines.last))
        if lines.count == 1 { return "line \(first)" }
        // A removed line and the one in its place have the same.
        return first == last ? "lines \(first)" : "lines \(first)–\(last)"
    }
}

/// The notes on the lines of an agent's diff, in its Changes: the line
/// cursor, the editor, and where each note is in the diff as it is now
/// (shell/agents/DiffReview.qml).
@Observable
final class DiffNotes {
    /// Lines, in the state of the diff they were seen in.
    struct Pin {
        var lines: DiffLines
        var range: ClosedRange<Int>
    }

    /// Lines of the diff as it is now.
    struct Place: Equatable {
        var file: ReviewModel.FileID
        var range: ClosedRange<Int>
    }

    static let keepsDraft = "Save or cancel the note you are writing first."

    let agent: String
    private(set) var draft: DiffDraft?
    private(set) var isSaving = false
    /// Why it was not saved, or what became of the note it was.
    private(set) var problem: String?
    /// The diff has the keys, not the files.
    private(set) var isInDiff = false
    /// A line of the selected file, and where a range began.
    private(set) var cursor: Int?
    private(set) var anchor: Int?
    /// Where the notes are that are still in the diff.
    private(set) var places: [Int: Place] = [:]
    /// Where the lines of the draft are.
    private(set) var draftPlace: Place?

    /// Sends the notes on their own.
    @ObservationIgnored var onSend: () -> Void = {}
    @ObservationIgnored var canSend: () -> Bool = { false }
    /// How many notes on a design would go too.
    @ObservationIgnored var designNotes: () -> Int = { 0 }
    /// The next thing sent takes them: it is no answer to a plan or question.
    @ObservationIgnored var goNext: () -> Bool = { true }
    @ObservationIgnored weak var review: ReviewModel?

    let store: ReviewNotes
    @ObservationIgnored private let backend: any ReviewNoteBackend
    @ObservationIgnored private let theme: Theme
    @ObservationIgnored private let list: DiffList
    @ObservationIgnored private var pins: [Int: Pin] = [:]
    /// Of the diff as it is now, by the file's place in it.
    @ObservationIgnored private var lines: [Int: DiffLines] = [:]
    /// `]` (1) or `[` (-1) was pressed, and waits for its `n`.
    @ObservationIgnored private var bracket: Int?
    /// The note the last jump went to, and where it left the cursor.
    @ObservationIgnored private var jumped: (id: Int, file: ReviewModel.FileID?, cursor: Int?)?

    init(agent: String, store: ReviewNotes, backend: any ReviewNoteBackend, list: DiffList, theme: Theme) {
        self.agent = agent
        self.store = store
        self.backend = backend
        self.list = list
        self.theme = theme
        list.onClick = { [weak self] in self?.click($0) }
        store.onChange[agent] = { [weak self] in self?.follow() }
        draft = store.takeKept(of: agent)
        tell()
    }

    /// Unsent, oldest first. Their numbers are their places here.
    var notes: [ReviewNote] { store.of(agent) }
    var unsent: UnsentNotes { store.unsent(of: agent) }

    /// Notes go with a prompt, which a session in a terminal does not take.
    var isNotable: Bool { review?.info.isHosted ?? false }

    func number(of id: Int?) -> Int? { notes.firstIndex { $0.id == id }.map { $0 + 1 } }

    /// The notes of a file, for its row.
    func count(in file: ReviewModel.FileID) -> Int {
        notes.count { places[$0.id].map { $0.file == file } ?? ($0.path == file.path && file.nth == 0) }
    }

    /// The range under the cursor.
    var range: ClosedRange<Int>? {
        guard let cursor else { return nil }
        return min(anchor ?? cursor, cursor)...max(anchor ?? cursor, cursor)
    }

    /// The editor is in what is shown: in its file, or above whichever is
    /// selected when that is not in the diff any more.
    var isWritingHere: Bool {
        // Until the changes are read there is nothing for it to be in.
        guard draft != nil, let review, review.diff != nil else { return false }
        return draftPlace.map { $0.file == review.selected } ?? isShownAbove(draft?.path)
    }

    /// Its lines are gone: it is above its file, or above every file when
    /// that is gone too.
    private func isShownAbove(_ path: String?) -> Bool {
        guard let review else { return false }
        return review.selected?.path == path || !review.files.contains { $0.path == path }
    }

    // MARK: From the daemon

    /// There is another diff, whose files are `review`'s. The cursor stays
    /// on its lines.
    func moved(from old: DiffLines?, isOther: Bool) {
        lines = [:]
        place()
        if isOther { return reset() }
        guard let old, let now = shown, old !== now else { return }
        let before = range
        let isDown = anchor.map { $0 <= cursor ?? 0 } ?? true
        anchor = nil
        if let before, let range = old.follow(before, to: now) {
            cursor = isDown ? range.upperBound : range.lowerBound
            if range.count > 1 { anchor = isDown ? range.lowerBound : range.upperBound }
        } else if let cursor {
            // Else the one that took its place.
            self.cursor = old.follow(cursor...cursor, to: now)?.lowerBound ?? now.last(upTo: cursor)
        }
        if cursor == nil { cursor = now.lines.isEmpty ? nil : 0 }
    }

    /// Another file is selected.
    func reset() {
        (anchor, jumped) = (nil, nil)
        cursor = shown?.lines.isEmpty == false ? 0 : nil
        if cursor == nil { isInDiff = false }
    }

    /// The lines of the selected file.
    var shown: DiffLines? { review?.index.flatMap(lines(at:)) }

    private func lines(at index: Int) -> DiffLines? {
        if let known = lines[index] { return known }
        guard let files = review?.diff?.files, files.indices.contains(index) else { return nil }
        let made = DiffLines(files[index])
        lines[index] = made
        return made
    }

    /// Finds the notes, and the draft, in the diff as it is now. One that
    /// was seen before is where its lines went. If they went away, it stays
    /// away until they are back, whatever else says the same.
    private func place() {
        let notes = notes
        pins = pins.filter { id, _ in notes.contains { $0.id == id } }
        var places: [Int: Place] = [:]
        for note in notes {
            guard let (place, pin) = find(note.path, note.lines, more: note.more, pins[note.id]) else { continue }
            places[note.id] = place
            pins[note.id] = pin
        }
        if places != self.places { self.places = places }
        let found = draft.flatMap { find($0.path, $0.lines, more: 0, $0.pin) }
        if let found { draft?.pin = found.1 }
        if draftPlace != found?.0 { draftPlace = found?.0 }
    }

    private func find(_ path: String, _ want: [Diff.Line], more: Int, _ pin: Pin?) -> (Place, Pin)? {
        guard let review else { return nil }
        for (index, file) in review.files.enumerated() where file.path == path {
            guard let lines = lines(at: index) else { continue }
            let range = pin.map { $0.lines.follow($0.range, to: lines) } ?? lines.find(want, more: more)
            if let range { return (Place(file: file, range: range), Pin(lines: lines, range: range)) }
        }
        return nil
    }

    /// The unsent notes changed.
    private func follow() {
        if let tried = draft?.tried,
            let saved = notes.first(where: {
                !tried.before.contains($0.id) && $0.path == draft?.path && $0.note == tried.text
            })
        {
            // It was saved after all, before the daemon went.
            pins[saved.id] = draft?.pin
            if draft?.said == tried.text {
                close()
            } else if var changed = draft {
                (changed.id, changed.original, changed.tried) = (saved.id, saved.note, nil)
                (draft, problem) = (changed, nil)
            }
        }
        lose()
        place()
        review?.notesChanged()
        redraw()
    }

    /// The saved note in the editor was sent, or removed elsewhere.
    private func lose() {
        guard let id = draft?.id, !isSaving, !notes.contains(where: { $0.id == id }) else { return }
        guard draft?.hasWords == true else { return close() }
        draft?.id = nil
        problem = "That note was sent or removed. What you wrote will be a new one."
        tell()
    }

    // MARK: Drawing

    func redraw() { review?.draw(fromTop: false) }

    /// The file's rows, with the notes and the editor under their last lines,
    /// or above them all.
    func rows(over file: [DiffRow]) -> [DiffRow] {
        let selected = review?.selected
        let isEditing = isWritingHere
        var under: [Int: [DiffRow]] = [:]
        var above: [DiffRow] = []
        for (index, note) in notes.enumerated() where note.id != draft?.id || !isEditing {
            let place = places[note.id]
            let row = DiffRow.note(.init(note: note, number: index + 1, isGone: place == nil))
            if let place {
                if place.file == selected { under[place.range.upperBound, default: []].append(row) }
            } else if isShownAbove(note.path) {
                if above.isEmpty { above.append(.heading("No longer in the diff (still sent as written):")) }
                above.append(row)
            }
        }
        if isEditing {
            if let place = draftPlace {
                under[place.range.upperBound, default: []].append(.editor)
            } else {
                above.insert(.editor, at: min(1, above.count))
            }
        }
        guard !under.isEmpty || !above.isEmpty else { return file }
        var rows: [DiffRow] = []
        rows.reserveCapacity(file.count + notes.count + 2)
        var line = 0
        for row in file {
            rows.append(row)
            if case .title = row { rows += above }
            if case .line(let text) = row, DiffLines.isLine(text) {
                if let notes = under[line] { rows += notes }
                line += 1
            }
        }
        // No file is left.
        if !file.contains(where: { if case .title = $0 { true } else { false } }) { rows = above + rows }
        return rows
    }

    /// The editor that belongs in the rows, and what is marked in them.
    func mark() {
        list.show(editor: isWritingHere ? draft?.card : nil) { [unowned self] in
            AnyView(NoteEditor(notes: self, theme: theme))
        }
        var pinned = IndexSet()
        for place in places.values where place.file == review?.selected {
            pinned.insert(integersIn: place.range)
        }
        list.marks = .init(
            cursor: isInDiff ? cursor : nil, range: isInDiff && anchor != nil ? range : nil, pinned: pinned,
            hasPlus: isNotable && !isWritingHere)
    }

    // MARK: The cursor

    /// Whether the key is one of these, or `nil` for the review to say.
    func press(_ key: ReviewModel.Key, isRepeat: Bool) -> Bool? {
        // Meant for the note, whose field is about to have the keyboard.
        if list.isEntering { return true }
        let pending = bracket
        bracket = nil
        if let pending, key == .letter("n") {
            if !isRepeat { jump(pending) }
            return true
        }
        switch key {
        case .next where isInDiff, .letter("j") where isInDiff: move(1)
        case .previous where isInDiff, .letter("k") where isInDiff: move(-1)
        case .extendNext where isInDiff: move(1, extends: true)
        case .extendPrevious where isInDiff: move(-1, extends: true)
        case .escape where isInDiff:
            if !isRepeat { anchor == nil ? leaveDiff() : clearRange() }
        case .right, .letter("l"): enterDiff()
        case .left, .letter("h"): leaveDiff()
        case .tab:
            if !isRepeat { isInDiff ? leaveDiff() : enterDiff() }
        case .letter("]"), .letter("["):
            bracket = key == .letter("]") ? 1 : -1
        case .enter where isAtDraft, .letter("c") where isAtDraft, .letter("e") where isAtDraft:
            // Goes on with it.
            if !isRepeat { showDraft() }
        case .enter, .letter("c"):
            guard isInDiff, isNotable else { return false }
            if !isRepeat { write() }
        case .letter("e"):
            guard isInDiff, let note = noteAtCursor else { return false }
            if !isRepeat { edit(note.id) }
        case .letter("d"):
            guard isInDiff, let note = noteAtCursor else { return false }
            if !isRepeat { remove(note.id) }
        case .letter("s"):
            guard !notes.isEmpty else { return false }
            if !isRepeat { send() }
        default: return nil
        }
        return true
    }

    /// The keys that write are for the note that is being written here.
    private var isAtDraft: Bool {
        guard isWritingHere else { return false }
        guard isInDiff, let cursor else { return true }
        return draftPlace?.range.contains(cursor) ?? false
    }

    func enterDiff() {
        guard cursor != nil, !isInDiff else { return }
        isInDiff = true
        mark()
        reveal()
    }

    func leaveDiff() {
        guard isInDiff else { return }
        isInDiff = false
        clearRange()
    }

    private func clearRange() {
        anchor = nil
        mark()
    }

    private func reveal() {
        if let cursor { list.reveal(line: cursor) }
    }

    /// A range stays in one hunk: its lines follow each other.
    private func move(_ step: Int, extends: Bool = false) {
        guard let cursor, let shown else { return }
        let next = cursor + step
        let canMove = shown.lines.indices.contains(next) && (!extends || shown.hunks[next] == shown.hunks[cursor])
        if !extends {
            anchor = nil
        } else if canMove, anchor == nil {
            anchor = cursor
        }
        if canMove { self.cursor = next }
        if anchor == self.cursor { anchor = nil }
        mark()
        reveal()
    }

    private func click(_ click: DiffList.Click) {
        bracket = nil
        review?.forgetAsk()
        if case .remove(let id) = click { return remove(id) }
        // A click beside the editor does not take its words away, nor the
        // keyboard from them.
        if isWritingHere, draft?.hasWords == true || isSaving, list.editorHasKeyboard || list.isEntering { return }
        closeEmpty()
        list.focus()
        switch click {
        case .line(let line, let extends): go(to: line, extends: extends)
        case .plus(let line):
            if !isInDiff || range?.contains(line) != true || anchor == nil { go(to: line, extends: false) }
            write()
        case .remove, .other: break
        }
    }

    private func go(to line: Int, extends: Bool) {
        guard let shown, shown.lines.indices.contains(line) else { return }
        if extends, let cursor, isInDiff, shown.hunks[cursor] == shown.hunks[line] {
            anchor = anchor ?? cursor
        } else {
            anchor = nil
        }
        cursor = line
        if anchor == line { anchor = nil }
        isInDiff = true
        mark()
    }

    /// The last of the notes on the line.
    private var noteAtCursor: ReviewNote? {
        guard let cursor else { return nil }
        return notes.last { note in
            places[note.id].map { $0.file == review?.selected && $0.range.contains(cursor) } ?? false
        }
    }

    /// The next note (1) or the one before (-1), in the order they are sent.
    private func jump(_ step: Int) {
        let notes = notes
        guard let review, !notes.isEmpty else { return }
        // On from where the last jump went, while the cursor stays there: a
        // note that is gone has no line of its own.
        let stays = jumped.map { $0.file == review.selected && $0.cursor == cursor } ?? false
        let here = (stays ? notes.firstIndex { $0.id == jumped?.id } : nil)
            ?? (isInDiff ? noteAtCursor : nil).flatMap { note in notes.firstIndex { $0.id == note.id } }
        let index = here.map { ($0 + step + notes.count) % notes.count } ?? (step > 0 ? 0 : notes.count - 1)
        let note = notes[index]
        let place = places[note.id]
        if let file = place?.file ?? review.files.first(where: { $0.path == note.path }) { review.select(file) }
        anchor = nil
        if let place { cursor = place.range.lowerBound }
        isInDiff = cursor != nil
        mark()
        if let place { list.reveal(line: place.range.lowerBound, through: note.id) } else { list.reveal(note: note.id) }
        jumped = (note.id, review.selected, cursor)
    }

    // MARK: The editor

    var text: String {
        get { draft?.text ?? "" }
        set {
            guard draft != nil, !isSaving, draft?.text != newValue else { return }
            draft?.text = newValue
            tell()
        }
    }

    /// As the daemon counts.
    var length: Int { draft?.said.unicodeScalars.count ?? 0 }

    /// On the range under the cursor. On one line that has a note, that note.
    private func write() {
        guard isNotable, let review, let file = review.selected, let shown, let range else { return }
        if anchor == nil, let note = noteAtCursor { return edit(note.id) }
        guard range.count <= ReviewNote.mostLinesIn else {
            return review.say(
                ReviewNotice(text: "A note takes at most \(ReviewNote.mostLinesIn) lines.", isError: true))
        }
        open(
            DiffDraft(path: file.path, lines: Array(shown.lines[range]), pin: Pin(lines: shown, range: range)),
            at: Place(file: file, range: range))
    }

    func edit(_ id: Int) {
        guard isNotable, let note = notes.first(where: { $0.id == id }) else { return }
        var lines = note.lines
        // All of them, in case it has to become a new one.
        if note.more > 0, let pin = pins[id], pin.range.count == lines.count + note.more {
            lines = Array(pin.lines.lines[pin.range])
        }
        open(
            DiffDraft(path: note.path, lines: lines, pin: pins[id], id: id, original: note.note, text: note.note),
            at: places[id])
    }

    private func open(_ new: DiffDraft, at place: Place?) {
        guard !isSaving, draft?.hasWords != true else {
            showDraft()
            review?.say(ReviewNotice(text: Self.keepsDraft, isError: true))
            return
        }
        (draft, draftPlace, problem) = (new, place, nil)
        tell()
        redraw()
        list.enterEditor()
        list.revealEditor()
    }

    /// An editor with nothing in it goes when the user turns to something
    /// else.
    func closeEmpty() {
        guard let draft, !draft.hasWords, !isSaving else { return }
        close()
        redraw()
    }

    /// Goes to the note that is being written.
    func showDraft() {
        guard let draft, let review else { return }
        review.forgetAsk()
        if !isWritingHere, let file = draftPlace?.file ?? review.files.first(where: { $0.path == draft.path }) {
            review.select(file)
        }
        list.enterEditor()
        list.revealEditor()
    }

    /// Closes the editor, whatever is in it.
    func cancel() {
        guard !isSaving else { return }
        close()
        redraw()
    }

    private func close() {
        review?.drop(notice: Self.keepsDraft)
        (draft, draftPlace, problem, isSaving) = (nil, nil, nil, false)
        tell()
        mark()
    }

    private func tell() {
        store.set(writing: isSaving ? .saving : draft?.hasWords == true ? .words : nil, for: agent)
    }

    func save() {
        guard let draft, !isSaving else { return }
        // As on Linux: nothing was said, or changed.
        if draft.said.isEmpty || draft.id != nil && draft.said == draft.original { return cancel() }
        guard length <= ReviewNote.mostNote else { return }
        isSaving = true
        problem = nil
        tell()
        let known = Set(notes.map(\.id))
        Task {
            do {
                var saved = draft.id
                if let id = draft.id {
                    try await backend.update(reviewNote: id, of: agent, to: draft.said)
                } else {
                    let input = ReviewNoteInput(path: draft.path, lines: draft.lines, note: draft.said)
                    saved = try await backend.add(reviewNote: input, to: agent).id
                }
                guard self.draft?.card == draft.card else { return }
                if let saved, let pin = self.draft?.pin { pins[saved] = pin }
                anchor = nil
                close()
                place()
                redraw()
            } catch {
                guard self.draft?.card == draft.card else { return }
                isSaving = false
                if draft.id == nil, error as? CallError == .disconnected { self.draft?.tried = (draft.said, known) }
                let why = StrataKit.text(of: error)
                problem = why
                tell()
                if review?.isShown != true {
                    review?.onLateError("The note on \(PlainLine.shown(draft.path)) was not saved: \(why)")
                }
                // The note may be there, or gone, by now.
                follow()
            }
        }
    }

    func remove(_ id: Int) {
        Task {
            do {
                try await backend.remove(reviewNote: id, of: agent)
            } catch {
                review?.say(
                    ReviewNotice(text: "The note was not removed: " + StrataKit.text(of: error), isError: true))
            }
        }
    }

    func send() {
        guard !notes.isEmpty else { return }
        // What it says would be behind the card.
        review?.forgetAsk()
        guard canSend() else {
            review?.say(ReviewNotice(text: "The notes can't go now: the agent waits for an answer, or something else is being sent.", isError: true))
            return
        }
        onSend()
    }

    /// The changes are not on screen any more.
    func hide() { bracket = nil }

    /// The session went. What was being written is there if it comes back.
    func end() {
        store.onChange[agent] = nil
        if let draft, draft.hasWords { store.keep(draft, of: agent) }
        // Its editor holds on to this, and this to the lines.
        close()
    }
}

extension DiffLines {
    fileprivate func last(upTo index: Int) -> Int? { lines.isEmpty ? nil : min(index, lines.count - 1) }
}
