import AppKit

/// A row of a file's diff. One line is one row, so that a row can be found,
/// pointed at, or have others put under it.
nonisolated enum DiffRow: Equatable, Sendable {
    case title(String)
    case hunk(String)
    case line(Diff.Line)
    /// What is not shown, and where it is.
    case info(String)
    /// Says what the notes under it are.
    case heading(String)
    case note(DiffNoteRow)
    /// Where a note is being written.
    case editor

    static func rows(of file: Diff.File?, in worktree: String?, omitted: Int) -> [DiffRow] {
        var rows: [DiffRow] = []
        if let file {
            rows.append(.title(file.oldPath.map { "\($0) → \(file.path)" } ?? file.path))
            for hunk in file.hunks ?? [] {
                rows.append(.hunk(hunk.header))
                rows += hunk.lines.map(DiffRow.line)
            }
            if file.binary == true {
                rows.append(.info("A binary file: its contents are not shown."))
            } else if file.truncated == true {
                rows.append(.info("Cut short: the rest is in \(worktree ?? "the worktree")/\(file.path)."))
            } else if rows.count == 1 {
                rows.append(
                    .info(
                        file.status == "renamed"
                            ? "Renamed from \(file.oldPath ?? "another name"), unchanged." : "No lines changed."))
            }
        }
        if omitted > 0 { rows.append(.info("\(count(omitted, "more file")) not listed: too many to show.")) }
        return rows
    }
}

/// Text as a diff shows it: a tab takes its columns, and a character that
/// draws as nothing shows its number.
nonisolated struct PlainLine {
    /// What was put in the place of what, in UTF-16, first to last.
    struct Edit: Equatable {
        var range: NSRange
        var text: String
        var isUnseen: Bool
    }

    var text: String
    var edits: [Edit] = []
    let isASCII: Bool

    static let tab = 4

    init(_ source: String) {
        text = source
        var hasTab = false
        var isASCII = true
        for byte in source.utf8 {
            if byte == 9 { hasTab = true }
            if byte >= 0x80 || byte < 0x20 { isASCII = false }
        }
        guard hasTab || !isASCII else {
            self.isASCII = true
            return
        }
        var out = ""
        var column = 0
        var at = 0
        let (joiner, picture): (Unicode.Scalar, Unicode.Scalar) = ("\u{200D}", "\u{FE0F}")
        for character in source {
            let isEmoji = character.unicodeScalars.contains { $0.properties.isEmoji && $0.value > 0xFF }
            var last: Unicode.Scalar?
            for scalar in character.unicodeScalars {
                let length = scalar.utf16.count
                // What joins an emoji belongs to it, but not a row of them.
                let joins = isEmoji && last != nil && last != scalar && (scalar == joiner || scalar == picture)
                var new: String?
                if scalar == "\t" {
                    new = String(repeating: " ", count: Self.tab - column % Self.tab)
                } else if Self.isUnseen(scalar), !joins {
                    new = "‹U+" + String(format: "%04X", scalar.value) + "›"
                }
                if let new {
                    edits.append(
                        Edit(range: NSRange(location: at, length: length), text: new, isUnseen: scalar != "\t"))
                    out += new
                    column += new.count
                } else {
                    out.unicodeScalars.append(scalar)
                }
                last = scalar
                at += length
            }
            if edits.last.map({ NSMaxRange($0.range) }) != at { column += 1 }
        }
        text = out
        self.isASCII = out.utf8.allSatisfy { $0 < 0x80 }
    }

    static func isUnseen(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.properties.generalCategory {
        case .control, .format, .lineSeparator, .paragraphSeparator: true
        default: scalar.properties.isDefaultIgnorableCodePoint
        }
    }

    /// A path, or a message that may name one.
    static func shown(_ text: String) -> String {
        text.split(separator: "\n", omittingEmptySubsequences: false).map { PlainLine(String($0)).text }
            .joined(separator: "\n")
    }
}

