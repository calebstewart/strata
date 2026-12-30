import AppKit
import SwiftUI

/// A saved note among a diff's rows.
nonisolated struct DiffNoteRow: Equatable, Sendable {
    var note: ReviewNote
    var number: Int
    /// Its lines are not in the diff any more, and it says where it was.
    var isGone: Bool

    var text: String {
        PlainLine.shown((isGone ? "\(note.path) · \(note.location): " : "") + note.note)
    }
}

// MARK: The list

extension DiffList {
    enum Click: Equatable {
        case line(Int, extends: Bool)
        /// The + of a line.
        case plus(Int)
        /// The × of a note.
        case remove(Int)
        case other
    }

    /// What is marked, by line.
    struct Marks: Equatable {
        var cursor: Int?
        var range: ClosedRange<Int>?
        var pinned = IndexSet()
        /// A line under the pointer has a +.
        var hasPlus = false
    }

    struct RowMarks: Equatable {
        var isCursor = false
        var isInRange = false
        var isPinned = false
        var hasPlus = false
    }

    func marks(of row: Int) -> RowMarks {
        guard let line = line(at: row) else { return RowMarks() }
        return RowMarks(
            isCursor: marks.cursor == line, isInRange: marks.range?.contains(line) ?? false,
            isPinned: marks.pinned.contains(line), hasPlus: marks.hasPlus && table.hovered == row)
    }

    /// Only the rows in sight have a view.
    func drawMarks() {
        table.enumerateAvailableRowViews { view, row in
            if let view = view.view(atColumn: 0) as? DiffRowView { view.marks = self.marks(of: row) }
        }
    }

    // MARK: Scrolling

    func reveal(line: Int, through note: Int? = nil) {
        if let note, let row = row(ofNote: note) { table.scrollRowToVisible(row) }
        if rowOf.indices.contains(line) { table.scrollRowToVisible(rowOf[line]) }
    }

    func reveal(note: Int) {
        if let row = row(ofNote: note) { table.scrollRowToVisible(row) }
    }

    func revealEditor() {
        if let row = editorRow { table.scrollRowToVisible(row) }
    }

    private func row(ofNote id: Int) -> Int? {
        rows.firstIndex { if case .note(let note) = $0 { note.note.id == id } else { false } }
    }

    // MARK: The editor

    /// Puts the editor `card` in its row, or takes it away. It is kept as
    /// the rows change around it, with the keyboard and what is composed.
    func show(editor card: UUID?, _ make: () -> AnyView) {
        if editor?.card != card {
            let hadKeyboard = editorHasKeyboard || isEntering
            editor?.host.view.removeFromSuperview()
            (editor, isEntering) = (nil, false)
            // Or the keys would go to nothing.
            if hadKeyboard { takeKeyboard() }
            if let card {
                let host = CardHost(Card(model: self, view: make())) { [weak self] in self?.resized(card, to: $0) }
                editor = DiffEditorHost(card: card, host: host, height: host.height(in: editorFrame.width))
                noteEditorHeight()
            }
        }
        placeEditor()
    }

    private func resized(_ card: UUID, to height: CGFloat) {
        guard let editor, editor.card == card, abs(editor.height - height) > 0.5 else { return }
        self.editor?.height = height
        noteEditorHeight()
        placeEditor()
        if editorHasKeyboard { revealEditor() }
    }

    private func noteEditorHeight() {
        guard let row = editorRow else { return }
        NSAnimationContext.beginGrouping()
        NSAnimationContext.current.duration = 0
        table.noteHeightOfRows(withIndexesChanged: [row])
        NSAnimationContext.endGrouping()
    }

    private var editorFrame: NSRect {
        guard let row = editorRow else { return NSRect(x: 0, y: 0, width: table.bounds.width, height: 0) }
        // Above the lines when its own are gone.
        let isAbove = rowOf.first.map { row < $0 } ?? true
        let rect = table.rect(ofRow: row).insetBy(dx: 0, dy: DiffNoteView.gap)
        let x = DiffNoteView.inset(isGone: isAbove, wrap)
        return NSRect(x: x, y: rect.minY, width: max(80, table.bounds.width - x), height: max(0, rect.height))
    }

    func placeEditor() {
        guard let view = editor?.host.view else { return }
        view.isHidden = editorRow == nil
        view.frame = editorFrame
        if view.superview !== table { table.addSubview(view) }
    }

    private var editorField: NSTextView? {
        func search(_ view: NSView) -> NSTextView? {
            view as? CardTextView ?? view.subviews.lazy.compactMap(search).first
        }
        return (editor?.host.view).flatMap(search)
    }

    var editorHasKeyboard: Bool {
        guard let view = editor?.host.view, let holder = window?.firstResponder as? NSView else { return false }
        return holder.isDescendant(of: view)
    }

