// strata's Quickshell entry point.
//
// For now this only draws the 3px status line, blank, on every screen. Its
// segments, the Alt overlay and everything else arrive in #4 onwards.
import Quickshell
import QtQuick

ShellRoot {
    Variants {
        model: Quickshell.screens

        StatusLine {}
    }
}
