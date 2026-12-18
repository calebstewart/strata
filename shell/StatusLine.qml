// The 3px colour-only status line along the top of one screen.
import Quickshell
import QtQuick

PanelWindow {
    required property ShellScreen modelData

    screen: modelData

    anchors {
        top: true
        left: true
        right: true
    }

    implicitHeight: Theme.statusLineHeight
    exclusiveZone: Theme.statusLineHeight
    color: Theme.surface
}
