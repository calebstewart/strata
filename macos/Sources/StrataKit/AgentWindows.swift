import AppKit
import SwiftUI

/// The agent windows: one per project, an ordinary window that AeroSpace
/// tiles. Closing one never stops an agent.
public final class AgentWindows {
    /// The key was pressed in Home, which has no agents of its own, or
    /// outside every project.
    public var onNoProject: () -> Void = {}
    /// The session the user looks at changed.
    public var onLook: () -> Void = {}

    private let backend: any AgentBackend
    private let theme: Theme
    private let designs: ShownDesigns
    private let reviews: Reviews
    /// Brings an agent's design window to the front. Whether it has one.
    public var onDesign: (String) -> Bool = { _ in false }
    /// Shows a project that is not on screen, without a terminal of its own.
    private let onOpenProject: (Int) async -> Void
    private var windows: [Int: AgentWindow] = [:]
    /// Kept after its window closes: it has what was typed there, and what is
    /// still on its way to the daemon.
    private var models: [Int: AgentModel] = [:]
    private var projects: [Project] = []
    private var agents: [Agent] = []
    private var intakes: [Intake]?
    private var isConnected = false
    private var observers: [any NSObjectProtocol] = []

    public init(
        backend: any AgentBackend, theme: Theme, designs: ShownDesigns = ShownDesigns(),
        reviews: Reviews = Reviews(), onOpenProject: @escaping (Int) async -> Void
    ) {
        self.backend = backend
        self.theme = theme
        self.designs = designs
        self.reviews = reviews
        self.onOpenProject = onOpenProject
        // A window may become the key one before the app is active, or stay it
        // after.
        for name in [NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification] {
            observers.append(
                NotificationCenter.default.addObserver(forName: name, object: nil, queue: nil) { [weak self] _ in
                    MainActor.assumeIsolated { self?.onLook() }
                })
        }
    }

    isolated deinit {
        for observer in observers { NotificationCenter.default.removeObserver(observer) }
    }

    /// The session of the window that has the keyboard.
    public var looking: String? {
        guard NSApp.isActive, let window = windows.values.first(where: \.isKeyWindow) else { return nil }
        return window.model.agent?.id
    }

    /// The same, when strata runs it.
    public var talking: String? {
        guard let id = looking, agents.first(where: { $0.id == id })?.isHosted == true else { return nil }
        return id
    }

    /// Its keys work while an agent window has the keyboard.
    public static func menu() -> NSMenu { AgentWindow.menu() }

    public func update(connected: Bool) {
        isConnected = connected
        // They come again, and are looked at then.
        if !connected { intakes = nil }
        for window in windows.values { window.model.update(connected: connected) }
    }

    public func update(_ parts: Parts) {
        if let projects = parts.projects {
            self.projects = projects
            for project in projects { windows[project.id]?.update(project) }
        }
        if let agents = parts.agents {
            self.agents = agents
            for window in windows.values { window.model.update(agents) }
        }
        if let intakes = parts.intake {
            self.intakes = intakes
            for window in windows.values { window.model.update(intakes: intakes) }
        }
    }

    public func receive(_ event: MessageEvent) {
        for window in windows.values { window.model.receive(event) }
    }

    /// Opens the window of `project`, the one in front, or closes it when it
    /// has the keyboard.
    public func toggle(project id: Int?) {
        guard let id, let project = projects.first(where: { $0.id == id }), !project.home else {
            return onNoProject()
        }
        if let window = windows[id], window.isKeyWindow, NSApp.isActive {
            window.close()
        } else {
            show(project, agent: nil)
        }
    }

    /// Goes to `project`, and shows a session, or its changes, in its window.
    public func open(project id: Int, agent: String?, changes: Bool = false) async {
        guard let project = projects.first(where: { $0.id == id }), !project.home else { return }
        await onOpenProject(id)
        show(project, agent: agent, changes: changes)
    }

