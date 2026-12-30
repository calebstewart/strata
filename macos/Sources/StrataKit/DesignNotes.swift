import AppKit
import Observation

/// What is asked of the daemon about the notes on a design.
public protocol DesignNoteBackend: AnyObject {
    /// `shot` is a picture of its place, as PNG.
    func add(note: DesignNoteToAdd, to agent: String) async throws
    func set(answer: DesignAnswerToSet, of agent: String) async throws
    func remove(note: Int, of agent: String) async throws
    /// All that were not sent.
    func clearNotes(of agent: String) async throws
}

public nonisolated struct DesignNoteToAdd: Encodable, Equatable, Sendable {
    var note: NoteInput
    var shot: String?
}

public nonisolated struct DesignAnswerToSet: Equatable, Sendable { var answer: DesignAnswer }

extension Daemon: DesignNoteBackend {
    nonisolated struct Add: Encodable {
        var agent: String
        var note: NoteInput
        var shot: String?
    }

    private nonisolated struct Answer: Encodable {
        var agent: String
        var question: String
        var label: String
        var values: [String]
    }

    private nonisolated struct Remove: Encodable {
        var agent: String
        var id: Int
    }

    public func add(note: DesignNoteToAdd, to agent: String) async throws {
        try await run("design.note.add", Add(agent: agent, note: note.note, shot: note.shot))
    }

    public func set(answer: DesignAnswerToSet, of agent: String) async throws {
        let answer = answer.answer
        try await run(
            "design.answer.set",
            Answer(agent: agent, question: answer.question, label: answer.label, values: answer.values))
    }

    public func remove(note: Int, of agent: String) async throws {
        try await run("design.note.remove", Remove(agent: agent, id: note))
    }

    public func clearNotes(of agent: String) async throws {
        try await run("design.note.clear", ["agent": agent])
    }
}

/// A note that is being written, or a saved one that is being edited.
nonisolated struct NoteDraft: Equatable, Sendable {
    /// The card it is in.
    var card = UUID()
    var anchor: NoteInput
    /// The saved note.
    var id: Int?
    /// What was saved.
    var original = ""
    var hasShot = false
    var text = ""

    init(at anchor: NoteInput) { self.anchor = anchor }

    init(of note: Design.Note) {
        anchor = note.anchor
        id = note.id
        original = note.note ?? ""
        hasShot = note.shot != nil
        text = original
    }

    var said: String { text.trimmingCharacters(in: .whitespacesAndNewlines) }

    /// Closing the card would lose something.
    var hasWords: Bool { id == nil ? !said.isEmpty : text != original }

    /// Its place among what is drawn.
    var mark: String { id.map(String.init) ?? "draft" }
}

/// The notes on a design in its window: the card one is written in, where
/// they are in the page, and the answers to its questions. The page only says
/// what was clicked; a note is made by what the user does in the card.
@Observable
final class DesignNotes {
    static let most = 4096
    /// Around what a picture is of.
    static let margin: CGFloat = 16
    static let keepsDraft = "Save or cancel the note you are writing first."

    let agent: String
    private(set) var design: Design
    private(set) var draft: NoteDraft?
    private(set) var isSaving = false
    /// Why it was not saved.
    private(set) var error: String?
    /// For the footer.
    private(set) var status: String?
    /// Clicks go to the page.
    var isExploring = false { didSet { draw() } }
    /// New notes have a picture. It holds for the window.
    var takesShots = false
    var showsChanges = false { didSet { draw() } }
    private(set) var places = NotePlaces()
    /// `places` are of the page as it is now.
    private(set) var isPlaced = false
    /// The card's text should have the keyboard.
    @ObservationIgnored var onFocus: () -> Void = {}

    @ObservationIgnored private let backend: any DesignBackend
    @ObservationIgnored private let shown: ShownDesigns
    @ObservationIgnored private let theme: Theme
    @ObservationIgnored private weak var page: DesignPage?
    /// Clicked while the last one was being saved: its card is next.
    @ObservationIgnored private var next: (draft: NoteDraft, place: CGRect?)?

