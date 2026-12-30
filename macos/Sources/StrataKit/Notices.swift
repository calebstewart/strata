import Foundation
import UserNotifications

/// What a notification about an agent says and offers.
struct Notice: Equatable {
    enum Offer: Equatable {
        /// Only a click, which opens the session.
        case open
        /// All that would run is shown.
        case allow(Item.Request)
        case deny(Item.Request)
        case keepPlanning(Item.Request)

        var request: Item.Request? {
            switch self {
            case .open: nil
            case .allow(let request), .deny(let request), .keepPlanning(let request): request
            }
        }
    }

    let agent: String
    let project: Int?
    let title: String
    let body: String
    let offer: Offer
    /// What it is about. One about nothing new is not shown again.
    let about: Set<String>
}

enum NoticeAnswer { case open, allow, deny }

/// Where notifications are shown.
protocol NoticeBoard: AnyObject {
    func post(_ notice: Notice)
    func withdraw(_ agent: String)
}

/// Tells of an agent that needs the user or failed, unless they are looking
/// at it, and takes that back once it is over. The words are Linux's
/// (crates/strata-core/src/attention/requests.rs).
public final class Notices {
    public var onOpen: (_ project: Int, _ agent: String) -> Void = { _, _ in }
    /// The session the user looks at.
    public var looking: () -> String? = { nil }

    private let backend: any AgentBackend
    private let board: any NoticeBoard
    private var agents: [Agent] = []
    private var requests: [Item.Request] = []
    private var waits = IntakeWaits()
    /// Requests answered here that the daemon still lists.
    private var answered: Set<Item.Number> = []
    /// Where each agent is, also a project's intake.
    private var projects: [String: Int] = [:]
    private var states: [String: String] = [:]
    /// Agents that failed while Strata ran.
    private var failed: Set<String> = []
    /// Told or seen already, by agent.
    private var known: [String: Set<String>] = [:]
    private var posted: [String: Notice] = [:]

    init(backend: any AgentBackend, board: any NoticeBoard) {
        self.backend = backend
        self.board = board
    }

    public func update(_ parts: Parts) {
        if let all = parts.agents {
            agents = all.filter(\.isSession)
            projects = all.reduce(into: [:]) { if let id = $1.id { $0[id] = $1.projectId } }
            for agent in agents {
                guard let id = agent.id else { continue }
                if !agent.hasFailed {
                    failed.remove(id)
                } else if let before = states[id], before != "failed" {
                    failed.insert(id)
                }
                states[id] = agent.state
            }
        }
        if let all = parts.agentRequests {
            requests = all
            answered.formIntersection(all.map(\.id))
        }
        let isWaitNew = waits.update(parts)
        if parts.agents != nil || parts.agentRequests != nil || isWaitNew { sync() }
    }

    /// The user looks at another session, or away.
    public func look() { sync() }

    private func sync() {
        let wanted = wanted()
        for agent in known.keys where wanted[agent] == nil {
            known[agent] = nil
            withdraw(agent)
        }
        let seen = looking()
        for (agent, notice) in wanted {
            if agent == seen {
                known[agent] = notice.about
                withdraw(agent)
            } else if !notice.about.isSubset(of: known[agent] ?? []) {
                known[agent] = notice.about
                post(notice)
            } else if let old = posted[agent], old.about != notice.about {
                // It says too much: one of several was answered.
                known[agent] = notice.about
                post(notice)
            }
        }
    }

    private func post(_ notice: Notice) {
        posted[notice.agent] = notice
        board.post(notice)
    }

    private func withdraw(_ agent: String) {
        if posted.removeValue(forKey: agent) != nil { board.withdraw(agent) }
    }

    /// From a notification, which the system took away with the click, and
    /// the id of the request it was about.
    func answer(_ answer: NoticeAnswer, for agent: String, request: String?) async {
        // One that was replaced under the pointer said something else.
        guard answer == .open || request == posted[agent]?.offer.request?.id.text else { return }
        let notice = posted.removeValue(forKey: agent)
        switch (answer, notice?.offer) {
        case (.allow, .allow(let request)):
            await send(RequestAnswer(id: request.id, decision: .allow), to: request)
        case (.deny, .allow(let request)), (.deny, .deny(let request)),
            (.deny, .keepPlanning(let request)):
            await send(RequestAnswer(id: request.id, decision: .deny), to: request)
        case (.open, _):
            let project = notice?.project ?? projects[agent]
            if let project { onOpen(project, agent) }
        default: break
        }
    }

