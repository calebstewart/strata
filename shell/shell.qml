// strata's Quickshell entry point: the 3px status line on every screen,
// the hold-Alt overlay, the palette and notification toasts.
import Quickshell
import QtQuick
import "palette"
import "overlay"
import "notifications"

ShellRoot {
    // QML singletons are created on first use. Touch StrataState here so the
    // daemon connection and state subscription start with the shell, not
    // whenever some feature first reads it.
    Component.onCompleted: StrataState.connected

    // The palette (#8): one hidden panel, opened over IPC.
    Palette {}

    Variants {
        model: Quickshell.screens

        StatusLine {
            overlayOpen: overlay.shown
        }
    }

    // The Alt overlay. The status lines hide their hover peek while it is up.
    Overlay {
        id: overlay
    }
    Toasts {}
}
