// A wide system tile on the overlay's top row (volume, brightness) that is
// its own slider: the fill is the level, with a track along the bottom edge,
// and the value at the right end. The detail follows the eyebrow. Muted
// keeps the level in a grey fill. Read-only for now: #199 and #200 add drag,
// wheel and the hover knob, and set `level` as it moves.
import QtQuick
import ".."

Rectangle {
    id: tile

    property string glyph
    property string iconKind: "label"
    property string eyebrow
    property string detail
    // 0..1; below 0 there is no level (its service is down): no fill, no
    // track, and the value is "--".
    property real level: -1
    // Shows "Muted" with the level after it, over a grey fill.
    property bool muted: false
    readonly property bool hasLevel: level >= 0
    readonly property int percent: hasLevel ? Math.round(level * 100) : -1
    // A button at the right end that opens a list (volume's outputs).
    property bool chevron: false

    readonly property real fillWidth: hasLevel ? width * Math.min(1, level) : 0

    implicitHeight: Theme.sliderHeight
    radius: Theme.radiusCard
    color: Qt.alpha(Theme.surfaceHigh, 0.6)

    // The fill, square at its right edge until it reaches the tile's own
    // rounded corners.
    Rectangle {
        id: fill

        visible: tile.hasLevel
        width: tile.fillWidth
        height: parent.height
        topLeftRadius: tile.radius
        bottomLeftRadius: tile.radius
        topRightRadius: Math.max(0, tile.radius - (tile.width - width))
        bottomRightRadius: topRightRadius
        color: tile.muted ? Qt.alpha(Theme.text3, 0.12) : Qt.alpha(Theme.accent, 0.17)
    }

    // The track along the bottom edge, filled to the level.
    Rectangle {
        id: track

        visible: tile.hasLevel
        anchors {
            left: parent.left
            leftMargin: Theme.spaceM
            right: parent.right
            rightMargin: Theme.spaceM
            bottom: parent.bottom
            bottomMargin: Theme.spaceS - Theme.hairline
        }
        height: Theme.trackHeight
        radius: height / 2
        color: Qt.alpha(Theme.foreground, 0.1)

        Rectangle {
            width: parent.width * Math.min(1, Math.max(0, tile.level))
            height: parent.height
            radius: parent.radius
            color: tile.muted ? Qt.alpha(Theme.text3, 0.6) : Qt.alpha(Theme.accent, 0.75)
        }
    }

    Item {
        anchors {
            fill: parent
            leftMargin: Theme.spaceM
            rightMargin: Theme.spaceM
            bottomMargin: Theme.trackHeight * 2
        }

        TileIcon {
            id: icon

            anchors.verticalCenter: parent.verticalCenter
            glyph: tile.glyph
            kind: tile.iconKind
        }

        Row {
            anchors {
                left: icon.right
                leftMargin: Theme.spaceS
                right: value.left
                rightMargin: Theme.spaceS
                verticalCenter: parent.verticalCenter
            }
            spacing: 0

            Text {
                id: eyebrowText

                width: Math.min(implicitWidth, parent.width)
                anchors.baseline: detailText.baseline
                textFormat: Text.PlainText
                text: tile.eyebrow
                font: Theme.eyebrow
                color: Theme.text3
                elide: Text.ElideRight
            }
            Text {
                id: detailText

                visible: tile.detail !== ""
                width: Math.max(0, Math.min(implicitWidth, parent.width - eyebrowText.width))
                textFormat: Text.PlainText
                text: " · " + tile.detail
                font: Theme.hint
                color: Theme.text3
                elide: Text.ElideRight
            }
        }

        Row {
            id: value

            anchors {
                right: chevron.visible ? chevron.left : parent.right
                rightMargin: chevron.visible ? Theme.spaceS : 0
                verticalCenter: parent.verticalCenter
            }
            spacing: Theme.spaceS

            Text {
                id: valueText

                textFormat: Text.PlainText
                text: !tile.hasLevel ? "--" : tile.muted ? "Muted" : tile.percent + "%"
                color: tile.hasLevel && !tile.muted ? Theme.foreground : Theme.text3
                font: Theme.withFont(Theme.title, { weight: Font.Medium })
            }
            Text {
                visible: tile.hasLevel && tile.muted
                anchors.baseline: valueText.baseline
                textFormat: Text.PlainText
                text: tile.percent + "%"
                color: Theme.text3
                font: Theme.withFont(Theme.label, { weight: Font.Normal })
            }
        }

        Glyph {
            id: chevron

            visible: tile.chevron
            anchors {
                right: parent.right
                verticalCenter: parent.verticalCenter
            }
            width: Theme.spaceM
            height: Theme.spaceM
            name: "chevron"
            color: Theme.text3
        }
    }
}
