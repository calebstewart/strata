import AppKit

/// An installed app.
public nonisolated struct App: Equatable, Sendable {
    /// What the Finder calls it.
    public var name: String
    /// Its other names, to search: its file's (Voice Memos: VoiceMemos) and
    /// what it calls itself (Visual Studio Code: Code).
    public var alias: String
    /// Its bundle identifier, or its path without one.
    public var key: String
    public var url: URL

    public init(name: String, alias: String = "", key: String, url: URL) {
        self.name = name
        self.alias = alias
        self.key = key
        self.url = url
    }
}

/// What the palette needs of the system's apps.
public protocol AppSource: AnyObject {
    func installed() async -> [App]
    func open(_ app: App) async throws
}

public final class InstalledApps: AppSource {
    /// Where one app is in two places, the earlier counts.
    nonisolated static let folders = [
        "/Applications", NSHomeDirectory() + "/Applications", "/System/Applications",
        "/System/Library/CoreServices/Applications",
    ].map { URL(filePath: $0) }
    nonisolated static let finder = URL(filePath: "/System/Library/CoreServices/Finder.app")

    public init() {}

    public func installed() async -> [App] {
        let apps = await Self.find()
        Icons.shared.load(apps)
        return apps
    }

    @concurrent private nonisolated static func find() async -> [App] {
        scan(folders) + [app(at: finder)].compactMap(\.self)
    }

    /// The apps in `folders` and the folders directly in them, by name.
    nonisolated static func scan(_ folders: [URL]) -> [App] {
        var found: [App] = []
        var files: Set<String> = []
        var keys: Set<String> = []
        func add(_ url: URL) {
            // By file name too: home-manager's setups often put a launcher
            // with an identifier of its own beside each app.
            let file = url.lastPathComponent.lowercased()
            guard let app = app(at: url), !files.contains(file), !keys.contains(app.key)
            else { return }
            files.insert(file)
            keys.insert(app.key)
            found.append(app)
        }
        for folder in folders {
            let entries = contents(folder)
            entries.filter { $0.pathExtension == "app" }.forEach(add)
            for inner in entries where inner.pathExtension != "app" {
                contents(inner).filter { $0.pathExtension == "app" }.forEach(add)
            }
        }
        return found.sorted {
            $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending
        }
    }

    private nonisolated static func contents(_ folder: URL) -> [URL] {
        // Resolved, as listing a link to a folder fails. Not the apps
        // themselves, whose links outlive what they point to.
        let names = try? FileManager.default.contentsOfDirectory(
            atPath: folder.resolvingSymlinksInPath().path)
        return (names ?? []).filter { !$0.hasPrefix(".") }.sorted()
            .map { folder.appending(path: $0) }
    }

    private nonisolated static func app(at url: URL) -> App? {
        guard
            let data = try? Data(contentsOf: url.appending(path: "Contents/Info.plist")),
            let info = try? PropertyListSerialization.propertyList(from: data, format: nil)
                as? [String: Any],
            info["LSBackgroundOnly"] as? Bool != true
        else { return nil }
        let file = url.deletingPathExtension().lastPathComponent
        // Ends in .app only if the Finder is set to show that.
        var name = FileManager.default.displayName(atPath: url.path)
        if name.hasSuffix(".app") { name.removeLast(4) }
        let own = (info["CFBundleDisplayName"] ?? info["CFBundleName"]) as? String ?? file
        return App(
            name: name, alias: Set([file, own]).subtracting([name]).sorted().joined(separator: " "),
            key: info["CFBundleIdentifier"] as? String ?? url.path, url: url)
    }

    public func open(_ app: App) async throws {
        // One that is running comes to the front, also when an update has
        // since put another copy in its place.
        let running = NSRunningApplication.runningApplications(withBundleIdentifier: app.key)
        let url = running.lazy.compactMap(\.bundleURL).first ?? app.url
        _ = try await NSWorkspace.shared.openApplication(
            at: url, configuration: NSWorkspace.OpenConfiguration())
    }
}
