import AppKit

/// The look of a conversation's rows: the theme's colours, and the system's
/// fonts at the sizes nix/theme.nix gives.
nonisolated struct RowStyle: @unchecked Sendable {
    let foreground, text2, text3, muted, surface, surfaceHigh, background: NSColor
    let accent, notify, attention, ok, warn, error: NSColor
    let syntax: [String: NSColor]

    let body = NSFont.systemFont(ofSize: 14)
    let strong = NSFont.systemFont(ofSize: 14, weight: .semibold)
    let title = NSFont.systemFont(ofSize: 18, weight: .semibold)
    let label = NSFont.systemFont(ofSize: 13, weight: .medium)
    let hint = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)

    init(_ theme: Theme) {
        foreground = NSColor(hex: theme.foreground)
        text2 = NSColor(hex: theme.text2)
        text3 = NSColor(hex: theme.text3)
        muted = NSColor(hex: theme.muted)
        surface = NSColor(hex: theme.surface)
        surfaceHigh = NSColor(hex: theme.surfaceHigh)
        background = NSColor(hex: theme.background)
        accent = NSColor(hex: theme.accent)
        notify = NSColor(hex: theme.notify)
        attention = NSColor(hex: theme.attention)
        ok = NSColor(hex: theme.ok)
        warn = NSColor(hex: theme.warn)
        error = NSColor(hex: theme.error)
        syntax = [
            "keyword": NSColor(hex: theme.syntaxKeyword), "type": NSColor(hex: theme.syntaxType),
            "function": NSColor(hex: theme.syntaxFunction),
            "string": NSColor(hex: theme.syntaxString),
            "constant": NSColor(hex: theme.syntaxConstant),
            "meta": NSColor(hex: theme.syntaxMeta), "comment": text3, "gutter": text3, "added": ok,
            "removed": error, "hunk": accent,
        ]
    }
}

/// A box around paragraphs, drawn behind them.
nonisolated final class BoxBlock: NSTextBlock {
    var fill: NSColor?
    var stroke: NSColor?
    var radius: CGFloat = 8
    /// A stripe down its left side.
    var stripe: NSColor?
    var stripeWidth: CGFloat = 2
    /// A code block's language, in its corner.
    var tag: NSAttributedString?
    /// What its copy button copies.
    var source: String?

    init(padding: NSEdgeInsets) {
        super.init()
        // Without a width of its own it is as narrow as one letter.
        setContentWidth(100, type: .percentageValueType)
        for (edge, width) in [
            (NSRectEdge.minX, padding.left), (.maxX, padding.right), (.minY, padding.top),
            (.maxY, padding.bottom),
        ] {
            setWidth(width, type: .absoluteValueType, for: .padding, edge: edge)
        }
    }

    required init?(coder: NSCoder) { nil }

    func setMargin(left: CGFloat = 0, top: CGFloat = 0) {
        setWidth(left, type: .absoluteValueType, for: .margin, edge: .minX)
        setWidth(top, type: .absoluteValueType, for: .margin, edge: .minY)
    }

    /// The box, in the bounds the layout gave it with its margins.
    func box(in bounds: NSRect) -> NSRect {
        let left = width(for: .margin, edge: .minX), top = width(for: .margin, edge: .minY)
        return NSRect(
            x: bounds.minX + left, y: bounds.minY + top, width: bounds.width - left,
            height: bounds.height - top)
    }

    override func drawBackground(
        withFrame frame: NSRect, in view: NSView?, characterRange: NSRange,
        layoutManager: NSLayoutManager
    ) {
        let box = box(in: frame)
        if fill != nil || stroke != nil {
            let shape = NSBezierPath(
                roundedRect: box.insetBy(dx: 0.5, dy: 0.5), xRadius: radius, yRadius: radius)
            fill?.setFill()
            if fill != nil { shape.fill() }
            stroke?.setStroke()
            if stroke != nil { shape.stroke() }
        }
        if let stripe {
            stripe.setFill()
            NSBezierPath(
                roundedRect: NSRect(x: box.minX, y: box.minY, width: stripeWidth, height: box.height),
                xRadius: stripeWidth / 2, yRadius: stripeWidth / 2
            ).fill()
        }
        if let tag {
            tag.draw(at: NSPoint(x: box.maxX - 34 - tag.size().width, y: box.minY + 5))
        }
    }
}

