// One of the overlay's toggle tiles (Wi-Fi or the network, Bluetooth, keep
// awake, spend, power mode, the charge limit): an icon and a mono eyebrow
// over a value in title type and a detail line in hint type, or a bar of
// shares in its place. A connected tile (or keep awake while on) is tinted with the
// accent; a `held` one (keep awake while only apps hold the machine up,
// #290) has the tint's outline without its fill, since its round button
// is not what keeps it up; a disabled one (its service is down) shows its
// value in text3.
//
// With `progress` (an external tile's, #522; 0 to 1, below 0 for none),
// the tile fills with the accent from its left edge, behind its content,
// with a hairline at the fill's edge; text3 when `progressMuted` (the app
// disabled its tile), stronger over
// the `connected` tint. The fill glides to a new level (it jumps under
// reduced motion) and fades out when the progress is cleared.
//
// A `busy` tile with no progress (#532) has a soft band of the same tone
// sweep across it from the left, behind its content, a pass and a rest at
// a time, stronger over the `connected` tint. It runs only while `animate`
// (the shade is shown), and starts each time from the left. Under reduced
// motion it stands still in the middle, wider, so it is clear at both
// sides: neither the tint (top to bottom) nor a fill (from the left edge).
// Progress wins: the band fades out as the fill fades in.
//
// With `meters` (spend's usage limit windows), the value and detail give
// way to one labelled bar per meter, and `aside` (the dollar figure) moves
// to the eyebrow's line.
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
    // An external tile's own icon, when `glyph` is not one strata has
    // (TileIcon).
    property string glyphPath
    property string iconImage
    property string iconKind: "label"
    property string eyebrow
    property string value
    property color valueColor: Theme.foreground
    // Small, after the value (spend's "est.").
    property string unit
    property string detail
    // The detail line's colour (warn for a degraded power profile).
    property color detailColor: Theme.text3
    // Signal strength bars before the detail, 1 to 4; 0 for none.
    property int bars: 0
    // A bar of shares in place of the detail line: [{ weight, color }], in
    // order. Shares with no weight are left out.
    property var shares: []
    // Bars in place of the value and detail, one per line: [{ label, level
    // (0 to 1), text, color }]. The label ("5h") is before the bar, the
    // text ("48m") after it, both in `color` past a warning.
    property var meters: []
    // Small, at the end of the eyebrow's line, with `asideUnit` after it
    // in text3 (spend's "$41 est." while meters show).
    property string aside
    property string asideUnit
    readonly property bool metered: (meters ?? []).length > 0
    // How far along the tile's work is, 0 to 1, as a fill; below 0, none.
    property real progress: -1
    readonly property bool progressed: progress >= 0
    // The fill in text3, not the accent: the tile takes no input now.
    property bool progressMuted: false
    // Working, with no figure: a band sweeps across the tile while there is
    // no progress.
    property bool busy: false
    // The band may move: the shade is on screen.
    property bool animate: true
    // Tinted with the accent: on a network, or a device connected.
    property bool connected: false
    // Outlined with the accent, not filled: kept up by someone else.
    property bool held: false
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
    border.width: open || connected || held ? Theme.hairline : 0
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

    // The progress fill, under the content. It keeps the width it had
    // while it fades out.
    Item {
        id: progressFill

        readonly property color tone: tile.progressMuted ? Theme.text3 : Theme.accent
        property real level: 0

        objectName: "progressFill"
        visible: opacity > 0
        opacity: tile.progressed ? 1 : 0
        width: tile.width * level
        height: tile.height
        clip: true

        // Kept when the progress is cleared, so the fill fades out where it
        // was; back to 0 once hidden, so the next progress grows from the
        // left.
        Binding on level {
            when: tile.progressed
            value: Math.min(1, tile.progress)
            restoreMode: Binding.RestoreNone
        }
        // Set while the hidden fill goes back to 0, so that is not animated.
        property bool resetting: false
        onVisibleChanged: {
            if (!visible) {
                resetting = true;
                level = 0;
                resetting = false;
            }
        }
        Behavior on level {
            enabled: !progressFill.resetting
            NumberAnimation {
                duration: Theme.motionMove(Theme.motionNormal)
                easing.type: Theme.motionEasing
            }
        }
        Behavior on opacity {
            NumberAnimation {
                duration: Theme.motionFast
            }
        }

        // As big as the tile, so the fill has its rounded left corners.
        Rectangle {
            width: tile.width
            height: tile.height
            radius: tile.radius
            color: Qt.alpha(progressFill.tone, tile.progressMuted ? 0.2 : tile.connected ? 0.3 : 0.22)
        }
        Rectangle {
            anchors.right: parent.right
            width: Theme.hairline
            height: parent.height
            visible: progressFill.level > 0 && progressFill.level < 1
            color: Qt.alpha(progressFill.tone, tile.progressMuted ? 0.5 : 0.65)
        }
    }

    // The busy band, beside the progress fill. A tile-sized Rectangle with
    // the tile's radius, so the band keeps the tile's rounded corners as it
    // crosses them; its stops move with `phase`, clamped to the tile.
    Item {
        id: busyBand

        readonly property bool shown: tile.busy && !tile.progressed
        readonly property bool still: Theme.reducedMotion
        readonly property color tone: tile.progressMuted ? Theme.text3 : Theme.accent
        // The band's width, as a share of the tile's.
        readonly property real span: still ? 0.7 : 0.45
        readonly property real peak: tile.progressMuted ? (still ? 0.14 : 0.16) : tile.connected ? (still ? 0.24 : 0.28) : (still ? 0.18 : 0.2)
        // 0: the band just off the left edge; 1: just off the right.
        property real phase: 0
        // Its middle, across the tile (0 to 1).
        readonly property real centre: still ? 0.5 : -span / 2 + phase * (1 + span)
        readonly property bool sweeping: sweep.running

        // The profile's alpha at `d` from the middle: soft on both sides.
        function alphaAt(d: real): real {
            const r = Math.abs(d) / (span / 2);
            if (r >= 1)
                return 0;
            return peak * (r <= 0.5 ? 1 - 1.1 * r : 0.9 * (1 - r));
        }
        function stopAt(offset: real): real {
            return Math.max(0, Math.min(1, centre + offset * span / 2));
        }
        function colorAt(offset: real): color {
            return Qt.alpha(tone, alphaAt(stopAt(offset) - centre));
        }

        objectName: "busyBand"
        anchors.fill: parent
        visible: opacity > 0
        opacity: shown ? 1 : 0

        Behavior on opacity {
            NumberAnimation {
                duration: busyBand.shown ? Theme.motionFast : Theme.motionNormal
            }
        }

        SequentialAnimation {
            id: sweep

            running: busyBand.visible && tile.animate && !busyBand.still
            loops: Animation.Infinite
            // It goes on as the band fades out. Each run starts from the left.
            onRunningChanged: {
                if (!running)
                    busyBand.phase = 0;
            }

            NumberAnimation {
                target: busyBand
                property: "phase"
                from: 0
                to: 1
                duration: Theme.motionSweep
                easing.type: Easing.InOutSine
            }
            PauseAnimation {
                duration: Theme.motionSweepRest
            }
        }

        Rectangle {
            anchors.fill: parent
            radius: tile.radius
            gradient: Gradient {
                orientation: Gradient.Horizontal

                GradientStop {
                    position: busyBand.stopAt(-1)
                    color: busyBand.colorAt(-1)
                }
                GradientStop {
                    position: busyBand.stopAt(-0.5)
                    color: busyBand.colorAt(-0.5)
                }
                GradientStop {
                    position: busyBand.stopAt(0)
                    color: busyBand.colorAt(0)
                }
                GradientStop {
                    position: busyBand.stopAt(0.5)
                    color: busyBand.colorAt(0.5)
                }
                GradientStop {
                    position: busyBand.stopAt(1)
                    color: busyBand.colorAt(1)
                }
            }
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
            glyphPath: tile.glyphPath
            image: tile.iconImage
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
                right: asideRow.visible ? asideRow.left : chevron.visible ? chevron.left : parent.right
                rightMargin: asideRow.visible ? Theme.spaceXs : 0
                verticalCenter: parent.verticalCenter
            }
            textFormat: Text.PlainText
            text: tile.eyebrow
            font: Theme.eyebrow
            color: tile.connected || tile.held ? Qt.tint(Theme.text3, Qt.alpha(Theme.accent, 0.6)) : Theme.text3
            elide: Text.ElideRight
        }

        Row {
            id: asideRow

            visible: tile.aside !== ""
            anchors {
                right: chevron.visible ? chevron.left : parent.right
                rightMargin: chevron.visible ? Theme.spaceXs : 0
                verticalCenter: parent.verticalCenter
            }
            spacing: Theme.spaceXs

            Text {
                id: asideText

                textFormat: Text.PlainText
                text: tile.aside
                font: Theme.hint
                color: Theme.text2
            }
            Text {
                visible: tile.asideUnit !== ""
                anchors.baseline: asideText.baseline
                textFormat: Text.PlainText
                text: tile.asideUnit
                font: Theme.hint
                color: Theme.text3
            }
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
        visible: !tile.metered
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

    // The meters, bottom up from where the footer is.
    Column {
        id: meterColumn

        visible: tile.metered
        anchors {
            bottom: parent.bottom
            bottomMargin: Theme.spaceS
            left: parent.left
            leftMargin: Theme.spaceM
            right: parent.right
            rightMargin: Theme.spaceM
        }
        spacing: Theme.spaceXs

        Repeater {
            model: tile.meters ?? []

            Item {
                id: meter

                required property var modelData
                readonly property color tone: modelData.color ?? Theme.text2

                width: meterColumn.width
                height: meterLabel.implicitHeight

                Text {
                    id: meterLabel

                    width: meterLabelWidth.implicitWidth
                    textFormat: Text.PlainText
                    text: meter.modelData.label ?? ""
                    font: Theme.hint
                    color: meter.modelData.color ? meter.tone : Theme.text3
                }

                Rectangle {
                    id: track

                    anchors {
                        left: meterLabel.right
                        leftMargin: Theme.spaceS
                        right: meterText.left
                        rightMargin: Theme.spaceS
                        verticalCenter: parent.verticalCenter
                    }
                    height: Theme.trackHeight
                    radius: height / 2
                    color: Theme.muted

                    Rectangle {
                        width: parent.width * Math.max(0, Math.min(1, meter.modelData.level ?? 0))
                        height: parent.height
                        radius: parent.radius
                        color: meter.tone
                    }
                }

                Text {
                    id: meterText

                    anchors.right: parent.right
                    textFormat: Text.PlainText
                    text: meter.modelData.text ?? ""
                    font: Theme.hint
                    color: meter.modelData.color ? meter.tone : Theme.text2
                }
            }
        }

        // The widest label, so the bars line up.
        Text {
            id: meterLabelWidth

            visible: false
            text: "wk"
            font: Theme.hint
        }
    }

    Item {
        id: footer

        visible: !tile.metered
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
            color: tile.detailColor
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
