import AppKit
import SwiftUI

/// Strata has a Dock icon while a window needs it: AeroSpace tiles only the
/// windows of an app with one.
enum DockIcon {
    private static var windows: Set<ObjectIdentifier> = []

    static func add(_ window: NSWindow) {
        windows.insert(ObjectIdentifier(window))
        NSApp.setActivationPolicy(.regular)
    }

    static func remove(_ window: NSWindow) {
        guard windows.remove(ObjectIdentifier(window)) != nil else { return }
        if windows.isEmpty { NSApp.setActivationPolicy(.accessory) }
    }
}

/// The design windows: one for each agent that shows a design, on its
/// project's workspace. They come and go with the daemon's state, and never
/// take the keyboard by themselves. Closing one closes the design.
public final class DesignWindows {
    /// AeroSpace may not have seen a new window yet.
    static var retry = Duration.milliseconds(100)
    private static let tries = 20

    /// Not key: the user may be typing, to the agent or elsewhere. The tests
    /// put none on the screen.
    var present: (NSWindow) -> Void = {
        DockIcon.add($0)
        $0.orderFrontRegardless()
    }

    private let backend: any DesignBackend
    private let designs: ShownDesigns
    private let theme: Theme
    private(set) var windows: [String: DesignWindow] = [:]
    /// Those the user closed, by agent, and when each was opened. The daemon
    /// may not know yet.
    private var closed: [String: Double] = [:]
    private var projects: [Project] = []
    private var isConnected = false
    /// Those in `closed` may have been closed while there was no daemon.
    private var mayBeOpen = false

    public init(backend: any DesignBackend, designs: ShownDesigns, theme: Theme) {
        self.backend = backend
        self.designs = designs
        self.theme = theme
    }

    public func update(connected: Bool) {
        // They stay: the pages are files, and the daemon will have them again.
        isConnected = connected
        guard connected else { return }
        mayBeOpen = true
    }

    /// After `designs` was given the same.
    public func update(_ parts: Parts) {
        if let projects = parts.projects { self.projects = projects }
        guard parts.designs != nil || parts.projects != nil else { return }
        for (agent, opened) in closed where designs.all[agent]?.lastOpenedAt != opened { closed[agent] = nil }
        let isBack = parts.designs != nil && mayBeOpen
        if isBack {
            mayBeOpen = false
            for agent in closed.keys { close(agent) }
        }
        for (agent, window) in windows where designs.all[agent] == nil {
            window.onClose = {}
            window.close()
            forget(agent)
        }
        for (agent, design) in designs.all where closed[agent] == nil {
            let project = projects.first { $0.id == design.project }?.name
            if let window = windows[agent] {
                window.update(design, in: project)
            } else {
                show(design, in: project)
            }
        }
        // Not before it said which design is shown: an answer goes to that.
        if isBack { for window in windows.values { window.model.notes.reconnected() } }
    }

    /// Brings an agent's design to the front. Whether it has one.
    public func focus(_ agent: String) -> Bool {
        guard let window = windows[agent] else { return false }
        NSApp.activate()
        if window.isMiniaturized { window.deminiaturize(nil) }
        window.makeKeyAndOrderFront(nil)
        return true
    }

    private func show(_ design: Design, in project: String?) {
        let model = DesignModel(design, backend: backend, shown: designs, theme: theme)
        model.project = project
        let window = DesignWindow(model: model, theme: theme)
        window.onClose = { [weak self] in
            guard let self, let window = windows[design.agent] else { return }
            closed[design.agent] = window.model.design.lastOpenedAt
            forget(design.agent)
            close(design.agent)
        }
        window.onMinimize = { [designs] in designs.set(window: !$0, for: design.agent) }
        windows[design.agent] = window
        designs.set(window: true, for: design.agent)
        present(window)
        place(window)
    }

    private func forget(_ agent: String) {
        guard let window = windows.removeValue(forKey: agent) else { return }
        window.model.close()
        designs.set(window: false, for: agent)
        DockIcon.remove(window)
    }

    private func close(_ agent: String) {
        guard isConnected else { return }
        Task {
            do {
                try await backend.closeDesign(of: agent)
            } catch {
                log("cannot close a design: \(text(of: error))")
            }
        }
    }

