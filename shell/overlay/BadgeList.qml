pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// Asks the palette for its badges mode (#563): the Apps box's "+N more"
// chip has no palette of its own to open, and the palette is no singleton
// (as BluetoothPairing does for pairing). The palette (Palette.qml,
// `listingBadges`) opens on it, and Esc closes it.
import Quickshell
import QtQuick

Singleton {
    signal wanted

    function show() {
        wanted();
    }
}
