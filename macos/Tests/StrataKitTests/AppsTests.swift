import Foundation
import Testing

@testable import StrataKit

@Suite struct AppsTests {
    private func add(_ app: String, _ id: String?, in folder: URL, _ more: [String: Any] = [:]) throws {
        let contents = folder.appending(path: "\(app).app/Contents")
        try FileManager.default.createDirectory(at: contents, withIntermediateDirectories: true)
        var info = more
        info["CFBundleIdentifier"] = id
        try PropertyListSerialization.data(fromPropertyList: info, format: .xml, options: 0)
            .write(to: contents.appending(path: "Info.plist"))
    }

    @Test func findsEachAppOnce() throws {
        let root = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let first = root.appending(path: "first")
        let store = root.appending(path: "store")
        try add("Zed", "dev.zed", in: first)
        try add("Visual Studio Code", "code", in: first, ["CFBundleName": "Code"])
        try add("Helper", "helper", in: first, ["LSBackgroundOnly": true])
        try add(".Hidden", "hidden", in: first)
        try add("No Identifier", nil, in: first)
        // As home-manager links its apps, and as launchers for them stand by.
        try add("Ghostty", "ghostty", in: store)
        try FileManager.default.createSymbolicLink(
            at: first.appending(path: "Home Apps"), withDestinationURL: store)
        try add("Ghostty", "launcher", in: first.appending(path: "Launchers"))
        let second = root.appending(path: "second")
        try add("Zed Copy", "dev.zed", in: second)

        let apps = InstalledApps.scan([first, second, root.appending(path: "nothing")])
        #expect(apps.map(\.name) == ["Ghostty", "No Identifier", "Visual Studio Code", "Zed"])
        #expect(apps.first?.key == "ghostty")
        #expect(apps[1].key == apps[1].url.path)
        #expect(apps[2].alias == "Code")
        #expect(apps[3].alias == "")
    }
}
