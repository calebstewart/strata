import Observation
import SwiftUI

public protocol QueueBackend: AnyObject {
    /// Whether it was withdrawn: the session had not taken it.
    func cancel(prompt: String, of agent: String) async throws -> Bool
    /// Keeps it, and those after it, from the session until they are released.
    func hold(prompt: String, of agent: String) async throws -> HeldPrompt
    /// Sends what is held again, this one with `text` in place of its own.
    func release(prompt: String, of agent: String, text: String?) async throws
    func move(prompt: String, of agent: String, to place: Int) async throws -> Bool
}

public nonisolated struct HeldPrompt: Decodable, Equatable, Sendable {
    /// `false`: the session had taken it.
    var held: Bool
    var text: String?
    /// Only its start was kept.
    var truncated: Bool?
}

extension Daemon: QueueBackend {
    private nonisolated struct Target: Encodable {
        var id: String
        var uuid: String
        var text: String?
        var to: Int?
    }

    private nonisolated struct Cancelled: Decodable, Sendable { var cancelled: Bool }
    private nonisolated struct Moved: Decodable, Sendable { var moved: Bool }

    public func cancel(prompt: String, of agent: String) async throws -> Bool {
        try await call(
            "agent.prompt.cancel", Target(id: agent, uuid: prompt), returning: Cancelled.self
        ).cancelled
    }

    public func hold(prompt: String, of agent: String) async throws -> HeldPrompt {
        try await call("agent.prompt.hold", Target(id: agent, uuid: prompt))
    }

    public func release(prompt: String, of agent: String, text: String?) async throws {
        try await run("agent.prompt.release", Target(id: agent, uuid: prompt, text: text))
    }

    public func move(prompt: String, of agent: String, to place: Int) async throws -> Bool {
        try await call(
            "agent.prompt.move", Target(id: agent, uuid: prompt, to: place), returning: Moved.self
        ).moved
    }
}

/// The prompts sent while the agent was busy, which it has not taken yet, and
/// what the user does with them (shell/agents/QueuedPrompts.qml).
@Observable
final class QueueModel {
    typealias Prompt = Agent.Live.Queued

    struct Edit: Equatable {
        var uuid: String
        /// What it was, to leave it so when it did not change.
        var original: String
        var text: String
    }

    struct Move: Equatable {
        var uuid: String
        var to: Int
        var isSent = false
    }

    /// By uuid: at its place there may be another by the time a key is
    /// pressed.
    struct Focus: Equatable {
        var uuid: String
        /// Where it is, or was when it left the queue.
        var place: Int
    }

    /// The newest this many show, until the list is opened.
    static let mostShown = 3

    private(set) var agent: String?
    private var waiting: [Prompt] = []
    /// By agent. The prompts stay held while another tab is shown.
    private(set) var edits: [String: Edit] = [:]
    /// Edits of agents that are gone, by prompt. An intake conversation's
    /// prompts come back with the next one.
    @ObservationIgnored private var orphans: [String: Edit] = [:]
    /// Agents with a call on its way.
    private(set) var busy: Set<String> = []
    /// Shown at its new place at once.
    private(set) var move: Move?
    /// The prompt the keys act on, once they are the list's.
    private(set) var focus: Focus?
    /// It is drawn anew, and the editor in it.
    private(set) var isOpen = false { didSet { if isOpen != oldValue, isEditorFocused { takesFocus = true } } }
    private(set) var expanded: Set<String> = []

    @ObservationIgnored var onError: (_ error: String?, _ agent: String) -> Void = { _, _ in }
    @ObservationIgnored var onFocus: () -> Void = {}
    /// The editor was opened by the user, and has not taken the keyboard yet.
    @ObservationIgnored private var takesFocus = false
    @ObservationIgnored var isEditorFocused = false
    /// Every prompt the session has not taken, also those not shown.
    @ObservationIgnored private var queue: [String] = []
    @ObservationIgnored private var withdrawing: Set<String> = []
    /// When the queue ended under the keys, which were meant for it.
    @ObservationIgnored private var emptied: ContinuousClock.Instant?
    static let grace = Duration.milliseconds(500)
    @ObservationIgnored private var timer: Task<Void, Never>?
    @ObservationIgnored private let backend: any QueueBackend

