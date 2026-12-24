// A button with the keyboard: an accent outline around it. Shared by the
// portal card (AccessCard.qml) and the polkit card (polkit/PolkitCard.qml).
import QtQuick
import ".."

Item {
    property bool on: false
    default property alias inner: holder.data

    implicitWidth: holder.childrenRect.width
    implicitHeight: holder.childrenRect.height

    Item {
        id: holder

        anchors.fill: parent
    }
    Rectangle {
        visible: parent.on
        anchors.fill: parent
        anchors.margins: -2 * Theme.hairline
        radius: Theme.radiusRow + 2 * Theme.hairline
        color: "transparent"
        border.width: 2 * Theme.hairline
        border.color: Theme.accent
    }
}