    private func send(_ answer: RequestAnswer, to request: Item.Request) async {
        guard let agent = request.agent else { return }
        // What was shown, and nothing that came in its place.
        guard requests.contains(where: { Self.isSame($0, request) }) else { return tellAgain(agent) }
        answered.insert(request.id)
        // Of the others it waits on: the click took their notification too.
        tellAgain(agent)
        do {
            _ = try await backend.answer(answer)
        } catch {
            log("cannot answer an agent's request: \(error)")
            // It still waits.
            if answered.remove(request.id) != nil { tellAgain(agent) }
        }
    }

    private func tellAgain(_ agent: String) {
        known[agent] = nil
        sync()
    }

    /// Whether both would run the same. A session can be renamed meanwhile.
    private static func isSame(_ one: Item.Request, _ other: Item.Request) -> Bool {
        var one = one
        one.agentName = other.agentName
        one.projectId = other.projectId
        one.projectName = other.projectName
        return one == other
    }

    // MARK: What to tell

    private func wanted() -> [String: Notice] {
        var wanted: [String: Notice] = [:]
        for agent in agents {
            guard let id = agent.id else { continue }
            let title = agent.title ?? "An agent"
            func notice(_ what: String, _ body: String, _ about: Set<String>) -> Notice {
                Notice(
                    agent: id, project: agent.projectId, title: "\(title) \(what)",
                    body: Self.cut(body), offer: .open, about: about)
            }
            let held = agent.live?.held ?? []
            if let first = held.first {
                wanted[id] = notice(
                    "holds a message", "From \(first.from ?? "another session"). Open it to deliver it.",
                    Set(held.map { "held:" + ($0.key ?? "") }))
            } else if failed.contains(id) {
                wanted[id] = notice(
                    "failed", AgentStatus(agent: agent, now: .now).detail,
                    ["failed:\(agent.since ?? 0)"])
            } else if !agent.isHosted, agent.needsYou {
                wanted[id] = notice("needs you", agent.detail ?? "", ["waits:\(agent.since ?? 0)"])
            }
        }
        // A change on GitHub holds nothing up: the inbox lists it.
        for wait in waits.all where wait.kind == .message { wanted[wait.agent] = Self.notice(for: wait) }
        // A plan's own notification stands for the design it shows.
        let asking = requests.filter { $0.kind != "design" && $0.agent != nil && !answered.contains($0.id) }
        for (agent, group) in Dictionary(grouping: asking, by: { $0.agent ?? "" }) {
            wanted[agent] = Self.notice(for: group, of: agent)
        }
        return wanted
    }

    /// Without a word of the message: its start would pass for all of it.
    static func notice(for message: IntakeWait) -> Notice {
        Notice(
            agent: message.agent, project: message.project,
            title: "\(message.name) wants to send a message",
            body: cut(message.text) + ". Open it to read it, and to send or decline it.", offer: .open,
            about: [message.id])
    }

    static func notice(for requests: [Item.Request], of agent: String) -> Notice {
        let first = requests[0]
        let name = first.agentName ?? "An agent"
        let title: String
        var body = cut(first.summary ?? "")
        let offer: Notice.Offer
        switch first.kind {
        case "question":
            title = "\(name) has a question"
            offer = .open
        case "plan":
            title = "\(name) has a plan for you"
            body += "\nApprove it in the agent window."
            offer = .keepPlanning(first)
        default:
            let tool = first.tool ?? "a tool"
            title = tool == "Bash" ? "\(name) wants to run Bash" : "\(name) wants to use \(tool)"
            let shown = first.target ?? first.summary ?? ""
            if let why = withheld(first) {
                body = cut(shown) + "\n" + why
                offer = .deny(first)
            } else {
                body = shown
                offer = .allow(first)
            }
        }
        return Notice(
            agent: agent, project: first.projectId,
            title: requests.count > 1 ? "\(name): \(requests.count) requests" : title, body: body,
            offer: offer, about: Set(requests.map { "request:" + $0.id.text }))
    }

