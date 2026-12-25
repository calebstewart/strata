// One process in the system monitor's list: name and arguments, PID, user,
// CPU share with a bar, and resident memory. Other users' processes are
// dimmed (they cannot be killed from here); guarded ones carry a tag.
import QtQuick
import ".."
import "sysmon.js" as Sysmon

Rectangle {
    id: row

    required property var monitor
    required property int index
    // The process this row shows; for a moment none, when the row goes
    // after its process did.
    property var process: null
    readonly property var p: process ?? ({
            pid: "",
            name: "",
            args: "",
            user: "",
            own: false,
            guard: null,
            cpu: null,
            rss: null
        })

    readonly property bool selected: monitor.current === index
    readonly property color ink: p.own ? Theme.foreground : Theme.text3
    readonly property string tag: Sysmon.tag(p.guard)

    // The column widths, as ProcessHeader has them.
    readonly property real pidWidth: 3 * Theme.spaceXl
    readonly property real userWidth: 4 * Theme.spaceXl
    readonly property real cpuWidth: 7 * Theme.spaceL
    readonly property real memWidth: 11 * Theme.spaceS

    height: Theme.rowHeight - Theme.spaceS
    radius: Theme.radiusRow
    color: selected ? Qt.alpha(Theme.accent, 0.14) : "transparent"

    MouseArea {
        anchors.fill: parent
        onClicked: row.monitor.select(row.index)
    }

    Rectangle {
        visible: row.selected
        width: 2 * Theme.hairline
        height: parent.height - Theme.spaceS
        anchors.verticalCenter: parent.verticalCenter
        radius: Theme.hairline
        color: Theme.accent
    }

    Row {
        x: Theme.spaceS
        width: row.width - row.pidWidth - row.userWidth - row.cpuWidth - row.memWidth - Theme.spaceM
        anchors.verticalCenter: parent.verticalCenter
        spacing: Theme.spaceS
        clip: true

        Text {
            id: name

            anchors.verticalCenter: parent.verticalCenter
            textFormat: Text.PlainText
            text: row.p.name
            color: row.ink
            font: Theme.label
        }

        Rectangle {
            visible: row.tag !== ""
            anchors.verticalCenter: parent.verticalCenter
            width: tagText.implicitWidth + 2 * Theme.spaceXs
            height: tagText.implicitHeight + 2
            radius: Theme.radiusChip
            color: "transparent"
            border.width: Theme.hairline
            border.color: Qt.alpha(Theme.warn, 0.45)

            Text {
                id: tagText

                anchors.centerIn: parent
                textFormat: Text.PlainText
                text: row.tag
                color: Theme.warn
                font: Theme.hint
            }
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            width: Math.max(0, parent.width - name.width - (row.tag !== "" ? tagText.implicitWidth + 3 * Theme.spaceS : Theme.spaceS))
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: row.p.args
            color: Theme.text3
            font: Theme.hint
        }
    }

    Text {
        x: row.width - row.memWidth - row.cpuWidth - row.userWidth - row.pidWidth
        width: row.pidWidth - Theme.spaceM
        anchors.verticalCenter: parent.verticalCenter
        horizontalAlignment: Text.AlignRight
        textFormat: Text.PlainText
        text: row.p.pid
        color: row.p.own ? Theme.text2 : Theme.text3
        font: Theme.hint
    }

    Text {
        x: row.width - row.memWidth - row.cpuWidth - row.userWidth
        width: row.userWidth - Theme.spaceS
        anchors.verticalCenter: parent.verticalCenter
        elide: Text.ElideRight
        textFormat: Text.PlainText
        text: row.p.user
        color: row.ink
        font: Theme.label
    }

    Row {
        x: row.width - row.memWidth - row.cpuWidth
        width: row.cpuWidth - Theme.spaceS
        anchors.verticalCenter: parent.verticalCenter
        layoutDirection: Qt.RightToLeft
        spacing: Theme.spaceS

        Text {
            textFormat: Text.PlainText
            text: Sysmon.percent(row.p.cpu)
            color: row.ink
            font: Theme.hint
        }

        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: Theme.spaceXxl + Theme.spaceL
            height: Theme.trackHeight
            radius: Theme.trackHeight / 2
            color: Qt.alpha(Theme.background, 0.8)

            Rectangle {
                // A process's share of the whole machine is small beside
                // the total; the bar reads against one core's worth, cut
                // at full.
                width: parent.width * Math.min(1, (row.p.cpu ?? 0) * (row.monitor.sample?.cpu?.cores?.length ?? 1))
                height: parent.height
                radius: Theme.trackHeight / 2
                color: Theme.accent
            }
        }
    }

    Text {
        x: row.width - row.memWidth
        width: row.memWidth - Theme.spaceS
        anchors.verticalCenter: parent.verticalCenter
        horizontalAlignment: Text.AlignRight
        textFormat: Text.PlainText
        text: Sysmon.bytes(row.p.rss)
        color: row.ink
        font: Theme.hint
    }
}
