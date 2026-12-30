import SwiftUI

/// The inside of an agent window: tabs, a header, the status strip, the
/// conversation and the reply box, laid out as in the Linux one
/// (shell/agents/AgentWindow.qml).
struct AgentView: View {
    @Bindable var model: AgentModel
    let theme: Theme
    let onReply: (ReplyTextView) -> Void
    /// The window's own buttons are in the first row, except in full screen.
    let buttons: WindowButtons
    /// The reply box has the keyboard.
    @State private var isReplying = false
    @State private var isDropping = false
    @State private var isLow = false

    var body: some View {
        VStack(spacing: 0) {
            TabBar(model: model, theme: theme, buttons: buttons)
            SessionHeader(model: model, theme: theme)
            if let agent = model.agent, !model.isBlankIntake {
                StatusStrip(
                    agent: agent, theme: theme, controls: ModelMode(model: model, theme: theme),
                    onStop: model.interrupt, onResume: model.resumeAtReset,
                    hasDesign: model.hasDesign, onDesign: model.focusDesign)
            }
            if let review = model.review {
                // It tells what waits for an answer.
                let _ = model.conversation(of: review.agent)
                ReviewView(review: review, error: model.error, theme: theme).id(ObjectIdentifier(review))
            } else {
                content.frame(maxWidth: .infinity, maxHeight: .infinity)
                    .overlay(alignment: .bottom) {
                        if isReplying, !model.isReadOnly, model.completion.isOpen {
                            CompletionList(completion: model.completion, theme: theme, onPick: model.onFocus)
                        }
                    }
                CardDock(model: model, theme: theme, isLow: isLow).layoutPriority(1)
                Composer(
                    model: model, theme: theme, isFocused: $isReplying, isDropping: $isDropping,
                    onReply: onReply)
            }
        }
        .onGeometryChange(for: Bool.self, of: { $0.size.height < 480 }) { isLow = $0 }
        .overlay { if isDropping, model.takesFiles { DropHint(theme: theme) } }
        .dropDestination(for: URL.self) { files, _ in
            guard model.takesFiles else { return false }
            model.attach(files)
            return true
        } isTargeted: {
            isDropping = $0
        }
        .background(Color(hex: theme.background))
        .ignoresSafeArea()
    }

    @ViewBuilder private var content: some View {
        if model.isBlankIntake {
            ProjectTab(model: model, theme: theme)
        } else if let id = model.agent?.id {
            ConversationHost(list: model.conversation(of: id).list)
        } else if model.selected == .new {
            VStack(alignment: .leading, spacing: 12) {
                Text(
                    """
                    Type a prompt below and press Enter to start an agent in \(model.name). It works in \
                    its own git worktree, on a branch of its own, and keeps working when this window is \
                    closed.
                    """
                )
                .font(.system(size: 14))
                .foregroundStyle(Color(hex: theme.text2))
                StartsWith(model: model, theme: theme)
                ClosedList(closed: model.closed, theme: theme, onFocus: model.onFocus).padding(.top, 12)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .padding(.horizontal, ConversationList.margin)
            .padding(.top, 24)
        } else {
            Color.clear
        }
    }
}

/// Where the first tab may begin.
@Observable
final class WindowButtons {
    var width: CGFloat = 84
}

/// Shows a conversation's list, which outlives its time on screen.
private struct ConversationHost: NSViewRepresentable {
    let list: ConversationList

    func makeNSView(context: Context) -> NSView {
        let host = NSView()
        // A card can leave it no room in a low window.
        host.clipsToBounds = true
        return host
    }

    func updateNSView(_ host: NSView, context: Context) {
        guard list.superview !== host else { return }
        for view in host.subviews { view.removeFromSuperview() }
        list.frame = host.bounds
        list.autoresizingMask = [.width, .height]
        host.addSubview(list)
    }
}

extension Theme {
    func color(_ tone: AgentStatus.Tone) -> Color {
        switch tone {
        case .accent: Color(hex: accent)
        case .attention: Color(hex: attention)
        case .ok: Color(hex: ok)
        case .warn: Color(hex: warn)
        case .error: Color(hex: error)
        case .quiet: Color(hex: text3)
        }
    }
}

private let hint = Font.system(size: 12, design: .monospaced)
private let label = Font.system(size: 13, weight: .medium)

/// A dot, or a turning ring while something runs.
struct Mark: View {
    let color: Color
    var isTurning = false
    var isHollow = false
    @Environment(\.accessibilityReduceMotion) private var isStill

