import Foundation

/// The app's configuration, a JSON file the home-manager module writes.
public nonisolated struct Config: Decodable, Equatable, Sendable {
    public nonisolated enum Surface: String, Decodable, Sendable {
        case palette, clipboard
    }

    public nonisolated struct Bind: Decodable, Equatable, Sendable {
        /// What the key shows or hides.
        public var app: Surface
        /// As AeroSpace spells it (`space`, `d`, `leftSquareBracket`).
        public var key: String
        /// `SUPER` (Command), `ALT`, `CTRL`, `SHIFT`.
        public var mods: [String]

        public init(app: Surface, key: String, mods: [String]) {
            self.app = app
            self.key = key
            self.mods = mods
        }
    }

    public var binds: [Bind] = []
    public var theme = Theme()
    public var clipboard = ClipRules()

    public init() {}

    private enum Keys: CodingKey { case binds, theme, clipboard }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        binds = try c.decodeIfPresent([Bind].self, forKey: .binds) ?? []
        theme = try c.decodeIfPresent(Theme.self, forKey: .theme) ?? Theme()
        clipboard = try c.decodeIfPresent(ClipRules.self, forKey: .clipboard) ?? ClipRules()
    }

    public static func load(_ path: String) throws -> Config {
        try JSONDecoder().decode(Config.self, from: Data(contentsOf: URL(filePath: path)))
    }
}
