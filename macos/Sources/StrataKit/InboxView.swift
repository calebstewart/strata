import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)
private let label = Font.system(size: 13, weight: .medium)

struct InboxView: View {
    let model: InboxModel
    let theme: Theme
    @State private var height: CGFloat = 0
    /// Of the pull request's card.
    @State private var cardHeight: CGFloat = 0

    var body: some View {
        GeometryReader { space in
            VStack(spacing: 0) {
                heading
                line
                if model.rows.isEmpty {
                    Text(
                        model.isConnected
                            ? "No hosted agents. Start one from the agent window." : "strata is not running"
                    )
                    .font(.system(size: 14)).foregroundStyle(Color(hex: theme.text3))
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20).frame(height: 40)
                } else {
                    // What the heading, the status and the footer leave.
                    list(most: space.size.height - 160 - (model.review.pullRequest.isOpen ? cardHeight : 0))
                }
                if let status = model.current?.request?.error ?? model.status {
                    Text(verbatim: status).font(label).foregroundStyle(Color(hex: theme.error))
                        .lineLimit(3)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 20).padding(.bottom, 8)
                }
                if let message = model.review.message {
                    Text(verbatim: PlainLine.shown(message.text)).font(label)
                        .foregroundStyle(Color(hex: message.isError ? theme.error : theme.text2))
                        .lineLimit(5)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 20).padding(.bottom, 8)
                }
                if model.review.pullRequest.isOpen {
                    PullRequestCard(ask: model.review.pullRequest, unsent: model.review.unsent, theme: theme)
                        .padding(.horizontal, 16).padding(.bottom, 8)
                        .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { cardHeight = $0 }
                }
                line
                Text("↑↓ move · ↩\u{FE0E} open conversation · p go to project · Esc close")
                    .font(hint).foregroundStyle(Color(hex: theme.text3)).lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 20).frame(height: 40)
            }
            .frame(width: InboxModel.width)
            .background(Color(hex: theme.surface).opacity(0.78))
            .glassEffect(.regular, in: .rect(cornerRadius: 14))
            .clipShape(.rect(cornerRadius: 14))
        }
    }

    private var line: some View { Color(hex: theme.surfaceHigh).frame(height: 1) }

    private var heading: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text("Agents").font(.system(size: 18, weight: .semibold))
                .foregroundStyle(Color(hex: theme.foreground))
                .accessibilityAddTraits(.isHeader)
            Text("\(model.agents.count)" + (model.needCount > 0 ? " · \(model.needCount) need you" : ""))
                .font(hint).foregroundStyle(Color(hex: theme.text3))
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 20).frame(height: 48)
    }

    private func list(most: CGFloat) -> some View {
        ScrollViewReader { reader in
            ScrollView {
                VStack(spacing: 0) {
                    ForEach(model.rows) { row in
                        if row.isHeader {
                            Text(row.group.label.uppercased())
                                .font(.system(size: 11, weight: .semibold))
                                .foregroundStyle(
                                    Color(hex: row.group == .need ? theme.attention : theme.text3)
                                )
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .padding(.horizontal, 20).padding(.top, 12).padding(.bottom, 4)
                                .accessibilityAddTraits(.isHeader)
                        } else {
                            InboxRow(row: row, model: model, theme: theme)
                        }
                    }
                }
                .padding(.vertical, 4)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { height = $0 }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: min(height, max(80, most)))
            .onChange(of: model.selected) { show(in: reader) }
            .onChange(of: height) { show(in: reader) }
        }
    }

    /// With its group's name, above the first of one.
    private func show(in reader: ScrollViewProxy) {
        guard let index = model.rows.firstIndex(where: { $0.id == model.selected }) else { return }
        if index > 0, model.rows[index - 1].isHeader { reader.scrollTo(model.rows[index - 1].id) }
        reader.scrollTo(model.rows[index].id)
    }
}

private struct InboxRow: View {
    let row: InboxModel.Row
    let model: InboxModel
    let theme: Theme