    var body: some View {
        Group {
            if isTurning {
                // A new one when the setting changes, which would not end a
                // turn that goes on.
                Ring(color: color, isStill: isStill).id(isStill)
            } else if isHollow {
                Circle().strokeBorder(color, lineWidth: 1).frame(width: 8, height: 8)
            } else {
                Circle().fill(color).frame(width: 8, height: 8)
            }
        }
        .frame(width: 10, height: 10)
        .accessibilityHidden(true)
    }

    /// Apart from the mark, so that each ring starts unturned: only the change
    /// to `turned` starts the animation.
    private struct Ring: View {
        let color: Color
        let isStill: Bool
        @State private var turned = false

        var body: some View {
            Circle().trim(from: 0, to: 0.75)
                .stroke(color, style: StrokeStyle(lineWidth: 2, lineCap: .round))
                .padding(1)
                .rotationEffect(.degrees(turned ? 360 : 0))
                .animation(
                    isStill ? nil : .linear(duration: 1.4).repeatForever(autoreverses: false),
                    value: turned
                )
                .onAppear { turned = true }
        }
    }
}

private struct Line: View {
    let theme: Theme
    var body: some View { Color(hex: theme.surfaceHigh).frame(height: 1) }
}

// MARK: Tabs

private struct TabBar: View {
    let model: AgentModel
    let theme: Theme
    let buttons: WindowButtons