    init(backend: any QueueBackend) { self.backend = backend }

    /// Oldest first, with a move not done yet made.
    var prompts: [Prompt] {
        guard let move, let index = waiting.firstIndex(where: { $0.uuid == move.uuid }) else { return waiting }
        var prompts = waiting
        let moved = prompts.remove(at: index)
        prompts.insert(moved, at: min(move.to, prompts.count))
        return prompts
    }

    var shown: [Prompt] { isOpen ? prompts : Array(prompts.suffix(Self.mostShown)) }
    /// The keys are the list's.
    var hasKeys: Bool { focus != nil }
    /// The place of the prompt they act on: none once it left the queue.
    var current: Int? { focus.flatMap { focus in prompts.firstIndex { $0.uuid == focus.uuid } } }
    var hidden: Int { prompts.count - shown.count }
    var edit: Edit? { agent.flatMap { edits[$0] } }
    var isBusy: Bool { agent.map(busy.contains) ?? false }
    var isHeld: Bool { waiting.contains { $0.held == true } }
    var canMove: Bool { edit == nil && !isBusy }

    // MARK: From the daemon

    /// `delivered`: prompts the conversation already shows.
    func show(_ agent: Agent?, delivered: Set<String>) {
        let id = agent?.isHosted == true ? agent?.id : nil
        if id != self.agent {
            // It was asked for of the one shown until now.
            sendMove()
            self.agent = id
            focus = nil
            emptied = nil
            isOpen = false
            // The keyboard goes to the reply box with the tab.
            takesFocus = false
            expanded = []
            move = nil
        }
        let queued = agent?.live?.queued ?? []
        queue = queued.filter { $0.taken != true }.compactMap(\.uuid)
        let waiting = id == nil
            ? []
            : queued.filter {
                $0.midTurn == true && $0.taken != true && $0.uuid.map { !delivered.contains($0) } == true
            }
        let before = self.waiting
        if waiting != before { self.waiting = waiting }
        if let move, !waiting.contains(where: { $0.uuid == move.uuid }) { self.move = nil }
        if waiting.count <= Self.mostShown { isOpen = false }
        follow(from: before)
    }

    /// Keeps the keys on their prompt. When it left they act on none, not
    /// on the one that is at its place now.
    private func follow(from before: [Prompt]) {
        guard var focus else { return }
        guard !waiting.isEmpty else {
            self.focus = nil
            emptied = .now
            return
        }
        if !waiting.contains(where: { $0.uuid == focus.uuid }),
            let old = before.first(where: { $0.uuid == focus.uuid }), let sentAt = old.sentAt
        {
            // One that is moved is sent again, under another uuid.
            let known = Set(before.map(\.uuid))
            let again = waiting.filter { $0.sentAt == sentAt && !known.contains($0.uuid) }
            if again.count == 1, let uuid = again[0].uuid { focus.uuid = uuid }
        }
        if let place = prompts.firstIndex(where: { $0.uuid == focus.uuid }) { focus.place = place }
        if focus != self.focus { self.focus = focus }
    }

    /// Editors whose prompt left its queue some other way. One the session
    /// ended with comes back to the reply box first.
    func dropLostEdits(_ agents: [Agent], but restoring: Set<String>) {
        for (id, edit) in edits where !busy.contains(id) && !restoring.contains(id) {
            guard let agent = agents.first(where: { $0.id == id }) else {
                orphans[edit.uuid] = edit
                close(id)
                continue
            }
            guard let live = agent.live else { continue }
            let all = (live.queued ?? []) + (live.unsent ?? [])
            if !all.contains(where: { $0.uuid == edit.uuid }) { close(id) }
        }
    }

    /// The edit of a prompt that comes back to the reply box, as typed.
    func takeEdit(of agent: String) -> Edit? {
        defer { close(agent) }
        return edits[agent]
    }

