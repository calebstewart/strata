import Foundation

/// What agents spent this week, by the API's list prices.
public nonisolated struct Spend: Decodable, Equatable, Sendable {
    nonisolated struct Share: Decodable, Equatable, Sendable {
        /// `nil`: outside every project.
        var project: Int?
        var costUsd: Double
    }

    var costUsd: Double
    /// Most expensive first.
    var projects: [Share]
}

/// The account's usage limits, as hosted agents last heard of them.
public nonisolated struct Limits: Decodable, Equatable, Sendable {
    nonisolated struct Window: Decodable, Equatable, Sendable {
        var type: String
        /// `allowed`, `allowed_warning` or `rejected`.
        var status: String
        /// 0 to 1.
        var utilization: Double?
        var resetsAt: Double?
        /// It was reset since it was heard of.
        var stale: Bool
    }

    var windows: [Window]
}