    var body: some View {
        HStack(spacing: 8) {
            ProjectTabButton(model: model, theme: theme)
            Color(hex: theme.muted).frame(width: 1, height: 16)
            ScrollViewReader { reader in
                ScrollView(.horizontal) {
                    HStack(spacing: 4) {
                        ForEach(model.sessions, id: \.id) { agent in
                            SessionTab(agent: agent, model: model, theme: theme)
                                .id(agent.id)
                        }
                    }
                }
                .scrollIndicators(.never)
                .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
                .onChange(of: model.selected, initial: true) {
                    if case .agent(let id) = model.selected { reader.scrollTo(id) }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            Button("+ new") { model.select(.new) }
                .buttonStyle(NewButton(isOn: model.selected == .new, theme: theme))
                .help("Start an agent (⌘N)")
        }
        .padding(.leading, buttons.width)
        .padding(.trailing, 12)
        .frame(height: 44)
        .background(Color(hex: theme.surface))
        .overlay(alignment: .bottom) { Line(theme: theme) }
    }

    private struct NewButton: ButtonStyle {
        let isOn: Bool
        let theme: Theme

        func makeBody(configuration: Configuration) -> some View {
            configuration.label
                .font(label)
                .foregroundStyle(Color(hex: isOn ? theme.foreground : theme.text3))
                .padding(.horizontal, 12)
                .padding(.vertical, 4)
                .background(isOn ? Color(hex: theme.surfaceHigh) : .clear, in: .rect(cornerRadius: 8))
                .overlay {
                    RoundedRectangle(cornerRadius: 8)
                        .strokeBorder(Color(hex: theme.muted), style: StrokeStyle(lineWidth: 1, dash: [4, 3]))
                }
                .contentShape(.rect)
        }
    }
}

private struct SessionTab: View {
    let agent: Agent
    let model: AgentModel
    let theme: Theme
    @State private var isHovered = false

    private var isOn: Bool { agent.id != nil && model.agent?.id == agent.id }

    var body: some View {
        let status = AgentStatus(agent: agent, now: .now)
        HStack(spacing: 8) {
            Mark(color: theme.color(status.tone), isTurning: status.isWorking && !status.isWaiting)
            Text(agent.title ?? "").font(label).lineLimit(1).truncationMode(.tail)
                .foregroundStyle(Color(hex: isOn ? theme.foreground : theme.text2))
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
                .accessibilityLabel("Session actions")
            } else {
                Button("×") { model.close(agent) }
                    .buttonStyle(.plain)
                    .font(label)
                    .foregroundStyle(Color(hex: theme.text3))
                    .padding(.horizontal, 4)
                    .contentShape(.rect)
                    .help("Close: stop it and take the tab away. Its worktree and branch stay.")
                    .accessibilityLabel("Close \(agent.title ?? "")")
            }
        }
        .padding(.leading, 12)
        .padding(.trailing, 4)
        .padding(.vertical, 4)
        .background(
            Color(hex: theme.surfaceHigh).opacity(isOn ? 1 : isHovered ? 0.5 : 0),
            in: .rect(cornerRadius: 8)
        )
        .contentShape(.rect)
        .onTapGesture { if let id = agent.id { model.select(.agent(id)) } }
        .onHover { isHovered = $0 }
        .contextMenu { actions }
        .help(agent.title ?? "")
        .accessibilityElement(children: .contain)
        .accessibilityLabel("\(agent.title ?? ""), \(status.label)")
        .accessibilityAddTraits(isOn ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { if let id = agent.id { model.select(.agent(id)) } }
    }

    @ViewBuilder private var actions: some View {
        Button {
            model.stop(agent)
        } label: {
            Text("Stop")
            Text("End the turn and the Claude Code process. The next prompt resumes it.")
        }
        .disabled(!agent.isHosted)
        Button {
            model.close(agent)
        } label: {
            Text("Close")
            Text(
                agent.isHosted
                    ? "Stop it and remove the tab. The worktree and branch stay."
                    : "Remove the tab. The terminal session goes on.")
        }
        Button {
            if let id = agent.id { model.select(.agent(id)) }
            model.isRenaming = true
        } label: {
            Text("Rename…")
            Text("In strata and in Claude Code. The branch keeps its name.")
        }
        .disabled(!agent.isHosted)
        Button {
            model.onOpenDesign(agent)
        } label: {
            Text("Open design…")
            Text("Show one of its designs again, or an .html file from its worktree, in a design window.")
        }
        .disabled(!agent.isHosted || agent.worktree == nil)
        Divider()
        Button(role: .destructive) {
            model.delete(.session(agent))
        } label: {
            Text("Delete…")
            Text("Stop it and remove its worktree and branch. Asks first, and says what is lost.")
        }
        .disabled(!agent.isHosted || agent.worktree == nil)
    }
}

// MARK: Header

private struct SessionHeader: View {
    @Bindable var model: AgentModel
    let theme: Theme
    @State private var title = ""
    @FocusState private var isTitleFocused: Bool

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            if model.isRenaming, let agent = model.agent {
                TextField("Title", text: $title)
                    .textFieldStyle(.roundedBorder)
                    .font(.system(size: 14, weight: .semibold))
                    .frame(width: 304)
                    .focused($isTitleFocused)
                    .onSubmit { model.rename(to: title) }
                    .onExitCommand { model.rename(to: "") }
                    .onAppear {
                        title = agent.title ?? ""
                        isTitleFocused = true
                    }
                    .onChange(of: isTitleFocused) { if !isTitleFocused { model.isRenaming = false } }
            } else {
                Text(title(of: model.agent))
                    .font(.system(size: 14, weight: .semibold))
                    .foregroundStyle(Color(hex: theme.foreground))
                    .lineLimit(1)
                    .layoutPriority(1)
            }
            Text(place).font(hint).foregroundStyle(Color(hex: theme.text3))
                .lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 0)
            if model.selected == .intake { IntakeHeader(model: model, theme: theme) }
            if model.agent?.worktree != nil { ReviewSwitch(model: model) }
        }
        .padding(.horizontal, ConversationList.margin)
        .frame(height: 52)
        .overlay(alignment: .bottom) { Line(theme: theme) }
    }

    private func title(of agent: Agent?) -> String {
        switch model.selected {
        case .intake: model.name
        case .new: "New agent in \(model.name)"
        case .agent: agent?.title ?? ""
        }
    }