/// Where a line breaks. Every character of a monospaced font is as wide, so
/// most lines need no measuring.
nonisolated struct DiffWrap {
    let font: NSFont
    let advance: CGFloat
    let height: CGFloat

    init(font: NSFont) {
        self.font = font
        advance = ("0" as NSString).size(withAttributes: [.font: font]).width
        height = NSLayoutManager().defaultLineHeight(for: font).rounded(.up) + 1
    }

    func ranges(of line: PlainLine, width: CGFloat) -> [NSRange] {
        let length = line.text.utf16.count
        guard length > 0 else { return [NSRange(location: 0, length: 0)] }
        if line.isASCII {
            let columns = columns(in: width)
            return stride(from: 0, to: length, by: columns).map {
                NSRange(location: $0, length: min(columns, length - $0))
            }
        }
        let setter = CTTypesetterCreateWithAttributedString(
            NSAttributedString(string: line.text, attributes: [.font: font]))
        var ranges: [NSRange] = []
        var at = 0
        while at < length {
            let count = max(1, CTTypesetterSuggestClusterBreak(setter, at, max(advance, width)))
            ranges.append(NSRange(location: at, length: min(count, length - at)))
            at += count
        }
        return ranges
    }

    func count(of line: PlainLine, width: CGFloat) -> Int {
        guard line.isASCII else { return ranges(of: line, width: width).count }
        return max(1, (line.text.utf8.count + columns(in: width) - 1) / columns(in: width))
    }

    private func columns(in width: CGFloat) -> Int { max(1, Int((width + 0.01) / advance)) }
}

/// The selected file's hunks. Only the rows in sight are drawn. It has the
/// keyboard while the changes are shown.
final class DiffList: NSView, NSTableViewDataSource, NSTableViewDelegate {
    /// Whether the key was taken.
    var onKey: (ReviewModel.Key, _ isRepeat: Bool) -> Bool = { _, _ in false }

    var onClick: (Click) -> Void = { _ in }

    private(set) var rows: [DiffRow] = []
    /// The row of each line, and the line of each row.
    private(set) var rowOf: [Int] = []
    private var lineOf: [Int?] = []
    /// Where the editor's room is.
    private(set) var editorRow: Int?
    let table = DiffTable()
    let scroll = NSScrollView()
    let style: RowStyle
    let wrap: DiffWrap
    var marks = Marks() { didSet { if marks != oldValue { drawMarks() } } }
    var editor: DiffEditorHost?
    private var measured: CGFloat = 0
    private var takesFocus = false
    /// Waits for the editor's field, to give it the keyboard.
    var isEntering = false

