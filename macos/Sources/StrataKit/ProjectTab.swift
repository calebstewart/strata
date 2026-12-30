import SwiftUI

private let hint = Font.system(size: 12, design: .monospaced)
private let label = Font.system(size: 13, weight: .medium)

/// The project's own tab before its conversation starts: what the
/// orchestrator is given, in two columns (shell/agents/IntakeSnapshot.qml).
struct ProjectTab: View {
    let model: AgentModel
    let theme: Theme

    var body: some View {
        if let error = model.intake.error, model.intake.part == nil {
            Text(verbatim: "Project intake is not available here: \(error)")
                .font(.system(size: 14)).foregroundStyle(Color(hex: theme.text2))
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .padding(.horizontal, ConversationList.margin)
                .padding(.top, 24)
        } else {
            GeometryReader { space in
                ScrollViewReader { reader in
                    ScrollView {
                        VStack(spacing: 16) {
                            Columns(model: model, theme: theme, width: space.size.width)
                            if model.issues.isVisible {
                                line
                                IssueListView(model: model, theme: theme)
                            }
                            Spacer(minLength: 0)
                            line
                            footer.padding(.horizontal, ConversationList.margin)
                        }
                        .padding(.vertical, 16)
                        .frame(minHeight: space.size.height)
                    }
                    .scrollBounceBehavior(.basedOnSize)
                    .onChange(of: model.issues.selected) { _, number in
                        guard let number else { return }
                        Task {
                            // Once its card has taken its room.
                            try? await Task.sleep(for: .milliseconds(50))
                            reader.scrollTo(IssueID(number: number))
                        }
                    }
                }
            }
            .onAppear { model.issues.appear() }
            // What has taken an issue changes with the sessions. The daemon
            // reads GitHub only every five minutes.
            .task(id: asks) { if asks != nil { model.issues.fetch() } }
        }
    }

    /// The sessions the list was asked for with, or `nil` before there is
    /// anyone to ask.
    private var asks: [String]? {
        model.isConnected && model.intake.part != nil ? model.sessions.compactMap(\.id) : nil
    }

    private var line: some View { Color(hex: theme.surfaceHigh).frame(height: 1) }

    private var footer: some View {
        VStack(spacing: 8) {
            Text(
                "Describe something you want to work on, "
                    + (model.issues.isVisible
                        ? "ask about the project, or pick an issue above. " : "or ask about the project. ")
                    + "Nothing carries over from "
                    + "earlier conversations except what is listed above."
            )
            .font(label)
            .multilineTextAlignment(.center)
            HStack(spacing: 0) {
                let mode = model.projectMode.map { Choices.mode($0).label }
                Text(
                    verbatim: "New sessions in \(model.name) "
                        + (mode.map { "start in \($0), the project's default · " }
                            ?? "follow Claude Code's settings · "))
                MenuButton(menu: ChoiceMenus(model: model).defaultModes) { isHovered in
                    Text(mode == nil ? "set a project default" : "change")
                        .foregroundStyle(Color(hex: isHovered ? theme.foreground : theme.text3))
                        .fixedSize()
                }
            }
            .font(hint)
            .lineLimit(1)
        }
        .foregroundStyle(Color(hex: theme.text3))
    }
}

private struct Columns: View {
    let model: AgentModel
    let theme: Theme
    let width: CGFloat

