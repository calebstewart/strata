// "Copy" chip: puts `payload` on the clipboard when clicked, then says
// "Copied" for a moment. The clipboard is written only here and by Ctrl+C
// on a selection, never by selecting alone. Clicking never moves keyboard
// focus.
import QtQuick
import ".."

Rectangle {
    id: button

    property string payload
    property string label: "Copy"
    property bool done: false
    // Just the icon, for a corner.
    property bool compact: false

    // Qt's TextEdit is the clipboard writer available to plain QML.
    function copy() {
        sink.text = payload;
        sink.selectAll();
        sink.copy();
        sink.text = "";
        done = true;
        reset.restart();
    }

    implicitWidth: text.implicitWidth + 2 * Theme.spaceS
    implicitHeight: text.implicitHeight + Theme.spaceXs
    radius: Theme.radiusRow
    color: area.containsMouse ? Theme.surfaceHigh : Theme.background
    border.width: Theme.hairline
    border.color: Theme.surfaceHigh

    Text {
        id: text

        anchors.centerIn: parent
        textFormat: Text.PlainText
        text: button.compact ? (button.done ? "✓" : "⧉") : button.done ? "✓ Copied" : "⧉ " + button.label
        color: button.done ? Theme.ok : Theme.text3
        font: Theme.hint
    }

    TextEdit {
        id: sink

        visible: false
        textFormat: TextEdit.PlainText
    }

    Timer {
        id: reset

        interval: 1500
        onTriggered: button.done = false
    }

    MouseArea {
        id: area

        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: button.copy()
    }
}
