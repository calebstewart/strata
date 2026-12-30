import AppKit
import SwiftUI

/// A text field of a card above the reply box, with the card's keys.
struct CardField: NSViewRepresentable {
    enum Key: Equatable {
        /// Cmd+Enter, or Ctrl+Enter as on Linux.
        case submit
        /// The same with Shift.
        case submitInBackground
        case escape, next, previous
    }

    let label: String
    @Binding var text: String
    /// Of all its text. A field without it has one line.
    var height: Binding<CGFloat>?
    /// Its text wraps, but is one paragraph.
    var isParagraph = false
    /// Enter submits it too, and Shift+Enter starts a new line.
    var entersSubmit = false
    var font = NSFont.systemFont(ofSize: 14)
    var isReadOnly = false
    let style: RowStyle
    let onKey: (Key) -> Void
    let onFocusChange: (Bool) -> Void
    /// Gives the card its view, to focus.
    var onReady: (NSView) -> Void = { _ in }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var field: CardField
        let undo = UndoManager()
        /// The view is being given its text.
        var isUpdating = false

        init(_ field: CardField) { self.field = field }

        func undoManager(for view: NSTextView) -> UndoManager? { undo }

        func textDidChange(_ notification: Notification) {
            guard let view = notification.object as? CardTextView, !isUpdating else { return }
            field.text = view.string
            measure(view)
        }

        func textView(
            _ view: NSTextView, shouldChangeTextIn range: NSRange, replacementString text: String?
        ) -> Bool {
            guard field.height == nil || field.isParagraph, let text, text.contains(where: \.isNewline) else { return true }
            view.insertText(
                text.split(whereSeparator: \.isNewline).joined(separator: " "), replacementRange: range)
            return false
        }

        func measure(_ view: CardTextView) {
            guard let height = field.height, let manager = view.layoutManager,
                let container = view.textContainer
            else { return }
            manager.ensureLayout(for: container)
            let used = manager.usedRect(for: container).height.rounded(.up)
            // Not while it is being drawn.
            if abs(used - height.wrappedValue) > 0.5 { Task { height.wrappedValue = used } }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSScrollView {
        let view = CardTextView(usingTextLayoutManager: false)
        view.isRichText = false
        view.importsGraphics = false
        view.allowsUndo = true
        view.drawsBackground = false
        view.font = font
        view.textColor = style.foreground
        view.insertionPointColor = style.foreground
        view.typingAttributes = [.font: font, .foregroundColor: style.foreground]
        view.selectedTextAttributes = [
            .backgroundColor: style.accent, .foregroundColor: style.background,
        ]
        view.textContainerInset = .zero
        view.textContainer?.lineFragmentPadding = 0
        view.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude)
        let isLong = height != nil
        view.isVerticallyResizable = isLong
        view.isHorizontallyResizable = !isLong
        view.textContainer?.widthTracksTextView = isLong
        if isLong {
            view.autoresizingMask = [.width]
        } else {
            view.textContainer?.size = view.maxSize
        }
        // It is an agent's prompt, and a branch's name.
        view.isAutomaticQuoteSubstitutionEnabled = false
        view.isAutomaticDashSubstitutionEnabled = false
        view.isAutomaticTextReplacementEnabled = false
        view.isAutomaticSpellingCorrectionEnabled = false
        view.setAccessibilityLabel(label)
        view.delegate = context.coordinator
        view.isLong = isLong && !isParagraph
        view.entersSubmit = entersSubmit
        view.onCompose = { [weak view, coordinator = context.coordinator] in
            if let view { coordinator.textDidChange(Notification(name: NSText.didChangeNotification, object: view)) }
        }
        view.onResize = { [weak view, coordinator = context.coordinator] in
            if let view { coordinator.measure(view) }
        }
        let scroll = NSScrollView()
        scroll.documentView = view
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = isLong
        scroll.autohidesScrollers = true
        onReady(view)
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? CardTextView else { return }
        context.coordinator.field = self
        view.onKey = onKey
        view.onFocusChange = onFocusChange
        view.isEditable = !isReadOnly
        guard view.string != text else { return }
        context.coordinator.isUpdating = true
        defer { context.coordinator.isUpdating = false }
        view.endComposing()
        // Undo would edit text that is no longer there.
        view.breakUndoCoalescing()
        context.coordinator.undo.removeAllActions()
        view.string = text
        context.coordinator.measure(view)
    }
}

extension NSTextView {
    /// Before it is given another text, which has what is being composed if
    /// that is to stay.
    func endComposing() {
        guard hasMarkedText() else { return }
        inputContext?.discardMarkedText()
        unmarkText()
    }
}

final class CardTextView: NSTextView {
    /// An input method changed what it composes. AppKit does not tell of it,
    /// but it is in the field: a button that acts on the text, or another
    /// text put in its place, must not lose it.
    var onCompose: () -> Void = {}
    var isLong = false
    var entersSubmit = false
    var onKey: (CardField.Key) -> Void = { _ in }
    var onFocusChange: (Bool) -> Void = { _ in }
    var onResize: () -> Void = {}

    override func setFrameSize(_ size: NSSize) {
        let changed = size.width != frame.width
        super.setFrameSize(size)
        if changed { onResize() }
    }

    override func keyDown(with event: NSEvent) {
        // An input method's keys are its own.
        guard !hasMarkedText(), let (key, repeats) = key(event) else { return super.keyDown(with: event) }
        // Held down it would start twice, or close what comes after.
        if let key, repeats || !event.isARepeat { onKey(key) }
    }

    /// What the card does with a key, if it is the card's: nothing for Enter
    /// in a field of one line.
    private func key(_ event: NSEvent) -> (CardField.Key?, repeats: Bool)? {
        let flags = event.modifierFlags.intersection([.command, .control, .option, .shift])
        if event.charactersIgnoringModifiers == "\u{1B}" { return (.escape, false) }
        switch event.specialKey {
        case .carriageReturn, .enter:
            if flags == .command || flags == .control { return (.submit, false) }
            if flags == [.command, .shift] || flags == [.control, .shift] {
                return (.submitInBackground, false)
            }
            if entersSubmit, flags.isEmpty { return (.submit, false) }
            return isLong ? nil : (nil, false)
        case .tab where flags.isEmpty: return (.next, true)
        case .backTab where flags == .shift, .tab where flags == .shift: return (.previous, true)
        default: return nil
        }
    }

    override func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        super.setMarkedText(string, selectedRange: selectedRange, replacementRange: replacementRange)
        onCompose()
    }

    override func becomeFirstResponder() -> Bool {
        let became = super.becomeFirstResponder()
        if became { onFocusChange(true) }
        return became
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        // AppKit does not ask a view that is taken away to resign.
        if window == nil { onFocusChange(false) }
    }

    override func resignFirstResponder() -> Bool {
        let resigned = super.resignFirstResponder()
        if resigned { onFocusChange(false) }
        return resigned
    }
}