/// What a click on some text in a row does.
nonisolated enum RowAction: Hashable, Sendable {
    /// Opens or closes the row or a part of it.
    case toggle(String)
    /// Fetches the tool call whole.
    case fetch(String)
}

/// A row as drawn: its text, and how that sits in the row.
nonisolated struct RowContent: @unchecked Sendable {
    enum Shape { case plain, bubble }

    var text: NSAttributedString
    var shape = Shape.plain
    /// How much of the text folds when it is long, from its start. All of it,
    /// unless something else follows.
    var folds: Int?
    /// How much of the row's width it may take.
    var share: CGFloat = 1
    /// What the row's copy button copies.
    var copy: String?
    /// A line under the text for the copy button.
    var copyBelow = false
}

extension NSAttributedString.Key {
    nonisolated static let rowAction = NSAttributedString.Key("strata.action")
}

/// Turns a conversation's items into text. Everything in them comes from the
/// agent or its tools: it is text here, never HTML, and no image is loaded.
nonisolated struct RowWriter: Sendable {
    static let codeFold = (over: 15, keeps: 12)
    static let promptFold = (over: 20, keeps: 12)

    let style: RowStyle

    /// What a row needs besides its item.
    struct Context: Sendable {
        var result: Item?
        var outcome: String?
        var full: FullCall?
        var failure: String?
        var expanded: Set<String> = []
        /// The prompt is the brief of a session started from intake.
        var isBrief = false
        /// Of the row's text, at most.
        var width: CGFloat = 800
    }

    func content(of item: Item, _ context: Context) -> RowContent {
        let page = Page(style: style)
        let open = context.expanded.contains(item.id)
        switch item.kind {
        case .prompt:
            for attachment in item.attachments ?? [] {
                page.line("⌕ \(attachment.name ?? "attachment")", style.hint, style.text2)
            }
            if context.isBrief {
                brief(item, on: page, context, open: open)
            } else if item.text?.isEmpty == false || (item.receipts ?? []).isEmpty && !item.hasNotes {
                markdown(item, on: page, context)
            }
            let folds = item.hasNotes ? page.text.length : nil
            if let sent = item.designNotes { notes(sent, on: page) }
            if let sent = item.reviewNotes { notes(sent, on: page) }
            let notes = [item.via == "phone" ? "from phone" : nil, strataLine(item.strata)]
            for note in notes.compactMap(\.self) { page.line(note, style.hint, style.text3) }
            for receipt in item.receipts ?? [] {
                let isQuiet = ["declined", "proposal_closed"].contains(receipt.status)
                page.line(
                    (isQuiet ? "" : receipt.ok ? "✓ " : "✕ ") + receipt.text, style.hint,
                    isQuiet ? style.text3 : receipt.ok ? style.ok : style.error)
                if let address = GithubReceipt.page(receipt.url) {
                    page.add(
                        NSMutableAttributedString(
                            string: "open on GitHub ↗",
                            attributes: [
                                .font: style.hint, .foregroundColor: style.text3, .link: address,
                                .toolTip: "\(address.absoluteString)\n⌘-click to open",
                            ]))
                }
            }
            return RowContent(text: page.text, shape: .bubble, folds: folds, share: 0.8, copy: copied(item))
        case .reply:
            markdown(item, on: page, context)
            return RowContent(text: page.text, share: 0.92, copy: item.text, copyBelow: true)
        case .toolCall:
            return toolCall(item, context, open: open, on: page)
        case .notice:
            let markdown = !(item.blocks ?? []).isEmpty
            let color =
                switch item.status {
                case "failed": style.error
                case "warn": style.warn
                default: style.text3
                }
            let cut = item.truncated == true && !markdown ? " …" : ""
            let detail = item.detail ?? ""
            page.line(
                (item.text ?? "") + cut, style.hint, color,
                action: detail.isEmpty ? nil : .toggle(item.id))
            if open, !detail.isEmpty {
                page.boxed(detailBox(top: 4)) {
                    if markdown {
                        blocks(item.blocks ?? [], of: item.id, on: page, context)
                    } else {
                        page.lines(detail, style.hint, style.text2)
                    }
                    if item.truncated == true { page.line("Cut short.", style.hint, style.text3) }
                }
            }
            return RowContent(text: page.text)
        case .peerMessage:
            return peerMessage(item, context, open: open, on: page)
        case .commandOutput:
            page.boxed(detailBox()) {
                page.lines(
                    (item.output ?? "") + (item.truncated == true ? " …" : ""), style.hint,
                    item.isError == true ? style.error : style.foreground)
            }
            return RowContent(text: page.text, copy: item.output)
        case .interrupted:
            page.line("Interrupted.", style.hint, style.text3)
        case .result:
            let failed = item.isError == true
            page.line(turnEnd(item), style.hint, failed ? style.error : style.text3)
        case .request:
            let what =
                switch item.request?.kind {
                case "design", "plan": ""
                case "question": "Question: "
                default: "Permission: "
                }
            let about = what + (item.request?.summary ?? item.request?.tool ?? "")
            page.line(
                about.replacing("\n", with: " ") + " · " + (context.outcome ?? "waiting"), style.hint,
                style.text3)
        case .peerHeld:
            let from = item.held?.from ?? "another session"
            if let outcome = context.outcome {
                let isDelivered = outcome == "delivered"
                page.line(
                    (isDelivered ? "✉" : "✗") + " Message from \(from) " + Self.end(ofHeld: outcome),
                    style.hint, isDelivered ? style.text3 : style.error)
            } else {
                page.line(
                    "✉ Message from \(from) is held · show", style.hint, style.attention,
                    action: .toggle(item.id + ":away"))
            }
        case .peerHeldClosed, .toolResult, .requestClosed:
            page.line(
                "✉ Message from \(item.from ?? "another session"): \(item.outcome ?? "gone")",
                style.hint, style.text3)
        }
        return RowContent(text: page.text)
    }

    /// The line under a long prompt.
    func fold(_ part: String, open: Bool, hidden: Int) -> NSAttributedString {
        let layout = NSMutableParagraphStyle()
        layout.paragraphSpacingBefore = 8
        return NSAttributedString(
            string: open ? "\nShow less" : "\nShow \(hidden) more lines",
            attributes: [
                .font: style.label, .foregroundColor: style.text3, .paragraphStyle: layout,
                .rowAction: RowAction.toggle(part), .cursor: NSCursor.pointingHand,
            ])
    }

    private static func end(ofHeld outcome: String) -> String {
        switch outcome {
        case "delivered": "delivered."
        case "expired": "expired before it was delivered."
        case "refused": "was refused."
        case "discarded": "was discarded."
        case "ended": "went with its session, undelivered."
        default: "was dropped."
        }
    }

    private func turnEnd(_ item: Item) -> String {
        if item.isError == true {
            return "The turn failed" + (item.text.map { ": " + $0 } ?? ".")
        }
        var parts = ["Turn done"]
        if let turns = item.numTurns { parts.append(turns == 1 ? "1 step" : "\(turns) steps") }
        if let cost = item.costUsd {
            parts.append(String(format: "$%.2f so far (estimate)", cost))
        }
        return parts.joined(separator: " · ")
    }

    private func strataLine(_ kind: String?) -> String? {
        switch kind {
        case nil, "": nil
        case "resumed": "↻ Resumed: project state refreshed"
        case "parked": "Parked: asked for a title and brief"
        case "idle": "Parked after 4 hours idle"
        default: "strata added context"
        }
    }

    /// Folded to its first line (shell/agents/BriefBubble.qml).
    private func brief(_ item: Item, on page: Page, _ context: Context, open: Bool) {
        page.line("brief · from project intake", style.hint, style.accent)
        let lines = (item.text ?? "").split(separator: "\n", omittingEmptySubsequences: false)
        let more = lines.dropFirst().count { !$0.allSatisfy(\.isWhitespace) }
        if open || more == 0 {
            markdown(item, on: page, context)
        } else {
            page.line(String(lines[0]), style.body, style.foreground)
        }
        if more > 0 {
            page.line(
                open ? "show less" : "… \(more) more \(more == 1 ? "line" : "lines")", style.label,
                style.text3, action: .toggle(item.id))
        }
    }

    /// The notes a prompt carried, each in a box (shell/agents/PromptNotes.qml).
    private func notes(_ sent: Item.SentNotes, on page: Page) {
        page.line(sent.heading, style.hint, style.attention, isCut: true)
        for (index, note) in sent.notes.enumerated() {
            let box = detailBox(top: 4)
            box.stroke = style.attention.withAlphaComponent(0.45)
            page.boxed(box) {
                page.line("\(index + 1)  \(note.place)", style.hint, style.text3, isCut: true)
                page.lines(note.note, style.body, style.foreground)
            }
        }
    }

    /// And those on lines of its diff (shell/agents/PromptReviewNotes.qml).
    private func notes(_ sent: Item.SentReviewNotes, on page: Page) {
        page.line(sent.heading, style.hint, style.attention, isCut: true)
        for (index, note) in sent.notes.enumerated() {
            let box = detailBox(top: 4)
            box.stroke = style.attention.withAlphaComponent(0.45)
            page.boxed(box) {
                page.line("\(index + 1)  \(note.place)", style.hint, style.text3, isCut: true)
                let code = BoxBlock(padding: NSEdgeInsets(top: 2, left: 8, bottom: 2, right: 8))
                code.fill = style.surfaceHigh.withAlphaComponent(0.6)
                code.radius = 4
                code.setMargin(top: 4)
                page.boxed(code) {
                    for line in note.lines.prefix(Item.SentReviewNotes.Note.most) {
                        let color = ["added": style.ok, "removed": style.error][line.kind] ?? style.text2
                        page.line(line.shown, style.hint, color, isCut: true)
                    }
                    if note.hidden > 0 { page.line("+\(note.hidden) more", style.hint, style.text3) }
                }
                page.lines(PlainLine.shown(note.note), style.body, style.foreground)
            }
        }
    }

    private func copied(_ item: Item) -> String? {
        guard item.hasNotes else { return item.text }
        let design = item.designNotes.map { [$0.heading] + $0.notes.map { "\($0.place)\n\($0.note)" } } ?? []
        let texts = [item.text ?? ""] + design + (item.reviewNotes?.copied ?? [])
        return texts.filter { !$0.isEmpty }.joined(separator: "\n\n")
    }

    private func detailBox(top: CGFloat = 0) -> BoxBlock {
        let box = BoxBlock(padding: NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12))
        box.fill = style.surface
        box.setMargin(top: top)
        return box
    }

    private func card(_ stripe: NSColor) -> BoxBlock {
        let box = detailBox()
        box.stroke = style.surfaceHigh
        box.stripe = stripe
        box.stripeWidth = 3
        return box
    }

    // MARK: Tool calls

    private func toolCall(_ item: Item, _ context: Context, open: Bool, on page: Page) -> RowContent {
        let failed = context.result?.isError == true
        let sent = item.tool == "SendMessage"
        let (mark, color) =
            failed
            ? ("✗", style.error)
            : sent
                ? ("✉", style.accent)
                : context.result == nil ? ("…", style.accent) : ("✓", style.ok)
        let line = NSMutableAttributedString(
            string: mark + " ", attributes: [.font: style.hint, .foregroundColor: color])
        line.append(
            NSAttributedString(
                string: (item.summary ?? item.tool ?? "").replacing("\n", with: " ")
                    .replacing("↩", with: "↩\u{FE0E}"),
                attributes: [.font: style.hint, .foregroundColor: open ? style.text2 : style.text3]))
        page.add(line, action: .toggle(item.id)) { $0.lineBreakMode = .byTruncatingTail }

        let input = context.full?.input ?? item.input
        let output = context.full?.output ?? context.result?.output
        if open {
            page.boxed(detailBox(top: 4)) {
                detail(item, context, input: input, output: output, on: page)
            }
        }
        let copied = [item.summary ?? item.tool, input?.pretty, output]
        return RowContent(
            text: page.text,
            copy: copied.compactMap(\.self).filter { !$0.isEmpty }.joined(separator: "\n\n"))
    }

    private func detail(
        _ item: Item, _ context: Context, input: JSON?, output: String?, on page: Page
    ) {
        var shown: Set<String> = []
        func field(_ label: String, _ write: () -> Void) {
            page.line(label, style.hint, style.text3)
            let inner = BoxBlock(padding: NSEdgeInsets(top: 4, left: 8, bottom: 4, right: 8))
            inner.fill = style.background
            page.boxed(inner, write)
        }
        if let message = item.messageBlocks, !message.isEmpty {
            shown.insert("message")
            field("message") { blocks(message, of: item.id, on: page, context) }
        }
        for code in context.full?.code ?? item.code ?? [] {
            guard let text = input?.string(at: code.field) else { continue }
            shown.insert(code.field)
            field([code.field, code.lang].compactMap(\.self).filter { !$0.isEmpty }.joined(separator: " · ")) {
                page.code(text, code.spans)
            }
        }
        if let rest = input?.without(shown)?.pretty, !rest.isEmpty {
            page.lines(rest, style.hint, style.text2)
        }
        if let output {
            let failed = context.full?.isError ?? context.result?.isError ?? false
            page.line(failed ? "error" : "output", style.hint, failed ? style.error : style.text3)
            if output.isEmpty {
                page.line("Nothing.", style.hint, style.text3)
            } else if failed {
                page.lines(output, style.hint, style.error)
            } else {
                page.code(output, context.full == nil ? context.result?.spans : context.full?.spans)
            }
        }
        if let failure = context.failure {
            page.line(failure, style.hint, style.text3)
        } else if let full = context.full {
            if full.truncated == true {
                page.line("Still cut short: too large to show whole.", style.hint, style.text3)
            }
        } else if item.truncated == true || context.result?.truncated == true, let call = item.toolUseId {
            page.line("Cut short. Show all", style.hint, style.text2, action: .fetch(call))
        }
    }

    // MARK: Messages from other sessions

    private func peerMessage(_ item: Item, _ context: Context, open: Bool, on page: Page) -> RowContent {
        page.boxed(card(style.accent)) {
            let head = NSMutableAttributedString(
                string: "✉ ", attributes: [.font: style.label, .foregroundColor: style.accent])
            head.append(
                NSAttributedString(
                    string: item.from ?? "another session",
                    attributes: [
                        .font: NSFont.systemFont(ofSize: 13, weight: .semibold),
                        .foregroundColor: style.foreground,
                    ]))
            var about = "   " + (item.midTurn == true ? "mid-turn" : "started a turn")
            if let at = item.at {
                about += " · "
                    + Date(timeIntervalSince1970: at / 1000).formatted(
                        .dateTime.hour(.twoDigits(amPM: .omitted)).minute())
            }
            head.append(
                NSAttributedString(
                    string: about, attributes: [.font: style.hint, .foregroundColor: style.text3]))
            page.add(head, action: .toggle(item.id)) { $0.lineBreakMode = .byTruncatingTail }
            if open {
                markdown(item, on: page, context)
                if let address = item.address { page.line(address, style.hint, style.text3) }
            } else {
                let body = (item.text ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                let first = body.split(separator: "\n").first.map(String.init) ?? ""
                page.add(
                    NSMutableAttributedString(
                        string: first + (body.contains("\n") ? " …" : ""),
                        attributes: [.font: style.body, .foregroundColor: style.text2]),
                    action: .toggle(item.id)
                ) { $0.lineBreakMode = .byTruncatingTail }
            }
        }
        return RowContent(text: page.text, share: 0.86, copy: item.text)
    }

    // MARK: Markdown

    private func markdown(_ item: Item, on page: Page, _ context: Context) {
        let blocks = item.blocks ?? []
        if blocks.isEmpty {
            page.lines(
                (item.text ?? "") + (item.truncated == true ? " …" : ""), style.body, style.foreground)
        } else {
            self.blocks(blocks, of: item.id, on: page, context)
            if item.truncated == true { page.line("Cut short.", style.hint, style.text3) }
        }
    }

    private func blocks(_ blocks: [Block], of row: String, on page: Page, _ context: Context) {
        var quotes: [BoxBlock] = []
        for (index, block) in blocks.enumerated() {
            let depth = min(block.quote ?? 0, 4)
            quotes = Array(quotes.prefix(depth))
            while quotes.count < depth {
                let quote = BoxBlock(padding: NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 0))
                quote.stripe = style.muted
                quote.setMargin(top: page.isEmpty ? 0 : 8)
                quotes.append(quote)
            }
            let before = index == 0 ? nil : blocks[index - 1]
            let isNewQuote = depth > (before?.quote ?? 0)
            let gap: CGFloat =
                before == nil || isNewQuote
                ? 0 : (block.indent ?? 0) > 0 && (before?.indent ?? 0) > 0 ? 4 : 8
            page.boxed(quotes) {
                self.block(block, key: "\(row):\(index)", gap: gap, on: page, context)
            }
        }
    }

    private func block(
        _ block: Block, key: String, gap: CGFloat, on page: Page, _ context: Context
    ) {
        let inset = CGFloat(min(block.indent ?? 0, 6)) * 24
        switch block.type {
        case "paragraph", "heading":
            let level = block.type == "heading" ? block.level ?? 1 : 0
            let font = level == 0 ? style.body : level <= 2 ? style.title : style.strong
            let text = NSMutableAttributedString()
            if let marker = block.marker, inset > 0 {
                text.append(
                    NSAttributedString(
                        string: "\t\(marker)\t",
                        attributes: [.font: style.body, .foregroundColor: style.text2]))
            }
            text.append(Markup(style: style, font: font).text(block.markup ?? ""))
            page.add(text) {
                $0.paragraphSpacingBefore = level > 0 && gap > 0 ? gap + 8 : gap
                $0.headIndent = inset
                $0.lineHeightMultiple = 1.1
                if block.marker != nil, inset > 0 {
                    $0.firstLineHeadIndent = 0
                    $0.tabStops = [
                        NSTextTab(textAlignment: .right, location: inset - 8),
                        NSTextTab(textAlignment: .left, location: inset),
                    ]
                } else {
                    $0.firstLineHeadIndent = inset
                }
            }
        case "code":
            let source = block.text ?? ""
            var lines = source.split(separator: "\n", omittingEmptySubsequences: false)
            if lines.last?.isEmpty == true { lines.removeLast() }
            let box = BoxBlock(padding: NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 34))
            box.fill = style.surface
            box.stroke = style.surfaceHigh
            box.source = source
            box.setMargin(left: inset, top: gap)
            if let lang = block.lang, !lang.isEmpty {
                box.tag = NSAttributedString(
                    string: lang, attributes: [.font: style.hint, .foregroundColor: style.text3])
                let width = min(160, box.tag?.size().width ?? 0)
                box.setWidth(42 + width, type: .absoluteValueType, for: .padding, edge: .maxX)
            }
            page.boxed(box) {
                let part = key + ":code"
                let folds = lines.count > Self.codeFold.over
                let open = context.expanded.contains(part)
                let shown = folds && !open ? lines.prefix(Self.codeFold.keeps) : lines[...]
                page.code(shown.joined(separator: "\n"), block.spans)
                if folds {
                    page.line(
                        open ? "Show less" : "Show \(lines.count - shown.count) more lines", style.label,
                        style.text3, action: .toggle(part))
                }
            }
        case "table":
            table(block, gap: gap, width: context.width, on: page)
        case "rule":
            let box = BoxBlock(padding: NSEdgeInsets(top: 0, left: 0, bottom: 0, right: 0))
            box.fill = style.muted
            box.radius = 0
            box.setMargin(top: gap + 8)
            page.boxed(box) {
                page.add(NSMutableAttributedString(string: "\u{200B}", attributes: [.font: style.body])) {
                    $0.minimumLineHeight = 2
                    $0.maximumLineHeight = 2
                }
            }
        default:
            break
        }
    }

    private func table(_ block: Block, gap: CGFloat, width: CGFloat, on page: Page) {
        let header = block.header ?? []
        guard !header.isEmpty else { return }
        let table = NSTextTable()
        table.numberOfColumns = header.count
        let cells = ([header] + (block.rows ?? [])).enumerated().map { r, row in
            header.indices.map { c in
                Markup(
                    style: style, font: r == 0 ? style.strong : style.body,
                    color: r == 0 ? style.foreground : style.text2
                ).text(row.indices.contains(c) ? row[c] : "")
            }
        }
        // As wide as its text, or all there is when that is not enough.
        let widths = header.indices.map { c in
            (cells.map { $0[c].size().width }.max() ?? 0).rounded(.up) + 2
        }
        let fits = widths.reduce(0, +) + CGFloat(header.count) * 16 <= width * 0.8
        if !fits { table.setContentWidth(100, type: .percentageValueType) }
        for (r, row) in cells.enumerated() {
            for c in header.indices {
                let cell = NSTextTableBlock(
                    table: table, startingRow: r, rowSpan: 1, startingColumn: c, columnSpan: 1)
                cell.setWidth(c == 0 ? 0 : 8, type: .absoluteValueType, for: .padding, edge: .minX)
                cell.setWidth(8, type: .absoluteValueType, for: .padding, edge: .maxX)
                cell.setWidth(r == 0 ? gap : 4, type: .absoluteValueType, for: .padding, edge: .minY)
                if fits { cell.setContentWidth(widths[c], type: .absoluteValueType) }
                let align = (block.align ?? []).indices.contains(c) ? block.align?[c] : nil
                page.boxed(cell) {
                    page.add(row[c]) {
                        $0.alignment = align == "right" ? .right : align == "center" ? .center : .left
                    }
                }
            }
        }
    }
}

