// One chord in the keys pill (#495): its keycaps, the bind's name, and how
// many times it was pressed in a row. A glass pill like OsdPill's; `older`
// dims the rows above the newest.
//
// Plain values in, so nix/tests/keys-osd.qml draws it offscreen.
import QtQuick
import ".."
import "keys.js" as Keys

GlassPanel {
    id: chord

    property string combo: ""
    property string name: ""
    property int count: 1
    property bool older: false

    readonly property var caps: Keys.caps(combo)

    implicitWidth: row.implicitWidth + Theme.spaceM + Theme.spaceL
    implicitHeight: row.implicitHeight + 2 * Theme.spaceS
    radius: height / 2
    opacity: older ? 0.55 : 1

    Behavior on opacity {
        NumberAnimation {
            duration: Theme.motionFast
        }
    }

    Row {
        id: row

        anchors {
            left: parent.left
            leftMargin: Theme.spaceM
            verticalCenter: parent.verticalCenter
        }
        spacing: Theme.spaceXs

        Repeater {
            model: chord.caps

            Row {
                required property string modelData
                required property int index

                spacing: Theme.spaceXs

                Text {
                    visible: parent.index > 0
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "+"
                    color: Theme.text3
                    font: Theme.hint
                }

                // A keycap: raised, with a thicker bottom edge.
                Rectangle {
                    objectName: "cap"
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.max(height, capText.implicitWidth + 2 * Theme.spaceS)
                    height: capText.implicitHeight + Theme.spaceXs
                    radius: Theme.radiusChip
                    color: Theme.surfaceHigh
                    border.width: Theme.hairline
                    border.color: Theme.subtle

                    Rectangle {
                        anchors {
                            left: parent.left
                            right: parent.right
                            bottom: parent.bottom
                        }
                        height: Theme.hairline * 2
                        radius: parent.radius
                        color: Theme.subtle
                    }

                    Text {
                        id: capText

                        anchors.centerIn: parent
                        textFormat: Text.PlainText
                        text: parent.parent.modelData
                        color: Theme.foreground
                        font: Theme.hint
                    }
                }
            }
        }

        Text {
            objectName: "name"
            visible: text !== ""
            anchors.verticalCenter: parent.verticalCenter
            leftPadding: Theme.spaceXs
            textFormat: Text.PlainText
            text: Keys.title(chord.name)
            color: Theme.text2
            font: Theme.label
        }

        Text {
            objectName: "count"
            visible: chord.count > 1
            anchors.verticalCenter: parent.verticalCenter
            textFormat: Text.PlainText
            text: "×" + chord.count
            color: Theme.accent
            font: Theme.withFont(Theme.hint, {
                weight: Font.DemiBold,
                features: { "tnum": 1 }
            })
        }
    }
}
