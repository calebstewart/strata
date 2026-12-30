import AppKit
import CoreGraphics

/// When the overlay is up: from the press of its key to the release, or until
/// something else says that the key is no longer meant (shell/overlay's
/// OverlayState.qml).
///
/// A release can go missing, as when the screen locks. So while the key is
/// held this also looks at the keyboard itself, and gives up after `most` in
/// any case. Nothing runs while the key is up.
final class OverlayHold {
    /// Which of a hotkey's keys are down.
    struct Keys: Equatable {
        var key: Bool
        var modifiers: Bool
    }

    static let most = 20.0
    private static let interval = 0.05

    private(set) var isShown = false
    var onShow: () -> Void = {}
    var onHide: () -> Void = {}
    /// Every `interval` while it is up.
    var onTick: (Date) -> Void = { _ in }

    private let delay: Double
    private let isButtonDown: () -> Bool
    private var read: () -> Keys = { Keys(key: false, modifiers: false) }
    /// What was down at some time in this hold. What macOS never said was
    /// down says nothing by being up.
    private var seen = Keys(key: false, modifiers: false)
    /// When the key went down, or the overlay was last used.
    private var since: Date?
    private var isPointerDown = false
    /// The key came up while a mouse button was down on the overlay.
    private var isReleased = false
    /// Looks since the mouse button came up without a word.
    private var strays = 0
    private var timer: Timer?

    /// `delay`: how long the key is held first, in seconds.
    init(
        delay: Double, isButtonDown: @escaping () -> Bool = { NSEvent.pressedMouseButtons != 0 }
    ) {
        self.delay = delay
        self.isButtonDown = isButtonDown
    }

    var isRunning: Bool { timer != nil }

    func press(at now: Date = .now, _ read: @escaping () -> Keys) {
        isReleased = false
        guard since == nil else { return }
        self.read = read
        seen = read()
        since = now
        let timer = Timer(timeInterval: Self.interval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick(at: .now) }
        }
        // Also while a click is followed.
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
        if delay <= 0 { show(at: now) }
    }

    func release() {
        guard since != nil else { return }
        if isPointerDown { isReleased = true } else { close() }
    }

    func close() {
        timer?.invalidate()
        timer = nil
        since = nil
        isPointerDown = false
        isReleased = false
        guard isShown else { return }
        isShown = false
        onHide()
    }

    /// A click that began before the release still counts.
    func pointerPressed(at now: Date = .now) {
        guard isShown else { return }
        isPointerDown = true
        strays = 0
        since = now
    }

    func pointerReleased() {
        isPointerDown = false
        if isReleased { close() }
    }

    func tick(at now: Date) {
        guard let since else { return }
        let keys = read()
        if (seen.key && !keys.key) || (seen.modifiers && !keys.modifiers) { release() }
        seen.key = seen.key || keys.key
        seen.modifiers = seen.modifiers || keys.modifiers
        // Its button came up where the overlay did not hear of it. The second
        // time, as the click may still be on its way.
        if isPointerDown, !isButtonDown() {
            strays += 1
            if strays > 1 { pointerReleased() }
        }
        guard self.since != nil else { return }
        if now.timeIntervalSince(since) >= (isShown ? Self.most : delay) {
            if isShown { close() } else { show(at: now) }
        }
        if isShown { onTick(now) }
    }

    private func show(at now: Date) {
        since = now
        isShown = true
        onShow()
    }
}

extension OverlayHold.Keys {
    /// Asks the keyboard. macOS does not ask the user about it. Should it say
    /// that no key is down, `seen` keeps that from ending the hold.
    static func reader(of bind: Config.Bind) -> () -> Self {
        let code = Hotkey.code(of: bind.key).map { CGKeyCode($0) }
        let flags = bind.mods.reduce(into: CGEventFlags()) { flags, name in
            switch name.uppercased() {
            case "SUPER": flags.insert(.maskCommand)
            case "ALT": flags.insert(.maskAlternate)
            case "CTRL": flags.insert(.maskControl)
            case "SHIFT": flags.insert(.maskShift)
            default: break
            }
        }
        return {
            Self(
                key: code.map { CGEventSource.keyState(.combinedSessionState, key: $0) } ?? false,
                modifiers: CGEventSource.flagsState(.combinedSessionState).contains(flags))
        }
    }
}
