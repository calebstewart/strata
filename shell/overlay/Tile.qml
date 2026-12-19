// One system-status tile: a big value over a small caption.
import QtQuick
import ".."

Rectangle {
    id: root

    property string value
    property string caption
    property color valueColor: Theme.foreground

    implicitHeight: col.implicitHeight + 24 * Theme.scale
    radius: 8 * Theme.scale
    color: Theme.surfaceHigh

    Column {
        id: col

        anchors {
            left: parent.left
            right: parent.right
            verticalCenter: parent.verticalCenter
            margins: 14 * Theme.scale
        }
        spacing: 2 * Theme.scale

        Text {
            width: parent.width
            text: root.value
            color: root.valueColor
            font.pixelSize: 22 * Theme.scale
            elide: Text.ElideRight
        }
        Text {
            width: parent.width
            text: root.caption
            color: Theme.subtle
            font.pixelSize: 12 * Theme.scale
            elide: Text.ElideRight
        }
    }
}
