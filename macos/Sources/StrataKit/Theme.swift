import AppKit
import SwiftUI

/// strata's colours, as nix/theme.nix derives them from the palette: six hex
/// digits each. The defaults are its default palette's.
public nonisolated struct Theme: Decodable, Equatable, Sendable {
    public var dark = true
    public var background = "1e1e2e"
    public var surface = "181825"
    public var surfaceHigh = "313244"
    public var foreground = "cdd6f4"
    public var text2 = "a6adc8"
    public var text3 = "7f849c"
    /// For lines and fills.
    public var muted = "45475a"
    public var accent = "89b4fa"
    public var ok = "a6e3a1"
    public var warn = "f9e2af"
    public var error = "f38ba8"
    /// Something to look at, and an agent that waits for you.
    public var notify = "94e2d5"
    public var attention = "cba6f7"
    public var syntaxKeyword = "cba6f7"
    public var syntaxType = "f9e2af"
    public var syntaxFunction = "89b4fa"
    public var syntaxString = "a6e3a1"
    public var syntaxConstant = "fab387"
    public var syntaxMeta = "94e2d5"
    /// In the order the daemon hands out projects' `color`.
    public var projects = ["89b4fa", "fab387", "a6e3a1", "f2cdcd", "b4befe"]

    public init() {}

    /// For what is on black whatever the theme: a light one's colours are too
    /// dark there, so the default palette's.
    var onBlack: Theme { dark ? self : Theme() }

    func project(_ index: Int?) -> Color {
        guard let index, index >= 0, !projects.isEmpty else { return Color(hex: text3) }
        return Color(hex: projects[index % projects.count])
    }
}

extension Color {
    nonisolated init(hex: String) {
        let value = UInt32(hex, radix: 16) ?? 0
        self.init(
            .sRGB,
            red: Double(value >> 16 & 0xFF) / 255,
            green: Double(value >> 8 & 0xFF) / 255,
            blue: Double(value & 0xFF) / 255
        )
    }
}

extension NSColor {
    nonisolated convenience init(hex: String) {
        let value = UInt32(hex, radix: 16) ?? 0
        self.init(
            srgbRed: Double(value >> 16 & 0xFF) / 255, green: Double(value >> 8 & 0xFF) / 255,
            blue: Double(value & 0xFF) / 255, alpha: 1)
    }
}
