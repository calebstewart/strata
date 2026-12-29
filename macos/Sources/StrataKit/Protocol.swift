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
    public var home: Bool
    /// Which of the theme's project colours it has, while it is open.
    public var color: Int?

    public init(
        id: Int, name: String, path: String, open: Bool = true, active: Bool = false,
        monitor: String? = nil, windows: Int = 0, home: Bool = false, color: Int? = nil
    ) {
        self.id = id
        self.name = name
        self.path = path
        self.open = open
        self.active = active
        self.monitor = monitor
        self.windows = windows
        self.home = home
        self.color = color
    }
}

public nonisolated struct Window: Codable, Equatable, Sendable {
    public var address: String
    /// Its app's bundle identifier.
    public var app: String
    public var title: String
    public var workspace: String
    /// The project whose workspace it is on.
    public var project: Int?

    private enum CodingKeys: String, CodingKey {
        case address, title, workspace, project
        case app = "class"
    }

    public init(address: String, app: String, title: String, workspace: String, project: Int? = nil) {
        self.address = address
        self.app = app
        self.title = title
        self.workspace = workspace
        self.project = project
    }
}

public nonisolated struct AeroSpace: Codable, Equatable, Sendable {
    public nonisolated struct Monitor: Codable, Equatable, Sendable {
        public var name: String
        public var focused: Bool
        /// The project it shows.
        public var project: Int?
    }
    public var monitors: [Monitor]
}

public nonisolated struct Agent: Decodable, Equatable, Sendable {
    nonisolated struct Live: Decodable, Equatable, Sendable {
        nonisolated struct Held: Decodable, Equatable, Sendable {}
        /// Messages from other sessions that wait for the user.
        var held: [Held]?
    }

    var state: String
    /// It is done, and its work was not reviewed since.
    var awaitingReview: Bool?
    var live: Live?

    var isFinished: Bool { awaitingReview ?? false }
    var hasFailed: Bool { state == "failed" }
    var needsYou: Bool {
        state == "needs_permission" || state == "waiting_input" || !(live?.held ?? []).isEmpty
    }
}

/// The parts of the daemon's state the app follows.
public nonisolated struct Parts: Decodable, Sendable {
    public static let names = ["projects", "aerospace", "timers", "ringing", "agents", "awake"]

    public var projects: [Project]?
    public var aerospace: AeroSpace?
    public var timers: [RunningTimer]?
    public var ringing: [RungTimer]?
    public var agents: [Agent]?
    public var awake: Awake?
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
