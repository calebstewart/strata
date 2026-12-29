import AppKit
import IOKit.pwr_mgt

/// What the palette can do to the Mac itself. The names are Linux's, under
/// which its use is counted.
public nonisolated enum SystemAction: String, CaseIterable, Sendable {
    case lock
    case sleep = "suspend"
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
        }
    }

    /// It ends every app, so it takes a second Enter.
    var confirms: Bool {
        switch self {
        case .lock, .sleep: false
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
        }
    }
}

/// What the palette needs to act on the Mac.
public protocol ActionRunner: AnyObject {
    func run(_ action: SystemAction) async throws
}

/// Runs them from the app, not the daemon: they must work when that is down.
public final class SystemActions: ActionRunner {
    public init() {}

    public func run(_ action: SystemAction) async throws {
        switch action {
        case .lock: try Self.lock()
        case .sleep: try Self.sleep()
        // The events of <AERegistry.h> that ask nothing: the palette has.
        case .restart: try await Self.tellLoginWindow("rest")
        case .shutDown: try await Self.tellLoginWindow("shut")
        case .logOut: try await Self.tellLoginWindow("rlgo")
        }
    }

    /// macOS has no public call that locks the screen. This one is behind the
    /// Apple menu's Lock Screen.
    private static func lock() throws {
        let path = "/System/Library/PrivateFrameworks/login.framework/Versions/Current/login"
        guard let login = dlopen(path, RTLD_LAZY),
            let symbol = dlsym(login, "SACLockScreenImmediate")
        else { throw CallError(message: "this macOS has no way for strata to lock the screen") }
        typealias Lock = @convention(c) () -> Void
        unsafeBitCast(symbol, to: Lock.self)()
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

    /// loginwindow asks the apps to quit first, and one with unsaved work can
    /// call it off, as from the Apple menu.
    ///
    /// Waits while macOS asks whether strata may control loginwindow.
    @concurrent private nonisolated static func tellLoginWindow(_ event: String) async throws {
        let kind = event.utf8.reduce(AEEventID(0)) { $0 << 8 | AEEventID($1) }
        let target = NSAppleEventDescriptor(bundleIdentifier: "com.apple.loginwindow")
        let allowed = AEDeterminePermissionToAutomateTarget(
            target.aeDesc, AEEventClass(kCoreEventClass), kind, true)
        if allowed == OSStatus(errAEEventNotPermitted) {
            throw CallError(
                message: "macOS does not let Strata do this. Allow it to control loginwindow in "
                    + "System Settings › Privacy & Security › Automation.")
        }
        guard allowed == noErr else {
            throw CallError(message: "cannot reach loginwindow (error \(allowed))")
        }
        let message = NSAppleEventDescriptor(
            eventClass: AEEventClass(kCoreEventClass), eventID: kind, targetDescriptor: target,
            returnID: AEReturnID(kAutoGenerateReturnID),
            transactionID: AETransactionID(kAnyTransactionID))
        _ = try message.sendEvent(options: .noReply, timeout: TimeInterval(kAEDefaultTimeout))
    }
}
