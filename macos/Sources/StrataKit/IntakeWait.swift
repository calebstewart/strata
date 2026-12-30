import Foundation

/// Something a project's intake conversation waits on the user for, in the
/// inbox and in a notification (shell/inbox/intake.js). It never has the text
/// that would go, and nothing is sent or approved from it: that is done on
/// the card, which shows all of it.
nonisolated struct IntakeWait: Equatable, Sendable {
    /// What waits.
    enum Kind: Equatable, Sendable {
        /// A message. The turn waits with it, so it needs the user.
        case message
        /// A change on GitHub. Nothing waits for it.
        case change
    }

    /// The same as long as the card is. The daemon counts ids from 1 again
    /// after a restart, so it has the time too.
    let id: String
    let kind: Kind
    let agent: String
    let project: Int
    /// The conversation's: `strata intake`.
    let name: String
    let text: String
    let since: Double

    var note: String {
        switch kind {
        case .message: "Enter shows it in the project's tab, where you can send or decline it."
        case .change: "Enter shows it in the project's tab, where you can approve or decline it."
        }
    }

    /// Those of a conversation.
    static func all(of intake: Intake, name: String) -> [Self] {
        func wait(_ kind: Kind, _ id: Int, _ at: Double, _ text: String) -> Self {
            Self(
                id: "i:\(intake.agent):\(kind):\(id):\(Int64(at))", kind: kind, agent: intake.agent,
                project: intake.project, name: name, text: text, since: at)
        }
        return [
            intake.message.map { wait(.message, $0.id, $0.proposedAt, "Message to \($0.to.title)") },
            intake.githubWrite.map { wait(.change, $0.id, $0.proposedAt, text(of: $0)) },
        ].compactMap(\.self)
    }

    private static func text(of write: GithubWrite) -> String {
        func number(_ item: GithubWrite.Item?) -> String { item.map { "#\($0.number)" } ?? "#?" }
        return switch write.kind {
        case "create": "New issue in \(write.repo): \(write.title ?? "")"
        case "update": "Edit \(number(write.issue)) in \(write.repo): \(write.issue?.title ?? "")"
        case "close_duplicate":
            "Close \(number(write.target)) in \(write.repo) as a duplicate of \(number(write.original))"
        default: "A change in \(write.repo)"
        }
    }
}

/// What every project's intake waits for, from the daemon's state.
nonisolated struct IntakeWaits {
    private var intakes: [Intake] = []
    private var names: [String: String] = [:]
    private(set) var all: [IntakeWait] = []

    /// Whether anything waits that did not, or no longer does.
    mutating func update(_ parts: Parts) -> Bool {
        if let intakes = parts.intake { self.intakes = intakes }
        if let agents = parts.agents {
            names = agents.reduce(into: [:]) {
                if $1.intake == true, let id = $1.id { $0[id] = $1.title }
            }
        }
        let before = all
        all = intakes.flatMap { IntakeWait.all(of: $0, name: names[$0.agent] ?? "Project intake") }
            .sorted { $0.since < $1.since }
        return all != before
    }

    func rows(_ group: InboxModel.Group) -> [InboxModel.Row] {
        all.filter { $0.kind == (group == .need ? .message : .change) }
            .map { InboxModel.Row(id: $0.id, group: group, what: .intake($0)) }
    }
}
