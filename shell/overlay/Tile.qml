// One read-only status tile on the shade: a value over a small caption.
import QtQuick
import ".."

Rectangle {
    id: root

    property string value
    property string caption
    property color valueColor: Theme.foreground

    implicitHeight: col.implicitHeight + 2 * Theme.spaceM
    radius: Theme.radiusRow
    color: Qt.alpha(Theme.surfaceHigh, 0.6)

    Column {
        id: col

        anchors {
            left: parent.left
            right: parent.right
            verticalCenter: parent.verticalCenter
            leftMargin: Theme.spaceM
            rightMargin: Theme.spaceM
        }
        spacing: Theme.spaceXs

        Text {
            width: parent.width
            textFormat: Text.PlainText
            text: root.value
            color: root.valueColor
            font: Theme.withFont(Theme.title, { weight: Font.Medium })
            elide: Text.ElideRight
        }
        Text {
            width: parent.width
            textFormat: Text.PlainText
            text: root.caption
            color: Theme.text3
            font: Theme.withFont(Theme.label, { weight: Font.Normal })
            elide: Text.ElideRight
        }
    }
}
