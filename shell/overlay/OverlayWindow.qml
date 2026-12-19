// The overlay on one screen: a full-screen layer surface that never takes
// keyboard focus, so Alt chords keep reaching the focused window.
import Quickshell
import Quickshell.Wayland
import QtQuick
import ".."

PanelWindow {
    id: root

    required property ShellScreen modelData
    required property var host

    screen: modelData
    visible: host.shown || fade.opacity > 0

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    // Overlay sits above fullscreen windows; Ignore so no space is reserved.
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
    WlrLayershell.namespace: "strata-overlay"
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"

    Rectangle {
        id: fade

        anchors.fill: parent
        color: Qt.alpha(Theme.background, 0.82)
        opacity: root.host.shown ? 1 : 0

        Behavior on opacity {
            NumberAnimation {
                duration: 120
            }
        }

        Flickable {
            id: scroll

            anchors {
                fill: parent
                leftMargin: parent.width * 0.07
                rightMargin: parent.width * 0.07
                topMargin: parent.height * 0.07
                bottomMargin: parent.height * 0.05
            }
            contentHeight: content.implicitHeight
            interactive: contentHeight > height
            clip: true

            Column {
                id: content

                width: scroll.width
                spacing: 28 * Theme.scale

                Row {
                    id: top

                    width: parent.width
                    spacing: 32 * Theme.scale

                    // Left: clock, date, projects.
                    Column {
                        width: (top.width - top.spacing) * 0.52
                        spacing: 6 * Theme.scale

                        Text {
                            color: Theme.foreground
                            font.pixelSize: 84 * Theme.scale
                            font.weight: Font.Light
                            text: Qt.formatTime(root.host.now, "hh:mm")
                        }
                        Text {
                            color: Theme.subtle
                            font.pixelSize: 17 * Theme.scale
                            text: Qt.formatDate(root.host.now, "dddd, d MMMM")
                        }
                        Item {
                            width: 1
                            height: 24 * Theme.scale
                        }
                        ProjectList {
                            width: parent.width
                        }
                    }

                    // Right: system tiles.
                    Grid {
                        id: tiles

                        readonly property real tileWidth: (width - columnSpacing) / 2

                        width: (top.width - top.spacing) * 0.48
                        columns: 2
                        columnSpacing: 10 * Theme.scale
                        rowSpacing: 10 * Theme.scale

                        Tile {
                            width: tiles.tileWidth
                            value: root.host.system.hasBattery ? root.host.system.batteryPercent + "%" : "AC"
                            caption: root.host.system.batteryDetail
                            valueColor: root.host.system.batteryPercent >= 0 && root.host.system.batteryPercent < 15 && !root.host.system.charging ? Theme.error : Theme.foreground
                        }
                        Tile {
                            width: tiles.tileWidth
                            value: root.host.system.networkName
                            caption: root.host.system.networkDetail
                        }
                        Tile {
                            width: tiles.tileWidth
                            value: root.host.system.hasVolume ? (root.host.system.muted ? "muted" : root.host.system.volumePercent + "%") : "--"
                            caption: root.host.system.volumeDetail
                        }
                        Tile {
                            width: tiles.tileWidth
                            value: root.host.system.brightnessPercent >= 0 ? root.host.system.brightnessPercent + "%" : "--"
                            caption: "brightness"
                        }
                    }
                }

                AgentsSection {
                    width: content.width
                }

                NotificationsSection {
                    width: content.width
                    unreadIds: root.host.unreadIds
                }
            }
        }
    }
}
