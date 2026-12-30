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
    /// What its new sessions start on, unless one is picked.
    public var defaultModel: String?
    public var defaultPermissionMode: String?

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
        nonisolated struct Held: Decodable, Equatable, Sendable {
            var key: String?
            var from: String?
            var canDeliver: Bool?
        }
        nonisolated struct Queued: Decodable, Equatable, Sendable {
            var uuid: String?
            var text: String?
            var truncated: Bool?
            /// It keeps this when it is sent again under another uuid.
            var sentAt: Double?
            /// The session has it: it is in the conversation.
            var taken: Bool?
            /// Sent while a turn ran, so it waits.
            var midTurn: Bool?
            /// Kept from the session, to be edited.
            var held: Bool?
            var attachments: [Staged]?
        }
        nonisolated struct Context: Decodable, Equatable, Sendable {
            var tokens: Double
            var limit: Double
        }
        nonisolated struct Todo: Decodable, Equatable, Sendable {
            var text: String
            var activeForm: String?
            var status: String

            var isDoing: Bool { status == "in_progress" }
            var label: String { isDoing ? activeForm ?? text : text }
        }
        nonisolated struct Task: Decodable, Equatable, Sendable, Identifiable {
            var id: String
            var kind: String
            var type: String?
            var description: String?
            var status: String
            var startedAt: Double
            var endedAt: Double?
            var tools: Int?

            var label: String {
                let kind = kind == "agent" ? "sub-agent" : "background"
                return type.map { "\(kind) · \($0)" } ?? kind
            }
        }

        /// The tool call it is running.
        var tool: String?
        var turnStartedAt: Double?
        var turnEndedAt: Double?
        var tokens: Int?
        var costUsd: Double?
        var context: Context?
        var todos: [Todo]?
        var tasks: [Task]?
        var queued: [Queued]?
        /// Prompts its session ended without taking.
        var unsent: [Queued]?
        /// Messages from other sessions that wait for the user.
        var held: [Held]?
    }

    nonisolated struct Limit: Decodable, Equatable, Sendable {
        var type: String?
        var resetsAt: Double?
    }

    var id: String?
    var projectId: Int?
    var projectName: String?
    /// The directory it works in, by name.
    var name: String?
    var title: String?
    var state: String
    var detail: String?
    var updatedAt: Double?
    /// When it came into its state.
    var since: Double?
    /// strata runs it, so it can be talked to here.
    var hosted: Bool?
    var handedOffAt: Double?
    var cwd: String?
    var worktree: String?
    var branch: String?
    /// The project's intake conversation, which is no session.
    var intake: Bool?
    var model: String?
    var permissionMode: String?
    /// The usage limit that stopped its last turn.
    var limit: Limit?
    var resumeAt: Double?
    /// It is done, and its work was not reviewed since.
    var awaitingReview: Bool?
    /// The one last opened from its branch.
    var pullRequest: PullRequest?
    /// The session it proposes.
    var proposal: Proposal?
    var live: Live?

    var isFinished: Bool { awaitingReview ?? false }
    var hasFailed: Bool { state == "failed" }
    var needsYou: Bool {
        state == "needs_permission" || state == "waiting_input" || !(live?.held ?? []).isEmpty
    }
    var isHosted: Bool { hosted ?? false }
    /// It has a tab in its project's window.
    var isSession: Bool { !(intake ?? false) && (isHosted || handedOffAt != nil) }
}

/// The parts of the daemon's state the app follows.
public nonisolated struct Parts: Decodable, Sendable {
    public static let names = [
        "projects", "aerospace", "timers", "ringing", "agents", "agentRequests", "awake", "intake",
        "designs", "reviewNotes", "spend", "limits",
    ]

    public var projects: [Project]?
    public var aerospace: AeroSpace?
    public var timers: [RunningTimer]?
    public var ringing: [RungTimer]?
    public var agents: [Agent]?
    /// What hosted agents wait on the user for, oldest first.
    public var agentRequests: [Item.Request]?
    public var awake: Awake?
    /// The design each agent shows, by its id.
    public var designs: [String: Design]?
    /// The notes on each agent's diff that were not sent, oldest first.
    public var reviewNotes: [String: [ReviewNote]]?
    /// Each project's intake conversation.
    public var intake: [Intake]?
    /// What agents spent this week.
    public var spend: Spend?
    public var limits: Limits?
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
    /// JSON-RPC's, of an error the daemon answered with.
    public var code: Int?
    /// Why GitHub could not be read, or what is wrong with a card's text.
    var data: Detail?

    nonisolated struct Detail: Decodable, Equatable, Sendable {
        var reason: String?
        /// When a rate limit ends, in Unix milliseconds.
        var until: Double?
        /// How many characters nobody can see a card's text has, and its
        /// fields without them.
        var hidden: Int?
        var title: String?
        var body: String?
        var text: String?
    }

    private enum Keys: CodingKey { case message, code, data }

    public init(from decoder: any Decoder) throws {
        let c = try decoder.container(keyedBy: Keys.self)
        message = try c.decode(String.self, forKey: .message)
        code = try c.decodeIfPresent(Int.self, forKey: .code)
        // Other errors have something else here.
        data = try? c.decodeIfPresent(Detail.self, forKey: .data)
    }

    public init(message: String, code: Int? = nil) {
        self.message = message
        self.code = code
    }

    static let disconnected = CallError(message: "strata is not running")
}
