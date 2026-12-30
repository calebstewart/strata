import Foundation

/// A conversation's rows and what is open in them. A tool's result and a
/// request's outcome belong to an earlier row, and are kept beside them.
public struct Conversation {
    /// What a change needs drawn again.
    enum Change: Equatable {
        case none
        /// Everything.
        case all
        case appended
        /// How many were put before the rest.
        case prepended(Int)
        /// The row with this id.
        case row(String)
    }

    private(set) var rows: [Item] = []
    /// How many earlier items the daemon left out.
    private(set) var omitted = 0
    private(set) var ended = false
    var error: String?

    private(set) var results: [String: Item] = [:]
    private(set) var outcomes: [String: String] = [:]
    private(set) var full: [String: FullCall] = [:]
    private(set) var failures: [String: String] = [:]
    /// The rows, and parts of rows (`<id>:code:2`), that are open.
    private(set) var expanded: Set<String> = []
    private var known: Set<String> = []

    mutating func add(_ event: MessageEvent) -> Change {
        switch event {
        case .history(let history):
            let open = expanded
            self = Conversation()
            // It is sent again when the app fell behind: what was open is.
            expanded = open
            omitted = history.omitted
            for item in history.items { _ = add(item) }
            return .all
        case .message(_, let item):
            return add(item)
        case .ended:
            ended = true
            return .all
        }
    }

    private mutating func add(_ item: Item) -> Change {
        switch item.kind {
        case .toolResult:
            guard let call = item.toolUseId else { return .none }
            results[call] = item
            // Fetched while it ran: there is more to fetch now.
            if full[call]?.output == nil { full[call] = nil }
            return row { $0.kind == .toolCall && $0.toolUseId == call }
        case .requestClosed:
            guard let request = item.requestId else { return .none }
            outcomes[request.text] = item.outcome ?? ""
            return row { $0.request?.id == request }
        case .peerHeldClosed:
            guard let key = item.key else { return .none }
            outcomes["held:" + key] = item.outcome ?? ""
            return row { $0.held?.key == key }
        default:
            guard known.insert(item.id).inserted else { return .none }
            rows.append(item)
            return .appended
        }
    }

    private func row(where matches: (Item) -> Bool) -> Change {
        rows.last(where: matches).map { .row($0.id) } ?? .none
    }

    /// Puts the items before the first row there, from a longer history.
    mutating func prepend(_ history: History) -> Change {
        guard let first = rows.first,
            let end = history.items.firstIndex(where: { $0.id == first.id })
        else { return .none }
        let later = rows
        rows = []
        omitted = history.omitted
        for item in history.items[..<end] { _ = add(item) }
        let count = rows.count
        rows += later
        return .prepended(count)
    }

    mutating func toggle(_ key: String) {
        if expanded.remove(key) == nil { expanded.insert(key) }
    }

    mutating func filled(_ call: String, _ result: Result<FullCall, any Error>) -> Change {
        switch result {
        case .success(let whole):
            full[call] = whole
            failures[call] = nil
        case .failure(let error):
            failures[call] = (error as? CallError)?.message ?? error.localizedDescription
        }
        return row { $0.toolUseId == call }
    }

    /// The quiet line above the first row.
    var note: String? {
        if let error { return error }
        if ended { return "This agent was forgotten." }
        guard omitted > 0 else { return nil }
        return omitted == 1
            ? "1 earlier message is not shown." : "\(omitted) earlier messages are not shown."
    }
}
