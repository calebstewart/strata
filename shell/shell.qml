// strata's Quickshell entry point: the 3px status line on every screen and
// the hold-Alt overlay.
import Quickshell
import QtQuick
import "overlay"

ShellRoot {
    // QML singletons are created on first use. Touch StrataState here so the
    // daemon connection and state subscription start with the shell, not
    // whenever some feature first reads it.
    Component.onCompleted: StrataState.connected

    Variants {
        model: Quickshell.screens

        StatusLine {}
    }

    Overlay {}
}