    func enterEditor() {
        guard let editor, !editorHasKeyboard, !isEntering, !takeEditor() else { return }
        isEntering = true
        // SwiftUI makes its field a moment later.
        Task { [weak self] in
            for _ in 0..<50 {
                try? await Task.sleep(for: .milliseconds(10))
                guard let self, isEntering, self.editor?.card == editor.card else { return }
                if takeEditor() { break }
            }
            self?.isEntering = false
        }
    }

    private func takeEditor() -> Bool {
        guard let window, let editor else { return false }
        editor.host.view.layoutSubtreeIfNeeded()
        guard let field = editorField, field.window === window else { return false }
        window.makeFirstResponder(field)
        if !editor.wasFocused {
            self.editor?.wasFocused = true
            // The end of what is there is where the user goes on.
            field.setSelectedRange(NSRange(location: (field.string as NSString).length, length: 0))
        }
        return true
    }
}

/// Where a note is being written: a view of the table's own, over the row
/// that keeps its room.
struct DiffEditorHost {
    let card: UUID
    let host: CardHost
    var height: CGFloat
    var wasFocused = false
}

/// The row under the editor, which takes none of its clicks.
final class UnderEditor: NSTableRowView {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

/// A click in it gives its owner the keyboard, and moves the cursor.
final class DiffTable: NSTableView {
    weak var owner: DiffList?
    /// The row under the pointer.
    private(set) var hovered: Int? { didSet { if hovered != oldValue { owner?.drawMarks() } } }
    /// The button the mouse went down on.
    private var pressed: DiffList.Click?

    // A field in the editor takes the keyboard at the first click.
    override func validateProposedFirstResponder(_ responder: NSResponder, for event: NSEvent?) -> Bool { true }

    private func click(_ event: NSEvent) -> DiffList.Click {
        let at = convert(event.locationInWindow, from: nil)
        let row = row(at: at)
        guard row >= 0, let owner else { return .other }
        let view = view(atColumn: 0, row: row, makeIfNecessary: false)
        let place = view?.convert(at, from: self) ?? .zero
        if let view = view as? DiffNoteView {
            return view.removeButton.contains(place) ? .remove(view.note?.note.id ?? 0) : .other
        }
        guard let line = owner.line(at: row) else { return .other }
        if owner.marks.hasPlus, DiffRowView.plus(owner.wrap).contains(place) { return .plus(line) }
        return .line(line, extends: event.modifierFlags.contains(.shift))
    }

    override func mouseDown(with event: NSEvent) {
        let click = click(event)
        switch click {
        case .plus: pressed = click
        // The second click of two is not for the note that moved up.
        case .remove: pressed = event.clickCount > 1 ? nil : click
        case .line, .other:
            pressed = nil
            owner?.onClick(click)
        }
    }

    override func mouseUp(with event: NSEvent) {
        defer { pressed = nil }
        if let pressed, click(event) == pressed { owner?.onClick(pressed) }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        guard !trackingAreas.contains(where: { $0.owner === self && $0.options.contains(.mouseMoved) }) else { return }
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow, .inVisibleRect],
                owner: self))
    }

    override func mouseMoved(with event: NSEvent) {
        let row = row(at: convert(event.locationInWindow, from: nil))
        hovered = row >= 0 ? row : nil
    }

    override func mouseExited(with event: NSEvent) { hovered = nil }

    override func scrollWheel(with event: NSEvent) {
        super.scrollWheel(with: event)
        hovered = nil
    }
}

extension DiffRowView {
    static func plus(_ wrap: DiffWrap) -> NSRect { NSRect(x: 0, y: 0, width: wrap.height, height: wrap.height) }

    func draw(_ marks: DiffList.RowMarks, _ style: RowStyle, _ wrap: DiffWrap) {
        if marks.isInRange || marks.isPinned {
            (marks.isInRange ? style.accent : style.attention).setFill()
            NSRect(x: 0, y: 0, width: 2, height: bounds.height).fill()
        }
        if marks.isCursor {
            style.accent.setStroke()
            NSBezierPath(rect: bounds.insetBy(dx: 0.5, dy: 0.5)).stroke()
        }
        if marks.hasPlus {
            let box = Self.plus(wrap)
            style.accent.setFill()
            NSBezierPath(roundedRect: box, xRadius: 4, yRadius: 4).fill()
            let font = NSFont.monospacedSystemFont(ofSize: wrap.font.pointSize, weight: .semibold)
            let plus = NSAttributedString(string: "+", attributes: [.font: font, .foregroundColor: style.background])
            let size = plus.size()
            plus.draw(at: NSPoint(x: box.midX - size.width / 2, y: box.midY - size.height / 2))
        }
    }
}

/// A note's card: its number, what it says, and its keys.
final class DiffNoteView: NSView {
    /// Above and below a card.
    static let gap: CGFloat = 4
    private static let padding: CGFloat = 6
    private static let keys = "e edit · d delete"

