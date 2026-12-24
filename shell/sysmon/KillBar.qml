// The system monitor's kill confirmation, in place of the key hints: what
// will be sent to which process, and the key that sends it. Enter for an
// ordinary process; Shift+Enter, in red, for a guarded one, so habit
// cannot fall through.
import QtQuick
import ".."
import "../inbox"

Rectangle {
    id: bar

    required property var monitor
    readonly property var c: monitor.confirm

    height: Math.max(Theme.controlHeight, text.implicitHeight + 2 * Theme.spaceS)
    color: c?.guarded ? Qt.alpha(Theme.error, 0.12) : Qt.alpha(Theme.surfaceHigh, 0.6)
    radius: Theme.radiusRow

    Column {
        id: text

        anchors.left: parent.left
        anchors.leftMargin: Theme.spaceL
        anchors.right: keys.left
        anchors.rightMargin: Theme.spaceM
        anchors.verticalCenter: parent.verticalCenter
        spacing: Theme.spaceXs / 2

        Text {
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: (bar.c?.title ?? "") + (bar.c?.warning ? " " + bar.c.warning : "")
            color: bar.c?.guarded ? Theme.error : Theme.foreground
            font: Theme.withFont(Theme.label, { weight: Font.Medium })
        }

        Text {
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: bar.c?.detail ?? ""
            color: Theme.text2
            font: Theme.hint
        }
    }

    Row {
        id: keys

        anchors.right: parent.right
        anchors.rightMargin: Theme.spaceL
        anchors.verticalCenter: parent.verticalCenter
        spacing: Theme.spaceL

        KeyHint {
            key: "Esc"
            label: "cancel"
        }

        KeyHint {
            key: bar.c?.guarded ? "Shift+Enter" : "Enter"
            label: (bar.c?.action ?? "").toLowerCase()
        }
    }
}