    var body: some View {
        let part = model.intake.part
        let ideas = part?.ideas ?? []
        TimelineView(.periodic(from: .now, by: 60)) { time in
            HStack(alignment: .top, spacing: 0) {
                inFlight(part?.snapshot)
                    .padding(.leading, ConversationList.margin).padding(.trailing, 16)
                    .frame(width: (width * 0.58).rounded(), alignment: .topLeading)
                VStack(alignment: .leading, spacing: 12) {
                    head("Parked ideas", max(ideas.count, part?.ideasTotal ?? 0))
                    if ideas.isEmpty { note("None. Park a conversation to come back to it later.") }
                    ForEach(ideas) { IdeaRow(idea: $0, now: time.date, model: model, theme: theme) }
                }
                .padding(.leading, 16).padding(.trailing, ConversationList.margin)
                .frame(maxWidth: .infinity, alignment: .topLeading)
                .overlay(alignment: .leading) { Color(hex: theme.surfaceHigh).frame(width: 1) }
            }
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    private func inFlight(_ snapshot: Intake.Snapshot?) -> some View {
        let sessions = snapshot?.sessions ?? []
        let total = snapshot?.sessionsTotal ?? sessions.count
        return VStack(alignment: .leading, spacing: 12) {
            head("In flight", total)
            if sessions.isEmpty { note(snapshot == nil ? "Reading the project…" : "No sessions yet.") }
            ForEach(sessions, id: \.agent) { SessionRow(session: $0, model: model, theme: theme) }
            if total > sessions.count {
                Text("and \(total - sessions.count) more").font(hint).foregroundStyle(Color(hex: theme.text3))
            }
        }
    }

    private func head(_ title: String, _ count: Int) -> some View {
        Text("\(title)  \(count)").font(.system(size: 13, weight: .semibold))
            .foregroundStyle(Color(hex: theme.text3))
            .accessibilityAddTraits(.isHeader)
    }

    private func note(_ text: String) -> some View {
        Text(text).font(label).foregroundStyle(Color(hex: theme.text3))
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A session as the orchestrator was told of it, with the state it is in now.
/// A click goes to its tab.
private struct SessionRow: View {
    let session: Intake.Session
    let model: AgentModel
    let theme: Theme
    @State private var isHovered = false

    var body: some View {
        let agent = model.sessions.first { $0.id == session.agent }
        Button {
            model.select(.agent(session.agent))
        } label: {
            HStack(alignment: .top, spacing: 12) {
                Mark(color: SessionState.color(agent, else: session.state, theme), isTurning: (agent?.state ?? session.state) == "running")
                    .padding(.top, 4)
                VStack(alignment: .leading, spacing: 4) {
                    HStack(spacing: 12) {
                        Text(verbatim: agent?.title ?? session.title).font(.system(size: 14))
                            .foregroundStyle(Color(hex: theme.foreground))
                        Spacer(minLength: 0)
                        state(agent).font(hint).fixedSize()
                    }
                    if let brief = firstLine(session.brief) {
                        Text(verbatim: brief).font(label).foregroundStyle(Color(hex: theme.text2))
                    }
                }
            }
            .lineLimit(1)
            .contentShape(.rect)
            .background {
                RoundedRectangle(cornerRadius: 8)
                    .fill(Color(hex: theme.surfaceHigh).opacity(isHovered && agent != nil ? 0.5 : 0))
                    .padding(-4)
            }
        }
        .buttonStyle(.plain)
        // It was closed since.
        .disabled(agent == nil)
        .onHover { isHovered = $0 }
        .accessibilityElement(children: .combine)
    }

    private func state(_ agent: Agent?) -> some View {
        HStack(spacing: 4) {
            Text(verbatim: SessionState.word(agent, else: session.state) + (session.diff == nil ? "" : " ·"))
                .foregroundStyle(Color(hex: theme.text3))
            if let diff = session.diff {
                Text(verbatim: "+\(diff.insertions ?? 0)").foregroundStyle(Color(hex: theme.ok))
                Text(verbatim: "-\(diff.deletions ?? 0)").foregroundStyle(Color(hex: theme.error))
            }
        }
    }
}

/// The state of a session as it is now, or as it was told when it is gone.
enum SessionState {
    static func word(_ agent: Agent?, else state: String) -> String {
        switch agent?.state ?? state {
        case "running": agent?.needsYou == true ? "needs you" : "working"
        case "needs_permission", "waiting_input": "needs you"
        case "done": agent?.isFinished == true ? "done · review" : "done"
        case let state: state
        }
    }

    static func color(_ agent: Agent?, else state: String, _ theme: Theme) -> Color {
        if let agent { return theme.color(AgentStatus(agent: agent, now: .now).tone) }
        return Color(
            hex: [
                "running": theme.accent, "needs_permission": theme.attention,
                "waiting_input": theme.attention, "done": theme.ok, "failed": theme.error,
            ][state] ?? theme.text3)
    }
}

private struct IdeaRow: View {
    let idea: Intake.Idea
    let now: Date
    let model: AgentModel
    let theme: Theme

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            Mark(color: Color(hex: theme.warn)).padding(.top, 4)
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 12) {
                    Text(verbatim: idea.title).font(.system(size: 14))
                        .foregroundStyle(Color(hex: theme.foreground)).help(idea.title)
                    Spacer(minLength: 0)
                    if let at = idea.touchedAt ?? idea.createdAt {
                        Text(age(at, now: now)).font(hint).foregroundStyle(Color(hex: theme.text3))
                            .fixedSize()
                    }
                }
                if let brief = firstLine(idea.brief) {
                    Text(verbatim: brief).font(label).foregroundStyle(Color(hex: theme.text2)).help(brief)
                }
                HStack(spacing: 8) {
                    CardButton(title: "Resume", theme: theme) { model.resume(idea) }
                        .disabled(model.intake.isChanging)
                    CardButton(title: "Drop", theme: theme) { model.drop(idea) }
                        .disabled(model.intake.dropping.contains(idea.id))
                }
                .controlSize(.small)
            }
        }
        .lineLimit(1)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(idea.title)
    }
}