    var note: DiffNoteRow? {
        didSet {
            needsDisplay = true
            guard let note else { return }
            setAccessibilityLabel("Note \(note.number): \(note.text)")
            setAccessibilityCustomActions([
                NSAccessibilityCustomAction(name: "Delete") { [weak self] in
                    self?.onAction(.remove(note.note.id))
                    return true
                }
            ])
        }
    }
    var onAction: (DiffList.Click) -> Void = { _ in }

    private let style: RowStyle
    private let wrap: DiffWrap

    init(style: RowStyle, wrap: DiffWrap) {
        self.style = style
        self.wrap = wrap
        super.init(frame: .zero)
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }

    /// Under the lines' text, past their numbers.
    static func inset(isGone: Bool, _ wrap: DiffWrap) -> CGFloat { isGone ? 0 : 11 * wrap.advance + 20 }

    private static func layout(of note: DiffNoteRow, width: CGFloat, _ wrap: DiffWrap) -> (box: CGFloat, text: NSRect, keys: Bool) {
        let x = inset(isGone: note.isGone, wrap)
        let left = x + 8 + wrap.height + 8
        // The × and its room, and the keys where there is some.
        let hasKeys = !note.isGone && width - left > 320
        let right = 8 + 2 * wrap.advance + (hasKeys ? CGFloat(keys.count) * wrap.advance + 8 : 0)
        return (x, NSRect(x: left, y: gap + padding, width: max(40, width - left - right), height: 0), hasKeys)
    }

    private static func string(_ text: String, _ font: NSFont, _ color: NSColor) -> NSAttributedString {
        let layout = NSMutableParagraphStyle()
        layout.baseWritingDirection = .leftToRight
        return NSAttributedString(string: text, attributes: [.font: font, .foregroundColor: color, .paragraphStyle: layout])
    }

    static func height(of note: DiffNoteRow, width: CGFloat, _ wrap: DiffWrap) -> CGFloat {
        let text = layout(of: note, width: width, wrap).text
        let size = string(note.text, wrap.font, .black).boundingRect(
            with: NSSize(width: text.width, height: .greatestFiniteMagnitude), options: .usesLineFragmentOrigin)
        return max(wrap.height, size.height.rounded(.up)) + 2 * (gap + padding)
    }

    var removeButton: NSRect {
        NSRect(x: bounds.width - 8 - 2 * wrap.advance, y: 0, width: 8 + 2 * wrap.advance, height: 2 * Self.gap + wrap.height + Self.padding)
    }

    override func draw(_ dirty: NSRect) {
        guard let note else { return }
        let layout = Self.layout(of: note, width: bounds.width, wrap)
        let box = NSRect(
            x: layout.box, y: Self.gap, width: bounds.width - layout.box, height: bounds.height - 2 * Self.gap)
        let shape = NSBezierPath(roundedRect: box.insetBy(dx: 0.5, dy: 0.5), xRadius: 8, yRadius: 8)
        style.attention.withAlphaComponent(0.06).setFill()
        shape.fill()
        style.attention.withAlphaComponent(0.45).setStroke()
        shape.stroke()

        let top = Self.gap + Self.padding
        let number = Self.string(
            "\(note.number)", .monospacedSystemFont(ofSize: 11, weight: .semibold), style.background)
        let size = number.size()
        let pin = NSRect(x: layout.box + 8, y: top, width: max(wrap.height, size.width + 6), height: wrap.height)
        style.attention.setFill()
        NSBezierPath(roundedRect: pin, xRadius: pin.height / 2, yRadius: pin.height / 2).fill()
        number.draw(at: NSPoint(x: pin.midX - size.width / 2, y: pin.midY - size.height / 2))

        Self.string(note.text, wrap.font, style.foreground).draw(
            with: NSRect(x: layout.text.minX, y: top, width: layout.text.width, height: bounds.height),
            options: .usesLineFragmentOrigin)
        let close = bounds.width - 8 - wrap.advance
        Self.string("×", wrap.font, style.text3).draw(at: NSPoint(x: close, y: top))
        if layout.keys {
            let x = close - 8 - CGFloat(Self.keys.count) * wrap.advance
            Self.string(Self.keys, wrap.font, style.text3).draw(at: NSPoint(x: x, y: top))
        }
    }

    override func resetCursorRects() { addCursorRect(removeButton, cursor: .pointingHand) }
}

// MARK: Writing

private let hint = Font.system(size: 12, design: .monospaced)

