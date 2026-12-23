pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// Asks the palette to show a tray item's menu (#343): the overlay's chips
// have no palette of their own to open, and the palette is no singleton.
//
//   TrayMenus.show({ id: ":1.42/StatusNotifierItem", name: "Discord",
//                    stop: { instance: "3792481925", stopping: false } })
//
// `id` is the item's (`""` for an app only in the background, whose menu is
// just Stop); `stop` adds the Background portal's Stop (#297), or is null.
// The palette opens on it (Palette.qml, `trayMenu`), and Esc closes it.
import Quickshell
import QtQuick

Singleton {
    signal menuWanted(var target)

    function show(target) {
        menuWanted(target);
    }
}