    private var place: String {
        if model.selected == .intake { return "project intake · main checkout · read-only" }
        guard let agent = model.agent else { return "" }
        let path = (agent.worktree ?? agent.cwd ?? "").split(separator: "/").suffix(2)
        return (agent.worktree == nil ? "" : "worktree ") + path.joined(separator: "/")
    }
}

// MARK: Status

private struct StatusStrip: View {
    let agent: Agent
    let theme: Theme
    let controls: ModelMode
    let onStop: () -> Void
    let onResume: (Bool) -> Void
    /// It shows a design, whose window a click goes to.
    let hasDesign: Bool
    let onDesign: () -> Void
    @State private var showsTodos = false
    @State private var showsTasks = false

    private static let most = 4

    var body: some View {
        let still = AgentStatus(agent: agent, now: .now)
        let tasks = agent.live?.tasks ?? []
        let ticks = still.isBusy || agent.resumeAt != nil || tasks.contains { $0.status == "running" }
        TimelineView(.periodic(from: .now, by: ticks ? 1 : 3600)) { time in
            let status = AgentStatus(agent: agent, now: time.date)
            VStack(spacing: 0) {
                strip(status)
                let todos = agent.live?.todos ?? []
                if !todos.isEmpty {
                    lines(
                        count: todos.count, isOpen: $showsTodos, summary: AgentStatus.summary(of: todos)
                    ) {
                        ForEach(todos.indices, id: \.self) { todo(todos[$0]) }
                    }
                }
                if !tasks.isEmpty {
                    let running = tasks.count { $0.status == "running" }
                    lines(
                        count: tasks.count, isOpen: $showsTasks,
                        summary: "\(tasks.count) sub-agents and tasks · \(running) running"
                    ) {
                        ForEach(tasks) { task($0, status) }
                    }
                }
            }
        }
        .font(hint)
        .lineLimit(1)
    }

    private func strip(_ status: AgentStatus) -> some View {
        let tone = theme.color(status.tone)
        return HStack(spacing: 12) {
            HStack(spacing: 8) {
                Mark(color: tone, isTurning: status.isWorking && !status.isWaiting)
                Text(status.label).font(.system(size: 13, weight: .semibold)).foregroundStyle(tone)
            }
            .fixedSize()
            Text(status.detail).foregroundStyle(Color(hex: theme.text2)).truncationMode(.tail)
                .frame(maxWidth: .infinity, alignment: .leading)
            if hasDesign, !status.isHandedOff { DesignChip(theme: theme, action: onDesign).layoutPriority(3) }
            if !status.isHandedOff { controls.fixedSize().layoutPriority(2) }
            // Beside other windows there may not be room for all of it.
            ViewThatFits(in: .horizontal) {
                figures(status, context: true, stats: true)
                figures(status, context: true, stats: false)
                figures(status, context: false, stats: false)
            }
            .layoutPriority(1)
        }
        .padding(.horizontal, ConversationList.margin)
        .frame(height: 44)
        .background(status.isBusy ? tone.opacity(0.08) : .clear)
        .overlay(alignment: .bottom) { Line(theme: theme) }
        .accessibilityElement(children: .contain)
    }

    private func figures(_ status: AgentStatus, context isShown: Bool, stats: Bool) -> some View {
        HStack(spacing: 12) {
            if isShown, let context = status.context { self.context(context) }
            if stats, !status.stats.isEmpty {
                Text((status.context == nil ? "" : "· ") + status.stats)
                    .foregroundStyle(Color(hex: theme.text3)).monospacedDigit()
            }
            if status.isBusy {
                Button("Stop turn · Esc", action: onStop).controlSize(.small)
            } else if let reset = status.limit?.resetsAt, !status.isHandedOff {
                Button(
                    agent.resumeAt == nil
                        ? "Resume at \(status.time(reset + 60_000))" : "Cancel"
                ) { onResume(agent.resumeAt == nil) }
                .controlSize(.small)
            }
        }
        .fixedSize()
    }

