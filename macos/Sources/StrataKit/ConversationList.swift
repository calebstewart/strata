import AppKit

/// A row, measured: its text and where that goes.
private nonisolated struct Laid: @unchecked Sendable {
    var id: String
    var content: RowContent
    var text: NSRect
    /// Behind the text, for a prompt.
    var bubble: NSRect?
    var height: CGFloat
    /// It waits for the user: a card is drawn, not the text.
    var isCard = false
}

/// A conversation, as a table with one text view per row. SwiftUI's lists
/// lose frames and their place in long ones; this does not (#617).
final class ConversationList: NSView, NSTableViewDataSource, NSTableViewDelegate {
    /// From the window's edge to the text, as in the rest of the window.
    nonisolated static let margin: CGFloat = 20
    private nonisolated static let gap: CGFloat = 12

    var onAction: (RowAction) -> Void = { _ in }
    /// The card of a row that waits for the user.
    var card: (Item) -> Card? = { _ in nil }
    /// The user scrolled up to the first row.
    var onEarlier: () -> Void = {}
    /// Typing here belongs in the reply box.
    var onKey: (NSEvent) -> Void = { _ in }

    private let writer: RowWriter
    private let scroll = NSScrollView()
    private let table = CardTable()
    private var conversation = Conversation()
    private var rows: [Laid] = []
    /// What the rows say, for the tests.
    var texts: [String] { rows.map(\.content.text.string) }
    /// Kept while their rows wait, with what is typed in them.
    private var cards: [String: CardHost] = [:]
    private var width: CGFloat = 0
    /// Follow what arrives: the user is at the end.
    private(set) var isPinned = true
    private var isAdjusting = false

    init(theme: Theme) {
        writer = RowWriter(style: RowStyle(theme))
        super.init(frame: .zero)
        let column = NSTableColumn(identifier: .init("row"))
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.headerView = nil
        table.style = .plain
        table.intercellSpacing = .zero
        table.backgroundColor = .clear
        table.selectionHighlightStyle = .none
        table.refusesFirstResponder = true
        table.usesAutomaticRowHeights = false
        table.dataSource = self
        table.delegate = self
        table.setAccessibilityLabel("Conversation")
        scroll.documentView = table
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.automaticallyAdjustsContentInsets = false
        scroll.contentView.postsBoundsChangedNotifications = true
        addSubview(scroll)
        NotificationCenter.default.addObserver(
            self, selector: #selector(scrolled), name: NSView.boundsDidChangeNotification,
            object: scroll.contentView)
    }

    required init?(coder: NSCoder) { nil }

    // MARK: Changes

    func show(_ conversation: Conversation, _ change: Conversation.Change) {
        self.conversation = conversation
        guard width > 0 else { return }
        switch change {
        case .none:
            break
        case .all:
            keepingPlace {
                for card in cards.values { card.keepKeyboard() }
                rows = measure(conversation.rows)
                let ids = Set(rows.lazy.filter(\.isCard).map(\.id))
                cards = cards.filter { ids.contains($0.key) }
                table.reloadData()
            }
        case .appended:
            let new = measure(Array(conversation.rows[rows.count...]))
            keepingPlace {
                let from = rows.count + 1
                rows += new
                table.insertRows(at: IndexSet(from..<from + new.count))
            }
        case .prepended(let count):
            keepingPlace {
                rows = measure(Array(conversation.rows[..<count])) + rows
                table.insertRows(at: IndexSet(1..<count + 1))
                reload(0)
            }
        case .row(let id):
            guard let index = rows.lastIndex(where: { $0.id == id }) else { return }
            keepingPlace {
                rows[index] = measure([conversation.rows[index]])[0]
                reload(index + 1)
            }
        }
    }

    /// Redraws a row that was opened or closed. What is on screen stays, even
    /// at the end: the user is reading it.
    func reopen(_ conversation: Conversation, row id: String) {
        isPinned = false
        show(conversation, .row(id))
        isPinned = isAtEnd
    }

    private func reload(_ row: Int) {
        table.noteHeightOfRows(withIndexesChanged: [row])
        table.reloadData(forRowIndexes: [row], columnIndexes: [0])
    }

    // MARK: Place

    private var isAtEnd: Bool {
        let clip = scroll.contentView
        return clip.bounds.maxY >= table.frame.maxY - 8
    }