    /// Prompts that come back, with the edits made of them where they waited
    /// before.
    func asTyped(_ prompts: [UnsentPrompt]) -> [UnsentPrompt] {
        prompts.map { prompt in
            guard let uuid = prompt.uuid else { return prompt }
            var edit = orphans.removeValue(forKey: uuid)
            if let (agent, open) = edits.first(where: { $0.value.uuid == uuid }) {
                edit = open
                close(agent)
            }
            guard let edit else { return prompt }
            var typed = prompt
            (typed.text, typed.truncated) = (edit.text, false)
            return typed
        }
    }

    private func close(_ agent: String) {
        guard edits.removeValue(forKey: agent) != nil, agent == self.agent else { return }
        if isEditorFocused {
            isEditorFocused = false
            onFocus()
        }
    }

    // MARK: From the user

    func cancel(_ uuid: String) {
        // Pressed again before it is gone.
        guard let agent, withdrawing.insert(uuid).inserted else { return }
        Task {
            defer { withdrawing.remove(uuid) }
            do {
                if try await backend.cancel(prompt: uuid, of: agent) {
                    if edits[agent]?.uuid == uuid { close(agent) }
                } else {
                    onError("Too late to cancel: the agent already took that reply.", agent)
                }
            } catch {
                onError(text(of: error), agent)
            }
        }
    }

    func edit(_ uuid: String) {
        guard let agent, !busy.contains(agent) else { return }
        if let open = edits[agent] {
            if open.uuid != uuid { onError("Save or keep the reply you are editing first.", agent) }
            return
        }
        focus = nil
        busy.insert(agent)
        Task {
            defer { busy.remove(agent) }
            do {
                let held = try await backend.hold(prompt: uuid, of: agent)
                guard held.held else {
                    return onError("Too late to edit: the agent already took that reply.", agent)
                }
                takesFocus = agent == self.agent
                edits[agent] = Edit(uuid: uuid, original: held.text ?? "", text: held.text ?? "")
                onError(
                    held.truncated == true
                        ? "Only the start of this reply was kept: what is shown is all that will be sent." : nil,
                    agent)
            } catch {
                onError(text(of: error), agent)
            }
        }
    }

    /// The editor asks once: drawn again later, it leaves the keyboard alone.
    func takeFocus() -> Bool {
        defer { takesFocus = false }
        return takesFocus
    }

    func type(_ text: String) {
        if let agent, edits[agent] != nil, edits[agent]?.text != text { edits[agent]?.text = text }
    }

    func save() {
        guard let edit else { return }
        release(edit.uuid, text: edit.text == edit.original ? nil : edit.text)
    }

    /// Sends it as it was.
    func keep(_ uuid: String) { release(uuid, text: nil) }

    private func release(_ uuid: String, text: String?) {
        guard let agent, !busy.contains(agent) else { return }
        busy.insert(agent)
        Task {
            defer { busy.remove(agent) }
            do {
                try await backend.release(prompt: uuid, of: agent, text: text)
                if edits[agent]?.uuid == uuid { close(agent) }
                onError(nil, agent)
            } catch {
                // It stays open, with what was typed.
                onError(StrataKit.text(of: error), agent)
            }
        }
    }

    func toggle() { isOpen.toggle() }

    func toggle(_ uuid: String) {
        if expanded.remove(uuid) == nil { expanded.insert(uuid) }
    }

    // MARK: Moving

    /// Puts it at `place`: at once when it was dropped there, else a moment
    /// after the last key.
    func place(_ uuid: String, at place: Int, isDropped: Bool) {
        if let move, !move.isSent, move.uuid != uuid { sendMove() }
        guard canMove, move?.isSent != true,
            let from = waiting.firstIndex(where: { $0.uuid == uuid })
        else { return }
        let to = max(0, min(place, waiting.count - 1))
        move = to == from ? nil : Move(uuid: uuid, to: to)
        if focus?.uuid == uuid { focus?.place = to }
        if to < waiting.count - shown.count { isOpen = true }
        timer?.cancel()
        if isDropped { return sendMove() }
        timer = Task {
            try? await Task.sleep(for: .milliseconds(250))
            if !Task.isCancelled { sendMove() }
        }
    }

