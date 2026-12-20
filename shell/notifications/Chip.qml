// A small text button in the notification centre's headers: Focus, Clear
// all, an app's Clear. `danger` outlines it in the error colour; `armed`
// (the first of a two-step Clear) fills it. `checked` makes it a toggle:
// filled with the accent while on, outlined while off.
import QtQuick
import ".."

Rectangle {
    id: chip

    property string label
    property bool danger: false
    property bool armed: false
    property bool checked: false
    // What a screen reader says; a toggle names its state and action.
    property string description: label
    // Dimmed, and deaf to clicks.
    property bool active: true
    signal clicked

    readonly property color tone: danger || armed ? Theme.error : (checked ? Theme.accent : Theme.muted)
    readonly property bool hovered: area.containsMouse && active

    Accessible.role: Accessible.Button
    Accessible.name: description
    Accessible.checked: checked

    implicitWidth: text.implicitWidth + 2 * Theme.spaceS
    implicitHeight: text.implicitHeight + Theme.spaceXs
    radius: Theme.radiusChip
    opacity: active ? 1 : 0.45
    color: armed ? Theme.error : (checked ? (hovered ? Theme.hovered(Theme.accent) : Theme.accent) : (hovered ? Theme.surfaceHigh : "transparent"))
    border.width: Theme.hairline
    border.color: tone

    Text {
        id: text

        anchors.centerIn: parent
        text: chip.label
        textFormat: Text.PlainText
        color: chip.armed || chip.checked ? Theme.background : (chip.danger ? Theme.error : Theme.text2)
        font: chip.armed || chip.checked ? Theme.withFont(Theme.label, { weight: Font.DemiBold }) : Theme.label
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