    /// Answers the daemon's state does not have yet.
    private struct Given {
        var answer: DesignAnswer
        var isSent = false
    }
    @ObservationIgnored private var given: [Given] = []
    @ObservationIgnored private var isAnswering = false
    /// What was asked on the last design, of answers that came too late.
    @ObservationIgnored private var late: [String] = []

    init(_ design: Design, backend: any DesignBackend, shown: ShownDesigns, theme: Theme) {
        agent = design.agent
        self.design = design
        self.backend = backend
        self.shown = shown
        self.theme = theme
        takeBack()
    }

    /// Unsent, oldest first. Their numbers are their places here.
    var notes: [Design.Note] { design.notes }

    func number(of id: Int?) -> Int? { notes.firstIndex { $0.id == id }.map { $0 + 1 } }

    /// Those with no place in the page as it is now.
    var unplaced: [Design.Note] {
        isPlaced ? notes.filter { places.unplaced.contains(String($0.id)) } : []
    }

    /// Where the card's place is in the view.
    var place: CGRect? { draft.flatMap { places.rects[$0.mark] } }

    /// `2 notes, 1 answer, 1 being written`
    var summary: String {
        let answers = notes.count(where: \.isAnswer), count = notes.count - answers
        return [
            count == 1 ? "1 note" : "\(count) notes",
            answers == 0 ? nil : answers == 1 ? "1 answer" : "\(answers) answers",
            draft != nil && draft?.id == nil ? "1 being written" : nil,
        ].compactMap(\.self).joined(separator: ", ")
    }

    func update(_ design: Design) {
        let old = self.design
        guard design != old else { return }
        if design.design != old.design {
            putAway()
            let unsent = given.filter { !$0.isSent }.map(\.answer)
            given = []
            next = nil
            (error, status, late) = (nil, nil, [])
            unsent.forEach(miss)
            // They are of the other page.
            (places, isPlaced) = (NotePlaces(), false)
        } else if design.notes != old.notes {
            given.removeAll(where: \.isSent)
        }
        self.design = design
        takeBack()
        lose()
        draw()
    }

    /// The daemon is there again.
    func reconnected() { sendAnswers() }

    // MARK: The page

    /// Draws on `page`, which is shown now, or on none.
    func show(on page: DesignPage?) {
        self.page = page
        page?.onMark = { [weak self, weak page] in
            guard let self, page != nil, self.page === page else { return }
            self.receive($0)
        }
        if let page, !page.isAnnotated {
            log("annotator.js is not in the app")
            status = "Notes do not work: a part of the app is missing."
        }
        draw()
    }

    /// Another load of the page begins.
    func unplace() { isPlaced = false }

    private func receive(_ marked: Marked) {
        // Another one's page is in the view until this one's is there.
        guard page?.design == design.design else {
            if case .answered(let answer) = marked { miss(answer) }
            return
        }
        switch marked {
        case .ready: break
        case .picked(let anchor, let rect): open(NoteDraft(at: anchor), at: rect)
        case .dismissed: dismiss()
        case .pin(let id): Int(id).map(open(note:))
        case .placed(let places):
            if self.places != places { self.places = places }
            if !isPlaced { isPlaced = true }
        case .answered(let answer): give(answer)
        }
    }

    private func draw() {
        guard let page else { return }
        var marks = Marks()
        marks.exploring = isExploring
        (marks.color, marks.ink) = ("#" + theme.attention, "#" + theme.background)
        (marks.rev, marks.changes) = (design.rev, showsChanges)
        marks.notes = notes.enumerated().compactMap { index, note in
            guard note.isAnswer else { return Marks.Note(id: String(note.id), n: index + 1, at: note.anchor) }
            // What was picked since then takes its place.
            guard let question = note.question, !given.contains(where: { $0.answer.question == question }) else {
                return nil
            }
            let answer = DesignAnswer(question: question, label: note.label ?? "", values: note.values ?? [])
            return Marks.Note(id: String(note.id), n: index + 1, answer: answer)
        }
        marks.notes += given.enumerated().map { Marks.Note(id: "given \($0)", n: 0, answer: $1.answer) }
        if let draft, draft.id == nil { marks.notes.append(Marks.Note(id: draft.mark, n: 0, at: draft.anchor)) }
        page.marks = marks
    }

