import AppKit

/// Calls from SkyLight, a private framework of macOS: any update may take one
/// away, so everything here does without.
enum SkyLight {
    private typealias Connection = @convention(c) () -> Int32
    private typealias SetAlpha = @convention(c) (Int32, Double, Double, Float) -> Int32
    private typealias CopySpaces = @convention(c) (Int32) -> Unmanaged<CFArray>?

    private static let library = dlopen(
        "/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight", RTLD_LAZY)
    private static let connection = call("SLSMainConnectionID", Connection.self)
    private static let setAlpha = call("SLSSetMenuBarInsetAndAlpha", SetAlpha.self)
    private static let copySpaces = call("SLSCopyManagedDisplaySpaces", CopySpaces.self)

    private static func call<Call>(_ name: String, _: Call.Type) -> Call? {
        guard let library, let symbol = dlsym(library, name) else {
            log("this macOS has no \(name)")
            return nil
        }
        return unsafeBitCast(symbol, to: Call.self)
    }

    static func setMenuBar(alpha: Float) {
        guard let connection, let setAlpha else { return }
        let error = setAlpha(connection(), 0, 1, alpha)
        if error != 0 { log("cannot change the menu bar's transparency (error \(error))") }
    }

    /// The displays showing an app's full-screen space.
    static func fullScreenDisplays() -> Set<String> {
        guard let connection, let copySpaces,
            let displays = copySpaces(connection())?.takeRetainedValue() as? [[String: Any]]
        else { return [] }
        return fullScreen(in: displays)
    }

    /// The one display listed while all of them share their spaces.
    nonisolated static let everyDisplay = "Main"

    nonisolated static func fullScreen(in displays: [[String: Any]]) -> Set<String> {
        // A desktop is 0.
        let fullScreen = 4
        return Set(
            displays.compactMap { display in
                let space = display["Current Space"] as? [String: Any]
                guard space?["type"] as? Int == fullScreen else { return nil }
                return display["Display Identifier"] as? String
            })
    }
}

extension NSScreen {
    /// What SkyLight calls it.
    var displayIdentifier: String? {
        let key = NSDeviceDescriptionKey("NSScreenNumber")
        guard let id = deviceDescription[key] as? CGDirectDisplayID,
            let uuid = CGDisplayCreateUUIDFromDisplayID(id)?.takeRetainedValue()
        else { return nil }
        return CFUUIDCreateString(nil, uuid) as String?
    }
}