    private var isSelected: Bool { row.id == model.selected }

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Circle().fill(theme.project(row.project.flatMap { model.projects[$0]?.color }))
                .frame(width: 8, height: 8).padding(.top, 5)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                title
                detail
                if isSelected {
                    if let wait = row.intake { line(wait.note, theme.text3) }
                    if let note { Text(verbatim: note).font(label).foregroundStyle(Color(hex: theme.warn)) }
                    if row.isPickable { options }
                }
                if row.agent != nil, model.expanded == row.agentID { tail }
                if isSelected { keys }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.horizontal, 16).padding(.vertical, 12)
        .background(isSelected ? Color(hex: theme.surfaceHigh) : .clear, in: .rect(cornerRadius: 8))
        .padding(.horizontal, 8)
        .contentShape(.rect)
        .onTapGesture(count: 2) { model.openSession(row) }
        .simultaneousGesture(TapGesture().onEnded { model.select(row.id) })
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(isSelected ? .isSelected : [])
    }

    private var title: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text(verbatim: row.request?.request.agentName ?? row.agent?.title ?? row.intake?.name ?? "")
                .font(.system(size: 14, weight: .semibold)).foregroundStyle(Color(hex: theme.foreground))
                .layoutPriority(1)
            Text(verbatim: place).font(hint).foregroundStyle(Color(hex: theme.text3))
            Spacer(minLength: 8)
            if let mark {
                Text(mark.0).font(hint).foregroundStyle(Color(hex: mark.1)).accessibilityHidden(true)
            }
            TimelineView(.periodic(from: .now, by: 1)) { time in
                Text(Self.age(of: row.since, at: time.date)).font(hint).monospacedDigit()
                    .foregroundStyle(Color(hex: theme.text3))
            }
            .fixedSize()
        }
        .lineLimit(1)
    }

    private var place: String {
        let project = row.project.flatMap { model.projects[$0]?.name } ?? row.request?.request.projectName
        return (project ?? "no project")
            + (row.request?.request.subagent == true ? " · helper agent" : "")
            + (row.agent.map { !$0.isHosted } ?? false ? " · in a terminal" : "")
    }

    private var mark: (String, String)? {
        switch row.group {
        case .running: ("●", theme.accent)
        case .done: ("✓", theme.ok)
        case .failed: ("✕", theme.error)
        case .need, .github, .idle: nil
        }
    }

    static func age(of milliseconds: Double?, at now: Date) -> String {
        guard let milliseconds else { return "" }
        let s = max(0, Int(now.timeIntervalSince1970 - milliseconds / 1000))
        if s < 60 { return "\(s)s" }
        if s < 3600 { return "\(s / 60)m" }
        return s < 86400 ? "\(s / 3600)h" : "\(s / 86400)d"
    }

    @ViewBuilder private var detail: some View {
        if let request = row.request {
            if isSelected, request.kind == .permission {
                // All of what `y` would allow, or it is not offered.
                InputText(
                    text: model.text(of: request), style: model.style, most: model.mostHeight,
                    onKey: { _ in }
                )
                .frame(width: InboxModel.textWidth)
                .padding(.horizontal, 12).padding(.vertical, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color(hex: theme.background).opacity(0.6), in: .rect(cornerRadius: 4))
            } else if request.kind == .design {
                line("Design: " + (request.request.target ?? ""), theme.text2).lineLimit(isSelected ? 12 : 1)
            } else {
                let what = request.kind == .question ? "Question: " : ""
                line(what + (request.request.summary ?? request.request.tool ?? ""), theme.text2)
                    .lineLimit(isSelected ? 12 : 1)
            }
        } else if let wait = row.intake {
            line(wait.text, theme.text2).lineLimit(isSelected ? 12 : 1)
        } else if let agent = row.agent {
            let status = AgentStatus(agent: agent, now: .now)
            let isFailed = row.group == .failed
            let color = !isFailed ? theme.text2 : agent.resumeAt == nil ? theme.error : theme.warn
            let stat = row.isReviewable ? model.review.stat(of: agent.id) : nil
            let opened = agent.pullRequest.map { " · PR #\($0.number)" } ?? ""
            line(stat.map { $0.text + opened } ?? (status.detail.isEmpty ? status.label : status.detail), color).lineLimit(1)
        }
    }

    private func line(_ text: String, _ color: String) -> some View {
        Text(verbatim: text).font(hint).foregroundStyle(Color(hex: color))
    }

    /// Where the request needs more than the inbox shows.
    private var note: String? {
        guard let request = row.request else { return nil }
        if row.project != nil, let why = model.unopenable(row) { return why }
        switch request.kind {
        case .question: return row.isPickable ? nil : "Enter answers it in the agent window."
        case .plan: return "Enter shows it in the agent window, where it can be approved."
        case .design: return nil
        case .permission:
            var notes = request.request.blockedPath.map { ["Outside the allowed directories: " + $0] } ?? []
            if request.hidesText {
                notes.append(
                    "The input has characters that don't show, so it can't be allowed from anywhere. "
                        + "Deny, or hand the session off to a terminal.")
            } else if !request.isWhole {
                notes.append(
                    "The input was cut short for display; the tool runs with all of it. Enter shows it "
                        + "in full in the agent window, where it can be allowed.")
            } else if !model.isShownWhole(request) {
                notes.append(
                    "Too long to show here. Enter shows it in full in the agent window, where it can be "
                        + "allowed.")
            }
            return notes.isEmpty ? nil : notes.joined(separator: "\n")
        }
    }

    private var options: some View {
        Flow(spacing: 12) {
            let options = row.request?.questions.first?.options ?? []
            ForEach(Array(options.prefix(9).enumerated()), id: \.offset) { index, option in
                KeyHint(key: "\(index + 1)", label: option.label, theme: theme)
            }
        }
    }

    private var tail: some View {
        ScrollView {
            Group {
                switch model.tail {
                case .loading: line("Loading…", theme.text2)
                case .failed(let why): line(why, theme.error)
                case .lines(let lines):
                    line(lines.isEmpty ? "No output." : lines.joined(separator: "\n"), theme.text2)
                }
            }
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 12).padding(.vertical, 8)
        }
        .defaultScrollAnchor(.bottom)
        .frame(maxHeight: 320)
        .fixedSize(horizontal: false, vertical: true)
        .background(Color(hex: theme.background).opacity(0.6), in: .rect(cornerRadius: 4))
    }

    @ViewBuilder private var reviewKeys: some View {
        let isAvailable = !model.review.isBusy(row.agentID)
        if model.review.isAsking(row.agentID) {
            KeyHint(
                key: "x", label: "again to discard \(row.agent?.branch ?? "") and its worktree",
                isAvailable: isAvailable, theme: theme)
        } else {
            KeyHint(key: "d", label: "diff", isAvailable: row.project != nil, theme: theme)
            KeyHint(key: "m", label: "merge", isAvailable: isAvailable, theme: theme)
            KeyHint(key: "r", label: "rebase", isAvailable: isAvailable, theme: theme)
            if model.review.canPullRequest(row.agentID) {
                let ask = model.review.pullRequest
                let isShown = ask.agent == row.agentID && ask.shown != nil
                KeyHint(
                    key: "o",
                    label: !isShown
                        ? "pull request"
                        : ask.shown?.draft.existing == nil ? "again to open the pull request" : "again to push",
                    isAvailable: isAvailable, theme: theme)
            }
            KeyHint(key: "x", label: "discard", isAvailable: isAvailable, theme: theme)
            KeyHint(key: "z", label: "dismiss", isAvailable: isAvailable, theme: theme)
        }
    }

    private var keys: some View {
        Flow(spacing: 12) {
            if let request = row.request {
                if request.kind == .permission {
                    let isAllowed = model.canAllow(row)
                    KeyHint(key: "y", label: "allow", isAvailable: isAllowed, theme: theme)
                    if request.request.canAlwaysAllow == true {
                        KeyHint(key: "a", label: "always", isAvailable: isAllowed, theme: theme)
                    }
                }
                if request.kind == .design { KeyHint(key: "y", label: "open design", theme: theme) }
                KeyHint(
                    key: "n",
                    label: request.kind == .plan
                        ? "keep planning" : request.kind == .permission ? "deny" : "dismiss",
                    theme: theme)
            }
            if row.held != nil { KeyHint(key: "y", label: "deliver message", theme: theme) }
            if row.group == .failed {
                KeyHint(
                    key: "space",
                    label: model.expanded == row.agentID
                        ? "hide output" : "last \(InboxModel.tailLines) lines", theme: theme)
            }
            if row.isResumable {
                KeyHint(
                    key: "r", label: row.agent?.resumeAt == nil ? "resume at reset" : "don't resume",
                    theme: theme)
            }
            if row.isReviewable { reviewKeys }
            KeyHint(key: "↩\u{FE0E}", label: "open", isAvailable: model.unopenable(row) == nil, theme: theme)
        }
        .padding(.top, 2)
    }
}

private struct KeyHint: View {
    let key: String
    let label: String
    var isAvailable = true
    let theme: Theme

    var body: some View {
        HStack(spacing: 4) {
            Text(key).foregroundStyle(Color(hex: theme.text2))
                .padding(.horizontal, 4).padding(.vertical, 2).frame(minWidth: 18)
                .overlay { RoundedRectangle(cornerRadius: 4).strokeBorder(Color(hex: theme.muted)) }
            Text(verbatim: label).foregroundStyle(Color(hex: theme.text3))
        }
        .font(hint)
        .opacity(isAvailable ? 1 : 0.45)
    }
}