    // MARK: The card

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
    var canSave: Bool { !isSaving && length > 0 && length <= Self.most }

    /// Opens the card of a saved note. An answer has none: it is in the page.
    func open(note id: Int) {
        guard let note = notes.first(where: { $0.id == id }), !note.isAnswer else { return }
        if draft?.id == id { return onFocus() }
        open(NoteDraft(of: note))
    }

    private func open(_ new: NoteDraft, at place: CGRect? = nil) {
        if isSaving { return next = (new, place) }
        guard draft?.hasWords != true else {
            status = Self.keepsDraft
            return onFocus()
        }
        (status, error) = (nil, nil)
        draft = new
        // Until the page says so itself.
        if let place { places.rects[new.mark] = place }
        tell()
        draw()
    }

    /// Closes the card, whatever is in it.
    func cancel() {
        guard !isSaving else { return }
        close()
    }

    /// A click beside everything: closes the card, if that loses nothing.
    private func dismiss() {
        guard let draft, !isSaving else { return }
        guard !draft.hasWords else {
            status = Self.keepsDraft
            return onFocus()
        }
        close()
    }

    private func close() {
        if status == Self.keepsDraft { status = nil }
        (draft, error, isSaving) = (nil, nil, false)
        tell()
        draw()
    }

    /// The agent's window says that there is one that is not saved.
    private func tell() { shown.set(writing: draft?.hasWords == true, for: agent) }

    /// The place to take a picture of, if it is in view.
    var shotPlace: CGRect? {
        guard isPlaced, let page, let place else { return nil }
        let rect = place.insetBy(dx: -Self.margin, dy: -Self.margin).intersection(page.view.bounds)
        return rect.isNull || rect.width < 1 || rect.height < 1 ? nil : rect
    }

    func save() {
        guard let draft, canSave else { return }
        // Nothing of it was changed.
        if draft.id != nil, draft.said == draft.original { return close() }
        isSaving = true
        error = nil
        let design = design.design
        // The daemon can't change a note: another takes its place.
        let takesShot = draft.id == nil ? takesShots : draft.hasShot
        let place = takesShot ? shotPlace : nil
        Task {
            do {
                var shot: Data?
                if let place {
                    shot = await page?.crop(place)
                    if shot == nil {
                        throw CallError(
                            message: draft.id == nil
                                ? "Could not crop the page; untick Attach crop to save without one."
                                : "Could not crop the page again. Try once more.")
                    }
                    // The note goes to whatever design is shown.
                    guard self.design.design == design else {
                        throw CallError(message: "Another design is shown now.")
                    }
                }
                var note = draft.anchor
                note.note = draft.said
                try await backend.add(
                    note: DesignNoteToAdd(note: note, shot: shot?.base64EncodedString()), to: agent)
            } catch {
                return failed(draft, StrataKit.text(of: error))
            }
            saved(draft, on: design, lostShot: draft.hasShot && place == nil)
        }
    }

    private func failed(_ draft: NoteDraft, _ why: String) {
        next = nil
        guard self.draft?.card == draft.card else { return }
        isSaving = false
        error = why
        onFocus()
    }

    private func saved(_ draft: NoteDraft, on design: Int, lostShot: Bool) {
        // It may have been put away meanwhile.
        shown.forget(draft.card)
        if self.draft?.card == draft.card { close() }
        guard self.design.design == design else { return }
        if let id = draft.id { remove(id) }
        if lostShot { status = "The note was saved without its picture: its place was not in view." }
        if let next {
            self.next = nil
            open(next.draft, at: next.place)
        }
    }

