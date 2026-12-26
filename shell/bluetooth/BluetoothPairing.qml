pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// Asks the palette for its "Pair a Bluetooth device…" mode (#438): the
// overlay's Bluetooth list has no palette of its own to open, and the
// palette is no singleton (as TrayMenus does for tray menus). The palette
// opens on it, and Esc closes it.
import Quickshell
import QtQuick

Singleton {
    signal wanted

    function show() {
        wanted();
    }
}
