// The system monitor's view tabs, in its header: Live and About, each with
// the digit that picks it, and Ctrl+Tab, which cycles them. A click
// switches too (monitor.setView).
import QtQuick
import ".."

Row {
    id: tabs

    required property var monitor

    spacing: Theme.spaceXs

    Repeater {
        model: [
            {
                id: "live",
                key: "1",
                label: "Live"
            },
            {
                id: "about",
                key: "2",
                label: "About"
            }
        ]

        delegate: Rectangle {
            required property var modelData
            readonly property bool on: tabs.monitor.view === modelData.id

            objectName: "tab-" + modelData.id
            anchors.verticalCenter: parent.verticalCenter
            width: tabRow.implicitWidth + 2 * Theme.spaceS
            height: tabRow.implicitHeight + Theme.spaceXs
            radius: Theme.radiusChip
            color: on ? Qt.alpha(Theme.accent, 0.18) : Theme.surfaceHigh

            Row {
                id: tabRow

                anchors.centerIn: parent
                spacing: Theme.spaceXs

                Text {
                    anchors.baseline: tabLabel.baseline
                    textFormat: Text.PlainText
                    text: parent.parent.modelData.key
                    color: parent.parent.on ? Theme.accent : Theme.text3
                    opacity: parent.parent.on ? 0.7 : 1
                    font: Theme.hint
                }

                Text {
                    id: tabLabel

                    textFormat: Text.PlainText
                    text: parent.parent.modelData.label
                    color: parent.parent.on ? Theme.accent : Theme.text2
                    font: Theme.label
                }
            }

            MouseArea {
                anchors.fill: parent
                onClicked: tabs.monitor.setView(parent.modelData.id)
            }
        }
    }

    Text {
        anchors.verticalCenter: parent.verticalCenter
        leftPadding: Theme.spaceXs
        textFormat: Text.PlainText
        text: "Ctrl+Tab"
        color: Theme.text3
        font: Theme.hint
    }
}