    /// Why Allow is not offered: the notification does not show all of what
    /// would run.
    private static func withheld(_ request: Item.Request) -> String? {
        if request.truncated == true { return "Cut short for display. Open it to see all of it." }
        let plain = [
            "Bash": ["command", "description", "timeout", "run_in_background"],
            "Read": ["file_path", "offset", "limit"], "WebFetch": ["url", "prompt"],
            "WebSearch": ["query"],
        ]
        guard let known = plain[request.tool ?? ""], let target = request.target,
            case .object(let fields) = request.input, fields.keys.allSatisfy(known.contains)
        else { return "Open it to see the whole request before allowing." }
        if request.hiddenChars == true {
            return "Has characters that don't show. Open it to see all of it."
        }
        // The system reads the text as a format, and drops `%s` and the like.
        if target.contains("%") { return "Has a % sign, which macOS may not show. Open it to see it." }
        // A banner has two short lines for it.
        if target.count > 80 || target.contains(where: \.isNewline) {
            return "Too long to show here. Open it before allowing."
        }
        return nil
    }

    private static func cut(_ text: String) -> String {
        text.count <= 160 ? text : text.prefix(160) + "…"
    }
}

/// The system's own notifications.
public final class SystemNotices: NSObject, NoticeBoard {
    private let center = UNUserNotificationCenter.current()
    /// Asks the user once. What comes meanwhile waits for the answer too.
    private var permission: Task<Void, any Error>?
    private var current: [String: Notice] = [:]
    private var onAnswer: (NoticeAnswer, String, String?) async -> Void = { _, _, _ in }

    /// `nil` outside an app's bundle, where the system has none to give.
    public static func start(backend: any AgentBackend) -> Notices? {
        guard Bundle.main.bundleIdentifier != nil, Bundle.main.bundlePath.hasSuffix(".app") else {
            return nil
        }
        let board = SystemNotices()
        let notices = Notices(backend: backend, board: board)
        board.onAnswer = { [weak notices] in await notices?.answer($0, for: $1, request: $2) }
        return notices
    }

    private override init() {
        super.init()
        center.delegate = self
        // Not from the lock screen.
        func action(_ id: String, _ title: String) -> UNNotificationAction {
            UNNotificationAction(identifier: id, title: title, options: .authenticationRequired)
        }
        let open = UNNotificationAction(identifier: "open", title: "Open", options: .foreground)
        center.setNotificationCategories([
            UNNotificationCategory(
                identifier: "allow", actions: [action("allow", "Allow"), action("deny", "Deny")],
                intentIdentifiers: []),
            UNNotificationCategory(
                identifier: "deny", actions: [action("deny", "Deny"), open], intentIdentifiers: []),
            UNNotificationCategory(
                identifier: "plan", actions: [action("deny", "Keep planning"), open],
                intentIdentifiers: []),
        ])
        // Another run's: what still waits is told again.
        center.removeAllDeliveredNotifications()
    }

    func post(_ notice: Notice) {
        let content = UNMutableNotificationContent()
        content.title = notice.title
        content.body = notice.body
        content.sound = .default
        content.threadIdentifier = notice.agent
        if let request = notice.offer.request { content.userInfo = ["request": request.id.text] }
        content.categoryIdentifier =
            switch notice.offer {
            case .open: ""
            case .allow: "allow"
            case .deny: "deny"
            case .keepPlanning: "plan"
            }
        let request = UNNotificationRequest(identifier: notice.agent, content: content, trigger: nil)
        current[notice.agent] = notice
        Task {
            do {
                try await askPermission()
                // The user may have taken a while to say, and it is over.
                guard current[notice.agent] == notice else { return }
                try await center.add(request)
                if current[notice.agent] == nil {
                    center.removeDeliveredNotifications(withIdentifiers: [notice.agent])
                }
            } catch {
                log("cannot send a notification: \(error.localizedDescription)")
            }
        }
    }

    private func askPermission() async throws {
        let asking =
            permission
            ?? Task { [center] in
                _ = try await center.requestAuthorization(options: [.alert, .sound])
            }
        permission = asking
        try await asking.value
    }

    func withdraw(_ agent: String) {
        current[agent] = nil
        center.removeDeliveredNotifications(withIdentifiers: [agent])
    }
}

extension SystemNotices: UNUserNotificationCenterDelegate {
    /// Also while an agent window is in front.
    public nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, willPresent notification: UNNotification
    ) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }

    public nonisolated func userNotificationCenter(
        _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
    ) async {
        let agent = response.notification.request.identifier
        let answer: NoticeAnswer? =
            switch response.actionIdentifier {
            case UNNotificationDefaultActionIdentifier, "open": .open
            case "allow": .allow
            case "deny": .deny
            default: nil
            }
        let request = response.notification.request.content.userInfo["request"] as? String
        if let answer { await self.answer(answer, agent, request) }
    }

    private func answer(_ answer: NoticeAnswer, _ agent: String, _ request: String?) async {
        await onAnswer(answer, agent, request)
    }
}