    private func sendMove() {
        timer?.cancel()
        guard let agent, let move, !move.isSent else { return }
        let rows = waiting.compactMap(\.uuid)
        guard canMove, let place = Self.place(of: move, among: rows, in: queue) else {
            self.move = nil
            return
        }
        self.move?.isSent = true
        busy.insert(agent)
        Task {
            defer {
                busy.remove(agent)
                if self.agent == agent, self.move?.uuid == move.uuid { self.move = nil }
            }
            do {
                if try await !backend.move(prompt: move.uuid, of: agent, to: place) {
                    onError("Too late to move: the agent already took that reply.", agent)
                }
            } catch {
                onError(text(of: error), agent)
            }
        }
    }

    /// Its place in the session's whole queue, which has prompts that are
    /// not shown: beside the one it lands next to.
    static func place(of move: Move, among rows: [String], in queue: [String]) -> Int? {
        let rows = rows.filter { $0 != move.uuid }
        let queue = queue.filter { $0 != move.uuid }
        guard let first = rows.first else { return nil }
        if move.to <= 0 { return queue.firstIndex(of: first) }
        return queue.firstIndex(of: rows[min(move.to, rows.count) - 1]).map { $0 + 1 }
    }

    // MARK: Keys

    /// The keys go to the list, from its newest prompt.
    func enter() {
        guard !prompts.isEmpty, edit == nil else { return }
        focus(on: prompts.count - 1)
    }

    func leave() { if focus != nil { focus = nil } }

    private func focus(on place: Int) {
        focus = prompts[place].uuid.map { Focus(uuid: $0, place: place) }
    }

    /// Files and images pasted in the editor: the daemon takes only text.
    func declineFiles() {
        guard let agent else { return }
        onError(
            "A queued reply keeps the attachments it was sent with: attach this to your next one instead.", agent)
    }

    /// While the keys are the list's, it takes them all.
    func press(_ key: ReplyKey, isRepeat: Bool) -> Bool {
        guard let focus else {
            // Meant for the prompt that just left, not for the reply box.
            guard let emptied, .now - emptied < Self.grace else { return false }
            return switch key {
            case .enter, .escape, .delete, .space, .raise, .lower, .letter("e"), .letter("E"): true
            default: false
            }
        }
        guard let current else {
            // It left: the arrows choose another, and the rest acts on none.
            switch key {
            case .up: go(to: min(focus.place, prompts.count) - 1)
            case .down: go(to: focus.place)
            case .escape: leave()
            default: break
            }
            return true
        }
        let uuid = focus.uuid
        switch key {
        case .up: go(to: current - 1)
        case .down: go(to: current + 1)
        case .raise: place(uuid, at: current - 1, isDropped: false)
        case .lower: place(uuid, at: current + 1, isDropped: false)
        case .escape: leave()
        // Held down, these would go on to the next one.
        case _ where isRepeat: break
        case .enter, .letter("e"), .letter("E"): edit(uuid)
        case .delete: cancel(uuid)
        case .space: toggle(uuid)
        default: break
        }
        return true
    }

    private func go(to place: Int) {
        sendMove()
        guard place < prompts.count else { return leave() }
        focus(on: max(0, place))
        if place < hidden { isOpen = true }
    }
}

// MARK: Drawing

/// Above the reply box, shaped like the prompts of the conversation but with
/// a dashed line.
struct QueuedPrompts: View {
    let queue: QueueModel
    let theme: Theme
    /// Files dropped on the editor go with the next prompt, as those
    /// dropped anywhere on the window do.
    let onDrop: ([URL]) -> Void
    let onFilesOver: (Bool) -> Void

    @State private var width: CGFloat = 0
    @State private var frames: [String: CGRect] = [:]
    @State private var dragged: String?
    @State private var drop: Int?

    /// Beside a bubble, for its actions and its place.
    private static let reserve: CGFloat = 250
    private static let mostOpen: CGFloat = 260
    private nonisolated static let space = "queued"
    private let hint = Font.system(size: 12, design: .monospaced)

    private var widest: CGFloat { max(120, min(width * 0.8, width - Self.reserve) - 24) }

