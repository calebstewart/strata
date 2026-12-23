// A button in the agent window: outlined, or filled for the primary answer
// (mauve for Allow; `tone` sets another colour). An outlined one keeps
// grey text unless `tinted`, which writes it in `tone` (a Stop that ends
// something). Clicking never moves
// keyboard focus, so the reply box keeps it.
import QtQuick
import ".."

Rectangle {
    id: button

    property string label
    property bool primary: false
    property bool available: true
    property color tone: Theme.attention
    property bool tinted: false
    signal clicked

    implicitWidth: text.implicitWidth + 2 * Theme.spaceM
    implicitHeight: text.implicitHeight + 2 * Theme.spaceXs + Theme.spaceXs
    radius: Theme.radiusRow
    opacity: available ? 1 : 0.45
    color: primary ? button.tone : area.containsMouse && available ? Theme.surfaceHigh : "transparent"
    border.width: Theme.hairline
    border.color: primary ? button.tone : Theme.surfaceHigh

    Text {
        id: text

        anchors.centerIn: parent
        text: button.label
        textFormat: Text.PlainText
        color: button.primary ? Theme.background : button.tinted ? button.tone : Theme.text2
        font: button.primary ? Theme.withFont(Theme.label, { weight: Font.DemiBold }) : Theme.label
    }

    MouseArea {
        id: area

        anchors.fill: parent
        hoverEnabled: true
        cursorShape: button.available ? Qt.PointingHandCursor : Qt.ArrowCursor
        onClicked: {
            if (button.available)
                button.clicked();
        }
    }
}
