import AppKit
import SwiftUI

/// The text box a prompt is typed in: the system's own text view, with
/// markdown coloured as it is typed.
struct ReplyBox: NSViewRepresentable {
    @Binding var text: String
    /// What it needs to show all its text.
    @Binding var height: CGFloat
    /// The tab it is for: another one's undo is not this one's.
    var tab: AgentModel.Tab
    var isReadOnly: Bool
    var style: RowStyle
    var onSubmit: () -> Void
    /// Cmd+Enter, or Ctrl+Enter as on Linux.
    var onApprove: () -> Void
    /// The same with Shift.
    var onBackground: () -> Void = {}
    var onEscape: () -> Void
    /// Ctrl+Backspace in an empty box.
    var onClearNotes: () -> Void = {}
    /// Shift+Tab.
    var onCycleMode: () -> Void = {}
    /// Asked first about the keys of what is beside the box.
    var onKey: (_ key: ReplyKey, _ isRepeat: Bool) -> Bool = { _, _ in false }
    /// The text or the caret in it changed.
    var onType: (_ text: String, _ caret: Int) -> Void = { _, _ in }
    /// Files and images pasted or dropped, and files over the box.
    var onFiles: ([URL]) -> Void = { _ in }
    var onImage: (Data, String) -> Void = { _, _ in }
    /// Dropped files, when they go elsewhere than pasted ones.
    var onDrop: (([URL]) -> Void)?
    var onFilesOver: (Bool) -> Void = { _ in }
    /// Cmd+Shift+S, or Ctrl+Shift+S as on Linux.
    var onScale: () -> Void = {}
    /// Its keys are the list's above it.
    var isAway = false
    var onClick: () -> Void = {}
    /// Sessions that a reference can name.
    var branches: Set<String> = []
    var onFocusChange: (Bool) -> Void
    /// Gives the window its text view, to focus.
    var onReady: (ReplyTextView) -> Void

    final class Coordinator: NSObject, NSTextViewDelegate {
        var box: ReplyBox

        /// Its own, or it would hold the title field's edits too.
        let undo = UndoManager()

        /// The view is being given its text: what follows waits until that
        /// is over.
        var isUpdating = false

        init(_ box: ReplyBox) { self.box = box }

        func textViewDidChangeSelection(_ notification: Notification) {
            guard let view = notification.object as? ReplyTextView, !isUpdating else { return }
            report(view)
        }

        func report(_ view: ReplyTextView) {
            // What an input method composes is not typed yet.
            guard !view.hasMarkedText() else { return }
            let selection = view.selectedRange()
            box.onType(view.string, selection.length == 0 ? selection.location : NSMaxRange(selection))
        }

        func undoManager(for view: NSTextView) -> UndoManager? { undo }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? ReplyTextView, !isUpdating else { return }
            box.text = view.string
            view.highlight()
            report(view)
            measure(view)
        }

        /// What is composed is in the box: what sends its text, or puts
        /// another in its place, must not lose it.
        func compose(_ view: ReplyTextView) {
            guard !isUpdating else { return }
            box.text = view.string
            measure(view)
        }