    private func context(_ percent: Int) -> some View {
        let color = Color(hex: percent >= 95 ? theme.error : percent >= 80 ? theme.warn : theme.text3)
        return HStack(spacing: 8) {
            Capsule().fill(Color(hex: theme.surfaceHigh)).frame(width: 32, height: 3)
                .overlay(alignment: .leading) {
                    Capsule().fill(color).frame(width: 32 * min(1, Double(percent) / 100))
                }
            Text("\(percent)%").foregroundStyle(color)
        }
        .help("How full its context is, before Claude Code compacts it")
        .accessibilityElement()
        .accessibilityLabel("Context \(percent) percent full")
    }

    /// Lines under the strip, or their count, which opens them.
    private func lines(
        count: Int, isOpen: Binding<Bool>, summary: String, @ViewBuilder _ content: () -> some View
    ) -> some View {
        VStack(spacing: 0) {
            if count > Self.most {
                Button {
                    isOpen.wrappedValue.toggle()
                } label: {
                    Text((isOpen.wrappedValue ? "▾ " : "▸ ") + summary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .contentShape(.rect)
                }
                .buttonStyle(.plain)
                .foregroundStyle(Color(hex: theme.text3))
                .frame(height: 28)
            }
            if count <= Self.most {
                content()
            } else if isOpen.wrappedValue {
                // A long list leaves room for the conversation.
                ScrollView { VStack(spacing: 0) { content() } }
                    .frame(maxHeight: min(CGFloat(count) * 28, 224))
            }
        }
        .padding(.horizontal, ConversationList.margin)
        .padding(.vertical, 4)
        .overlay(alignment: .bottom) { Line(theme: theme) }
    }

    private func todo(_ todo: Agent.Live.Todo) -> some View {
        let isDone = todo.status == "completed"
        return HStack(spacing: 12) {
            Mark(
                color: Color(hex: isDone ? theme.ok : todo.isDoing ? theme.accent : theme.text3),
                isTurning: todo.isDoing, isHollow: !isDone && !todo.isDoing)
            Text(todo.label).strikethrough(isDone)
                .foregroundStyle(Color(hex: todo.isDoing ? theme.text2 : theme.text3))
            Spacer(minLength: 0)
        }
        .frame(height: 28)
    }

    private func task(_ task: Agent.Live.Task, _ status: AgentStatus) -> some View {
        let color =
            switch task.status {
            case "done": theme.ok
            case "failed": theme.error
            case "stopped": theme.text3
            default: task.kind == "agent" ? theme.accent : theme.notify
            }
        return HStack(spacing: 12) {
            Mark(color: Color(hex: color), isTurning: task.status == "running")
            Text(task.label).foregroundStyle(Color(hex: theme.text3)).fixedSize()
            Text(task.description ?? "").foregroundStyle(Color(hex: theme.text2))
            Spacer(minLength: 0)
            Text(status.stats(of: task)).foregroundStyle(Color(hex: theme.text3)).monospacedDigit()
                .fixedSize()
        }
        .frame(height: 28)
    }
}

private struct DesignChip: View {
    let theme: Theme
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        let color = Color(hex: theme.attention)
        Button(action: action) {
            Text("◧ design open").foregroundStyle(color)
                .padding(.horizontal, 8).padding(.vertical, 2)
                .background(isHovered ? color.opacity(0.12) : .clear, in: .rect(cornerRadius: 4))
                .overlay { RoundedRectangle(cornerRadius: 4).strokeBorder(color) }
                .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .fixedSize()
        .onHover { isHovered = $0 }
        .help("Go to the design's window")
        .accessibilityLabel("Design open, go to its window")
    }
}

// MARK: Reply box

private struct Composer: View {
    @Bindable var model: AgentModel
    let theme: Theme
    @Binding var isFocused: Bool
    @Binding var isDropping: Bool
    let onReply: (ReplyTextView) -> Void
    @State private var height: CGFloat = 17

    private static let mostLines: CGFloat = 8

    /// Mauve while it answers what the agent asked.
    private var tone: String { model.asked == nil ? theme.accent : theme.attention }

    private var stops: Bool { model.isBusy && !model.isReadOnly && isEmpty }
    private var isEmpty: Bool {
        model.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && (model.asked != nil || model.chips.isEmpty) && !model.sendsNotesAlone
    }

