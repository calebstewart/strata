// The process list's column heads, and the columns' widths, which the rows
// (ProcessRow) share.
import QtQuick
import ".."

Item {
    id: head

    readonly property real pidWidth: 3 * Theme.spaceXl
    readonly property real userWidth: 4 * Theme.spaceXl
    readonly property real cpuWidth: 7 * Theme.spaceL
    readonly property real memWidth: 11 * Theme.spaceS

    height: Theme.rowHeight - Theme.spaceM

    component Head: Text {
        anchors.verticalCenter: parent.verticalCenter
        textFormat: Text.PlainText
        color: Theme.text3
        font: Theme.eyebrow
    }

    Head {
        x: Theme.spaceS
        text: "Name"
    }
    Head {
        x: head.width - head.memWidth - head.cpuWidth - head.userWidth - head.pidWidth
        width: head.pidWidth - Theme.spaceM
        horizontalAlignment: Text.AlignRight
        text: "PID"
    }
    Head {
        x: head.width - head.memWidth - head.cpuWidth - head.userWidth
        text: "User"
    }
    Head {
        x: head.width - head.memWidth - head.cpuWidth
        width: head.cpuWidth - Theme.spaceS
        horizontalAlignment: Text.AlignRight
        text: "CPU"
    }
    Head {
        x: head.width - head.memWidth
        width: head.memWidth - Theme.spaceS
        horizontalAlignment: Text.AlignRight
        text: "Memory"
    }
}