        func measure(_ view: ReplyTextView) {
            guard let manager = view.layoutManager, let container = view.textContainer else { return }
            manager.ensureLayout(for: container)
            let height = manager.usedRect(for: container).height.rounded(.up)
            if abs(height - box.height) > 0.5 {
                Task { box.height = height }
            }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSScrollView {
        let view = ReplyTextView.make(style: style)
        view.delegate = context.coordinator
        let scroll = NSScrollView()
        scroll.documentView = view
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        view.onCompose = { [weak view, coordinator = context.coordinator] in
            if let view { coordinator.compose(view) }
        }
        view.onResize = { [weak view, coordinator = context.coordinator] in
            if let view { coordinator.measure(view) }
        }
        onReady(view)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? ReplyTextView else { return }
        let isOther = context.coordinator.box.tab != tab
        let isStale = view.string != text
        if isOther || isStale {
            context.coordinator.isUpdating = true
            view.endComposing()
            context.coordinator.isUpdating = false
        }
        // Undo would edit text that is no longer there.
        if isOther || isStale {
            view.breakUndoCoalescing()
            context.coordinator.undo.removeAllActions()
        }
        context.coordinator.box = self
        view.onSubmit = onSubmit
        view.onApprove = onApprove
        view.onBackground = onBackground
        view.onEscape = onEscape
        view.onClearNotes = onClearNotes
        view.onCycleMode = onCycleMode
        view.onKey = onKey
        view.onFiles = onFiles
        view.onImage = onImage
        view.onDrop = onDrop ?? onFiles
        view.onFilesOver = onFilesOver
        view.onScale = onScale
        view.onClick = onClick
        view.insertionPointColor = isAway ? .clear : style.foreground
        view.onFocusChange = onFocusChange
        view.isEditable = !isReadOnly
        let isRenamed = view.branches != branches
        view.branches = branches
        if isStale {
            context.coordinator.isUpdating = true
            defer { context.coordinator.isUpdating = false }
            view.string = text
            view.setSelectedRange(NSRange(location: (text as NSString).length, length: 0))
            view.highlight()
            context.coordinator.measure(view)
            reportLater(view, context)
        } else {
            if isRenamed, !view.hasMarkedText() { view.highlight() }
            if isOther { reportLater(view, context) }
        }
    }

    private func reportLater(_ view: ReplyTextView, _ context: Context) {
        Task { [weak view, coordinator = context.coordinator] in
            if let view { coordinator.report(view) }
        }
    }
}

final class ReplyTextView: NSTextView {
    var onSubmit: () -> Void = {}
    var onApprove: () -> Void = {}
    var onBackground: () -> Void = {}
    var onEscape: () -> Void = {}
    var onClearNotes: () -> Void = {}
    /// An input method changed what it composes, which AppKit does not tell.
    var onCompose: () -> Void = {}
    var onCycleMode: () -> Void = {}
    var onKey: (ReplyKey, Bool) -> Bool = { _, _ in false }
    var onFiles: ([URL]) -> Void = { _ in }
    var onImage: (Data, String) -> Void = { _, _ in }
    var onDrop: ([URL]) -> Void = { _ in }
    var onFilesOver: (Bool) -> Void = { _ in }
    var onScale: () -> Void = {}
    var onClick: () -> Void = {}
    /// Another than the clipboard, for the tests.
    var board = NSPasteboard.general
    var branches: Set<String> = []
    var onFocusChange: (Bool) -> Void = { _ in }
    var onResize: () -> Void = {}
    var takesFocus = false
    private var style: RowStyle?

    static func make(style: RowStyle) -> ReplyTextView {
        let view = ReplyTextView(usingTextLayoutManager: false)
        view.style = style
        view.isRichText = false
        view.importsGraphics = false
        view.allowsUndo = true
        view.drawsBackground = false
        view.font = style.body
        view.textColor = style.foreground
        view.insertionPointColor = style.foreground
        view.typingAttributes = [.font: style.body, .foregroundColor: style.foreground]
        view.selectedTextAttributes = [
            .backgroundColor: style.accent, .foregroundColor: style.background,
        ]
        view.textContainerInset = .zero
        view.textContainer?.lineFragmentPadding = 0
        view.textContainer?.widthTracksTextView = true
        view.isVerticallyResizable = true
        view.isHorizontallyResizable = false
        view.autoresizingMask = [.width]
        view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude)
        // A prompt is often code, which must go as it was typed.
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        view.isAutomaticLinkDetectionEnabled = false
        view.isAutomaticDataDetectionEnabled = false
        view.setAccessibilityLabel("Reply")
        return view
    }

