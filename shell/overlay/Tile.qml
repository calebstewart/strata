// One system tile on the overlay's second row (Wi-Fi or the network,
// Bluetooth, keep awake, spend): an icon and a mono eyebrow over a value in
// title type and a detail line in hint type, or a bar of shares in its
// place. A connected tile (or keep awake while on) is tinted with the
// accent; a disabled one (its service is down) shows its value in text3.
//
// A `clickable` tile (Wi-Fi, Bluetooth, keep awake) emits `clicked` for a
// click anywhere but its round button, to open its list, and lights up
// under the pointer; the chevron there is only a hint. The round button
// emits `iconClicked` (toggle the radio, or keep awake). The wheel does
// nothing. `host` is the overlay (Overlay.qml) or null: a press holds the
// shade through a release of the key.
import QtQuick
import ".."

Rectangle {
    id: tile

    // The icon: its glyph and kind (TileIcon).
    property string glyph
    property string iconKind: "label"
    property string eyebrow
    property string value
    property color valueColor: Theme.foreground
    // Small, after the value (spend's "est.").
    property string unit
    property string detail
    // Signal strength bars before the detail, 1 to 4; 0 for none.
    property int bars: 0
    // A bar of shares in place of the detail line: [{ weight, color }], in
    // order. Shares with no weight are left out.
    property var shares: []
    // Tinted with the accent: on a network, or a device connected.
    property bool connected: false
    // A hint that the tile opens a list, and whether that list is open.
    property bool chevron: false
    property bool open: false
    // A click on the tile (not its round button) emits `clicked`.
    property bool clickable: false
    property var host: null

    readonly property var shownShares: (shares ?? []).filter(s => s.weight > 0)
    readonly property bool hovered: clickable && enabled && hover.hovered
    readonly property bool pressed: area.pressed

    // The tile's body was clicked (open or close its list).
    signal clicked
    // The round button was clicked (toggle the radio).
    signal iconClicked

    implicitHeight: Theme.tileHeight
    radius: Theme.radiusCard
    color: hovered || pressed ? Qt.alpha(Theme.muted, 0.75) : Qt.alpha(Theme.surfaceHigh, 0.6)
    gradient: connected && !hovered && !pressed ? tint : null
    border.width: open || connected ? Theme.hairline : 0
    border.color: open ? Theme.accent : Qt.alpha(Theme.accent, 0.32)

    HoverHandler {
        id: hover
    }

    // The body's input, under the round button.
    MouseArea {
        id: area

        anchors.fill: parent
        enabled: tile.clickable
        cursorShape: Qt.PointingHandCursor
        onPressed: tile.host?.pointerPressed()
        onReleased: tile.host?.pointerReleased()
        onCanceled: tile.host?.pointerReleased()
        onClicked: tile.clicked()
    }

    Gradient {
        id: tint

        GradientStop {
            position: 0
            color: Qt.alpha(Theme.accent, 0.2)
        }
        GradientStop {
            position: 1
            color: Qt.alpha(Theme.accent, 0.1)
        }
    }

    Item {
        id: header

        height: Theme.tileIconSize
        anchors {
            top: parent.top
            topMargin: Theme.spaceS
            left: parent.left
            leftMargin: Theme.spaceM
            right: parent.right
            rightMargin: Theme.spaceM
        }

        TileIcon {
            id: icon

            anchors.verticalCenter: parent.verticalCenter
            glyph: tile.glyph
            kind: tile.iconKind
            host: tile.host
            onClicked: {
                tile.host?.interact();
                tile.iconClicked();
            }
        }

        Text {
            anchors {
                left: icon.right
                leftMargin: Theme.spaceS
                right: chevron.visible ? chevron.left : parent.right
                verticalCenter: parent.verticalCenter
            }
            textFormat: Text.PlainText
            text: tile.eyebrow
            font: Theme.eyebrow
            color: tile.connected ? Qt.tint(Theme.text3, Qt.alpha(Theme.accent, 0.6)) : Theme.text3
            elide: Text.ElideRight
        }

        // A hint only: the whole tile opens the list.
        ChevronButton {
            id: chevron

            visible: tile.chevron
            anchors {
                right: parent.right
                verticalCenter: parent.verticalCenter
            }
            open: tile.open
        }
    }

    Row {
        anchors {
            bottom: footer.top
            left: parent.left
            leftMargin: Theme.spaceM
            right: parent.right
            rightMargin: Theme.spaceM
        }
        spacing: Theme.spaceS

        Text {
            id: valueText

            width: Math.min(implicitWidth, parent.width - (unitText.visible ? unitText.width + parent.spacing : 0))
            textFormat: Text.PlainText
            text: tile.value
            color: tile.valueColor
            font: Theme.withFont(Theme.title, { weight: Font.Medium })
            elide: Text.ElideRight
        }
        Text {
            id: unitText

            visible: tile.unit !== ""
            anchors.baseline: valueText.baseline
            textFormat: Text.PlainText
            text: tile.unit
            color: Theme.text3
            font: Theme.withFont(Theme.label, { weight: Font.Normal })
        }
    }

    Item {
        id: footer

        height: detailText.implicitHeight
        anchors {
            bottom: parent.bottom
            bottomMargin: Theme.spaceS
            left: parent.left
            leftMargin: Theme.spaceM
            right: parent.right
            rightMargin: Theme.spaceM
        }

        Row {
            id: signal

            visible: tile.bars > 0 && tile.shownShares.length === 0
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.hairline

            Repeater {
                model: 4

                Rectangle {
                    required property int index

                    anchors.bottom: parent.bottom
                    width: Theme.trackHeight
                    height: Theme.spaceM * (index + 1) / 4
                    radius: Theme.hairline
                    color: index < tile.bars ? Theme.text2 : Theme.muted
                }
            }
        }

        Text {
            id: detailText

            visible: tile.shownShares.length === 0
            anchors {
                left: signal.visible ? signal.right : parent.left
                leftMargin: signal.visible ? Theme.spaceXs : 0
                right: parent.right
            }
            textFormat: Text.PlainText
            text: tile.detail
            font: Theme.hint
            color: Theme.text3
            elide: Text.ElideRight
        }

        // The shares, end to end, each as wide as its part of the whole.
        Row {
            id: shareBar

            readonly property real total: tile.shownShares.reduce((sum, s) => sum + s.weight, 0)

            visible: tile.shownShares.length > 0
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width
            height: Theme.spaceXs
            spacing: Theme.hairline

            Repeater {
                model: tile.shownShares

                Rectangle {
                    required property var modelData

                    width: (shareBar.width - shareBar.spacing * (tile.shownShares.length - 1)) * modelData.weight / shareBar.total
                    height: shareBar.height
                    radius: height / 2
                    color: modelData.color
                }
            }
        }
    }
}