    /// Runs `change` and puts the first row on screen back where it was, or
    /// the end at the end.
    private func keepingPlace(_ change: () -> Void) {
        let clip = scroll.contentView
        // Not the note above them, which stays the first.
        let top = max(1, table.row(at: NSPoint(x: 1, y: max(0, clip.bounds.minY))))
        let id = top <= rows.count ? rows[top - 1].id : nil
        let offset = id == nil ? 0 : clip.bounds.minY - table.rect(ofRow: top).minY
        isAdjusting = true
        NSAnimationContext.runAnimationGroup { context in
            context.duration = 0
            context.allowsImplicitAnimation = false
            change()
        }
        table.layoutSubtreeIfNeeded()
        if isPinned {
            toEnd()
        } else if let id, let row = rows.firstIndex(where: { $0.id == id }) {
            move(to: table.rect(ofRow: row + 1).minY + offset)
        }
        isAdjusting = false
    }

    private func toEnd() {
        move(to: table.frame.maxY - scroll.contentView.bounds.height)
    }

    private func move(to y: CGFloat) {
        let clip = scroll.contentView
        clip.scroll(to: NSPoint(x: 0, y: max(0, min(y, table.frame.maxY - clip.bounds.height))))
        scroll.reflectScrolledClipView(clip)
    }

    @objc private func scrolled() {
        guard !isAdjusting else { return }
        isPinned = isAtEnd
        if !isPinned, scroll.contentView.bounds.minY < 400 { onEarlier() }
    }

    override func layout() {
        super.layout()
        guard bounds.width > 0, bounds.height > 0 else { return }
        isAdjusting = true
        scroll.frame = bounds
        table.sizeLastColumnToFit()
        isAdjusting = false
        if abs(bounds.width - width) > 0.5 {
            width = bounds.width
            show(conversation, .all)
        } else if isPinned {
            isAdjusting = true
            toEnd()
            isAdjusting = false
        }
    }

    // MARK: Measuring

    private var inner: CGFloat { max(120, width - 2 * Self.margin) }

    /// The card's height, or `nil` when the row is only text.
    private func measureCard(of item: Item, in inner: CGFloat) -> CGFloat? {
        guard let card = card(item) else {
            cards[item.id] = nil
            return nil
        }
        if cards[item.id]?.model !== card.model {
            let id = item.id
            cards[id] = CardHost(card) { [weak self] in self?.resized(id, to: $0) }
        }
        return cards[item.id]?.height(in: inner)
    }

    /// What is in a card changed.
    private func resized(_ id: String, to height: CGFloat) {
        guard let index = rows.lastIndex(where: { $0.id == id }), rows[index].isCard,
            abs(rows[index].height - Self.gap - height) > 0.5
        else { return }
        keepingPlace {
            rows[index].height = height + Self.gap
            table.noteHeightOfRows(withIndexesChanged: [index + 1])
        }
    }

    private func measure(_ items: [Item]) -> [Laid] {
        let inner = inner
        let brief = conversation.brief
        let jobs = items.map { item in
            (
                item,
                RowWriter.Context(
                    result: item.toolUseId.flatMap { conversation.results[$0] },
                    outcome: item.request.flatMap { conversation.outcomes[$0.id.text] }
                        ?? item.held.flatMap { conversation.outcomes["held:" + $0.key] },
                    full: item.toolUseId.flatMap { conversation.full[$0] },
                    failure: item.toolUseId.flatMap { conversation.failures[$0] },
                    expanded: conversation.expanded, isBrief: item.id == brief, width: inner)
            )
        }
        let writer = writer
        nonisolated(unsafe) let laid = UnsafeMutablePointer<Laid?>.allocate(capacity: jobs.count)
        laid.initialize(repeating: nil, count: jobs.count)
        defer {
            laid.deinitialize(count: jobs.count)
            laid.deallocate()
        }
        // A long conversation on one core would keep the window waiting.
        DispatchQueue.concurrentPerform(iterations: jobs.count) { index in
            let (item, context) = jobs[index]
            laid[index] = Self.lay(
                writer.content(of: item, context), of: item, in: inner, context, writer)
        }
        return (0..<jobs.count).compactMap { index in
            guard var row = laid[index] else { return nil }
            if let height = measureCard(of: items[index], in: inner) {
                row.isCard = true
                row.height = height + Self.gap
            }
            return row
        }
    }