    private func show(_ project: Project, agent: String?, changes: Bool = false) {
        let window = windows[project.id] ?? make(project)
        if let agent { changes ? window.model.showChanges(of: agent) : window.model.show(agent) }
        NSApp.activate()
        window.makeKeyAndOrderFront(nil)
        window.focusReply()
    }

    private func make(_ project: Project) -> AgentWindow {
        let model =
            models[project.id]
            ?? AgentModel(project: project, backend: backend, theme: theme, designs: designs, reviews: reviews)
        model.onDesign = { [weak self] in self?.onDesign($0) ?? false }
        models[project.id] = model
        model.update(project)
        model.update(connected: isConnected)
        model.update(agents)
        if let intakes { model.update(intakes: intakes) }
        let window = AgentWindow(model: model, theme: theme)
        window.onClose = { [weak self] in self?.closed(project.id) }
        window.onLook = { [weak self] in self?.onLook() }
        windows[project.id] = window
        DockIcon.add(window)
        return window
    }

    private func closed(_ project: Int) {
        guard let window = windows.removeValue(forKey: project) else { return }
        window.model.close()
        DockIcon.remove(window)
    }
}

private struct Weak<Value: AnyObject> {
    weak var value: Value?
    init(_ value: Value?) { self.value = value }
}

final class AgentWindow: NSWindow, NSWindowDelegate {
    let model: AgentModel
    var onClose: () -> Void = {}
    var onLook: () -> Void = {}
    private weak var reply: ReplyTextView?
    /// It takes the keyboard once it is there: it goes while changes show.
    private var awaitsReply = false
    private let buttons = WindowButtons()

    init(model: AgentModel, theme: Theme) {
        self.model = model
        super.init(
            contentRect: NSRect(x: 0, y: 0, width: 960, height: 720),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered, defer: false)
        title = "Agents · \(model.name)"
        titleVisibility = .hidden
        titlebarAppearsTransparent = true
        // Makes the title bar about as high as the tabs, which the window's
        // buttons are then in line with.
        toolbar = NSToolbar()
        toolbarStyle = .unifiedCompact
        titlebarSeparatorStyle = .none
        isReleasedWhenClosed = false
        tabbingMode = .disallowed
        minSize = NSSize(width: 480, height: 320)
        backgroundColor = NSColor(hex: theme.background)
        appearance = NSAppearance(named: theme.dark ? .darkAqua : .aqua)
        delegate = self
        let view = NSHostingView(
            rootView: AgentView(
                model: model, theme: theme, onReply: { [weak self] in self?.replies($0) }, buttons: buttons))
        // Or the window would be as big as its text.
        view.sizingOptions = []
        contentView = view
        model.onBypass = { [weak self] title in
            guard let self else { return false }
            return await ModeQuestions.bypass(for: title, on: self)
        }
        model.onOtherModel = { [weak self] current in
            guard let self else { return nil }
            return await ModeQuestions.model(current, on: self)
        }
        model.onDelete = { [weak self] deletion, onError in
            guard let self, attachedSheet == nil else { return }
            await DeletionSheet.ask(deletion, on: self, onError: onError)
        }
        model.onOpenDesign = { [weak self] in self?.openDesign(of: $0) }
        model.onFocus = { [weak self] in
            self?.focusReply()
            self?.onLook()
        }
        center()
    }

    func update(_ project: Project) {
        model.update(project)
        title = "Agents · \(project.name)"
    }

    /// The reply box has the keyboard whenever nothing else needs it.
    func focusReply() {
        // SwiftUI makes the box after this turn of the run loop at first.
        Task {
            guard !model.isRenaming else { return }
            if let review = model.review {
                awaitsReply = false
                review.list.focus()
            } else if let reply, reply.window === self {
                makeFirstResponder(reply)
            } else {
                awaitsReply = true
            }
        }
    }

    private func replies(_ view: ReplyTextView) {
        reply = view
        if awaitsReply { view.takesFocus = true }
        awaitsReply = false
    }

