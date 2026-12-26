// The system monitor's About view: what this machine is, in the manner of
// fastfetch. strata's mark and the palette's accents on the left, the
// facts strata-core read once (`sysmon.about`, monitor.about) in two
// columns of label/value lines, and the view's keys at the bottom. Lines
// with no value are left out (sysmon.js, aboutGroups). Everything read
// off the machine is plain text.
import QtQuick
import ".."
import "../inbox"
import "sysmon.js" as Sysmon

Item {
    id: view

    required property var monitor
    // The horizontal padding, the panel's.
    property real pad: Theme.spaceL

    readonly property var groups: Sysmon.aboutGroups(monitor.about, {
        sans: Theme.sans,
        mono: Theme.mono
    })
    // Software and Displays on the left, Hardware and Storage on the right.
    readonly property var leftGroups: groups.filter(g => g.id === "software" || g.id === "displays")
    readonly property var rightGroups: groups.filter(g => g.id !== "software" && g.id !== "displays")

    readonly property real labelWidth: 3 * Theme.spaceXxl

    // One group: its eyebrow, then its lines.
    component Group: Column {
        id: group

        required property var modelData

        width: parent.width
        spacing: Theme.spaceXs
        bottomPadding: Theme.spaceM

        Text {
            textFormat: Text.PlainText
            text: group.modelData.title
            color: Theme.text3
            font: Theme.eyebrow
        }

        Repeater {
            model: group.modelData.lines

            delegate: Column {
                id: fact

                required property var modelData

                width: group.width
                spacing: Theme.spaceXs

                Row {
                    width: parent.width
                    spacing: Theme.spaceM

                    Text {
                        width: view.labelWidth
                        anchors.baseline: value.baseline
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: fact.modelData.label
                        color: Theme.accent
                        font: Theme.hint
                    }

                    Text {
                        id: value

                        width: Math.min(implicitWidth, fact.width - view.labelWidth - Theme.spaceM)
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: fact.modelData.value
                        color: Theme.foreground
                        font: Theme.body
                    }

                    Text {
                        anchors.baseline: value.baseline
                        width: Math.max(0, fact.width - view.labelWidth - value.width - 2 * Theme.spaceM)
                        visible: text !== ""
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: fact.modelData.detail
                        color: Theme.text2
                        font: Theme.label
                    }
                }

                // A disk's use, under its value.
                Rectangle {
                    visible: fact.modelData.bar >= 0
                    x: view.labelWidth + Theme.spaceM
                    width: fact.width - x
                    height: Theme.trackHeight
                    radius: Theme.radiusChip
                    clip: true
                    color: Qt.alpha(Theme.background, 0.7)

                    Rectangle {
                        width: Math.max(0, fact.modelData.bar) * parent.width
                        height: parent.height
                        color: Theme.accent
                    }
                }
            }
        }
    }

    Item {
        id: body

        anchors.left: parent.left
        anchors.right: parent.right
        anchors.top: parent.top
        anchors.bottom: rule.top
        clip: true

        Column {
            id: markColumn

            x: view.pad
            y: Theme.spaceL
            width: Theme.tileHeight + Theme.spaceXl
            spacing: Theme.spaceL

            StrataMark {
                anchors.horizontalCenter: parent.horizontalCenter
                width: Theme.tileHeight
                height: width
            }

            // The palette's eight accents (base08..base0F), as fastfetch
            // shows the terminal's colours.
            Grid {
                anchors.horizontalCenter: parent.horizontalCenter
                columns: 4
                spacing: Theme.spaceXs

                Repeater {
                    model: [Theme.error, Theme.syntaxConstant, Theme.warn, Theme.ok, Theme.notify, Theme.accent, Theme.attention, Theme.projectColor(3)]

                    delegate: Rectangle {
                        required property color modelData

                        width: Theme.iconSize
                        height: width
                        radius: Theme.radiusChip
                        color: modelData
                    }
                }
            }
        }

        Text {
            anchors.centerIn: columns
            visible: view.monitor.about === null
            textFormat: Text.PlainText
            text: view.monitor.aboutError !== "" ? "Could not read this machine: " + view.monitor.aboutError : "Reading…"
            color: view.monitor.aboutError !== "" ? Theme.error : Theme.text3
            font: Theme.body
        }

        Row {
            id: columns

            anchors.left: markColumn.right
            anchors.leftMargin: Theme.spaceXl
            anchors.right: parent.right
            anchors.rightMargin: view.pad
            y: Theme.spaceL
            height: parent.height - y
            spacing: Theme.spaceXl

            Column {
                width: (columns.width - columns.spacing) / 2

                Repeater {
                    model: view.leftGroups
                    delegate: Group {}
                }
            }

            Column {
                width: (columns.width - columns.spacing) / 2

                Repeater {
                    model: view.rightGroups
                    delegate: Group {}
                }
            }
        }
    }

    Rectangle {
        id: rule

        anchors.bottom: hints.top
        width: parent.width
        height: Theme.hairline
        color: Theme.surfaceHigh
    }

    Item {
        id: hints

        anchors.bottom: parent.bottom
        width: parent.width
        height: Theme.rowHeight

        Row {
            anchors.left: parent.left
            anchors.leftMargin: view.pad
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.spaceL

            KeyHint {
                key: "1 2"
                label: "switch view"
            }
            KeyHint {
                key: "Esc"
                label: "close"
            }
        }
    }
}
