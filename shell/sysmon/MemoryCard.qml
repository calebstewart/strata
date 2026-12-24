// The system monitor's memory card: used, cached and free as one bar, and
// swap under it.
import QtQuick
import ".."
import "sysmon.js" as Sysmon

Card {
    id: card

    required property var monitor
    readonly property var mem: monitor.sample?.memory ?? null
    readonly property real total: Math.max(1, mem?.total ?? 1)

    Row {
        spacing: Theme.spaceM

        Text {
            anchors.baseline: used.baseline
            textFormat: Text.PlainText
            text: "Memory"
            color: Theme.text3
            font: Theme.eyebrow
        }

        Text {
            id: used

            textFormat: Text.PlainText
            text: card.mem ? Sysmon.gib(card.mem.used) : "--"
            color: Theme.foreground
            font: Theme.withFont(Theme.title, { weight: Font.Light })
        }

        Text {
            anchors.baseline: used.baseline
            textFormat: Text.PlainText
            text: card.mem ? "of " + Sysmon.gib(card.mem.total) + " GiB used" : ""
            color: Theme.text2
            font: Theme.hint
        }
    }

    Rectangle {
        id: track

        width: parent.width
        height: Theme.dotSize
        radius: Theme.radiusChip
        clip: true
        color: Qt.alpha(Theme.background, 0.7)

        Row {
            Rectangle {
                width: (card.mem?.used ?? 0) / card.total * track.width
                height: Theme.dotSize
                color: Theme.accent
            }
            Rectangle {
                width: (card.mem?.cached ?? 0) / card.total * track.width
                height: Theme.dotSize
                color: Qt.alpha(Theme.accent, 0.35)
            }
        }
    }

    Row {
        spacing: Theme.spaceL

        Repeater {
            model: [
                { label: "used", value: card.mem?.used, colour: Theme.accent },
                { label: "cached", value: card.mem?.cached, colour: Qt.alpha(Theme.accent, 0.35) },
                { label: "free", value: card.mem?.free, colour: Qt.alpha(Theme.background, 0.9) }
            ]

            delegate: Row {
                required property var modelData

                spacing: Theme.spaceXs

                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.dotSize
                    height: Theme.dotSize
                    radius: Theme.radiusChip / 2
                    color: parent.modelData.colour
                    border.width: parent.modelData.label === "free" ? Theme.hairline : 0
                    border.color: Theme.muted
                }

                Text {
                    textFormat: Text.PlainText
                    text: parent.modelData.label + " " + (typeof parent.modelData.value === "number" ? Sysmon.gib(parent.modelData.value) : "--")
                    color: Theme.text2
                    font: Theme.hint
                }
            }
        }
    }

    Row {
        spacing: Theme.spaceM
        topPadding: Theme.spaceXs

        Text {
            textFormat: Text.PlainText
            text: "Swap"
            color: Theme.text3
            font: Theme.eyebrow
        }

        Text {
            textFormat: Text.PlainText
            text: !card.mem ? "--" : card.mem.swapTotal > 0 ? Sysmon.gib(card.mem.swapUsed) + " of " + Sysmon.gib(card.mem.swapTotal) + " GiB" : "none"
            color: Theme.text2
            font: Theme.hint
        }
    }

    Rectangle {
        visible: (card.mem?.swapTotal ?? 0) > 0
        width: parent.width
        height: Theme.dotSize
        radius: Theme.radiusChip
        clip: true
        color: Qt.alpha(Theme.background, 0.7)

        Rectangle {
            width: (card.mem?.swapUsed ?? 0) / Math.max(1, card.mem?.swapTotal ?? 1) * parent.width
            height: Theme.dotSize
            color: Theme.syntaxConstant
        }
    }
}
