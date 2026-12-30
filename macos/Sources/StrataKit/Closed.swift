import SwiftUI

/// The project's closed sessions, below the form of a new one
/// (shell/agents/ClosedSessions.qml).
@Observable
final class ClosedModel {
    private(set) var sessions: [ClosedSession] = []
    private(set) var total = 0
    /// By its agent: the rows move when another session is closed.
    private(set) var chosen: String?
    private(set) var reopening: String?

    @ObservationIgnored var onError: (String) -> Void = { _ in }
    @ObservationIgnored var onReopened: (Reopened) -> Void = { _ in }
    /// Asks before it is discarded.
    @ObservationIgnored var onDiscard: (ClosedSession) -> Void = { _ in }
    @ObservationIgnored private let project: Int
    @ObservationIgnored private let backend: any ReviewBackend
    @ObservationIgnored private var asks = 0

    init(project: Int, backend: any ReviewBackend) {
        self.project = project
        self.backend = backend
    }

    var row: ClosedSession? { sessions.first { $0.agent == chosen } }

    func load() {
        asks += 1
        let ask = asks
        Task {
            do {
                let list = try await backend.closedSessions(of: project)
                guard ask == asks else { return }
                if sessions != list.sessions { sessions = list.sessions }
                total = list.total
                if row == nil { chosen = nil }
            } catch {
                guard ask == asks else { return }
                onError(StrataKit.text(of: error))
            }
        }
    }

    func choose(_ agent: String?) { chosen = agent }

    /// A key of the empty reply box. Whether it is for the list.
    func press(_ key: ReplyKey, isRepeat: Bool) -> Bool {
        guard !sessions.isEmpty else { return false }
        let index = sessions.firstIndex { $0.agent == chosen }
        switch key {
        case .down: chosen = sessions[min((index ?? -1) + 1, sessions.count - 1)].agent
        case .up:
            guard let index else { return false }
            chosen = index == 0 ? nil : sessions[index - 1].agent
        case .enter:
            guard let row else { return false }
            if !isRepeat { reopen(row) }
        case .delete:
            guard let row else { return false }
            if !isRepeat { onDiscard(row) }
        default: return false
        }
        return true
    }

    func reopen(_ session: ClosedSession) {
        guard reopening == nil else { return }
        reopening = session.agent
        Task {
            defer { reopening = nil }
            do {
                let reopened = try await backend.reopen(closed: session.agent)
                chosen = nil
                onReopened(reopened)
            } catch {
                onError(StrataKit.text(of: error))
            }
        }
    }
}

extension ClosedSession {
    /// `2 unmerged commits · uncommitted changes`
    var leftText: String {
        if left == "transcriptOnly" { return "transcript only" }
        var parts: [String] = []
        if left == "branch" { parts.append("worktree missing") }
        if unmerged == nil {
            parts.append("commits not counted")
        } else if let unmerged, unmerged > 0 {
            parts.append(count(unmerged, "unmerged commit"))
        } else if let commits, commits > 0 {
            parts.append("merged")
        }
        if uncommitted == true { parts.append("uncommitted changes") }
        return parts.isEmpty ? "no changes" : parts.joined(separator: " · ")
    }

    var hasWork: Bool { (unmerged ?? 1) > 0 || uncommitted == true }

    func age(at now: Date) -> String {
        guard let at = closedAt ?? createdAt else { return "" }
        let s = max(0, now.timeIntervalSince1970 - at / 1000)
        let age =
            s < 60
            ? "just now"
            : s < 3600
                ? "\(Int((s / 60).rounded()))m ago"
                : s < 86400 ? "\(Int((s / 3600).rounded()))h ago" : "\(Int((s / 86400).rounded()))d ago"
        return (closedAt == nil ? "started " : "closed ") + age
    }
}

struct ClosedList: View {
    let closed: ClosedModel
    let theme: Theme
    let onFocus: () -> Void

    var body: some View {
        if !closed.sessions.isEmpty {
            ScrollViewReader { reader in
                ScrollView {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(verbatim: "Closed sessions  \(closed.total)")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(Color(hex: theme.text3))
                            .accessibilityAddTraits(.isHeader)
                        ForEach(closed.sessions, id: \.agent) { session in
                            ClosedRow(session: session, closed: closed, theme: theme, onFocus: onFocus)
                        }
                        if closed.total > closed.sessions.count {
                            Text(
                                verbatim: "… and \(closed.total - closed.sessions.count) more: strata agent closed"
                            )
                            .font(.system(size: 12, design: .monospaced))
                            .foregroundStyle(Color(hex: theme.text3))
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.bottom, 12)
                }
                .scrollBounceBehavior(.basedOnSize)
                .onChange(of: closed.chosen) { if let chosen = closed.chosen { reader.scrollTo(chosen) } }
            }
        }
    }
}

private struct ClosedRow: View {
    let session: ClosedSession
    let closed: ClosedModel
    let theme: Theme
    let onFocus: () -> Void
    @State private var isHovered = false

    private var isChosen: Bool { closed.chosen == session.agent }

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Circle().strokeBorder(Color(hex: theme.text3), lineWidth: 1).frame(width: 8, height: 8)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    Text(verbatim: session.title).font(.system(size: 14))
                        .foregroundStyle(Color(hex: theme.foreground))
                    Spacer(minLength: 0)
                    TimelineView(.periodic(from: .now, by: 60)) { time in
                        Text(verbatim: session.age(at: time.date))
                            .font(.system(size: 12, design: .monospaced))
                            .foregroundStyle(Color(hex: theme.text3))
                    }
                    .fixedSize()
                }
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    Text(verbatim: session.branch ?? "").font(.system(size: 13, design: .monospaced))
                        .foregroundStyle(Color(hex: theme.text2))
                    Text(verbatim: session.leftText).font(.system(size: 13, weight: .medium))
                        .foregroundStyle(
                            Color(
                                hex: session.left == "transcriptOnly"
                                    ? theme.text3 : session.hasWork ? theme.warn : theme.text2)
                        )
                        .layoutPriority(1)
                }
                HStack(spacing: 8) {
                    CardButton(
                        title: closed.reopening == session.agent
                            ? "Reopening…" : isChosen ? "Reopen  ↩\u{FE0E}" : "Reopen", theme: theme
                    ) { closed.reopen(session) }
                    CardButton(title: isChosen ? "Discard…  Del" : "Discard…", theme: theme) {
                        closed.onDiscard(session)
                    }
                }
                .controlSize(.small)
                .disabled(closed.reopening != nil)
            }
        }
        .lineLimit(1)
        .padding(8)
        .background(
            Color(hex: theme.surfaceHigh).opacity(isChosen ? 1 : isHovered ? 0.5 : 0), in: .rect(cornerRadius: 8)
        )
        .contentShape(.rect)
        .onTapGesture(count: 2) { closed.reopen(session) }
        .simultaneousGesture(
            TapGesture().onEnded {
                closed.choose(session.agent)
                onFocus()
            }
        )
        .onHover { isHovered = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(isChosen ? .isSelected : [])
    }
}
