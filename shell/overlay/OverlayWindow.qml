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
    // 0 hidden .. 1 shown. The shade drops down as it opens and slides back up as
    // it closes, so the surface is hidden only once it has reached 0.
    property real reveal: host.shown ? 1 : 0

    Behavior on reveal {
        NumberAnimation {
            duration: Theme.motionSlow
            easing.type: Theme.motionEasing
        }
    }

    visible: host.shown || reveal > 0
    // Click-through while sliding up, so the windows underneath get their
    // clicks back as soon as it starts closing.
    mask: host.shown ? null : closedMask

    Region {
        id: closedMask
    }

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
        opacity: root.reveal
        transform: Translate {
            y: -(1 - root.reveal) * Theme.spaceXxl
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
                spacing: Theme.spaceXl

                Row {
                    id: top

                    width: parent.width
                    spacing: Theme.spaceXxl

                    // Left: clock, date, projects.
                    Column {
                        width: (top.width - top.spacing) * 0.52
                        spacing: Theme.spaceS

                        Text {
                            color: Theme.foreground
                            font: Theme.display
                            text: Qt.formatTime(root.host.now, Theme.clockFormat)
                        }
                        Text {
                            color: Theme.text2
                            font: Theme.withFont(Theme.title, { weight: Font.Normal })
                            text: Qt.formatDate(root.host.now, Theme.dateFormat)
                        }
                        Item {
                            width: 1
                            height: Theme.spaceXl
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
                        columnSpacing: Theme.spaceM
                        rowSpacing: Theme.spaceM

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