    /// Typing over the conversation goes on in the reply box.
    func type(_ event: NSEvent) {
        guard let reply else { return }
        makeFirstResponder(reply)
        pressed.view = Weak(reply)
        reply.keyDown(with: event)
    }

    /// The key that is down, and what it was pressed in.
    private var pressed: (key: UInt16?, view: Weak<NSResponder>) = (nil, Weak(nil))

    /// A key that opened a text field, or left for the reply box, does not go
    /// on typing in it while it is held.
    override func sendEvent(_ event: NSEvent) {
        if event.type == .keyDown {
            if !event.isARepeat {
                pressed = (event.keyCode, Weak(firstResponder))
            } else if firstResponder is NSTextView, pressed.key == event.keyCode, pressed.view.value !== firstResponder,
                event.modifierFlags.isDisjoint(with: [.command, .control]),
                event.characters?.unicodeScalars.first.map({ $0.value >= 0x20 && $0.value < 0xF700 }) == true
            {
                return
            }
        }
        super.sendEvent(event)
    }

    func windowDidBecomeKey(_ notification: Notification) { onLook() }
    func windowDidResignKey(_ notification: Notification) { onLook() }
    func windowWillClose(_ notification: Notification) {
        // Or what it asks would wait for good.
        if let attachedSheet { endSheet(attachedSheet) }
        onClose()
    }
    func windowWillEnterFullScreen(_ notification: Notification) { buttons.width = 16 }
    func windowWillExitFullScreen(_ notification: Notification) { buttons.width = 84 }

    // MARK: The menu's commands

    @objc func newAgent(_ sender: Any?) { model.select(.new) }
    @objc func stopAgent(_ sender: Any?) { model.agent.map(model.stop) }
    @objc func closeAgent(_ sender: Any?) {
        // Holding the keys down would close, and stop, one after another.
        if let event = NSApp.currentEvent, event.type == .keyDown, event.isARepeat { return }
        model.agent.map(model.close)
    }
    @objc func renameAgent(_ sender: Any?) { model.isRenaming = true }
    @objc func nextAgent(_ sender: Any?) { model.cycle(1) }
    @objc func previousAgent(_ sender: Any?) { model.cycle(-1) }
    @objc func selectAgent(_ sender: NSMenuItem) { model.select(at: sender.tag) }

    override func validateMenuItem(_ item: NSMenuItem) -> Bool {
        // The inbox and the palette leave this the main window, which would
        // then get the keys they have no use for.
        guard isKeyWindow else { return false }
        return switch item.action {
        case #selector(stopAgent): model.agent?.isHosted ?? false
        case #selector(renameAgent): model.agent.map { $0.isHosted && $0.isSession } ?? false
        case #selector(closeAgent): model.agent?.isSession ?? false
        case #selector(selectAgent): model.tabs.indices.contains(item.tag)
        default: super.validateMenuItem(item)
        }
    }

    /// The Agent menu, whose keys work in an agent window.
    static func menu() -> NSMenu {
        let menu = NSMenu(title: "Agent")
        func add(_ title: String, _ action: Selector, _ key: String, _ flags: NSEvent.ModifierFlags = .command) {
            menu.addItem(withTitle: title, action: action, keyEquivalent: key).keyEquivalentModifierMask = flags
        }
        add("New Agent", #selector(newAgent), "n")
        menu.addItem(.separator())
        add("Stop", #selector(stopAgent), ".")
        add("Close", #selector(closeAgent), "w")
        add("Rename…", #selector(renameAgent), String(UnicodeScalar(NSF2FunctionKey)!), [])
        menu.addItem(.separator())
        add("Next Tab", #selector(nextAgent), "\t", .control)
        add("Previous Tab", #selector(previousAgent), "\t", [.control, .shift])
        for index in 0..<9 {
            let item = menu.addItem(
                withTitle: "Tab \(index + 1)", action: #selector(selectAgent), keyEquivalent: "\(index + 1)")
            item.tag = index
        }
        return menu
    }
}