    var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
            HStack(spacing: 12) {
                if queue.prompts.count > QueueModel.mostShown {
                    Button(queue.isOpen ? "show fewer" : "+\(queue.hidden) earlier", action: queue.toggle)
                        .buttonStyle(.plain).foregroundStyle(Color(hex: theme.accent))
                }
                if queue.isHeld {
                    Text(queue.edit == nil ? "held" : "held while you edit")
                        .foregroundStyle(Color(hex: theme.warn))
                }
                Text("queued · \(queue.prompts.count)").foregroundStyle(Color(hex: theme.text3))
            }
            .font(hint)
            if queue.isOpen {
                ScrollViewReader { reader in
                    ScrollView { rows }
                        .scrollBounceBehavior(.basedOnSize)
                        .frame(maxHeight: Self.mostOpen)
                        .fixedSize(horizontal: false, vertical: true)
                        .onChange(of: queue.current) {
                            if let current = queue.current { reader.scrollTo(queue.prompts[current].uuid) }
                        }
                }
            } else {
                rows
            }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .onGeometryChange(for: CGFloat.self, of: \.size.width) { width = $0 }
    }

    private var rows: some View {
        let shown = queue.shown
        return VStack(alignment: .trailing, spacing: 4) {
            // By prompt, or an open editor would go when one before it does.
            ForEach(Array(shown.enumerated()), id: \.element.uuid) { index, prompt in
                let uuid = prompt.uuid ?? ""
                VStack(alignment: .trailing, spacing: 4) {
                    if dragged != nil, drop == index { line }
                    QueuedRow(
                        prompt: prompt, place: queue.hidden + index, queue: queue, theme: theme,
                        widest: widest, isDragged: dragged == uuid, isDragging: dragged != nil,
                        onDrop: onDrop, onFilesOver: onFilesOver
                    )
                    .onGeometryChange(for: CGRect.self) { $0.frame(in: .named(Self.space)) } action: {
                        frames[uuid] = $0
                    }
                    .gesture(drag(uuid, shown), isEnabled: queue.canMove && queue.prompts.count > 1)
                }
            }
            if dragged != nil, drop == shown.count { line }
        }
        .frame(maxWidth: .infinity, alignment: .trailing)
        .coordinateSpace(.named(Self.space))
    }

    private var line: some View {
        Capsule().fill(Color(hex: theme.accent)).frame(width: width * 0.6, height: 2)
    }

    private func drag(_ uuid: String, _ shown: [QueueModel.Prompt]) -> some Gesture {
        DragGesture(minimumDistance: 8, coordinateSpace: .named(Self.space))
            .onChanged { value in
                dragged = uuid
                drop = shown.firstIndex { value.location.y < (frames[$0.uuid ?? ""]?.midY ?? 0) } ?? shown.count
            }
            .onEnded { _ in
                defer { (dragged, drop) = (nil, nil) }
                // The queue may have changed under it.
                guard let drop, let from = queue.shown.firstIndex(where: { $0.uuid == uuid }) else { return }
                queue.place(uuid, at: queue.hidden + (drop > from ? drop - 1 : drop), isDropped: true)
            }
    }
}

private struct QueuedRow: View {
    let prompt: QueueModel.Prompt
    let place: Int
    let queue: QueueModel
    let theme: Theme
    let widest: CGFloat
    let isDragged: Bool
    let isDragging: Bool
    let onDrop: ([URL]) -> Void
    let onFilesOver: (Bool) -> Void

    @State private var isHovered = false
    @State private var height: CGFloat = 17
    private let hint = Font.system(size: 12, design: .monospaced)

    private var uuid: String { prompt.uuid ?? "" }
    private var isEditing: Bool { queue.edit?.uuid == uuid }
    private var isCurrent: Bool { queue.current == place }
    private var isExpanded: Bool { queue.expanded.contains(uuid) }
    private var isHeld: Bool { prompt.held ?? false }
    private var files: [Staged] { prompt.attachments ?? [] }