    init(style: RowStyle) {
        self.style = style
        wrap = DiffWrap(font: style.hint)
        super.init(frame: .zero)
        let column = NSTableColumn()
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.headerView = nil
        table.style = .plain
        table.intercellSpacing = .zero
        table.backgroundColor = .clear
        table.selectionHighlightStyle = .none
        table.usesAutomaticRowHeights = false
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.refusesFirstResponder = true
        table.dataSource = self
        table.delegate = self
        table.owner = self
        table.setAccessibilityLabel("Changes in the file")
        scroll.documentView = table
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentInsets = NSEdgeInsets(top: 8, left: 0, bottom: 8, right: 0)
        scroll.frame = bounds
        scroll.autoresizingMask = [.width, .height]
        addSubview(scroll)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    // MARK: Rows

    func show(_ new: [DiffRow], fromTop: Bool) {
        guard new != rows || fromTop else { return }
        let place = fromTop ? nil : place()
        rows = new
        (rowOf, lineOf, editorRow) = ([], [], new.firstIndex(of: .editor))
        for (index, row) in new.enumerated() {
            if case .line(let line) = row, DiffLines.isLine(line) {
                lineOf.append(rowOf.count)
                rowOf.append(index)
            } else {
                lineOf.append(nil)
            }
        }
        table.reloadData()
        placeEditor()
        let row = place.flatMap { find($0.line, near: $0.row) }
        if fromTop {
            scroll(to: -scroll.contentInsets.top)
        } else if let place, let row {
            scroll(to: table.rect(ofRow: row).minY - place.offset)
        }
    }

    /// The line that is drawn in `row`.
    func line(at row: Int) -> Int? { lineOf.indices.contains(row) ? lineOf[row] : nil }

    /// The first line in sight, and where it is.
    private func place() -> (line: Diff.Line, row: Int, offset: CGFloat)? {
        let top = scroll.contentView.bounds.minY
        guard top > 0 else { return nil }
        for row in max(0, table.row(at: NSPoint(x: 1, y: top)))..<rows.count {
            if case .line(let line) = rows[row] { return (line, row, table.rect(ofRow: row).minY - top) }
        }
        return nil
    }

    /// Where a line is now: the nearest that says the same, one with its
    /// numbers first.
    private func find(_ line: Diff.Line, near row: Int) -> Int? {
        var best: (row: Int, isSame: Bool)?
        for index in rows.indices {
            guard case .line(let other) = rows[index], other.kind == line.kind, other.text == line.text else {
                continue
            }
            let isSame = other.isSame(as: line)
            if let best, best.isSame && !isSame || best.isSame == isSame && abs(best.row - row) <= abs(index - row) {
                continue
            }
            best = (index, isSame)
        }
        return best?.row
    }

    func scroll(to y: CGFloat) {
        let insets = scroll.contentInsets
        let bottom = table.frame.height + insets.bottom - scroll.contentView.bounds.height
        scroll.contentView.scroll(to: NSPoint(x: 0, y: max(-insets.top, min(y, bottom))))
        scroll.reflectScrolledClipView(scroll.contentView)
    }

    /// A screen down (1) or up (-1).
    func page(_ direction: CGFloat) {
        scroll(to: scroll.contentView.bounds.minY + direction * scroll.contentView.bounds.height * 0.9)
    }

    override func setFrameSize(_ size: NSSize) {
        super.setFrameSize(size)
        guard abs(table.bounds.width - measured) > 0.5 else { return }
        let place = place()
        measured = table.bounds.width
        NSAnimationContext.beginGrouping()
        NSAnimationContext.current.duration = 0
        table.noteHeightOfRows(withIndexesChanged: IndexSet(rows.indices))
        NSAnimationContext.endGrouping()
        placeEditor()
        if let place { scroll(to: table.rect(ofRow: place.row).minY - place.offset) }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        switch rows[row] {
        case .note(let note): DiffNoteView.height(of: note, width: table.bounds.width, wrap)
        case .editor: (editor?.height ?? 0) + 2 * DiffNoteView.gap
        default: DiffRowView.height(of: rows[row], width: table.bounds.width, wrap)
        }
    }

    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        rows[row] == .editor ? UnderEditor() : nil
    }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        if rows[row] == .editor { return nil }
        if case .note(let note) = rows[row] {
            let view = DiffNoteView(style: style, wrap: wrap)
            view.note = note
            view.onAction = { [weak self] in self?.onClick($0) }
            return view
        }
        let id = NSUserInterfaceItemIdentifier("row")
        let view =
            tableView.makeView(withIdentifier: id, owner: nil) as? DiffRowView
            ?? DiffRowView(style: style, wrap: wrap)
        view.identifier = id
        view.row = rows[row]
        view.marks = marks(of: row)
        return view
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { false }

    // MARK: The keyboard

    override var acceptsFirstResponder: Bool { true }

    /// Now, or once it is in a window, unless the editor has it.
    func focus() {
        guard !editorHasKeyboard, !isEntering else { return }
        takeKeyboard()
    }

