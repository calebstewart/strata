// The lock screen's agenda (#377): up to three rows at the top right,
// right-aligned against the clock on the left. Loaded by LockSurface only
// with LockConfig.agenda on and outside safe mode; the data is Agenda.qml's.
// Each row reads, from the right edge: the time, the calendar's colour, and
// the title (or `busy · Work`). The event under way is tinted and says how
// long it has left, as in the shade. Nothing at all shows with no events.
import QtQuick
import "lockagenda.js" as AgendaRows

Column {
    id: root

    // From LockSurface: its minute clock, so ended events drop and the time
    // left counts down between polls.
    property date now: new Date()
    // From LockSurface: how many resumes shell.qml has seen. A new one
    // makes Agenda drop what it had and ask again.
    property int wakes: 0

    onWakesChanged: Agenda.resumed(wakes)

    readonly property real rowHeight: Math.round(Theme.bodySize * 1.9)
    readonly property var rows: AgendaRows.rows(Agenda.events, now.getTime(), LockConfig.agenda, ms => Qt.formatTime(new Date(ms), Theme.clockFormat))

    Component.onCompleted: Agenda.surfaces += 1
    Component.onDestruction: Agenda.surfaces -= 1

    Repeater {
        model: root.rows

        Item {
            id: row

            required property var modelData

            width: root.width
            height: root.rowHeight

            // Tomorrow.
            Text {
                visible: row.modelData.kind === "head"
                anchors.right: parent.right
                anchors.bottom: parent.bottom
                anchors.bottomMargin: Theme.spaceXs
                textFormat: Text.PlainText
                text: row.modelData.label ?? ""
                color: Theme.text3
                font: Theme.eyebrow
            }

            Rectangle {
                visible: row.modelData.kind === "event"
                x: -Theme.spaceS
                width: parent.width + 2 * Theme.spaceS
                height: parent.height
                radius: Theme.radiusRow
                color: row.modelData.now ? Qt.alpha(Theme.accent, 0.14) : "transparent"

                Text {
                    id: time

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: row.modelData.time ?? ""
                    color: row.modelData.now ? Theme.accent : Theme.text2
                    font: Theme.hint
                }

                Rectangle {
                    id: dot

                    anchors.right: time.left
                    anchors.rightMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.dotSize
                    height: Theme.dotSize
                    radius: Theme.radiusPill
                    color: Theme.projectColor(row.modelData.color ?? 0)
                }

                Text {
                    id: label

                    readonly property real room: dot.x - Theme.spaceS - (left.text.length > 0 ? left.implicitWidth + Theme.spaceS : 0) - Theme.spaceS

                    anchors.right: dot.left
                    anchors.rightMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.max(0, Math.min(implicitWidth, room))
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    horizontalAlignment: Text.AlignRight
                    text: row.modelData.text ?? ""
                    color: LockConfig.agenda === "titles" ? Theme.foreground : Theme.text2
                    font: Theme.body
                }

                Text {
                    id: left

                    anchors.right: label.left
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
