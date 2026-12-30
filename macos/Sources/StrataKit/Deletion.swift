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
    /// The daemon was told: it can't be stopped any more.
    private(set) var isSent = false
    /// Its unsent notes, which go too.
    @ObservationIgnored var lostNotes: () -> String? = { nil }
    /// The question is gone, and what was agreed to in it.
    private var isCancelled = false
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
        if isSent { return "\(title) is being deleted. This can't be stopped any more." }
        let lost = losses?.text ?? "Looking at what would be lost…"
        return about + "\n\n" + (hasChanged ? "It has changed since you were asked. " : "") + lost
            + (lostNotes().map { "\n\n" + $0 } ?? "")
    }

    /// The question ended. Nothing is deleted after it, unless it is already.
    func cancel() { isCancelled = true }

    /// Discards it, if what was shown is still all that is lost. Whether it
    /// did; else what is lost now is shown.
    func confirm() async throws -> Bool {
        guard isReady, !isCancelled, let agreed = losses else { return false }
        isDeleting = true
        defer { isDeleting = false }
        asks += 1
        let found = await Losses.read(agent, closedIn: project, backend, most: most)
        guard !isCancelled else { return false }
        guard found.isSame(as: agreed) else {
            losses = found
            hasChanged = true
            return false
        }
        isSent = true
        defer { isSent = false }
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
        defer {
            deletion.cancel()
            sheet.monitor.map(NSEvent.removeMonitor)
        }
        _ = await sheet.alert.beginSheetModal(for: window)
    }

    private func draw() {
        let (text, isReady, isSent) = withObservationTracking {
            (deletion.text, deletion.isReady, deletion.isSent)
        } onChange: { [weak self] in
            Task { @MainActor in self?.draw() }
        }
        alert.informativeText = text
        let delete = alert.buttons[1]
        delete.isEnabled = isReady
        alert.buttons[0].title = isSent ? "Close" : "Cancel"
        delete.title = isSent ? "Deleting…" : deletion.isDeleting ? "Checking…" : deletion.losses == nil ? "Looking…" : "Delete"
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