/// What a note is on, and its text.
struct NoteEditor: View {
    @Bindable var notes: DiffNotes
    let theme: Theme
    @State private var height: CGFloat = 15
    @State private var hasKeyboard = false

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(verbatim: head).foregroundStyle(Color(hex: theme.text3)).lineLimit(1).truncationMode(.middle)
                .help(head)
            CardField(
                label: "Note", text: $notes.text, height: $height, entersSubmit: true,
                font: .monospacedSystemFont(ofSize: 12, weight: .regular), isReadOnly: notes.isSaving,
                style: RowStyle(theme), onKey: press, onFocusChange: { hasKeyboard = $0 }
            )
            .overlay(alignment: .topLeading) {
                if notes.text.isEmpty {
                    Text("What should the agent change here?").foregroundStyle(Color(hex: theme.text3))
                        .allowsHitTesting(false).accessibilityHidden(true)
                }
            }
            .frame(height: min(max(height, 15), 180))
            if let problem {
                Text(verbatim: PlainLine.shown(problem)).foregroundStyle(Color(hex: theme.error))
                    .fixedSize(horizontal: false, vertical: true)
            }
            Text(notes.isSaving ? "Saving…" : hasKeyboard ? "Enter save · Shift+Enter new line · Esc cancel" : "c go on writing")
                .foregroundStyle(Color(hex: theme.text3)).lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .trailing)
        }
        .font(hint)
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(Color(hex: theme.surface), in: .rect(cornerRadius: 8))
        .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Color(hex: hasKeyboard ? theme.accent : theme.text3)).allowsHitTesting(false) }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(head)
    }

    private var head: String {
        guard let draft = notes.draft else { return "" }
        return PlainLine.shown(
            (draft.id == nil ? "Note on " : "Edit the note on ") + "\(draft.path) \(draft.location)"
                + (notes.draftPlace == nil ? " (no longer in the diff)" : ""))
    }

    private var problem: String? {
        if notes.length > ReviewNote.mostNote {
            return "Too long: \(notes.length) of \(ReviewNote.mostNote) characters."
        }
        return notes.problem
    }

    private func press(_ key: CardField.Key) {
        switch key {
        case .submit: notes.save()
        case .escape: notes.cancel()
        case .submitInBackground, .next, .previous: break
        }
    }
}

/// The notes that wait, above what is done with the branch.
struct NotesStrip: View {
    let notes: DiffNotes
    let theme: Theme

    var body: some View {
        let waiting = notes.notes.count
        let away = Self.away(notes)
        if waiting > 0 || away != nil {
            VStack(alignment: .leading, spacing: 4) {
                if waiting > 0 {
                    ViewThatFits(in: .horizontal) {
                        HStack(spacing: 12) {
                            what(waiting)
                            send
                            if notes.goNext() {
                                Text("or Esc to write a reply with them").foregroundStyle(Color(hex: theme.text3))
                                    .fixedSize()
                            }
                        }
                        HStack(spacing: 12) {
                            what(waiting)
                            send
                        }
                        VStack(alignment: .leading, spacing: 4) {
                            what(waiting).lineLimit(2)
                            send
                        }
                    }
                }
                if let away {
                    HStack(spacing: 12) {
                        Text(verbatim: away)
                            .foregroundStyle(Color(hex: theme.warn)).lineLimit(1).truncationMode(.middle)
                        // It opens in the changes, once they are read.
                        if notes.review?.diff != nil {
                            CardButton(title: "Show", theme: theme, action: notes.showDraft).fixedSize()
                        }
                    }
                }
            }
            .font(hint)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, ConversationList.margin).padding(.vertical, 8)
            .background(Color(hex: theme.attention).opacity(0.05))
        }
    }

    private func what(_ waiting: Int) -> some View {
        let design = notes.designNotes()
        return Text(NotesStrip.what(waiting, design: design, goNext: notes.goNext()))
            .foregroundStyle(Color(hex: theme.attention))
    }

    /// The note being written, when its editor is not in sight.
    static func away(_ notes: DiffNotes) -> String? {
        guard let draft = notes.draft, draft.hasWords, !notes.isWritingHere else { return nil }
        return PlainLine.shown("◧ 1 note being written on \(draft.path) \(draft.location)")
    }

    /// What waits, and for what.
    static func what(_ waiting: Int, design: Int, goNext: Bool) -> String {
        let what = count(waiting, "review note")
        // A design's go with the answer to its plan.
        guard goNext else { return "◧ \(what) for your next prompt, not with your answer" }
        return "◧ \(what)" + (design > 0 ? " and \(count(design, "design note"))" : "")
            + " \(waiting + design == 1 ? "goes" : "go") with your next reply"
    }

    private var sendTitle: String {
        let design = notes.goNext() ? 0 : notes.designNotes()
        return "s  Send now" + (design > 0 ? " with \(count(design, "design note"))" : "")
    }

    private var send: some View {
        CardButton(title: sendTitle, theme: theme) {
            notes.send()
            notes.review?.list.focus()
        }
        .disabled(!notes.canSend())
        .fixedSize()
    }
}
