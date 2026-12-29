import Foundation

/// What strata's daemon says over its socket (docs/protocol.md). Only the
/// fields the app reads.

public nonisolated struct Project: Codable, Equatable, Sendable, Identifiable {
    public var id: Int
    public var name: String
    public var path: String
    public var open: Bool
    public var active: Bool
    /// The monitor showing it.
    public var monitor: String?
    public var windows: Int
    /// Which of the theme's project colours it has, while it is open.
    public var color: Int?

    public init(
        id: Int, name: String, path: String, open: Bool = true, active: Bool = false,
        monitor: String? = nil, windows: Int = 0, color: Int? = nil
    ) {
        self.id = id
        self.name = name
        self.path = path
        self.open = open
        self.active = active
        self.monitor = monitor
        self.windows = windows
        self.color = color
    }
}

public nonisolated struct AeroSpace: Codable, Equatable, Sendable {
    public nonisolated struct Monitor: Codable, Equatable, Sendable {
        public var name: String
        public var focused: Bool
    }
    public var monitors: [Monitor]
}

/// The parts of the daemon's state the app follows.
public nonisolated struct Parts: Decodable, Sendable {
    public static let names = ["projects", "aerospace"]

    public var projects: [Project]?
    public var aerospace: AeroSpace?
}

/// An entry to rank, and where one ranked.
public nonisolated struct RankItem: Encodable, Equatable, Sendable {
    public var kind: String
    public var key: String
    public var label: String
    public var extra: String
}

public nonisolated struct Ranked: Decodable, Equatable, Sendable {
    public var index: Int
    /// The characters of the label that matched.
    public var positions: [Int]

    public init(index: Int, positions: [Int] = []) {
        self.index = index
        self.positions = positions
    }
}

/// An error the daemon answered with, or that kept a call from reaching it.
public nonisolated struct CallError: Error, Equatable, Decodable, Sendable {
    public var message: String

    public init(message: String) {
        self.message = message
    }

    static let disconnected = CallError(message: "strata is not running")
}