    private nonisolated static func lay(
        _ content: RowContent, of item: Item, in inner: CGFloat, _ context: RowWriter.Context,
        _ writer: RowWriter
    ) -> Laid {
        var content = content
        let isBubble = content.shape == .bubble
        let widest = (inner * content.share).rounded(.down) - (isBubble ? 24 : 0)
        var ruler = Ruler(content.text, width: widest)
        if isBubble {
            let part = item.id + ":all"
            let fold = RowWriter.promptFold
            let folds = content.folds ?? content.text.length
            let lines = ruler.lineEnds.filter { $0 <= folds + 1 }
            if lines.count > fold.over, !context.isBrief {
                let open = context.expanded.contains(part)
                let cut = NSMutableAttributedString(attributedString: content.text)
                if !open {
                    let end = lines[fold.keeps - 1]
                    cut.deleteCharacters(in: NSRange(location: end, length: folds - end))
                }
                // What follows begins with the newline that ends it.
                var end = open ? folds : lines[fold.keeps - 1]
                while !open, end > 0,
                    ["\n", "\u{2028}"].contains(
                        (cut.string as NSString).substring(with: NSRange(location: end - 1, length: 1)))
                {
                    end -= 1
                    cut.deleteCharacters(in: NSRange(location: end, length: 1))
                }
                cut.insert(writer.fold(part, open: open, hidden: lines.count - fold.keeps), at: end)
                content.text = cut
                ruler = Ruler(cut, width: widest)
            }
        }
        let size = ruler.size
        if isBubble {
            let width = min(widest, size.width.rounded(.up) + 1)
            let box = NSRect(
                x: margin + inner - width - 24, y: 0, width: width + 24, height: size.height + 16)
            return Laid(
                id: item.id, content: content, text: box.insetBy(dx: 12, dy: 8), bubble: box,
                height: box.height + gap)
        }
        return Laid(
            id: item.id, content: content,
            text: NSRect(x: margin, y: 0, width: widest, height: size.height),
            height: size.height + (content.copyBelow ? 22 : 0) + gap)
    }

    // MARK: Table

    func numberOfRows(in tableView: NSTableView) -> Int { rows.count + 1 }

    /// The first row is the space above the conversation, and its note.
    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        if row == 0 { return conversation.note == nil ? 16 : 44 }
        return max(1, rows[row - 1].height)
    }

    func tableView(_ tableView: NSTableView, shouldSelectRow row: Int) -> Bool { false }

    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        if row == 0 {
            let note = NSTextField(wrappingLabelWithString: conversation.note ?? "")
            note.font = writer.style.hint
            note.textColor = conversation.error == nil ? writer.style.text3 : writer.style.error
            let view = NSView()
            note.frame = NSRect(x: Self.margin - 2, y: 6, width: width - 2 * Self.margin, height: 20)
            note.autoresizingMask = [.width]
            view.addSubview(note)
            return view
        }
        let laid = rows[row - 1]
        if laid.isCard, let card = cards[laid.id] {
            let view = CardRow()
            card.view.frame = NSRect(x: Self.margin, y: 0, width: inner, height: laid.height - Self.gap)
            card.view.autoresizingMask = [.height]
            view.addSubview(card.view)
            return view
        }
        let id = NSUserInterfaceItemIdentifier("text")
        let view = table.makeView(withIdentifier: id, owner: nil) as? RowView ?? RowView(style: writer.style)
        view.identifier = id
        view.onAction = { [weak self] in self?.onAction($0) }
        view.text.onKey = { [weak self] in self?.onKey($0) }
        view.show(laid.content, text: laid.text, bubble: laid.bubble)
        return view
    }
}

/// Its cards' fields take the keyboard at the first click, though a row is
/// never selected.
private final class CardTable: NSTableView {
    override func validateProposedFirstResponder(_ responder: NSResponder, for event: NSEvent?) -> Bool {
        true
    }
}

private final class CardRow: NSView {
    override var isFlipped: Bool { true }
}

