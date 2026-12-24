// A wide system tile on the overlay's top row (volume, brightness) that is
// its own slider: the fill is the level, with a track along the bottom edge,
// and the value at the right end. The detail follows the eyebrow. Muted
// keeps the level in a grey fill.
//
// The whole tile is the slider. A press anywhere (but the round button and
// the chevron) sets the level at the pointer, and dragging follows it; the
// wheel steps by `step`. Each new level goes out through `moved(level)` as it
// happens, for the backend to apply; the tile shows the dragged level until
// the button comes up, then `level` again. Hovered or dragged, a knob sits on
// the track at the level; dragging tints the fill and turns the value accent.
//
// `host` is the overlay (Overlay.qml) or null: a press holds the shade
// through a release of the key, and the wheel restarts its safety timeout.
import QtQuick
import ".."

Rectangle {
    id: tile

    property string glyph
    // An external slider's own icon (TileIcon).
    property string glyphPath
    property string iconImage
    property string iconKind: "label"
    property string eyebrow
    property string detail
    // Who is using it, after the detail in red (the mic: the apps reading
    // it, #288). Kept whole before the detail is cut short.
    property string user: ""
    // 0..1; below 0 there is no level (its service is down): no fill, no
    // track, the value is "--", and the tile takes no input.
    property real level: -1
    // Shows "Muted" with the level after it, over a grey fill.
    property bool muted: false
    // The lowest level the pointer and the wheel can set (brightness: 0.01,
    // so the panel never goes black), and the wheel's step.
    property real minimum: 0
    property real step: 0.05
    // A button at the right end that opens a list (volume's outputs), and
    // whether that list is open.
    property bool chevron: false
    property bool open: false
    property var host: null

    readonly property bool hasLevel: level >= 0
    readonly property bool interactive: hasLevel && enabled
    readonly property bool hovered: hover.hovered && interactive
    readonly property bool dragging: area.pressed
    // The level shown: the pointer's while dragging, else `level`.
    property real dragLevel: 0
    readonly property real shownLevel: dragging ? dragLevel : level
    readonly property int percent: hasLevel ? Math.round(shownLevel * 100) : -1

    readonly property real fillWidth: hasLevel ? width * Math.min(1, shownLevel) : 0
    // The track's ends, in the tile: the level is measured along it.
    readonly property real trackStart: Theme.spaceM
    readonly property real trackLength: width - 2 * Theme.spaceM

    // A new level from the pointer or the wheel, already clamped to
    // minimum..1 and rounded to a percent.
    signal moved(real level)
    // The round button was clicked (volume: mute).
    signal iconClicked
    // The chevron was clicked: open or close the list.
    signal chevronClicked

    // The part of a wheel step not yet sent, in angleDelta units.
    property real wheelRemainder: 0

    // The level at x (in the tile) along the track.
    function levelAt(x) {
        return clampLevel((x - trackStart) / Math.max(1, trackLength));
    }

    function clampLevel(l) {
        return Math.round(Math.max(minimum, Math.min(1, l)) * 100) / 100;
    }

    // One wheel notch is 120 eighths of a degree; a step per notch.
    function wheelLevel(from, angleDelta) {
        return clampLevel(from + step * angleDelta / 120);
    }

    implicitHeight: Theme.sliderHeight
    radius: Theme.radiusCard
    color: hovered || dragging ? Qt.alpha(Theme.muted, 0.75) : Qt.alpha(Theme.surfaceHigh, 0.6)
    border.width: open ? Theme.hairline : 0
    border.color: Theme.accent

    HoverHandler {
        id: hover
    }

    // The slider's own input, under the round button and the chevron.
    MouseArea {
        id: area

        anchors.fill: parent
        enabled: tile.interactive
        preventStealing: true

        function drag(x) {
            const l = tile.levelAt(x);
            if (l === tile.dragLevel)
                return;
            tile.dragLevel = l;
            tile.host?.interact();
            tile.moved(l);
        }

        onPressed: mouse => {
            tile.host?.pointerPressed();
            // So the first position always goes out, even at today's level.
            tile.dragLevel = -1;
            drag(mouse.x);
        }
        onPositionChanged: mouse => {
            if (pressed)
                drag(mouse.x);
        }
        onReleased: tile.host?.pointerReleased()
        onCanceled: tile.host?.pointerReleased()
        onWheel: wheel => {
            const d = wheel.angleDelta.y !== 0 ? wheel.angleDelta.y : wheel.angleDelta.x;
            if (d === 0)
                return;
            tile.host?.interact();
            // A touchpad sends many small deltas, each under one percent:
            // they add up until a whole percent is due, and the rest carries.
            const unit = 120 * 0.01 / tile.step;
            if (tile.wheelRemainder * d < 0)
                tile.wheelRemainder = 0;
            const total = tile.wheelRemainder + d;
            const whole = Math.trunc(total / unit);
            tile.wheelRemainder = total - whole * unit;
            if (whole === 0)
                return;
            const from = Math.round(tile.level * 100) / 100;
            const l = tile.wheelLevel(Math.max(0, tile.level), whole * unit);
            // Only in the wheel's direction: up from past 100% (a volume
            // boosted elsewhere) must not clamp it down to 100%.
            if (d > 0 ? l > from : l < from)
                tile.moved(l);
            else
                tile.wheelRemainder = 0;
        }
    }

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
        color: tile.dragging ? Qt.alpha(Theme.accent, 0.28) : tile.muted ? Qt.alpha(Theme.text3, 0.12) : Qt.alpha(Theme.accent, 0.17)
    }

    // The track along the bottom edge, filled to the level.
    Rectangle {
        id: track

        visible: tile.hasLevel
        x: tile.trackStart
        width: tile.trackLength
        anchors {
            bottom: parent.bottom
            bottomMargin: Theme.spaceS - Theme.hairline
        }
        height: Theme.trackHeight
        radius: height / 2
        color: Qt.alpha(Theme.foreground, tile.hovered || tile.dragging ? 0.16 : 0.1)

        Rectangle {
            width: parent.width * Math.min(1, Math.max(0, tile.shownLevel))
            height: parent.height
            radius: parent.radius
            color: tile.hovered || tile.dragging ? Theme.accent : tile.muted ? Qt.alpha(Theme.text3, 0.6) : Qt.alpha(Theme.accent, 0.75)
        }

        // The knob, on hover and while dragging: larger, with a wider ring,
        // while dragging.
        Rectangle {
            id: knob

            objectName: "knob"
            readonly property real ring: tile.dragging ? Theme.spaceXs + Theme.hairline : Theme.trackHeight

            visible: tile.hovered || tile.dragging
            width: (tile.dragging ? Theme.spaceL : Theme.spaceM) + Theme.hairline + 2 * ring
            height: width
            radius: width / 2
            x: parent.width * Math.min(1, Math.max(0, tile.shownLevel)) - width / 2
            anchors.verticalCenter: parent.verticalCenter
            color: Qt.alpha(Theme.accent, tile.dragging ? 0.35 : 0.45)

            Rectangle {
                anchors {
                    fill: parent
                    margins: knob.ring
                }
                radius: width / 2
                color: Theme.foreground
            }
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
            glyphPath: tile.glyphPath
            image: tile.iconImage
            kind: tile.iconKind
            host: tile.host
            onClicked: {
                tile.host?.interact();
                tile.iconClicked();
            }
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
                width: Math.max(0, Math.min(implicitWidth, parent.width - eyebrowText.width - userText.width))
                textFormat: Text.PlainText
                text: " · " + tile.detail
                font: Theme.hint
                color: Theme.text3
                elide: Text.ElideRight
            }
            Text {
                id: userText

                objectName: "user"
                visible: tile.user !== ""
                // Measured apart: an elided Text's own implicitWidth moves
                // as its width is set, a binding loop when the name changes.
                width: tile.user !== "" ? Math.max(0, Math.min(Math.ceil(userMetrics.advanceWidth), parent.width - eyebrowText.width)) : 0
                anchors.baseline: detailText.baseline
                textFormat: Text.PlainText
                text: " · " + tile.user
                font: Theme.hint
                color: Theme.error
                elide: Text.ElideRight

                TextMetrics {
                    id: userMetrics

                    font: Theme.hint
                    text: " · " + tile.user
                }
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

                readonly property bool showMuted: tile.muted && !tile.dragging

                textFormat: Text.PlainText
                text: !tile.hasLevel ? "--" : showMuted ? "Muted" : tile.percent + "%"
                color: !tile.hasLevel || showMuted ? Theme.text3 : tile.dragging ? Theme.accent : Theme.foreground
                font: Theme.withFont(Theme.title, { weight: Font.Medium })
            }
            Text {
                visible: tile.hasLevel && valueText.showMuted
                anchors.baseline: valueText.baseline
                textFormat: Text.PlainText
                text: tile.percent + "%"
                color: Theme.text3
                font: Theme.withFont(Theme.label, { weight: Font.Normal })
            }
        }

        ChevronButton {
            id: chevron

            objectName: "chevron"
            visible: tile.chevron
            anchors {
                right: parent.right
                verticalCenter: parent.verticalCenter
            }
            interactive: true
            open: tile.open
            host: tile.host
            // The tile's full height, and out to its right edge.
            hitWidth: width + 2 * Theme.spaceM
            hitHeight: tile.height
            onClicked: tile.chevronClicked()
        }
    }
}
