import AppKit
import StrataKit

// Strata.app: strata's surfaces on macOS. It draws the daemon's state and
// keeps none, so it can restart at any time. So far, the palette (#601).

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
let palette = PaletteModel(
    backend: daemon, apps: InstalledApps(), actions: SystemActions())
let panel = PalettePanel(model: palette, theme: config.theme)
var aerospace: AeroSpace?

palette.onOpenChange = { open in
    if open, let screen = focusedScreen(aerospace) {
        panel.show(on: screen)
    } else {
        panel.orderOut(nil)
    }
}
palette.frontWindow = frontWindow
daemon.onConnected = { palette.update(connected: $0) }
daemon.onParts = { parts in
    if let projects = parts.projects { palette.update(projects: projects) }
    if let changed = parts.aerospace { aerospace = changed }
}
daemon.connect()

for bind in config.binds {
    let toggle: () -> Void =
        switch bind.app {
        case .palette: { palette.toggle() }
        }
    if Hotkey(bind, action: toggle) == nil {
        let keys = (bind.mods + [bind.key]).joined(separator: "+")
        log("cannot use \(keys) for the \(bind.app.rawValue)")
    }
}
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
