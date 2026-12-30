import AppKit
import StrataKit

// Strata.app: strata's surfaces on macOS. It draws the daemon's state and
// keeps none but the clipboard's history and unsent replies, so it can restart
// at any time. So far, the palette, the timers' cards, the status line,
// the agent windows, the designs', the inbox and the overlay (#601).

var config = Config()
var showPalette = false
var showAgents: Int?
var arguments = CommandLine.arguments.dropFirst()
while let argument = arguments.popFirst() {
    switch argument {
    case "--config":
        guard let path = arguments.popFirst() else { fail("--config needs a file") }
        do {
            config = try Config.load(path)
        } catch {
            fail("cannot read \(path): \(error)")
        }
    // For trying a build without its key.
    case "--palette":
        showPalette = true
    case "--agents":
        guard let id = arguments.popFirst().flatMap({ Int($0) }) else {
            fail("--agents needs a project's id")
        }
        showAgents = id
    default:
        fail("usage: Strata [--config FILE] [--palette] [--agents PROJECT]")
    }
}

func fail(_ message: String) -> Never {
    log(message)
    exit(1)
}

/// The monitor AeroSpace has focus on, where a chosen project will show. The
/// system's idea of the main screen misses an empty workspace.
func focusedScreen(_ aerospace: AeroSpace?) -> NSScreen? {
    let name = aerospace?.monitors.first(where: \.focused)?.name
    return NSScreen.screens.first { $0.localizedName == name } ?? NSScreen.main
        ?? NSScreen.screens.first
}

let app = NSApplication.shared
app.setActivationPolicy(.accessory)
// Never seen, but copy, paste and undo in a text field are its items' keys.
app.mainMenu = mainMenu()

if let icon = Bundle.main.url(forResource: "strata", withExtension: "svg") {
    app.applicationIconImage = NSImage(contentsOf: icon)
}

let daemon = Daemon(socket: Daemon.defaultSocket())
let clipboard = Clipboard(board: SystemBoard(), rules: config.clipboard) {
    NSWorkspace.shared.frontmostApplication?.bundleIdentifier
}
let menuBar = MenuBar()
let palette = PaletteModel(
    backend: daemon, apps: InstalledApps(), actions: SystemActions(menuBar: menuBar),
    clipboard: clipboard)
let panel = PalettePanel(model: palette, theme: config.theme)
var aerospace: AeroSpace?
let ringing = RingPanel(theme: config.theme, place: { focusedScreen(aerospace) }) { id, snooze in
    Task {
        do {
            try await daemon.answer(timer: id, snooze: snooze)
        } catch {
            log("cannot answer a timer: \(error)")
        }
    }
}
let statusLine =
    config.statusLine
    ? StatusLine(theme: config.theme) { project, monitor in
        Task {
            do {
                try await daemon.open(project: project, on: monitor)
            } catch {
                log("cannot open a project: \(error)")
            }
        }
    } : nil

let designs = ShownDesigns()
let designWindows = DesignWindows(backend: daemon, designs: designs, theme: config.theme)
let sessionFocus = SessionFocus(backend: daemon)
let reviews = Reviews()
let agentWindows = AgentWindows(
    backend: daemon, theme: config.theme, designs: designs, reviews: reviews
) { project in
    do {
        try await daemon.show(project: project)
    } catch {
        log("cannot open a project: \(error)")
    }
}

let notices = SystemNotices.start(backend: daemon)
notices?.looking = { agentWindows.looking }
notices?.onOpen = { project, agent in
    Task { await agentWindows.open(project: project, agent: agent) }
}
agentWindows.onLook = {
    notices?.look()
    sessionFocus.look(at: agentWindows.talking)
}
agentWindows.onDesign = designWindows.focus

let inbox = InboxModel(backend: daemon, theme: config.theme, reviews: reviews)
let inboxPanel = InboxPanel(model: inbox, theme: config.theme)
inbox.onOpenChange = { open in
    if open, let screen = focusedScreen(aerospace) {
        inboxPanel.show(on: screen)
    } else {
        inboxPanel.orderOut(nil)
    }
}
agentWindows.onNoProject = { inbox.toggle() }
inbox.onOpenProject = { try await daemon.show(project: $0) }
inbox.onOpenSession = { project, agent in
    Task { await agentWindows.open(project: project, agent: agent) }
}

inbox.onOpenChanges = { project, agent in
    Task { await agentWindows.open(project: project, agent: agent, changes: true) }
}