/// Text put together paragraph by paragraph.
private nonisolated final class Page {
    let style: RowStyle
    let text = NSMutableAttributedString()
    private var boxes: [NSTextBlock] = []

    init(style: RowStyle) { self.style = style }

    var isEmpty: Bool { text.length == 0 }

    func boxed(_ box: NSTextBlock, _ write: () -> Void) { boxed([box], write) }

    func boxed(_ inner: [NSTextBlock], _ write: () -> Void) {
        boxes += inner
        write()
        boxes.removeLast(inner.count)
    }

    func add(
        _ paragraph: NSMutableAttributedString, action: RowAction? = nil,
        _ format: (NSMutableParagraphStyle) -> Void = { _ in }
    ) {
        let layout = NSMutableParagraphStyle()
        layout.textBlocks = boxes
        format(layout)
        if !isEmpty {
            // The line's end belongs to the paragraph before it.
            let last = text.attributes(at: text.length - 1, effectiveRange: nil)
            text.append(NSAttributedString(string: "\n", attributes: last))
        }
        // An empty paragraph would take its height, and box, from nowhere.
        if paragraph.length == 0 {
            paragraph.append(NSAttributedString(string: "\u{200B}", attributes: [.font: style.body]))
        }
        let all = NSRange(location: 0, length: paragraph.length)
        paragraph.addAttribute(.paragraphStyle, value: layout, range: all)
        if let action {
            paragraph.addAttributes([.rowAction: action, .cursor: NSCursor.pointingHand], range: all)
        }
        text.append(paragraph)
    }

    /// A paragraph of its own. Line breaks in it stay breaks.
    /// `isCut`: to one line, as wide as there is.
    func line(
        _ string: String, _ font: NSFont, _ color: NSColor, action: RowAction? = nil, isCut: Bool = false
    ) {
        // Without the selector these are emoji.
        let plain = string.replacing("↩", with: "↩\u{FE0E}").replacing("✉", with: "✉\u{FE0E}")
        add(
            NSMutableAttributedString(
                string: plain.replacing("\n", with: "\u{2028}"),
                attributes: [.font: font, .foregroundColor: color]), action: action
        ) { [isEmpty] in
            $0.paragraphSpacingBefore = isEmpty ? 0 : 4
            if isCut { $0.lineBreakMode = .byTruncatingTail }
        }
    }

    /// Text of the agent's or a tool's, as it is.
    func lines(_ string: String, _ font: NSFont, _ color: NSColor) {
        add(
            NSMutableAttributedString(
                string: string, attributes: [.font: font, .foregroundColor: color])
        ) { if font == self.style.hint { $0.lineBreakMode = .byCharWrapping } }
    }

    func code(_ source: String, _ spans: [Span]?) {
        let code = NSMutableAttributedString(
            string: source.hasSuffix("\n") ? String(source.dropLast()) : source, attributes: [.font: style.hint, .foregroundColor: style.text2])
        var at = 0
        for span in spans ?? [] where span.length > 0 {
            // A folded block's spans go on after its text.
            let length = min(span.length, code.length - at)
            guard length > 0 else { break }
            if let color = style.syntax[span.role] {
                code.addAttribute(
                    .foregroundColor, value: color, range: NSRange(location: at, length: length))
            }
            at += length
        }
        add(code) { $0.lineBreakMode = .byWordWrapping }
    }
}