/// Lays text out as a row's text view will.
nonisolated struct Ruler {
    private let storage: NSTextStorage
    private let manager = NSLayoutManager()
    private let container: NSTextContainer

    init(_ text: NSAttributedString, width: CGFloat) {
        storage = NSTextStorage(attributedString: text)
        container = NSTextContainer(size: NSSize(width: width, height: .greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
        manager.ensureLayout(for: container)
    }

    var size: NSSize {
        let used = manager.usedRect(for: container)
        return NSSize(width: used.maxX, height: used.maxY.rounded(.up))
    }

    /// Where each line, as drawn, ends.
    var lineEnds: [Int] {
        var ends: [Int] = []
        manager.enumerateLineFragments(
            forGlyphRange: NSRange(location: 0, length: manager.numberOfGlyphs)
        ) { _, _, _, glyphs, _ in
            ends.append(NSMaxRange(manager.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)))
        }
        return ends
    }
}

/// One row: its text, the bubble behind it, and copy buttons while the
/// pointer is over it.
private final class RowView: NSView {
    let text = RowTextView.make()
    var onAction: (RowAction) -> Void = { _ in }

    private let style: RowStyle
    private var bubble: NSRect?
    private var content: RowContent?
    private let copyRow: CopyButton
    private let copyCode: CopyButton

    init(style: RowStyle) {
        self.style = style
        copyRow = CopyButton(style: style)
        copyCode = CopyButton(style: style)
        super.init(frame: .zero)
        text.linkTextAttributes = [
            .foregroundColor: style.accent, .underlineStyle: NSUnderlineStyle.single.rawValue,
            .cursor: NSCursor.pointingHand,
        ]
        text.selectedTextAttributes = [
            .backgroundColor: style.accent, .foregroundColor: style.background,
        ]
        text.onAction = { [weak self] in self?.onAction($0) }
        addSubview(text)
        addSubview(copyRow)
        addSubview(copyCode)
        addTrackingArea(
            NSTrackingArea(
                rect: .zero, options: [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow, .inVisibleRect],
                owner: self))
    }

    required init?(coder: NSCoder) { nil }

    override var isFlipped: Bool { true }

    func show(_ content: RowContent, text frame: NSRect, bubble: NSRect?) {
        self.content = content
        self.bubble = bubble
        text.frame = frame
        text.textStorage?.setAttributedString(content.text)
        copyRow.hide()
        copyCode.hide()
        needsDisplay = true
    }

    override func draw(_ dirty: NSRect) {
        guard let bubble else { return }
        style.surfaceHigh.setFill()
        let path = NSBezierPath(roundedRect: bubble, xRadius: 12, yRadius: 12)
        path.fill()
        // The corner it comes from.
        NSBezierPath(
            roundedRect: NSRect(x: bubble.maxX - 14, y: bubble.maxY - 14, width: 14, height: 14),
            xRadius: 4, yRadius: 4
        ).fill()
    }

    override func mouseMoved(with event: NSEvent) { pointer(at: event) }
    override func mouseEntered(with event: NSEvent) { pointer(at: event) }

    override func mouseExited(with event: NSEvent) {
        copyRow.hide()
        copyCode.hide()
    }

    private func pointer(at event: NSEvent) {
        guard let content else { return }
        if let copy = content.copy, !copy.isEmpty {
            copyRow.show(copy, label: content.copyBelow ? "copy message" : nil)
            let size = copyRow.frame.size
            let frame = text.frame
            if content.copyBelow {
                copyRow.setFrameOrigin(NSPoint(x: frame.minX - 4, y: frame.maxY + 2))
            } else if let bubble {
                copyRow.setFrameOrigin(
                    NSPoint(x: bubble.minX - size.width - 8, y: bubble.midY - size.height / 2))
            } else {
                copyRow.setFrameOrigin(NSPoint(x: frame.maxX - size.width - 2, y: frame.minY))
            }
        }
        let point = text.convert(event.locationInWindow, from: nil)
        if let (box, frame) = text.codeBox(at: point), let source = box.source {
            copyCode.show(source, label: nil)
            copyCode.setFrameOrigin(
                convert(NSPoint(x: frame.maxX - 28, y: frame.minY + 3), from: text))
        } else {
            copyCode.hide()
        }
    }
}

/// Copies something, and says that it did.
private final class CopyButton: NSButton {
    private var payload = ""
    private var label: String?
    private let style: RowStyle

    init(style: RowStyle) {
        self.style = style
        super.init(frame: .zero)
        isBordered = false
        refusesFirstResponder = true
        font = .systemFont(ofSize: 12)
        contentTintColor = style.text3
        target = self
        action = #selector(copyPayload)
        toolTip = "Copy"
        setAccessibilityLabel("Copy")
        isHidden = true
    }

    required init?(coder: NSCoder) { nil }

    func show(_ payload: String, label: String?) {
        guard isHidden || payload != self.payload else { return }
        self.payload = payload
        self.label = label
        draw(copied: false)
        isHidden = false
    }

    func hide() { isHidden = true }

    private func draw(copied: Bool) {
        image = NSImage(systemSymbolName: copied ? "checkmark" : "doc.on.doc", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 11, weight: .regular))
        contentTintColor = copied ? style.ok : style.text3
        attributedTitle = NSAttributedString(
            string: label.map { " " + (copied ? "copied" : $0) } ?? "",
            attributes: [.font: NSFont.systemFont(ofSize: 12), .foregroundColor: copied ? style.ok : style.text3])
        imagePosition = label == nil ? .imageOnly : .imageLeading
        sizeToFit()
        setFrameSize(NSSize(width: max(22, frame.width), height: 18))
    }

    @objc private func copyPayload() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(payload, forType: .string)
        draw(copied: true)
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(1.2))
            self?.draw(copied: false)
        }
    }
}

