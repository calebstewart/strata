import AppKit
import StrataKit

// Strata.app: strata's surfaces on macOS. It draws the daemon's state and
// keeps none but the clipboard's history, so it can restart at any time. So
// far, the palette, the timers' cards and the status line (#601).

var config = Config()
var showPalette = false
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
    default:
        fail("usage: Strata [--config FILE] [--palette]")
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
app.mainMenu = editMenu()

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

palette.onOpenChange = { open in
    if open, let screen = focusedScreen(aerospace) {
        panel.show(on: screen)
    } else {
        panel.orderOut(nil)
    }
}
palette.frontWindow = frontWindow
daemon.onConnected = { connected in
    palette.update(connected: connected)
    statusLine?.update(connected: connected)
    // A daemon that restarts forgets them, and could not be told an answer.
    if !connected { ringing.update([]) }
}
daemon.onParts = { parts in
    if let projects = parts.projects { palette.update(projects: projects) }
    if let changed = parts.aerospace { aerospace = changed }
    if let timers = parts.timers { palette.update(timers: timers) }
    if let awake = parts.awake { palette.update(awake: awake) }
    if let rung = parts.ringing { ringing.update(rung) }
    statusLine?.update(parts)
}
daemon.connect()
clipboard.start()

for bind in config.binds {
    let toggle: () -> Void =
        switch bind.app {
        case .palette: { palette.toggle() }
        case .clipboard: { palette.toggle(.clipboard) }
        }
    if Hotkey(bind, action: toggle) == nil {
        let keys = (bind.mods + [bind.key]).joined(separator: "+")
        log("cannot use \(keys) for the \(bind.app.rawValue)")
    }
}
menuBar.onChange = { statusLine?.takesClicks = $0 }
statusLine?.takesClicks = menuBar.isHidden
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

func editMenu() -> NSMenu {
    let edit = NSMenu(title: "Edit")
    edit.addItem(withTitle: "Undo", action: Selector(("undo:")), keyEquivalent: "z")
    edit.addItem(withTitle: "Redo", action: Selector(("redo:")), keyEquivalent: "Z")
    edit.addItem(withTitle: "Cut", action: #selector(NSText.cut), keyEquivalent: "x")
    edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
    edit.addItem(withTitle: "Paste", action: #selector(NSText.paste), keyEquivalent: "v")
    edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll), keyEquivalent: "a")
    let item = NSMenuItem()
    item.submenu = edit
    let menu = NSMenu()
    menu.addItem(item)
    return menu
}