    var body: some View {
        VStack(spacing: 4) {
            if !model.queue.prompts.isEmpty {
                QueuedPrompts(
                    queue: model.queue, theme: theme, onDrop: model.attach,
                    onFilesOver: { isDropping = $0 }
                )
                .padding(.bottom, 4)
            }
            if !model.chips.isEmpty, model.agent?.isHosted != false {
                AttachmentChips(
                    chips: model.chips, theme: theme, isLocked: model.isReadOnly,
                    onRemove: model.remove, onFit: model.fit
                )
                .padding(.bottom, 4)
            }
            VStack(spacing: -1) {
                if !notes.isEmpty { notes }
                box
            }
            hints
        }
        .padding(.horizontal, 16)
        .padding(.top, 12)
        .padding(.bottom, 12)
        .overlay(alignment: .top) { Line(theme: theme) }
    }

    private var notes: NotesBar {
        NotesBar(
            groups: model.noteGroups, isWriting: model.isWritingNote, isWritingReview: model.isWritingReview,
            kept: model.keptNotes,
            clearsByKey: model.draft.isEmpty && !model.isReadOnly, isLocked: model.isReadOnly, theme: theme,
            onTake: model.take, onDrop: model.drop, onShowReview: model.showReviewDraft)
    }

    private var box: some View {
        ReplyBox(
            text: $model.draft, height: $height, tab: model.selected, isReadOnly: model.isReadOnly,
            style: RowStyle(theme), onSubmit: { Task { await model.send() } },
            onApprove: { model.approve(inBackground: false) },
            onBackground: { model.approve(inBackground: true) },
            onEscape: model.escape, onClearNotes: model.clearNotes, onCycleMode: model.cycleMode, onKey: model.press,
            onType: model.completion.type, onFiles: model.attach,
            onImage: { model.attach(image: $0, type: $1) }, onFilesOver: { isDropping = $0 },
            onScale: model.scaleAll, isAway: model.queue.hasKeys, onClick: model.queue.leave,
            branches: model.completion.branches,
            onFocusChange: { isFocused = $0 },
            onReady: { view in
                model.completion.onEdit = { [weak view] in view?.apply($0) }
                onReply(view)
            }
        )
        .overlay(alignment: .topLeading) {
            if model.draft.isEmpty {
                Text(placeholder).font(.system(size: 14)).foregroundStyle(Color(hex: theme.text3))
                    .lineLimit(1).allowsHitTesting(false).accessibilityHidden(true)
            }
        }
        .frame(height: min(height, 17 * Self.mostLines))
        .padding(.leading, 12)
        .padding(.trailing, 44)
        .padding(.vertical, 14)
        .overlay(alignment: .bottomTrailing) { button.padding(8) }
        .overlay {
            let top: CGFloat = notes.isEmpty ? 8 : 0
            UnevenRoundedRectangle(
                topLeadingRadius: top, bottomLeadingRadius: 8, bottomTrailingRadius: 8, topTrailingRadius: top
            )
            .strokeBorder(Color(hex: isFocused && !model.queue.hasKeys ? tone : theme.surfaceHigh))
        }
    }

    private var button: some View {
        let isActive = stops || (!isEmpty && !model.isReadOnly)
        return Button {
            if stops { model.interrupt() } else { Task { await model.send() } }
            model.onFocus()
        } label: {
            Image(systemName: stops ? "stop.fill" : "arrow.up")
                .font(.system(size: stops ? 10 : 13, weight: .bold))
                .foregroundStyle(
                    Color(hex: stops ? theme.foreground : isActive ? theme.background : theme.text3)
                )
                .frame(width: 28, height: 28)
                .background(
                    Color(hex: isActive && !stops ? tone : theme.surfaceHigh),
                    in: .rect(cornerRadius: 8))
        }
        .buttonStyle(.plain)
        .disabled(!isActive)
        .opacity(isActive ? 1 : 0.6)
        .accessibilityLabel(stops ? "Stop turn" : sends.capitalized)
    }

