import AppKit

/// The window in front, by AeroSpace's id, which is the window server's. No
/// permission is needed for a window's number and owner, only for its title.
public func frontWindow() -> String? {
    guard let app = NSWorkspace.shared.frontmostApplication,
        let windows = CGWindowListCopyWindowInfo(
            [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]
    else { return nil }
    // Front to back. Layer 0 leaves out menus and panels.
    let front = windows.first {
        $0[kCGWindowOwnerPID as String] as? pid_t == app.processIdentifier
            && $0[kCGWindowLayer as String] as? Int == 0
    }
    return (front?[kCGWindowNumber as String] as? Int).map(String.init)
}