/// `3m`, `5h`, `9d`
func age(_ at: Double, now: Date) -> String {
    let seconds = max(0, now.timeIntervalSince1970 - at / 1000)
    return switch seconds {
    case ..<3600: "\(max(1, Int((seconds / 60).rounded())))m"
    case ..<86400: "\(Int((seconds / 3600).rounded()))h"
    default: "\(Int((seconds / 86400).rounded()))d"
    }
}

private func firstLine(_ text: String?) -> String? {
    let line = text?.split(whereSeparator: \.isNewline).first?.trimmingCharacters(in: .whitespaces)
    return line?.isEmpty == false ? line : nil
}

// MARK: The tab and its header

/// The project's name in the tab bar, which is its tab: outlined in its
/// colour, with a dot while something waits there.
struct ProjectTabButton: View {
    let model: AgentModel
    let theme: Theme
    @State private var isHovered = false

    private var isOn: Bool { model.selected == .intake }

    var body: some View {
        let color = theme.project(model.color)
        HStack(spacing: 8) {
            Mark(color: color)
            Text(verbatim: model.name).font(.system(size: 13, weight: .semibold))
                .foregroundStyle(isOn ? Color(hex: theme.foreground) : color)
                .frame(maxWidth: 228)
                .fixedSize()
            if isOn {
                Menu {
                    actions
                } label: {
                    Text("⋯").font(label).foregroundStyle(Color(hex: theme.text3))
                }
                .menuStyle(.button)
                .buttonStyle(.plain)
                .menuIndicator(.hidden)
                .fixedSize()
                .padding(.horizontal, 4)
                .background(Color(hex: theme.surface), in: .rect(cornerRadius: 4))
                .accessibilityLabel("Conversation actions")
            } else if let badge {
                Mark(color: badge)
            }
        }
        .lineLimit(1)
        .padding(.leading, 12)
        .padding(.trailing, isOn ? 4 : 12)
        .padding(.vertical, 4)
        .background(color.opacity(isOn ? 0.16 : isHovered ? 0.08 : 0), in: .rect(cornerRadius: 8))
        .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(color.opacity(0.55)) }
        .contentShape(.rect)
        .onTapGesture { model.select(.intake) }
        .onHover { isHovered = $0 }
        .contextMenu { actions }
        .help("Project intake (⌘1)")
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(model.name), project intake" + (badge == nil ? "" : ", waiting"))
        .accessibilityAddTraits(isOn ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { model.select(.intake) }
    }

    /// Mauve when it waits for the user, else blue once there is something
    /// to go back to.
    private var badge: Color? {
        let part = model.intake.part
        // Its turn waits for Send.
        if model.intake.agent?.needsYou == true || part?.message != nil { return Color(hex: theme.attention) }
        return model.intake.isStarted || part?.proposal != nil || part?.githubWrite != nil
            ? Color(hex: theme.accent) : nil
    }

    @ViewBuilder private var actions: some View {
        Button {
            model.closeIntake()
        } label: {
            Text("Close conversation")
            Text("End it and start a blank one. Its transcript is kept.")
        }
        .disabled(!model.canEndIntake)
        Button {
            model.parkIntake()
        } label: {
            Text("Park")
            Text("Put it aside as an idea to resume later, and start a blank one.")
        }
        .disabled(!model.canEndIntake)
    }
}

/// At the end of the header: the model until the conversation starts, then
/// how far it is, and what ends it.
struct IntakeHeader: View {
    let model: AgentModel
    let theme: Theme

    var body: some View {
        if let agent = model.intake.agent, let id = agent.id {
            HStack(spacing: 8) {
                if model.intake.isStarted {
                    Text(model.conversation(of: id).tally.text).foregroundStyle(Color(hex: theme.text3))
                    Group {
                        CardButton(title: "Park", theme: theme, action: model.parkIntake)
                        CardButton(title: "Close", theme: theme, action: model.closeIntake)
                    }
                    .controlSize(.small)
                    .disabled(!model.canEndIntake)
                } else {
                    MenuButton(menu: ChoiceMenus(model: model).models) { isHovered in
                        Text("\(AgentStatus.model(agent.model)) · new conversation")
                            .foregroundStyle(Color(hex: isHovered ? theme.foreground : theme.text3))
                    }
                    .help("The orchestrator's model")
                }
            }
            .font(hint)
            .lineLimit(1)
            .fixedSize()
        }
    }
}

/// How far a conversation is.
@Observable
final class Tally {
    private var prompts = 0
    private var spent: Double?

    func count(_ rows: [Item]) {
        let prompts = rows.count { $0.kind == .prompt }
        if prompts != self.prompts { self.prompts = prompts }
        let spent = rows.last { $0.kind == .result && $0.costUsd != nil }?.costUsd
        if spent != self.spent { self.spent = spent }
    }

    var text: String {
        (["turn \(max(1, prompts))"] + (spent.map { [String(format: "$%.2f est.", $0)] } ?? []))
            .joined(separator: " · ")
    }
}
