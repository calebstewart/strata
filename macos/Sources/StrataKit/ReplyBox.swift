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
    var onEscape: () -> Void
    /// Shift+Tab.
    var onCycleMode: () -> Void = {}
    var onFocusChange: (Bool) -> Void
    /// Gives the window its text view, to focus.
    var onReady: (ReplyTextView) -> Void

    final class Coordinator: NSObject, NSTextViewDelegate {
        var box: ReplyBox

        /// Its own, or it would hold the title field's edits too.
        let undo = UndoManager()

        init(_ box: ReplyBox) { self.box = box }

        func undoManager(for view: NSTextView) -> UndoManager? { undo }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? ReplyTextView else { return }
            box.text = view.string
            view.highlight()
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
        view.onResize = { [weak view, coordinator = context.coordinator] in
            if let view { coordinator.measure(view) }
        }
        onReady(view)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? ReplyTextView else { return }
        let isOther = context.coordinator.box.tab != tab
        // Undo would edit text that is no longer there.
        if isOther || view.string != text {
            view.breakUndoCoalescing()
            context.coordinator.undo.removeAllActions()
        }
        context.coordinator.box = self
        view.onSubmit = onSubmit
        view.onApprove = onApprove
        view.onEscape = onEscape
        view.onCycleMode = onCycleMode
        view.onFocusChange = onFocusChange
        view.isEditable = !isReadOnly
        if view.string != text {
            view.string = text
            view.setSelectedRange(NSRange(location: (text as NSString).length, length: 0))
            view.highlight()
            context.coordinator.measure(view)
        }
    }
}

final class ReplyTextView: NSTextView {
    var onSubmit: () -> Void = {}
    var onApprove: () -> Void = {}
    var onEscape: () -> Void = {}
    var onCycleMode: () -> Void = {}
    var onFocusChange: (Bool) -> Void = { _ in }
    var onResize: () -> Void = {}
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

    override func setFrameSize(_ size: NSSize) {
        let changed = size.width != frame.width
        super.setFrameSize(size)
        if changed { onResize() }
    }

    override func keyDown(with event: NSEvent) {
        let flags = event.modifierFlags.intersection([.command, .control, .option, .shift])
        // An input method's keys are its own.
        guard !hasMarkedText() else { return super.keyDown(with: event) }
        switch (event.specialKey, event.charactersIgnoringModifiers) {
        case (.carriageReturn, _) where flags.isEmpty, (.enter, _) where flags.isEmpty:
            // Holding it down would send the next prompt too.
            if !event.isARepeat { onSubmit() }
        case (.carriageReturn, _) where flags == .shift, (.enter, _) where flags == .shift:
            insertNewlineIgnoringFieldEditor(nil)
        case (.carriageReturn, _) where flags == .command || flags == .control,
            (.enter, _) where flags == .command || flags == .control:
            if !event.isARepeat { onApprove() }
        case (.backTab, _) where flags == .shift, (.tab, _) where flags == .shift:
            if !event.isARepeat { onCycleMode() }
        case (_, "\u{1B}"):
            if !event.isARepeat { onEscape() }
        case (_, "u") where flags == .control && isEditable:
            insertText("", replacementRange: NSRange(location: 0, length: (string as NSString).length))
        default:
            super.keyDown(with: event)
        }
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