/// The daemon's markup as text: only `<b> <i> <s> <code> <br>` and
/// `<a href>`, with `&`, `<` and `>` escaped. Any other tag is dropped.
nonisolated struct Markup {
    let style: RowStyle
    let font: NSFont
    var color: NSColor?

    func text(_ markup: String) -> NSMutableAttributedString {
        let out = NSMutableAttributedString()
        var bold = 0, italic = 0, struck = 0, code = 0
        var links: [URL?] = []

        func append(_ string: String) {
            guard !string.isEmpty else { return }
            let size = font.pointSize
            var font =
                code > 0
                ? NSFont.monospacedSystemFont(ofSize: size - 1.5, weight: bold > 0 ? .bold : .regular)
                : bold > 0 ? NSFont.systemFont(ofSize: size, weight: .bold) : font
            var attributes: [NSAttributedString.Key: Any] = [
                .foregroundColor: code > 0 ? style.notify : color ?? style.foreground
            ]
            if italic > 0 {
                font = NSFont(
                    descriptor: font.fontDescriptor.withSymbolicTraits(
                        font.fontDescriptor.symbolicTraits.union(.italic)), size: font.pointSize) ?? font
            }
            if struck > 0 { attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue }
            if let link = links.last ?? nil {
                attributes[.link] = link
                attributes[.toolTip] = "\(link.absoluteString)\n⌘-click to open"
            }
            attributes[.font] = font
            out.append(NSAttributedString(string: string, attributes: attributes))
        }

        var rest = markup[...]
        while let special = rest.firstIndex(where: { $0 == "<" || $0 == "&" }) {
            append(String(rest[..<special]))
            rest = rest[special...]
            if rest.first == "&" {
                let entity = Self.entities.first { rest.hasPrefix($0.key) }
                append(entity?.value ?? "&")
                rest = rest.dropFirst(entity?.key.count ?? 1)
                continue
            }
            guard let end = rest.firstIndex(of: ">") else { return out }
            let tag = rest[rest.index(after: rest.startIndex)..<end]
            rest = rest[rest.index(after: end)...]
            switch tag {
            case "b": bold += 1
            case "/b": bold -= 1
            case "i": italic += 1
            case "/i": italic -= 1
            case "s": struck += 1
            case "/s": struck -= 1
            case "code": code += 1
            case "/code": code -= 1
            // A break in the same paragraph, or its indent would go.
            case "br": append("\u{2028}")
            case "/a": _ = links.popLast()
            case _ where tag.hasPrefix("a href=\""):
                links.append(Self.link(String(tag.dropFirst(8).dropLast())))
            default: break
            }
        }
        append(String(rest))
        return out
    }

    /// `&amp;` last: what it stands for is no entity.
    private static let entities: KeyValuePairs = [
        "&lt;": "<", "&gt;": ">", "&quot;": "\"", "&#39;": "'", "&amp;": "&",
    ]

    /// The web address written at `index`.
    static func address(in text: String, at index: Int) -> URL? {
        let line = (text as NSString).paragraphRange(for: NSRange(location: index, length: 0))
        let detector = try? NSDataDetector(types: NSTextCheckingResult.CheckingType.link.rawValue)
        let found = detector?.matches(in: text, range: line) ?? []
        guard let match = found.first(where: { NSLocationInRange(index, $0.range) }) else { return nil }
        // The detector makes one up for a bare domain.
        let written = (text as NSString).substring(with: match.range)
        return written.lowercased().hasPrefix("http") ? link(written) : nil
    }

    /// Only addresses on the web are links.
    static func link(_ address: String) -> URL? {
        let plain = entities.reduce(address) { $0.replacing($1.key, with: $1.value) }
        guard let url = URL(string: plain), ["http", "https"].contains(url.scheme?.lowercased()),
            url.host() != nil
        else { return nil }
        return url
    }
}
