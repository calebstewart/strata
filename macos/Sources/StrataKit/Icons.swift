import AppKit
import Observation

/// Apps' icons, drawn before they are needed: the first time one is drawn
/// takes up to 60 ms, which would hold up typing.
@Observable
final class Icons {
    static let shared = Icons()

    private var images: [String: CGImage] = [:]
    /// Which files' icons `images` has, or will have soon.
    @ObservationIgnored private var files: [String: URL] = [:]
    @ObservationIgnored private var loading: Task<Void, Never>?

    /// `nil` until it is drawn.
    func of(_ key: String) -> CGImage? { images[key] }

    /// Draws the icons of the apps it does not have, one after the other.
    func load(_ apps: [App]) {
        // A link's own icon has an arrow on it. And an app that Nix updated
        // is a link to another place.
        let new = apps.map { (key: $0.key, file: $0.url.resolvingSymlinksInPath()) }
            .filter { files[$0.key] != $0.file }
        guard !new.isEmpty else { return }
        for (key, file) in new { files[key] = file }
        let before = loading
        loading = Task(priority: .utility) {
            await before?.value
            for (key, file) in new {
                images[key] = await Self.draw(file)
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
