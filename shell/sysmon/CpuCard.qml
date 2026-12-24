// The system monitor's CPU card: the total with its minute of history,
// load, frequency and temperature (when the machine reports them), and a
// cell per core with its short history as bars.
import QtQuick
import ".."
import "sysmon.js" as Sysmon

Card {
    id: card

    required property var monitor
    readonly property var cpu: monitor.sample?.cpu ?? null

    Item {
        width: parent.width
        height: total.height

    Row {
        spacing: Theme.spaceM

        Text {
            anchors.baseline: total.baseline
            textFormat: Text.PlainText
            text: "CPU"
            color: Theme.text3
            font: Theme.eyebrow
        }

        Text {
            id: total

            textFormat: Text.PlainText
            text: Sysmon.percent(card.cpu?.total)
            color: Theme.foreground
            font: Theme.withFont(Theme.title, { weight: Font.Light })
        }

        Text {
            anchors.baseline: total.baseline
            textFormat: Text.PlainText
            text: card.cpu ? "load " + card.cpu.load.map(l => l.toFixed(2)).join(" ") : ""
            color: Theme.text2
            font: Theme.hint
        }
    }

    Text {
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Theme.spaceXs / 2
        visible: text !== ""
        textFormat: Text.PlainText
        text: [typeof card.cpu?.mhz === "number" ? (card.cpu.mhz / 1000).toFixed(1) + " GHz" : "", typeof card.cpu?.celsius === "number" ? Math.round(card.cpu.celsius) + " °C" : ""].filter(t => t !== "").join(" · ")
        color: Theme.text2
        font: Theme.hint
    }
    }

    Spark {
        width: parent.width
        height: Theme.controlHeight
        values: card.monitor.hist.total
        color: Theme.accent
    }

    Grid {
        id: grid

        readonly property int count: card.cpu?.cores?.length ?? 0

        width: parent.width
        columns: Math.max(1, Math.min(8, count))
        spacing: Theme.spaceXs

        Repeater {
            model: grid.count

            delegate: Rectangle {
                required property int index

                width: (grid.width - (grid.columns - 1) * grid.spacing) / grid.columns
                height: label.height + bars.height + Theme.spaceS
                radius: Theme.radiusChip
                color: Qt.alpha(Theme.background, 0.6)

                Text {
                    id: label

                    x: Theme.spaceXs
                    y: Theme.spaceXs / 2
                    textFormat: Text.PlainText
                    text: parent.index
                    color: Theme.text3
                    font: Theme.hint
                }

                Text {
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceXs
                    y: Theme.spaceXs / 2
                    textFormat: Text.PlainText
                    text: Sysmon.percent(card.cpu?.cores?.[parent.index])
                    color: Theme.text3
                    font: label.font
                }

                Spark {
                    id: bars

                    x: Theme.spaceXs
                    y: label.height + Theme.spaceXs
                    width: parent.width - 2 * Theme.spaceXs
                    height: Theme.spaceXl
                    bars: true
                    slots: Sysmon.CORE_HISTORY
                    values: card.monitor.hist.cores[parent.index] ?? []
                    color: Theme.accent
                }
            }
        }
    }
}
