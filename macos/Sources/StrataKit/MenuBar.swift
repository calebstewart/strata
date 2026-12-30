import AppKit

/// macOS's menu bar, hidden for good: it hides by itself, which frees its
/// space for windows, and is transparent, so that it stays unseen when the
/// pointer brings it back.
public final class MenuBar {
    public private(set) var isHidden = false {
        didSet { onChange(isHidden) }
    }
    public var onChange: (Bool) -> Void = { _ in }
    private var observers: [any NSObjectProtocol] = []

    public init() {}

    public func hide() {
        isHidden = true
        Self.setAutoHide(true)
        SkyLight.setMenuBar(alpha: 0)
        guard observers.isEmpty else { return }
        // Where macOS may draw it anew. Nothing tells when it did.
        observers = [
            (NotificationCenter.default, NSApplication.didChangeScreenParametersNotification),
            (NSWorkspace.shared.notificationCenter, NSWorkspace.didWakeNotification),
            (NSWorkspace.shared.notificationCenter, NSWorkspace.screensDidWakeNotification),
            (NSWorkspace.shared.notificationCenter, NSWorkspace.sessionDidBecomeActiveNotification),
            (NSWorkspace.shared.notificationCenter, NSWorkspace.activeSpaceDidChangeNotification),
        ].map { center, name in
            center.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    if let self, self.isHidden { SkyLight.setMenuBar(alpha: 0) }
                }
            }
        }
    }

    public func show() {
        isHidden = false
        Self.setAutoHide(false)
        SkyLight.setMenuBar(alpha: 1)
    }

    /// For when the app ends. It still hides by itself, as windows would
    /// move at every restart otherwise.
    public func release() {
        if isHidden { SkyLight.setMenuBar(alpha: 1) }
    }

    /// The setting in System Settings › Menu Bar, and what that posts to have
    /// it followed at once.
    private static func setAutoHide(_ on: Bool) {
        let key = "_HIHideMenuBar" as CFString
        let isOn = CFPreferencesGetAppBooleanValue(key, kCFPreferencesAnyApplication, nil)
        guard isOn != on else { return }
        CFPreferencesSetValue(
            key, on as CFBoolean, kCFPreferencesAnyApplication, kCFPreferencesCurrentUser,
            kCFPreferencesAnyHost)
        CFPreferencesSynchronize(
            kCFPreferencesAnyApplication, kCFPreferencesCurrentUser, kCFPreferencesAnyHost)
        DistributedNotificationCenter.default().postNotificationName(
            .init("AppleInterfaceMenuBarHidingChangedNotification"), object: nil, userInfo: nil,
            deliverImmediately: true)
    }
}
