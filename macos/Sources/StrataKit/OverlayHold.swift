import AppKit
import Carbon.HIToolbox

/// When the overlay is up: from the press of its key to the release, or until
/// something else says that the key is no longer meant (shell/overlay's
/// OverlayState.qml).
///
/// A release can go missing, as when the screen locks. So while the key is
/// held this also looks at the keyboard itself, and gives up after `most` in
/// any case. Nothing runs once the key is up.
final class OverlayHold {
    /// Which of a hotkey's keys are down.
    struct Keys: Equatable {
        var key: Bool
        var modifiers: Bool
    }

    static let most = 20.0
    /// A press after this long without one is a new one, though the release
    /// before it was missed. A key held repeats sooner: at macOS's slowest,
    /// after 1.8 s.
    static let quiet = 2.0
    private static let interval = 0.05

    private(set) var isShown = false
    var onShow: () -> Void = {}
    /// Says why.
    var onHide: (String) -> Void = { _ in }
    /// Every `interval` while it is up.
    var onTick: (Date) -> Void = { _ in }

    private let delay: Double
    private let isButtonDown: () -> Bool
    /// `nil` while macOS may not say.
    private var read: () -> Keys? = { nil }
    /// What was down at some time in this hold. What macOS never said was
    /// down says nothing by being up.
    private(set) var seen = Keys(key: false, modifiers: false)
    /// Presses in this hold: more than one if macOS repeats them.
    private(set) var presses = 0
    private var pressed = Date.distantPast
    /// When the key went down, or the overlay was last used.
    private var since: Date?
    /// It closed with the key still held, so what the key does until it comes
    /// up is not for the overlay.
    private var isSpent = false
    private var spent = Date.distantPast
    private var isPointerDown = false
    /// Why it is to close once the mouse button comes up.
    private var released: String?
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

    func press(at now: Date = .now, _ read: @escaping () -> Keys?) {
        let isRepeat = now.timeIntervalSince(pressed) < Self.quiet
        pressed = now
        if isSpent {
            if isRepeat { return }
            rest()
        }
        released = nil
        presses = since == nil ? 1 : presses + 1
        guard since == nil else { return }
        self.read = read
        seen = read() ?? Keys(key: false, modifiers: false)
        since = now
        let timer = Timer(timeInterval: Self.interval, repeats: true) { [weak self] _ in
            MainActor.assumeIsolated { self?.tick(at: .now) }
        }
        // Also while a click is followed.
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
        if delay <= 0 { show(at: now) }
    }

    func release() { keyUp("the key was released") }

    private func keyUp(_ why: String) {
        if isSpent { return rest() }
        guard since != nil else { return }
        if isPointerDown { released = released ?? why } else { end(why) }
    }

    /// Closes it though the key may still be held.
    func close(_ why: String, at now: Date = .now) {
        guard since != nil else { return }
        // Until the key is seen to come up, for as long as a hold lasts.
        isSpent = true
        spent = now
        end(why, keepsLooking: true)
    }

    private func end(_ why: String, keepsLooking: Bool = false) {
        if !keepsLooking { rest() }
        since = nil
        isPointerDown = false
        released = nil
        guard isShown else { return }
        isShown = false
        onHide(why)
    }

    /// The key is up.
    private func rest() {
        isSpent = false
        timer?.invalidate()
        timer = nil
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
        if let released { end(released) }
    }

    func tick(at now: Date) {
        if isSpent {
            if isUp() {
                rest()
            } else if now.timeIntervalSince(spent) >= Self.most {
                timer?.invalidate()
                timer = nil
            }
            return
        }
        guard let since else { return }
        if isUp() { keyUp("the keyboard says the key is up") }
        // Its button came up where the overlay did not hear of it. The second
        // time, as the click may still be on its way.
        if isPointerDown, !isButtonDown() {
            strays += 1
            if strays > 1 { pointerReleased() }
        }
        guard self.since != nil else { return }
        if now.timeIntervalSince(since) >= (isShown ? Self.most : delay) {
            if isShown { close("it was up for \(Int(Self.most)) s", at: now) } else { show(at: now) }
        }
        if isShown { onTick(now) }
    }

    private func isUp() -> Bool {
        guard let keys = read() else { return false }
        defer {
            seen.key = seen.key || keys.key
            seen.modifiers = seen.modifiers || keys.modifiers
        }
        return (seen.key && !keys.key) || (seen.modifiers && !keys.modifiers)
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
    static func reader(of bind: Config.Bind) -> () -> Self? {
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
            let keys = Self(
                key: code.map { CGEventSource.keyState(.combinedSessionState, key: $0) } ?? false,
                modifiers: CGEventSource.flagsState(.combinedSessionState).contains(flags))
            // In a password field a key that is down may read as up.
            return IsSecureEventInputEnabled() ? nil : keys
        }
    }
}
