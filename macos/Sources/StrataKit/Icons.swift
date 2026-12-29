import AppKit
import Observation

/// Apps' icons, drawn before they are needed: the first time one is drawn
/// takes up to 60 ms, which would hold up typing.
@Observable
final class Icons {
    static let shared = Icons()

    private var images: [String: CGImage] = [:]
    private struct Source: Equatable {
        var file: URL
        /// Changes when the app is updated in place.
        var modified: Date?
    }

    /// Where the icons `images` has, or will have soon, are from.
    @ObservationIgnored private var sources: [String: Source] = [:]
    @ObservationIgnored private var loading: Task<Void, Never>?

    /// `nil` until it is drawn.
    func of(_ key: String) -> CGImage? { images[key] }

    /// Draws the icons of the apps it does not have, one after the other.
    func load(_ apps: [App]) {
        load(apps.map { ($0.key, $0.url) })
    }

    /// Draws the icon of an app that is not in the usual folders, but has a
    /// window.
    func find(_ key: String) {
        guard sources[key] == nil,
            let url = NSWorkspace.shared.urlForApplication(withBundleIdentifier: key)
        else { return }
        load([(key, url)])
    }

    private func load(_ apps: [(key: String, url: URL)]) {
        let new = apps.map { app in
            // A link's own icon has an arrow on it. And an app that Nix
            // updated is a link to another place.
            let file = app.url.resolvingSymlinksInPath()
            let attributes = try? FileManager.default.attributesOfItem(
                atPath: file.appending(path: "Contents/Info.plist").path)
            return (app.key, Source(file: file, modified: attributes?[.modificationDate] as? Date))
        }.filter { sources[$0.0] != $0.1 }
        guard !new.isEmpty else { return }
        for (key, source) in new { sources[key] = source }
        let before = loading
        loading = Task(priority: .utility) {
            await before?.value
            for (key, source) in new {
                if let image = await Self.draw(source.file) { images[key] = image }
            }
        }
    }

    @concurrent private nonisolated static func draw(_ file: URL) async -> CGImage? {
        // For 20 points on a Retina screen.
        let side = 40
        guard
            let space = CGColorSpace(name: CGColorSpace.sRGB),
            let context = CGContext(
                data: nil, width: side, height: side, bitsPerComponent: 8, bytesPerRow: 0,
                space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return nil }
        let icon = NSWorkspace.shared.icon(forFile: file.path)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        icon.draw(in: NSRect(x: 0, y: 0, width: side, height: side))
        NSGraphicsContext.restoreGraphicsState()
        return context.makeImage()
    }
}
