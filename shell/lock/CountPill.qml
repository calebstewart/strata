// One footer pill on the lock screen: a coloured dot and `2 agents running`.
// A count and a fixed label, never content (see Counts.qml). Hidden at zero.
import QtQuick

Rectangle {
    id: root

    property int count: 0
    property string label: ""
    property color dot: Theme.accent

    visible: count > 0
    implicitWidth: row.implicitWidth + 2 * Theme.spaceM
    implicitHeight: Theme.spaceXxl
    radius: Theme.radiusPill
    color: Qt.alpha(Theme.surfaceHigh, 0.6)

    Row {
        id: row

        anchors.centerIn: parent
        spacing: Theme.spaceS

        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: Theme.dotSize
            height: Theme.dotSize
            radius: Theme.radiusPill
            color: root.dot
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            text: root.count + " " + root.label
            color: Theme.text2
            font: Theme.hint
        }
    }
}
