// The agenda under the overlay's clock (#261): today's and tomorrow's
// events from the `calendar` part, in the room the system tiles leave
// beside it (agenda.js decides the rows). It never makes the shade taller:
// past what fits, its last row says how many more there are. Rows are not
// clickable (#376). The lock screen shows none of it: its own agenda, off
// by default, comes cut down from strata-core (shell/lock/LockAgenda.qml, #377).
import QtQuick
import ".."
import "agenda.js" as Agenda

Item {
    id: root

    // The `calendar` part, or null without strata-core.
    property var part: null
    property date now: new Date()

    readonly property real rowHeight: Math.round(Theme.bodySize * 1.9)
    readonly property int maxRows: Math.max(0, Math.floor(height / rowHeight))
    readonly property var rows: Agenda.rows(part, now.getTime(), maxRows, ms => Qt.formatTime(new Date(ms), Theme.clockFormat))

    Column {
        width: parent.width

        Repeater {
            model: root.rows

            Item {
                id: row

                required property var modelData

                width: parent.width
                height: root.rowHeight

                // Today, Tomorrow.
                Text {
                    visible: row.modelData.kind === "head"
                    anchors.bottom: parent.bottom
                    anchors.bottomMargin: Theme.spaceXs
                    textFormat: Text.PlainText
                    text: row.modelData.label ?? ""
                    color: Theme.text3
                    font: Theme.eyebrow
                }

                // How many more, nothing left today, or what went wrong.
                Text {
                    visible: row.modelData.kind === "note"
                    width: parent.width
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    text: row.modelData.text ?? ""
                    color: Theme.text3
                    font: Theme.hint
                }

                // An event: the ongoing one tinted, with its time left.
                Rectangle {
                    visible: row.modelData.kind === "event"
                    x: -Theme.spaceS
                    width: parent.width + 2 * Theme.spaceS
                    height: parent.height
                    radius: Theme.radiusRow
                    color: row.modelData.now ? Qt.alpha(Theme.accent, 0.14) : "transparent"

                    Text {
                        id: time

                        x: Theme.spaceS
                        width: Theme.bodySize * 3.6
                        anchors.verticalCenter: parent.verticalCenter
                        textFormat: Text.PlainText
                        text: row.modelData.time ?? ""
                        color: row.modelData.now ? Theme.accent : Theme.text2
                        font: Theme.hint
                    }

                    Rectangle {
                        id: dot

                        anchors.left: time.right
                        anchors.leftMargin: Theme.spaceXs
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.dotSize
                        height: width
                        radius: width / 2
                        color: Theme.projectColor(row.modelData.color ?? 0)
                    }

                    Text {
                        anchors.left: dot.right
                        anchors.leftMargin: Theme.spaceS
                        anchors.right: timeLeft.left
                        anchors.rightMargin: timeLeft.text === "" ? 0 : Theme.spaceS
                        anchors.verticalCenter: parent.verticalCenter
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        text: row.modelData.title ?? ""
                        color: Theme.foreground
                        font: Theme.body
                    }

                    Text {
                        id: timeLeft

                        anchors.right: parent.right
                        anchors.rightMargin: Theme.spaceS
                        anchors.verticalCenter: parent.verticalCenter
                        textFormat: Text.PlainText
                        text: row.modelData.left ?? ""
                        color: Theme.accent
                        font: Theme.hint
                    }
                }
            }
        }
    }
}
