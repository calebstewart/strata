// strata's Quickshell entry point.
//
// For now this only draws the 3px status line, blank, on every screen. Its
// segments, the Alt overlay and everything else arrive in #4 onwards.
import Quickshell
import QtQuick
import "palette"

ShellRoot {
    // QML singletons are created on first use. Touch StrataState here so the
    // daemon connection and state subscription start with the shell, not
    // whenever some feature first reads it.
    Component.onCompleted: StrataState.connected

    // The palette (#8): one hidden panel, opened over IPC.
    Palette {}

    Variants {
        model: Quickshell.screens

        StatusLine {}
    }
}
