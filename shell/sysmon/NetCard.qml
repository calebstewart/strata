// The system monitor's network card: each interface that is up, busiest
// first, with its download and upload rates and their minute of history.
import QtQuick
import ".."
import "sysmon.js" as Sysmon

Card {
    id: card

    required property var monitor
    readonly property var net: monitor.sample?.net ?? []

    Text {
        textFormat: Text.PlainText
        text: "Network"
        color: Theme.text3
        font: Theme.eyebrow
    }

    Text {
        visible: card.monitor.sample !== null && card.net.length === 0
        textFormat: Text.PlainText
        text: "No interface is up."
        color: Theme.text3
        font: Theme.label
    }

    Repeater {
        // At most four: the busiest come first.
        model: card.net.slice(0, 4)

        delegate: Item {
            id: row

            required property var modelData
            readonly property var h: card.monitor.hist.net[modelData.name] ?? { rx: [], tx: [] }
            readonly property real peak: Math.max(1000, Math.max.apply(null, h.rx.concat(h.tx, [0])))

            width: card.width - 2 * Theme.spaceM
            height: Theme.spaceXxl

            Column {
                id: name

                width: 3 * Theme.spaceXxl
                anchors.verticalCenter: parent.verticalCenter

                Text {
                    width: parent.width
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: row.modelData.name
                    color: Theme.foreground
                    font: Theme.withFont(Theme.hint, { weight: Font.Medium })
                }

                Text {
                    textFormat: Text.PlainText
                    text: row.modelData.kind
                    color: Theme.text3
                    font: Theme.hint
                }
            }

            Spark {
                anchors.left: name.right
                anchors.leftMargin: Theme.spaceS
                anchors.right: rates.left
                anchors.rightMargin: Theme.spaceS
                height: Theme.spaceXl
                anchors.verticalCenter: parent.verticalCenter
                values: row.h.rx
                max: row.peak
                color: Theme.notify
            }

            Spark {
                anchors.left: name.right
                anchors.leftMargin: Theme.spaceS
                anchors.right: rates.left
                anchors.rightMargin: Theme.spaceS
                height: Theme.spaceXl
                anchors.verticalCenter: parent.verticalCenter
                values: row.h.tx
                max: row.peak
                fill: false
                color: Theme.attention
            }

            Column {
                id: rates

                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                width: 3 * Theme.spaceXxl

                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignRight
                    textFormat: Text.PlainText
                    text: "↓ " + Sysmon.rate(row.modelData.rx)
                    color: Theme.notify
                    font: Theme.hint
                }

                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignRight
                    textFormat: Text.PlainText
                    text: "↑ " + Sysmon.rate(row.modelData.tx)
                    color: Theme.attention
                    font: Theme.hint
                }
            }
        }
    }
}