    /// Removes the saved note whose card is open.
    func remove() {
        guard let id = draft?.id, !isSaving else { return }
        close()
        remove(id)
    }

    private func remove(_ id: Int) {
        Task {
            do {
                try await backend.remove(note: id, of: agent)
            } catch {
                status = "Could not remove the note: " + StrataKit.text(of: error)
            }
        }
    }

    /// The saved note in the card was sent, or removed elsewhere.
    private func lose() {
        guard let id = draft?.id, !isSaving, !notes.contains(where: { $0.id == id }) else { return }
        guard draft?.hasWords == true else { return close() }
        draft?.id = nil
        draft?.hasShot = false
        status = "That note was sent or removed. What you wrote will be a new one."
        tell()
    }

    // MARK: When the design goes

    /// What closing the window would lose, if anything: the daemon drops
    /// the unsent notes of a design that is closed.
    var loss: String? {
        let answers = notes.count(where: \.isAnswer), count = notes.count - answers
        let unsent = [
            count == 0 ? nil : count == 1 ? "1 note" : "\(count) notes",
            answers == 0 ? nil : answers == 1 ? "1 answer" : "\(answers) answers",
        ].compactMap(\.self).joined(separator: " and ")
        let isWriting = draft?.hasWords == true
        switch (unsent.isEmpty, isWriting) {
        case (true, false): return nil
        case (true, true): return "The note you are writing is not saved, and will be lost."
        case (false, false): return "It has \(unsent) that you did not send, which will be lost."
        case (false, true):
            return "It has \(unsent) that you did not send, and the note you are writing is not saved. They will be lost."
        }
    }

    /// The user gave it up with the window.
    func discard() {
        isSaving = false
        close()
    }

    /// The window goes. What was being written is kept for when the design
    /// is shown again.
    func end() {
        putAway()
        shown.set(writing: false, for: agent)
        page = nil
    }

    private func putAway() {
        if let draft, draft.hasWords {
            shown.keep(KeptNote(agent: agent, design: design.design, path: design.path, draft: draft))
        }
        (draft, isSaving, error) = (nil, false, nil)
        tell()
    }

    private func takeBack() {
        guard draft == nil, let kept = shown.takeKept(of: design.design) else { return }
        draft = kept.draft
        lose()
        tell()
    }

    // MARK: Answers

    private func give(_ answer: DesignAnswer) {
        if let index = given.firstIndex(where: { $0.answer.question == answer.question }) {
            given[index] = Given(answer: answer)
        } else {
            given.append(Given(answer: answer))
        }
        draw()
        sendAnswers()
    }

    /// The daemon keeps answers only for the design that is shown.
    private func miss(_ answer: DesignAnswer) {
        let label = "“\(answer.label.isEmpty ? answer.question : answer.label)”"
        if !late.contains(label) { late.append(label) }
        status = "Another design was opened before your answer to \(late.joined(separator: ", ")) was kept."
    }

    /// One at a time, so that the last one picked is the one that stays.
    /// Without a daemon they wait for it.
    private func sendAnswers() {
        guard !isAnswering else { return }
        isAnswering = true
        Task {
            defer { isAnswering = false }
            while let first = given.first(where: { !$0.isSent }) {
                let answer = first.answer
                @MainActor func index() -> Int? { given.firstIndex { !$0.isSent && $0.answer == answer } }
                do {
                    try await backend.set(answer: DesignAnswerToSet(answer: answer), of: agent)
                    if let index = index() { given[index].isSent = true }
                    if status?.hasPrefix(Self.lostAnswer) == true { status = nil }
                } catch {
                    status = "\(Self.lostAnswer): \(StrataKit.text(of: error))"
                    if error as? CallError == .disconnected { return }
                    if let index = index() { given.remove(at: index) }
                    draw()
                }
            }
        }
    }

    private static let lostAnswer = "Could not keep the answer"
}

/// What was being written on a design that is not shown any more.
nonisolated struct KeptNote: Equatable, Sendable {
    var agent: String
    var design: Int
    var path: String
    var draft: NoteDraft
}
