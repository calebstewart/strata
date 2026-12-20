// A small text button in the notification centre's headers: Focus, Clear
// all, an app's Clear. `danger` outlines it in the error colour; `armed`
// (the first of a two-step Clear) fills it.
import QtQuick
import ".."

Rectangle {
    id: chip

    property string label
    property bool danger: false
    property bool armed: false
    // Dimmed, and deaf to clicks.
    property bool active: true
    signal clicked

    readonly property color tone: danger || armed ? Theme.error : Theme.muted

    implicitWidth: text.implicitWidth + 2 * Theme.spaceS
    implicitHeight: text.implicitHeight + Theme.spaceXs
    radius: Theme.radiusChip
    opacity: active ? 1 : 0.45
    color: armed ? Theme.error : (area.containsMouse && active ? Theme.surfaceHigh : "transparent")
    border.width: Theme.hairline
    border.color: tone

    Text {
        id: text

        anchors.centerIn: parent
        text: chip.label
        textFormat: Text.PlainText
        color: chip.armed ? Theme.background : (chip.danger ? Theme.error : Theme.text2)
        font: chip.armed ? Theme.withFont(Theme.label, { weight: Font.DemiBold }) : Theme.label
    }

    MouseArea {
        id: area

        anchors.fill: parent
        hoverEnabled: true
        enabled: chip.active
        cursorShape: Qt.PointingHandCursor
        onClicked: chip.clicked()
    }
}