    /// From the editor too.
    func takeKeyboard() {
        isEntering = false
        if let window { window.makeFirstResponder(self) } else { takesFocus = true }
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        // Its editor waits for a key or a click when it is back.
        if window == nil { isEntering = false }
        guard takesFocus, window != nil else { return }
        // Not while SwiftUI is drawing.
        Task { [weak self] in
            guard let self, takesFocus, let window else { return }
            takesFocus = false
            if !editorHasKeyboard, !isEntering { window.makeFirstResponder(self) }
        }
    }

    override func keyDown(with event: NSEvent) {
        guard let key = ReviewModel.Key(event), onKey(key, event.isARepeat) else {
            return super.keyDown(with: event)
        }
    }
}

extension ReviewModel.Key {
    init?(_ event: NSEvent) {
        let flags = event.modifierFlags.intersection([.command, .control, .option, .shift])
        switch (event.specialKey, event.charactersIgnoringModifiers) {
        case (_, " ") where flags == .shift: self = .pageUp
        case (.downArrow, _) where flags == .shift, (_, "J") where flags == .shift: self = .extendNext
        case (.upArrow, _) where flags == .shift, (_, "K") where flags == .shift: self = .extendPrevious
        case (.backTab, _) where flags == .shift, (.tab, _) where flags == .shift: self = .tab
        // Some keyboards have them with Option.
        case _ where [.option, [.option, .shift]].contains(flags) && ["[", "]"].contains(event.characters):
            self = .letter(event.characters == "]" ? "]" : "[")
        case _ where !flags.isEmpty: return nil
        case (.downArrow, _): self = .next
        case (.upArrow, _): self = .previous
        case (.leftArrow, _): self = .left
        case (.rightArrow, _): self = .right
        case (.tab, _): self = .tab
        case (.carriageReturn, _), (.enter, _): self = .enter
        case (.pageDown, _), (_, " "): self = .pageDown
        case (.pageUp, _): self = .pageUp
        case (_, "\u{1B}"): self = .escape
        case (nil, let text?):
            guard let letter = text.first else { return nil }
            self = .letter(letter)
        default: return nil
        }
    }
}

/// Draws one row: the line's numbers, its sign, and its text, broken where
/// the width ends.
final class DiffRowView: NSView {
    var row = DiffRow.info("") {
        didSet {
            needsDisplay = true
            setAccessibilityLabel(spoken)
        }
    }

    /// The cursor, a range or a note is on it, or the pointer.
    var marks = DiffList.RowMarks() { didSet { if marks != oldValue { needsDisplay = true } } }

    private let style: RowStyle
    private let wrap: DiffWrap

    init(style: RowStyle, wrap: DiffWrap) {
        self.style = style
        self.wrap = wrap
        super.init(frame: .zero)
        // Marks piled on a letter reach out of their line.
        clipsToBounds = true
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }

    private static let inset: CGFloat = 4

    /// Where the text begins, and what is above and below it.
    private static func layout(of row: DiffRow, _ wrap: DiffWrap) -> (x: CGFloat, above: CGFloat, below: CGFloat) {
        switch row {
        case .title: (0, 0, 8)
        case .hunk: (inset, 2, 2)
        case .info: (inset, 4, 0)
        case .heading, .note, .editor: (0, 0, 4)
        // Two numbers of five digits and a sign.
        case .line(let line):
            line.kind == "note" ? (inset, 0, 0) : (11 * wrap.advance + inset + 8 + 8, 0, 0)
        }
    }

    private static func text(of row: DiffRow) -> String {
        switch row {
        case .title(let text), .hunk(let text), .info(let text), .heading(let text): text
        case .note, .editor: ""
        case .line(let line): line.kind == "note" ? "\\ " + line.text : line.text
        }
    }

    static func height(of row: DiffRow, width: CGFloat, _ wrap: DiffWrap) -> CGFloat {
        let layout = layout(of: row, wrap)
        let lines = wrap.count(of: PlainLine(text(of: row)), width: width - layout.x - inset)
        return CGFloat(lines) * wrap.height + layout.above + layout.below
    }