    /// Takes the keyboard once it is in a window, which is some time after
    /// it was made.
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        guard takesFocus, window != nil else { return }
        // Not while SwiftUI is drawing, which the change of focus changes.
        Task { [weak self] in
            guard let self, takesFocus, let window else { return }
            takesFocus = false
            window.makeFirstResponder(self)
        }
    }

    override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange)
        onCompose()
    }

    override func setFrameSize(_ size: NSSize) {
        let changed = size.width != frame.width
        super.setFrameSize(size)
        if changed { onResize() }
    }

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection([.command, .control, .option, .shift])
        // An input method's keys are its own.
        guard !hasMarkedText() else { return super.keyDown(with: event) }
        if let key = ReplyKey(event) {
            // It first goes to the start of a longer text.
            let isAtStart = selectedRange() == NSRange(location: 0, length: 0)
            if key != .leave || isAtStart, onKey(key, event.isARepeat) { return }
        }
        switch (event.specialKey, event.charactersIgnoringModifiers) {
        case (.carriageReturn, _) where flags.isEmpty, (.enter, _) where flags.isEmpty:
            // Holding it down would send the next prompt too.
            if !event.isARepeat { onSubmit() }
        case (.carriageReturn, _) where flags == .shift, (.enter, _) where flags == .shift:
            insertNewlineIgnoringFieldEditor(nil)
        case (.carriageReturn, _) where flags == .command || flags == .control,
            (.enter, _) where flags == .command || flags == .control:
            if !event.isARepeat { onApprove() }
        case (.carriageReturn, _) where flags == [.command, .shift] || flags == [.control, .shift],
            (.enter, _) where flags == [.command, .shift] || flags == [.control, .shift]:
            if !event.isARepeat { onBackground() }
        case (.delete, _) where flags == .control && string.isEmpty && isEditable,
            (.backspace, _) where flags == .control && string.isEmpty && isEditable:
            // Not by holding it down to clear the text.
            if !event.isARepeat { onClearNotes() }
        case (.backTab, _) where flags == .shift, (.tab, _) where flags == .shift:
            if !event.isARepeat { onCycleMode() }
        case (_, "s") where flags == [.command, .shift] || flags == [.control, .shift],
            (_, "S") where flags == [.command, .shift] || flags == [.control, .shift]:
            if !event.isARepeat { onScale() }
        case (_, "\u{1B}"):
            if !event.isARepeat { onEscape() }
        case (_, "u") where flags == .control && isEditable:
            insertText("", replacementRange: NSRange(location: 0, length: (string as NSString).length))
        default:
            super.keyDown(with: event)
        }
    }

    override func mouseDown(with event: NSEvent) {
        onClick()
        super.mouseDown(with: event)
    }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        if became { onFocusChange(true) }
        return became
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned { onFocusChange(false) }
        return resigned
    }

    // MARK: Files

    /// Files and an image are attached; anything else is text.
    override func paste(_ sender: Any?) {
        guard isEditable else { return }
        let files = PastedImage.files(board)
        if !files.isEmpty {
            onFiles(files)
        } else if let (data, type) = PastedImage.read(board) {
            onImage(data, type)
        } else {
            super.paste(sender)
        }
    }

    /// Or Paste is off for an image, which plain text does not take.
    override func validateUserInterfaceItem(_ item: any NSValidatedUserInterfaceItem) -> Bool {
        if item.action == #selector(paste) { return isEditable }
        return super.validateUserInterfaceItem(item)
    }

    override var acceptableDragTypes: [NSPasteboard.PasteboardType] { super.acceptableDragTypes + [.fileURL] }

    private func hasFiles(_ drag: any NSDraggingInfo) -> Bool {
        drag.draggingPasteboard.types?.contains(.fileURL) ?? false
    }

    override func draggingEntered(_ drag: any NSDraggingInfo) -> NSDragOperation {
        guard hasFiles(drag) else { return super.draggingEntered(drag) }
        guard isEditable else { return [] }
        onFilesOver(true)
        return .copy
    }

    override func draggingUpdated(_ drag: any NSDraggingInfo) -> NSDragOperation {
        guard hasFiles(drag) else { return super.draggingUpdated(drag) }
        return isEditable ? .copy : []
    }

    override func draggingExited(_ drag: (any NSDraggingInfo)?) {
        onFilesOver(false)
        super.draggingExited(drag)
    }

    override func prepareForDragOperation(_ drag: any NSDraggingInfo) -> Bool {
        hasFiles(drag) || super.prepareForDragOperation(drag)
    }

    override func performDragOperation(_ drag: any NSDraggingInfo) -> Bool {
        guard hasFiles(drag) else { return super.performDragOperation(drag) }
        onFilesOver(false)
        let options: [NSPasteboard.ReadingOptionKey: Any] = [.urlReadingFileURLsOnly: true]
        let urls = drag.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: options)
        onDrop((urls as? [URL] ?? []).map { ($0 as NSURL).filePathURL ?? $0 })
        return true
    }

    override func concludeDragOperation(_ drag: (any NSDraggingInfo)?) {
        if let drag, hasFiles(drag) { return }
        super.concludeDragOperation(drag)
    }

    /// Makes one change that undo takes back whole.
    func apply(_ edit: TextEdit) {
        guard isEditable, NSMaxRange(edit.range) <= (string as NSString).length else { return }
        breakUndoCoalescing()
        insertText(edit.text, replacementRange: edit.range)
        breakUndoCoalescing()
        setSelectedRange(NSRange(location: min(edit.caret, (string as NSString).length), length: 0))
    }

    /// Colours markdown, which stays as typed.
    func highlight() {
        guard let storage = textStorage, let style else { return }
        let all = NSRange(location: 0, length: storage.length)
        storage.beginEditing()
        storage.setAttributes([.font: style.body, .foregroundColor: style.foreground], range: all)
        for mark in MarkdownMark.find(in: storage.string) {
            switch mark.kind {
            case .code: storage.addAttribute(.foregroundColor, value: style.notify, range: mark.range)
            case .strong, .heading: storage.addAttribute(.font, value: style.strong, range: mark.range)
            case .sign: storage.addAttribute(.foregroundColor, value: style.text3, range: mark.range)
            }
        }
        if let command = storage.string.prefixMatch(of: /\/\S*/) {
            storage.addAttribute(
                .foregroundColor, value: style.attention,
                range: NSRange(command.range, in: storage.string))
        }
        for reference in Reference.find(in: storage.string) {
            storage.addAttributes(
                branches.contains(reference.branch)
                    ? [.foregroundColor: style.accent, .backgroundColor: style.surfaceHigh]
                    : [
                        .underlineStyle: NSUnderlineStyle([.thick, .patternDot]).rawValue,
                        .underlineColor: style.warn,
                    ], range: reference.range)
        }
        storage.endEditing()
        typingAttributes = [.font: style.body, .foregroundColor: style.foreground]
    }
}

