// One system-status tile: a big value over a small caption.
import QtQuick
import ".."

Rectangle {
    id: root

    property string value
    property string caption
    property color valueColor: Theme.foreground

    implicitHeight: col.implicitHeight + 2 * Theme.spaceM
    radius: Theme.radiusRow
    color: Theme.surfaceHigh

    Column {
        id: col

        anchors {
            left: parent.left
            right: parent.right
            verticalCenter: parent.verticalCenter
            margins: Theme.spaceM
        }
        spacing: Theme.spaceXs

        Text {
            width: parent.width
            text: root.value
            color: root.valueColor
            font: Theme.withFont(Theme.title, { weight: Font.Normal })
            elide: Text.ElideRight
        }
        Text {
            width: parent.width
            text: root.caption
            color: Theme.text3
            font: Theme.hint
            elide: Text.ElideRight
        }
    }
}
