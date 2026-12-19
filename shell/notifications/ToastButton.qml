// An action button on a toast.
import QtQuick
import ".."

Rectangle {
    id: button

    property string label
    // The answer the toast leads with (Allow): filled in the attention colour.
    property bool primary: false
    signal clicked

    implicitWidth: text.implicitWidth + 2 * Theme.spaceS
    implicitHeight: text.implicitHeight + 2 * Theme.spaceXs
    radius: Theme.radiusChip
    color: primary ? (area.containsMouse ? Qt.lighter(Theme.attention, 1.1) : Theme.attention) : (area.containsMouse ? Theme.surfaceHigh : Theme.background)
    border.width: Theme.hairline
    border.color: primary ? Theme.attention : Theme.surfaceHigh

    Text {
        id: text

        anchors.centerIn: parent
        text: button.label
        textFormat: Text.PlainText
        color: button.primary ? Theme.background : Theme.foreground
        font: Theme.label
    }

    MouseArea {
        id: area

        anchors.fill: parent
        hoverEnabled: true
        onClicked: button.clicked()
    }
}