/// A stretch of a prompt that is markdown.
nonisolated struct MarkdownMark: Equatable {
    enum Kind { case code, strong, heading, sign }

    var kind: Kind
    var range: NSRange

    // Fences first: nothing in one is markdown, nor in a code span.
    private static let patterns: [(Kind, NSRegularExpression)] = [
        (.code, "(?ms)^```.*?(?:^```[ \\t]*$|\\z)"), (.code, "`[^`\\n]+`"),
        (.strong, "\\*\\*[^*\\n]+\\*\\*"), (.heading, "(?m)^#{1,6} .+$"),
        (.sign, "(?m)^[ \\t]*(?:[-*+]|\\d+[.)])(?= )"), (.sign, "(?m)^>+"),
    ].map { ($0, try! NSRegularExpression(pattern: $1)) }

    static func find(in text: String) -> [MarkdownMark] {
        let all = NSRange(location: 0, length: (text as NSString).length)
        var marks: [MarkdownMark] = []
        for (kind, pattern) in patterns {
            for match in pattern.matches(in: text, range: all)
            where !marks.contains(where: {
                $0.kind == .code && NSIntersectionRange($0.range, match.range).length > 0
            }) {
                marks.append(MarkdownMark(kind: kind, range: match.range))
            }
        }
        return marks
    }
}