/// A row's text. It can be selected and copied, as plain text; a click runs
/// its action; and typing goes to the reply box.
final class RowTextView: NSTextView, NSTextViewDelegate {
    var onAction: (RowAction) -> Void = { _ in }
    var onKey: (NSEvent) -> Void = { _ in }

    /// With TextKit 1, which is what draws boxes and tables.
    static func make() -> RowTextView {
        let view = RowTextView(usingTextLayoutManager: false)
        view.isEditable = false
        view.isSelectable = true
        view.isRichText = true
        view.drawsBackground = false
        view.textContainerInset = .zero
        view.textContainer?.lineFragmentPadding = 0
        view.textContainer?.widthTracksTextView = true
        view.isVerticallyResizable = false
        view.isHorizontallyResizable = false
        view.isAutomaticLinkDetectionEnabled = false
        view.delegate = view
        return view
    }

    override var writablePasteboardTypes: [NSPasteboard.PasteboardType] { [.string] }

    override func writeSelection(
        to board: NSPasteboard, type: NSPasteboard.PasteboardType
    ) -> Bool {
        let text = selectedRanges.map { (string as NSString).substring(with: $0.rangeValue) }
            .joined(separator: "\n")
        return board.setString(
            text.replacing("\u{2028}", with: "\n").replacing("\u{200B}", with: ""), forType: type)
    }

    func textView(_ view: NSTextView, clickedOnLink link: Any, at index: Int) -> Bool {
        // The agent chose the address, so a plain click does not go there.
        if NSApp.currentEvent?.modifierFlags.contains(.command) == true, let url = link as? URL {
            NSWorkspace.shared.open(url)
        }
        return true
    }

    override func mouseDown(with event: NSEvent) {
        let before = selectedRange().length
        // Returns once the button is up.
        super.mouseDown(with: event)
        guard event.clickCount == 1, before == 0, selectedRange().length == 0,
            let index = character(at: convert(event.locationInWindow, from: nil))
        else { return }
        if event.modifierFlags.contains(.command) {
            // A link's click was its delegate's. This is one that is only text.
            if textStorage?.attribute(.link, at: index, effectiveRange: nil) == nil,
                let url = Markup.address(in: string, at: index)
            {
                NSWorkspace.shared.open(url)
            }
            return
        }
        guard let action = textStorage?.attribute(.rowAction, at: index, effectiveRange: nil) as? RowAction
        else { return }
        onAction(action)
    }

    private func character(at point: NSPoint) -> Int? {
        guard let layoutManager, let textContainer, layoutManager.numberOfGlyphs > 0 else { return nil }
        let glyph = layoutManager.glyphIndex(for: point, in: textContainer)
        let line = layoutManager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: nil)
        guard line.contains(point) else { return nil }
        return layoutManager.characterIndexForGlyph(at: glyph)
    }

    /// The code block under `point`, and where it is.
    func codeBox(at point: NSPoint) -> (BoxBlock, NSRect)? {
        guard let layoutManager, let textContainer, let textStorage, textStorage.length > 0 else {
            return nil
        }
        let glyph = layoutManager.glyphIndex(for: point, in: textContainer)
        let index = min(layoutManager.characterIndexForGlyph(at: glyph), textStorage.length - 1)
        let style = textStorage.attribute(.paragraphStyle, at: index, effectiveRange: nil)
        for case let box as BoxBlock in (style as? NSParagraphStyle)?.textBlocks ?? []
        where box.source != nil {
            let range = textStorage.range(of: box, at: index)
            let glyphs = layoutManager.glyphRange(forCharacterRange: range, actualCharacterRange: nil)
            let frame = box.box(in: layoutManager.boundsRect(for: box, glyphRange: glyphs))
            if frame.contains(point) { return (box, frame) }
        }
        return nil
    }

    override func keyDown(with event: NSEvent) {
        if event.modifierFlags.isDisjoint(with: [.command, .control]) {
            onKey(event)
        } else {
            super.keyDown(with: event)
        }
    }

    override func resignFirstResponder() -> Bool {
        setSelectedRange(NSRange(location: 0, length: 0))
        return super.resignFirstResponder()
    }
}