    private var placeholder: String {
        guard let agent = model.agent else {
            return model.selected == .new ? "What should the new agent do?" : ""
        }
        guard agent.isHosted else { return "Continues in a terminal." }
        guard let asked = model.asked else {
            if let card = model.card {
                return card.issue == nil
                    ? "Edit the proposal above, or keep talking…"
                    : model.isBlankIntake
                        ? "Edit the card above, or talk it through with intake…"
                        : "Edit the card above, or keep talking…"
            }
            guard model.selected == .intake else { return "Reply…" }
            return model.isBlankIntake
                ? "Describe something you want to work on, or ask about the project…"
                : "Reply to the orchestrator…"
        }
        return asked.kind == .question
            ? "Answer the question…"
            : asked.isOwnDesign ? "What should change in the design?" : "What should change in the plan?"
    }

    private var hints: some View {
        let status = Text(message.text).foregroundStyle(Color(hex: message.color)).truncationMode(.tail)
        // Beside other windows there is not room for all the keys, and a
        // message goes before them.
        return ViewThatFits(in: .horizontal) {
            ForEach([8, 4, 2, 0], id: \.self) { count in
                HStack(spacing: 16) {
                    ForEach(keys.prefix(count), id: \.0) { key($0.0, $0.1) }
                    Spacer(minLength: 0)
                    if count == 0 { status } else { status.fixedSize() }
                }
            }
        }
        .help(model.error ?? "")
        .font(hint)
        .lineLimit(1)
        .padding(.horizontal, 4)
        .frame(height: 16)
    }

    private var message: (text: String, color: String) {
        if let error = model.error { return (error, theme.error) }
        if let note = model.note { return (note, theme.text3) }
        if let branch = model.completion.unresolved {
            return ("no session on “\(branch)” in this project", theme.warn)
        }
        return (status, theme.text3)
    }

    /// The ones to keep first come first.
    private var keys: [(String, String)] {
        guard !model.isReadOnly else { return [] }
        if model.queue.hasKeys {
            return [
                ("E", "edit"), ("Del", "withdraw"), ("Option+↑↓", "move"), ("Space", "more"),
                ("Esc", "back"),
            ]
        }
        var keys = [("Enter", sends)]
        if let plan = model.plan {
            keys.append(
                (
                    "Cmd+Enter",
                    !plan.notes.isEmpty ? "approve with notes" : plan.isOwnDesign ? "approve design" : "approve plan"
                ))
        } else if let card = model.card {
            keys.append(("Cmd+Enter", card.issue == nil ? "start the proposal" : "start the issue"))
        }
        if model.isBusy { keys.append(("Esc", "stop turn")) }
        if model.chips.contains(where: { $0.staged.isTooBig && !$0.isFitting }) {
            keys.append(("Cmd+Shift+S", "scale down"))
        }
        if !model.queue.prompts.isEmpty, model.queue.edit == nil, model.draft.isEmpty {
            keys.insert(("↑", "edit queued"), at: 0)
        }
        if model.selected == .intake { keys.append(("Cmd+N", "+ new (skip intake)")) }
        if model.selected == .new, !model.closed.sessions.isEmpty {
            keys.append(model.closed.row == nil ? ("↑↓", "closed sessions") : ("Del", "discard"))
        }
        return keys + [
            ("Shift+Enter", "new line"), ("/", "commands"),
            ("@", model.completion.sessions.isEmpty ? "files" : "files, sessions"), ("Shift+Tab", "mode"),
        ]
    }

    /// What Enter does.
    private var sends: String {
        if model.selected == .new { return model.closed.row != nil && isEmpty ? "reopen" : "start" }
        let notes = AgentModel.with(notes: model.noteCount)
        guard let asked = model.asked else { return "send" + notes }
        return asked.kind == .question
            ? "answer" : (asked.isOwnDesign ? "keep designing" : "keep planning") + notes
    }

    private var status: String {
        if !model.isConnected { return "strata is not running" }
        if model.sending.contains(model.selected) {
            return model.selected == .new ? "Starting…" : "Sending…"
        }
        return "markdown"
    }

    private func key(_ key: String, _ action: String) -> some View {
        HStack(spacing: 4) {
            Text(key).foregroundStyle(Color(hex: theme.text2))
            Text(action).foregroundStyle(Color(hex: theme.text3))
        }
        .fixedSize()
    }
}
