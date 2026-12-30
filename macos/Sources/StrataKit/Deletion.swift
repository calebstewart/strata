import AppKit

/// Asks before a session goes with its worktree and branch, or a closed one
/// does, and says what is lost (shell/agents/DeleteConfirm.qml).
@Observable
final class Deletion {
    enum Subject {
        case session(Agent)
        case closed(ClosedSession)
    }

    let agent: String
    let title: String
    let about: String
    private(set) var losses: Losses?
    /// The work changed after it was shown.
    private(set) var hasChanged = false
    private(set) var isDeleting = false
    @ObservationIgnored private let project: Int?
    @ObservationIgnored private let backend: any ReviewBackend
    @ObservationIgnored private let most: Duration
    @ObservationIgnored private var asks = 0
    @ObservationIgnored private var updatedAt: Double?

    init?(
        _ subject: Subject, in project: Int, backend: any ReviewBackend, most: Duration = .seconds(10)
    ) {
        self.backend = backend
        self.most = most
        switch subject {
        case .session(let info):
            guard let id = info.id, info.isHosted, let worktree = info.worktree else { return nil }
            agent = id
            title = info.title ?? info.name ?? "this session"
            about =
                "This stops it, removes its worktree \(worktree) with everything in it, deletes its branch "
                + "\(info.branch ?? "") and closes its tab."
            self.project = nil
            updatedAt = info.updatedAt
        case .closed(let session):
            agent = session.agent
            title = session.title
            about =
                session.left == "transcriptOnly"
                ? "It can't be reopened after this."
                : "This removes what is left of its worktree with everything in it, and deletes its branch "
                    + "\(session.branch ?? ""). It can't be reopened after this."
            self.project = project
        }
        read()
    }

    private func read() {
        losses = nil
        asks += 1
        let ask = asks
        Task {
            let found = await Losses.read(agent, closedIn: project, backend, most: most)
            if ask == asks { losses = found }
        }
    }

    /// It went on working while this asks.
    func update(_ agents: [Agent]) {
        guard let info = agents.first(where: { $0.id == agent }), info.updatedAt != updatedAt else { return }
        updatedAt = info.updatedAt
        // An agent at work would keep it from ever being answered: it is
        // looked at again when it is.
        if !AgentStatus(agent: info, now: .now).isBusy, !isDeleting { read() }
    }

    var isReady: Bool { losses != nil && !isDeleting }

    var text: String {
        let lost = losses?.text ?? "Looking at what would be lost…"
        return about + "\n\n" + (hasChanged ? "It has changed since you were asked. " : "") + lost
    }

    /// Discards it, if what was shown is still all that is lost. Whether it
    /// did; else what is lost now is shown.
    func confirm() async throws -> Bool {
        guard isReady, let agreed = losses else { return false }
        isDeleting = true
        defer { isDeleting = false }
        asks += 1
        let found = await Losses.read(agent, closedIn: project, backend, most: most)
        guard found.isSame(as: agreed) else {
            losses = found
            hasChanged = true
            return false
        }
        try await backend.discard(agent: agent)
        return true
    }
}

/// The question, on the agent window. Cancel is what Enter and Esc press,
/// and nothing is deleted before what would be lost is shown.
@MainActor
final class DeletionSheet: NSObject {
    private let deletion: Deletion
    private let alert = NSAlert()
    private var monitor: Any?
    private let onError: @MainActor (String) -> Void
    /// When what is lost was shown: a click meant for less is not for this.
    private var shownAt = ContinuousClock.now
    private var shown: String?

    private init(_ deletion: Deletion, onError: @escaping @MainActor (String) -> Void) {
        self.deletion = deletion
        self.onError = onError
        super.init()
        alert.alertStyle = .critical
        alert.messageText = "Delete \(deletion.title)?"
        alert.addButton(withTitle: "Cancel")
        let delete = alert.addButton(withTitle: "Delete")
        delete.hasDestructiveAction = true
        delete.keyEquivalent = ""
        delete.target = self
        delete.action = #selector(press)
        let cancel = alert.buttons[0]
        cancel.keyEquivalent = "\r"
        let sheet = alert.window
        monitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            guard event.window === sheet, event.charactersIgnoringModifiers == "\u{1B}" else { return event }
            cancel.performClick(nil)
            return nil
        }
        draw()
    }

    /// `onError` may come after it was closed.
    static func ask(_ deletion: Deletion, on window: NSWindow, onError: @escaping @MainActor (String) -> Void) async {
        let sheet = DeletionSheet(deletion, onError: onError)
        defer { sheet.monitor.map(NSEvent.removeMonitor) }
        _ = await sheet.alert.beginSheetModal(for: window)
    }

    private func draw() {
        let (text, isReady) = withObservationTracking {
            (deletion.text, deletion.isReady)
        } onChange: { [weak self] in
            Task { @MainActor in self?.draw() }
        }
        alert.informativeText = text
        let delete = alert.buttons[1]
        delete.isEnabled = isReady
        delete.title = deletion.isDeleting ? "Deleting…" : deletion.losses == nil ? "Looking…" : "Delete"
        if text != shown {
            shown = text
            shownAt = .now
        }
        alert.layout()
    }

    @objc private func press() {
        guard deletion.isReady, shownAt.duration(to: .now) >= .milliseconds(500) else { return }
        Task {
            do {
                guard try await deletion.confirm() else { return }
            } catch {
                onError(text(of: error))
            }
            guard let parent = alert.window.sheetParent else { return }
            parent.endSheet(alert.window)
        }
    }
}