let overlay = Overlay(
    backend: daemon, theme: config.theme, holdDelay: config.overlayHoldDelay,
    place: { focusedScreen(aerospace) })
overlay.onOpenSession = { project, agent in
    Task { await agentWindows.open(project: project, agent: agent) }
}
overlay.onShownChange = { statusLine?.isOverlayUp = $0 }

palette.onOpenChange = { open in
    if open, let screen = focusedScreen(aerospace) {
        panel.show(on: screen)
    } else {
        panel.orderOut(nil)
    }
}
palette.frontWindow = frontWindow
palette.frontSession = { agentWindows.looking }
palette.onOpenSession = { project, agent in
    Task { await agentWindows.open(project: project, agent: agent) }
}
daemon.onConnected = { connected in
    palette.update(connected: connected)
    statusLine?.update(connected: connected)
    agentWindows.update(connected: connected)
    designWindows.update(connected: connected)
    sessionFocus.update(connected: connected)
    inbox.update(connected: connected)
    overlay.update(connected: connected)
    // A daemon that restarts forgets them, and could not be told an answer.
    if !connected { ringing.update([]) }
}
daemon.onParts = { parts in
    if let projects = parts.projects { palette.update(projects: projects) }
    if let agents = parts.agents { palette.update(agents: agents) }
    if let changed = parts.aerospace { aerospace = changed }
    if let timers = parts.timers { palette.update(timers: timers) }
    if let awake = parts.awake { palette.update(awake: awake) }
    if let rung = parts.ringing { ringing.update(rung) }
    statusLine?.update(parts)
    // Before the windows that draw them.
    designs.update(parts)
    reviews.update(parts)
    agentWindows.update(parts)
    designWindows.update(parts)
    sessionFocus.look(at: agentWindows.talking)
    inbox.update(parts)
    notices?.update(parts)
    overlay.update(parts)
    if let project = showAgents {
        showAgents = nil
        agentWindows.toggle(project: project)
    }
}
daemon.onMessages = { agentWindows.receive($0) }
daemon.onAgentWindow = { project, agent in
    Task { await agentWindows.open(project: project, agent: agent) }
}
daemon.connect()
clipboard.start()

for bind in config.binds {
    let toggle: () -> Void =
        switch bind.app {
        case .palette: { palette.toggle() }
        case .clipboard: { palette.toggle(.clipboard) }
        case .inbox: { inbox.toggle() }
        case .conversations: { palette.toggle(.conversations) }
        // Held, not pressed.
        case .overlay: { overlay.press(bind) }
        case .agents:
            { agentWindows.toggle(project: aerospace?.monitors.first(where: \.focused)?.project) }
        }
    let isOverlay = bind.app == .overlay
    let action = isOverlay ? toggle : { overlay.close(); toggle() }
    if Hotkey(bind, released: { if isOverlay { overlay.release() } }, action: action) == nil {
        let keys = (bind.mods + [bind.key]).joined(separator: "+")
        log("cannot use \(keys) for the \(bind.app.rawValue)")
    }
}
menuBar.onChange = { statusLine?.isMenuBarHidden = $0 }
statusLine?.isMenuBarHidden = menuBar.isHidden
if config.hideMenuBar {
    menuBar.hide()
}
// How launchd stops the app.
signal(SIGTERM, SIG_IGN)
let terminated = DispatchSource.makeSignalSource(signal: SIGTERM, queue: .main)
terminated.setEventHandler {
    menuBar.release()
    exit(0)
}
terminated.resume()
if showPalette {
    palette.open()
}
app.run()

func mainMenu() -> NSMenu {
    // The first one is the app's, under its name.
    let strata = NSMenu(title: "Strata")
    strata.addItem(
        withTitle: "Hide Strata", action: #selector(NSApplication.hide), keyEquivalent: "h")

    let edit = NSMenu(title: "Edit")
    edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
    edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
    edit.addItem(withTitle: "Cut", action: #selector(NSText.cut), keyEquivalent: "x")
    edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
    edit.addItem(withTitle: "Paste", action: #selector(NSText.paste), keyEquivalent: "v")
    edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll), keyEquivalent: "a")

    let menu = NSMenu()
    for submenu in [strata, edit, AgentWindows.menu()] {
        let item = NSMenuItem(title: submenu.title, action: nil, keyEquivalent: "")
        item.submenu = submenu
        menu.addItem(item)
    }
    return menu
}
