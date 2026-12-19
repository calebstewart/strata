pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// The screen that has focus: the one holding Hyprland's focused monitor. For
// surfaces that appear on demand (the palette, and later the overlay) and
// belong where the user is looking, not on the first screen.
//
// Read `screen` when the surface opens, not as a live binding: a surface that
// changes screen while it is up is recreated, and an open palette would lose
// keyboard focus.
import Quickshell
import Quickshell.Hyprland

Singleton {
    readonly property var screen: {
        const name = Hyprland.focusedMonitor?.name;
        return Quickshell.screens.find(s => s.name === name) ?? Quickshell.screens[0] ?? null;
    }
}
