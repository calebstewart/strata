import AppKit
import SwiftUI

/// The palette's window: it takes the keyboard without making Strata the
/// active app, so closing it leaves the app that was in front in front.
public final class PalettePanel: NSPanel, NSWindowDelegate {
    private let model: PaletteModel

    public init(model: PaletteModel, theme: Theme) {
        self.model = model
        // Tall enough for the longest list under a message. The rest is
        // clear, and clicks there go through.
        let size = NSSize(width: PaletteView.width, height: 640)
        super.init(
            contentRect: NSRect(origin: .zero, size: size),
            styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        level = .modalPanel
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle]
        animationBehavior = .none
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        isReleasedWhenClosed = false
        hidesOnDeactivate = false
        appearance = NSAppearance(named: theme.dark ? .darkAqua : .aqua)
        let view = NSHostingView(rootView: PaletteView(model: model, theme: theme))
        // The window keeps its size, or the search field would move.
        view.sizingOptions = []
        contentView = view
        delegate = self
        model.onReplace = { [weak self] in self?.replaceText() }
    }

    public override var canBecomeKey: Bool { true }

    /// Shows it on `screen`, a fifth of the way down.
    public func show(on screen: NSScreen) {
        let area = screen.visibleFrame
        setFrameOrigin(
            NSPoint(x: area.midX - frame.width / 2, y: area.maxY - area.height / 5 - frame.height))
        makeKeyAndOrderFront(nil)
    }

    public func windowDidResignKey(_ notification: Notification) {
        model.close()
    }

    public override func sendEvent(_ event: NSEvent) {
        if event.type == .keyDown, !isComposing, let command = Command(event) {
            // Elsewhere it deletes what was typed, as without Shift.
            if case .forget = command {
                guard model.mode == .clipboard || model.mode == .designs else { return super.sendEvent(event) }
                // Holding it down would forget one design after another.
                if model.mode == .designs, event.isARepeat { return }
            }
            // Holding Enter down would confirm what it chose.
            if case .choose = command, event.isARepeat { return }
            if case .tab = command {
                guard model.mode == .conversations || model.mode == .newAgent else {
                    return super.sendEvent(event)
                }
                if event.isARepeat { return }
            }
            return perform(command)
        }
        super.sendEvent(event)
    }

    /// SwiftUI gives the field its new text only after a while. A key before
    /// that would go into what it had, and undoing what was typed into that
    /// is a crash.
    private func replaceText() {
        guard let field = firstResponder as? NSTextView else { return }
        field.breakUndoCoalescing()
        field.undoManager?.removeAllActions()
        guard field.string != model.query else { return }
        field.string = model.query
        field.setSelectedRange(NSRange(location: field.string.utf16.count, length: 0))
    }

    /// An input method is composing: its keys are not the palette's.
    private var isComposing: Bool {
        (firstResponder as? any NSTextInputClient)?.hasMarkedText() ?? false
    }

    private enum Command {
        case close, choose, forget, tab
        case move(PaletteModel.Move)

        init?(_ event: NSEvent) {
            let control = event.modifierFlags.contains(.control)
            switch (event.specialKey, event.charactersIgnoringModifiers) {
            case (.upArrow, _),
                (_, "p") where control,
                (_, "k") where control:
                self = .move(.up)
            case (.downArrow, _),
                (_, "n") where control,
                (_, "j") where control:
                self = .move(.down)
            case (.carriageReturn, _), (.enter, _): self = .choose
            case (_, "\u{1B}"): self = .close
            case (.tab, _), (.backTab, _): self = .tab
            case (.delete, _) where event.modifierFlags.contains(.shift),
                (.deleteForward, _) where event.modifierFlags.contains(.shift),
                (.backspace, _) where event.modifierFlags.contains(.shift):
                self = .forget
            default: return nil
            }
        }
    }

    private func perform(_ command: Command) {
        switch command {
        case .close: model.leave()
        case .forget: model.forget()
        case .tab: model.tab()
        case .choose: Task { await model.choose() }
        case .move(let move): model.move(move)
        }
    }
}
