// A follow-up an approved plan asks for after implementing (a pull
// request, code review), on the plan's card (RequestCard): on, or crossed
// out when turned off for this approve. A click asks to flip it
// (`clicked`); the window keeps the state.
import QtQuick
import ".."

Rectangle {
    id: chip

    property string label: ""
    property bool on: false

    signal clicked

    implicitWidth: chipText.implicitWidth + 2 * Theme.spaceS
    implicitHeight: chipText.implicitHeight + Theme.spaceXs
    radius: height / 2
    color: "transparent"
    border.width: Theme.hairline
    border.color: chipArea.containsMouse ? Theme.text2 : Theme.surfaceHigh

    Text {
        id: chipText

        anchors.centerIn: parent
        textFormat: Text.PlainText
        text: chip.label
        font: Theme.withFont(Theme.hint, {
            strikeout: !chip.on
        })
        color: chip.on ? Theme.foreground : Theme.text3
    }

    MouseArea {
        id: chipArea

        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: chip.clicked()
    }
}
