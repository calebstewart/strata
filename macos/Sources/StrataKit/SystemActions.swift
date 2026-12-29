import AppKit
import IOKit.pwr_mgt

/// What the palette can do to the Mac itself. The names are Linux's, under
/// which its use is counted.
public nonisolated enum SystemAction: String, CaseIterable, Sendable {
    case lock
    case sleep = "suspend"
    case menuBar = "menubar"
    case restart = "reboot"
    case shutDown = "poweroff"
    case logOut = "logout"

    var label: String {
        switch self {
        case .lock: "Lock"
        case .sleep: "Sleep"
        case .restart: "Restart"
        case .shutDown: "Shut down"
        case .logOut: "Log out"
        case .menuBar: "Show or hide the menu bar"
        }
    }

    /// Other words for it, Linux's among them.
    var extra: String {
        switch self {
        case .lock: "lock screen session"
        case .sleep: "suspend"
        case .restart: "reboot"
        case .shutDown: "shutdown power off poweroff"
        case .logOut: "logout sign out exit session"
        case .menuBar: "menubar tray"
        }
    }

    /// It ends every app, so it takes a second Enter.
    var confirms: Bool {
        switch self {
        case .lock, .sleep, .menuBar: false
        case .restart, .shutDown, .logOut: true
        }
    }

    var symbol: String {
        switch self {
        case .lock: "lock.fill"
        case .sleep: "moon.fill"
        case .restart: "arrow.clockwise"
        case .shutDown: "power"
        case .logOut: "rectangle.portrait.and.arrow.right"
        case .menuBar: "menubar.rectangle"
        }
    }
}

/// What the palette needs to act on the Mac.
public protocol ActionRunner: AnyObject {
    /// Gets macOS's permission, which may take the user's answer.
    func prepare(_ action: SystemAction) async throws
    func run(_ action: SystemAction) async throws
}

/// Runs them from the app, not the daemon: they must work when that is down.
public final class SystemActions: ActionRunner {
    private let menuBar: MenuBar

    public init(menuBar: MenuBar) {
        self.menuBar = menuBar
    }

    public func prepare(_ action: SystemAction) async throws {
        if let event = Self.event(for: action) { try await Self.askToSend(event) }
    }

    public func run(_ action: SystemAction) async throws {
        switch action {
        case .lock: try Self.lock()
        case .sleep: try Self.sleep()
        case .menuBar: if menuBar.isHidden { menuBar.show() } else { menuBar.hide() }
        case .restart, .shutDown, .logOut:
            if let event = Self.event(for: action) { try await Self.tellLoginWindow(event) }
        }
    }

    /// What loginwindow is sent: the events of <AERegistry.h> that ask
    /// nothing, as the palette has.
    private static func event(for action: SystemAction) -> AEEventID? {
        let code: String
        switch action {
        case .lock, .sleep, .menuBar: return nil
        case .restart: code = "rest"
        case .shutDown: code = "shut"
        case .logOut: code = "rlgo"
        }
        return code.utf8.reduce(0) { $0 << 8 | AEEventID($1) }
    }

    /// macOS has no public call that locks the screen. This one is behind the
    /// Apple menu's Lock Screen.
    private static func lock() throws {
        let path = "/System/Library/PrivateFrameworks/login.framework/Versions/Current/login"
        guard let login = dlopen(path, RTLD_LAZY),
            let symbol = dlsym(login, "SACLockScreenImmediate")
        else { throw CallError(message: "this macOS has no way for strata to lock the screen") }
        typealias Lock = @convention(c) () -> Int32
        let result = unsafeBitCast(symbol, to: Lock.self)()
        guard result == 0 else {
            throw CallError(message: "macOS did not lock the screen (error \(result))")
        }
    }

    private static func sleep() throws {
        let port = IOPMFindPowerManagement(mach_port_t(MACH_PORT_NULL))
        guard port != 0 else { throw CallError(message: "cannot reach macOS's power management") }
        defer { IOServiceClose(port) }
        let result = IOPMSleepSystem(port)
        guard result == kIOReturnSuccess else {
            throw CallError(message: "macOS did not go to sleep: \(String(cString: mach_error_string(result)))")
        }
    }

    private nonisolated static let loginWindow = "com.apple.loginwindow"

    /// Waits while macOS asks whether strata may control loginwindow.
    @concurrent private nonisolated static func askToSend(_ event: AEEventID) async throws {
        let target = NSAppleEventDescriptor(bundleIdentifier: loginWindow)
        let allowed = AEDeterminePermissionToAutomateTarget(
            target.aeDesc, AEEventClass(kCoreEventClass), event, true)
        if allowed == OSStatus(errAEEventNotPermitted) {
            throw CallError(
                message: "macOS does not let Strata do this. Allow it to control loginwindow in "
                    + "System Settings › Privacy & Security › Automation.")
        }
        guard allowed == noErr else {
            throw CallError(message: "cannot reach loginwindow (error \(allowed))")
        }
    }

    /// loginwindow asks the apps to quit first, and one with unsaved work can
    /// call it off, as from the Apple menu.
    @concurrent private nonisolated static func tellLoginWindow(_ event: AEEventID) async throws {
        let target = NSAppleEventDescriptor(bundleIdentifier: loginWindow)
        let message = NSAppleEventDescriptor(
            eventClass: AEEventClass(kCoreEventClass), eventID: event, targetDescriptor: target,
            returnID: AEReturnID(kAutoGenerateReturnID),
            transactionID: AETransactionID(kAnyTransactionID))
        _ = try message.sendEvent(options: .noReply, timeout: TimeInterval(kAEDefaultTimeout))
    }
}
