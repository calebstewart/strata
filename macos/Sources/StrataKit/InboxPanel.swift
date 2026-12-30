import AppKit
import SwiftUI

/// The inbox's window. Like the palette's, it takes the keyboard without
/// making Strata the active app.
public final class InboxPanel: NSPanel, NSWindowDelegate {
    private let model: InboxModel

    public init(model: InboxModel, theme: Theme) {
        self.model = model
        super.init(
            contentRect: NSRect(x: 0, y: 0, width: InboxModel.width, height: 640),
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
        let view = NSHostingView(rootView: InboxView(model: model, theme: theme))
        view.sizingOptions = []
        contentView = view
        delegate = self
    }

    public override var canBecomeKey: Bool { true }

    /// Shows it on `screen`, near the top. What it does not fill is clear,
    /// and clicks there go through.
    public func show(on screen: NSScreen) {
        let area = screen.visibleFrame
        let height = (area.height * 0.82).rounded()
        setFrame(
            NSRect(
                x: area.midX - InboxModel.width / 2, y: area.maxY - area.height * 0.09 - height,
                width: InboxModel.width, height: height), display: true)
        makeKeyAndOrderFront(nil)
    }

    public func windowDidResignKey(_ notification: Notification) { model.close() }

    public override func sendEvent(_ event: NSEvent) {
        if event.type == .keyDown, let key = InboxModel.Key(event),
            model.press(key, isRepeat: event.isARepeat)
        {
            return
        }
        super.sendEvent(event)
    }

    /// A key that is not the inbox's does nothing, quietly.
    public override func keyDown(with event: NSEvent) {}
}

extension InboxModel.Key {
    init?(_ event: NSEvent) {
        let flags = event.modifierFlags.intersection([.command, .control, .option])
        switch (event.specialKey, event.charactersIgnoringModifiers) {
        case (.upArrow, _), (_, "p") where flags == .control, (_, "k") where flags == .control: self = .up
        case (.downArrow, _), (_, "n") where flags == .control, (_, "j") where flags == .control:
            self = .down
        case _ where !flags.isEmpty: return nil
        case (.carriageReturn, _), (.enter, _): self = .enter
        case (_, "\u{1B}"): self = .escape
        case (_, " "): self = .space
        case (nil, let text?):
            guard let letter = text.lowercased().first else { return nil }
            self = .letter(letter)
        default: return nil
        }
    }
}