    private var spoken: String {
        guard case .line(let line) = row, line.kind != "note" else { return PlainLine.shown(Self.text(of: row)) }
        let kind = ["added": "added ", "removed": "removed "][line.kind] ?? ""
        return "\(kind)line \(line.new ?? line.old ?? 0): " + PlainLine.shown(line.text)
    }

    override func draw(_ dirty: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        let layout = Self.layout(of: row, wrap)
        var color = style.text2
        var spans: [Span]?
        switch row {
        case .title: color = style.foreground
        case .info: color = style.warn
        case .heading, .note, .editor: color = style.text3
        case .hunk:
            color = style.accent
            style.accent.withAlphaComponent(0.07).setFill()
            NSBezierPath(roundedRect: bounds, xRadius: 4, yRadius: 4).fill()
        case .line(let line):
            spans = line.spans
            switch line.kind {
            case "added", "removed":
                let tone = line.kind == "added" ? style.ok : style.error
                color = style.foreground
                tone.withAlphaComponent(0.09).setFill()
                bounds.fill(using: .sourceOver)
                write(line.kind == "added" ? "+" : "−", at: 10 * wrap.advance + Self.inset + 8, tone)
            case "note": color = style.text3
            default: break
            }
            if line.kind != "note" {
                write(number: line.old, endingAt: 5 * wrap.advance)
                write(number: line.new, endingAt: 10 * wrap.advance + Self.inset)
            }
        }
        let plain = PlainLine(Self.text(of: row))
        let text = attributed(plain, color, spans)
        let ranges = wrap.ranges(of: plain, width: bounds.width - layout.x - Self.inset)
        context.saveGState()
        context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        for (index, range) in ranges.enumerated() {
            let line = CTLineCreateWithAttributedString(text.attributedSubstring(from: range))
            context.textPosition = CGPoint(x: layout.x, y: layout.above + CGFloat(index) * wrap.height + ascent)
            CTLineDraw(line, context)
        }
        context.restoreGState()
        draw(marks, style, wrap)
    }

    private var ascent: CGFloat { (wrap.height + wrap.font.ascender + wrap.font.descender) / 2 }

    private func attributed(_ plain: PlainLine, _ color: NSColor, _ spans: [Span]?) -> NSAttributedString {
        // An agent's text runs left to right, whatever it begins with.
        let direction = NSMutableParagraphStyle()
        direction.baseWritingDirection = .leftToRight
        var font = wrap.font
        if case .title = row { font = .monospacedSystemFont(ofSize: font.pointSize, weight: .semibold) }
        let source = NSMutableAttributedString(
            string: Self.text(of: row),
            attributes: [.font: font, .foregroundColor: color, .paragraphStyle: direction])
        var at = 0
        for span in spans ?? [] where span.length > 0 {
            let length = min(span.length, source.length - at)
            guard length > 0 else { break }
            if let color = style.syntax[span.role] {
                source.addAttribute(.foregroundColor, value: color, range: NSRange(location: at, length: length))
            }
            at += length
        }
        for edit in plain.edits.reversed() {
            source.replaceCharacters(in: edit.range, with: edit.text)
            if edit.isUnseen {
                source.addAttribute(
                    .foregroundColor, value: style.warn,
                    range: NSRange(location: edit.range.location, length: edit.text.utf16.count))
            }
        }
        return source
    }

    private func write(number: Int?, endingAt x: CGFloat) {
        guard let number else { return }
        let text = String(number)
        write(text, at: x - CGFloat(text.count) * wrap.advance, style.text3)
    }

    private func write(_ text: String, at x: CGFloat, _ color: NSColor) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.saveGState()
        context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        context.textPosition = CGPoint(x: x, y: ascent)
        CTLineDraw(
            CTLineCreateWithAttributedString(
                NSAttributedString(string: text, attributes: [.font: wrap.font, .foregroundColor: color])), context)
        context.restoreGState()
    }
}