    /// AeroSpace puts a new window on the workspace in front.
    private func place(_ window: DesignWindow) {
        guard let project = window.model.design.project else { return }
        let address = String(window.windowNumber)
        Task { [weak self, weak window, backend] in
            for _ in 0..<Self.tries {
                guard let window, self?.windows[window.model.agent] === window else { return }
                do {
                    return try await backend.place(window: address, in: project)
                } catch let error as CallError where error.code == -32001 {
                    try? await Task.sleep(for: Self.retry)
                } catch {
                    return log("cannot move a design to its project: \(text(of: error))")
                }
            }
            log("cannot move a design to its project: AeroSpace does not list its window")
        }
    }
}

final class DesignWindow: NSWindow, NSWindowDelegate {
    let model: DesignModel
    var onClose: () -> Void = {}
    var onMinimize: (Bool) -> Void = { _ in }
    private let buttons = WindowButtons()

    init(model: DesignModel, theme: Theme) {
        self.model = model
        super.init(
            contentRect: NSRect(x: 0, y: 0, width: 960, height: 720),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: false)
        titleVisibility = .hidden
        titlebarAppearsTransparent = true
        // As the agent window's, whose buttons it has.
        toolbar = NSToolbar()
        toolbarStyle = .unifiedCompact
        titlebarSeparatorStyle = .none
        isReleasedWhenClosed = false
        tabbingMode = .disallowed
        animationBehavior = .none
        minSize = NSSize(width: 480, height: 320)
        backgroundColor = NSColor(hex: theme.background)
        appearance = NSAppearance(named: theme.dark ? .darkAqua : .aqua)
        delegate = self
        let view = NSHostingView(rootView: DesignView(model: model, theme: theme, buttons: buttons))
        view.sizingOptions = []
        contentView = view
        title = model.title
        center()
    }

    func update(_ design: Design, in project: String?) {
        if model.project != project { model.project = project }
        model.update(design)
        if title != model.title { title = model.title }
    }

    /// Closing it closes the design, which drops the notes that were not sent.
    func windowShouldClose(_ window: NSWindow) -> Bool {
        guard let loss = model.notes.loss else { return true }
        guard attachedSheet == nil else { return false }
        let question = NSAlert()
        question.messageText = "Close this design?"
        question.informativeText = loss
        question.addButton(withTitle: "Keep Open")
        let close = question.addButton(withTitle: "Close and Lose Them")
        close.hasDestructiveAction = true
        question.buttons[0].keyEquivalent = "\u{1B}"
        question.beginSheetModal(for: self) { [weak self] answer in
            guard let self, answer == .alertSecondButtonReturn else { return }
            model.notes.discard()
            self.close()
        }
        return false
    }
    func windowWillClose(_ notification: Notification) {
        if let attachedSheet { endSheet(attachedSheet) }
        onClose()
    }
    func windowDidMiniaturize(_ notification: Notification) { onMinimize(true) }
    func windowDidDeminiaturize(_ notification: Notification) { onMinimize(false) }
    func windowWillEnterFullScreen(_ notification: Notification) { buttons.width = 16 }
    func windowWillExitFullScreen(_ notification: Notification) { buttons.width = 84 }

    /// Before the page, which must not keep them from the user.
    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let flags = event.modifierFlags.intersection([.command, .control, .option, .shift])
        guard isKeyWindow, event.type == .keyDown, flags == .command else {
            return super.performKeyEquivalent(with: event)
        }
        switch event.charactersIgnoringModifiers {
        case "w": if !event.isARepeat { performClose(nil) }
        case "r": if !event.isARepeat { model.reload() }
        default: return super.performKeyEquivalent(with: event)
        }
        return true
    }
}

/// Tells the daemon which session the user is at: only there may an agent
/// show a design without asking first.
public final class SessionFocus {
    private let backend: any DesignBackend
    private var wanted: String?
    private var told: String?
    private var isConnected = false
    private var isTelling = false

    public init(backend: any DesignBackend) { self.backend = backend }

    public func update(connected: Bool) {
        isConnected = connected
        // It forgets with the connection.
        told = nil
        tell()
    }

    public func look(at agent: String?) {
        guard agent != wanted else { return }
        wanted = agent
        tell()
    }

    private func tell() {
        guard isConnected, !isTelling, wanted != told else { return }
        isTelling = true
        Task {
            while isConnected, wanted != told {
                let now = wanted
                let before = told
                told = now
                do {
                    // Another one takes the place of the last by itself.
                    if let now {
                        try await backend.focus(agent: now, true)
                    } else if let before {
                        try await backend.focus(agent: before, false)
                    }
                } catch {
                    log("cannot tell which session is in front: \(text(of: error))")
                }
            }
            isTelling = false
        }
    }
}
