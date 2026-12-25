// The desktop's system card (#403): the CPU over the last minute and the
// memory in use, from strata-core's sampler (`sysmon.watch`, as the system
// monitor reads it, through DesktopWindow's SysmonWatch). It is sampled only
// while it exists: the desktop unloads it whenever a window, a special
// workspace or the lock screen covers it.
import QtQuick
import ".."
import "../sysmon"
import "../sysmon/sysmon.js" as Sysmon

DesktopCard {
    id: card

    // DesktopWindow's SysmonWatch, or null.
    property var source: null

    readonly property var hist: source?.hist ?? ({
            total: []
        })
    readonly property var cpu: source?.cpu ?? null
    readonly property var memory: source?.memory ?? null

    contentHeight: column.implicitHeight

    // Counted in and out, so the watch runs only while a card shows it.
    Component.onCompleted: if (source)
        source.users += 1
    Component.onDestruction: if (source)
        source.users -= 1

    Column {
        id: column

        width: parent.width
        spacing: Theme.spaceS

        Text {
            textFormat: Text.PlainText
            color: Theme.text3
            font: Theme.eyebrow
            text: "System"
        }

        Item {
            width: parent.width
            height: cpuLabel.implicitHeight

            Text {
                id: cpuLabel

                textFormat: Text.PlainText
                color: Theme.text2
                font: Theme.hint
                text: "CPU " + Sysmon.percent(card.cpu?.total)
            }
        }

        Spark {
            width: parent.width
            height: Theme.controlHeight
            values: card.hist.total
            color: Theme.accent
        }

        Text {
            textFormat: Text.PlainText
            color: Theme.text2
            font: Theme.hint
            text: "Memory " + (card.memory ? Sysmon.gib(card.memory.used) + " / " + Sysmon.gib(card.memory.total) + " GiB" : "--")
        }

        Rectangle {
            width: parent.width
            height: Theme.trackHeight
            radius: height / 2
            color: Theme.surfaceHigh

            Rectangle {
                width: card.memory?.total > 0 ? parent.width * Math.min(1, card.memory.used / card.memory.total) : 0
                height: parent.height
                radius: parent.radius
                color: Theme.accent
            }
        }
    }
}