    var body: some View {
        VStack(alignment: .trailing, spacing: 4) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                if !isEditing, !isDragging, isHovered || isCurrent || isHeld && queue.edit == nil {
                    action("✎ edit") { queue.edit(uuid) }
                    if isHeld, queue.edit == nil { action("↑ send") { queue.keep(uuid) } }
                    action("× withdraw") { queue.cancel(uuid) }
                }
                Text(place == 0 ? "next" : "\(place + 1)").font(hint)
                    .foregroundStyle(Color(hex: place == 0 ? theme.accent : theme.text3))
                bubble
            }
            if isEditing {
                HStack(spacing: 16) {
                    key("Enter", queue.isBusy ? "saving…" : "save")
                    key("Esc", "keep")
                }
            }
        }
        .opacity(isDragged || queue.move?.uuid == uuid ? 0.55 : 1)
        .contentShape(.rect)
        .onHover { isHovered = $0 }
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Queued prompt \(place + 1)")
    }

    private var bubble: some View {
        VStack(alignment: .trailing, spacing: 4) {
            if isEditing {
                editor
            } else {
                Text(verbatim: text).font(.system(size: 14)).foregroundStyle(Color(hex: theme.text2))
                    .lineLimit(isExpanded ? nil : 2)
                    .frame(maxWidth: widest, alignment: .leading)
                    .fixedSize(horizontal: isShort, vertical: true)
                    .opacity(isHeld ? 0.65 : 1)
            }
            if isExpanded || isEditing, !files.isEmpty {
                AttachmentChips(chips: files.map { Chip(staged: $0) }, theme: theme).frame(width: widest)
            }
            if !isEditing, !isShort || !files.isEmpty || prompt.text?.contains("\n") == true {
                Button(isExpanded ? "▴ less" : "▾ more") { queue.toggle(uuid) }
                    .buttonStyle(.plain).font(hint).foregroundStyle(Color(hex: theme.accent))
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(
            isEditing
                ? Color(hex: theme.surface)
                : Color(hex: theme.surfaceHigh).opacity(isHovered || isCurrent ? 0.35 : 0),
            in: .rect(cornerRadius: 12)
        )
        .overlay {
            RoundedRectangle(cornerRadius: 12).strokeBorder(
                Color(hex: isEditing || isCurrent ? theme.accent : isHovered ? theme.muted : theme.surfaceHigh),
                style: StrokeStyle(
                    lineWidth: isCurrent ? 2 : 1, dash: isEditing || isCurrent ? [] : [4, 3]))
        }
    }

    private var said: String { (prompt.text ?? "") + (prompt.truncated == true ? " …" : "") }

    private var text: String {
        let count =
            isExpanded || files.isEmpty ? "" : files.count == 1 ? "1 attachment" : "\(files.count) attachments"
        return [said, count].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    /// It fits one line, which the bubble is then as wide as.
    private var isShort: Bool {
        guard !text.contains("\n") else { return false }
        let font = NSFont.systemFont(ofSize: 14)
        return (text as NSString).size(withAttributes: [.font: font]).width.rounded(.up) <= widest
    }

    private var editor: some View {
        ReplyBox(
            text: Binding { queue.edit?.text ?? "" } set: { queue.type($0) }, height: $height,
            tab: .agent(uuid), isReadOnly: queue.isBusy, style: RowStyle(theme), onSubmit: queue.save,
            onApprove: queue.save, onEscape: { if let edit = queue.edit { queue.keep(edit.uuid) } },
            onFiles: { _ in queue.declineFiles() }, onImage: { _, _ in queue.declineFiles() },
            onDrop: onDrop, onFilesOver: onFilesOver,
            onFocusChange: { queue.isEditorFocused = $0 },
            onReady: { view in
                view.setAccessibilityLabel("Edit the queued prompt")
                view.takesFocus = queue.takeFocus()
            }
        )
        .frame(width: widest, height: min(height, 17 * 8))
    }

    private func action(_ label: String, _ run: @escaping () -> Void) -> some View {
        Button(label, action: run).buttonStyle(.plain).font(hint)
            .foregroundStyle(Color(hex: theme.text3)).fixedSize()
    }

    private func key(_ key: String, _ action: String) -> some View {
        HStack(spacing: 4) {
            Text(key).foregroundStyle(Color(hex: theme.text2))
            Text(action).foregroundStyle(Color(hex: theme.text3))
        }
        .font(hint)
    }
}
