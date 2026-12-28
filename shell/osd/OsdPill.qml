// The volume and brightness pill (#251): a glass pill with a glyph, a bar and
// the percent, or, for the mic-mute key, a glyph and a word. The charging
// pill (#244) is a glyph, a word and the charge, in ok green while plugged
// in. Muted keeps the level but greys the bar and reads "Muted", like the
// overlay's volume tile.
// The bar eases to each new level, so a held key reads as motion.
//
// Plain values in, so the tests draw it offscreen (nix/tests/osd.qml); Osd.qml
// reads them from PipeWire and the backlight.
import QtQuick
import ".."
import "../overlay"

GlassPanel {
    id: pill

    // "volume", "sounds" (strata's own level, #425: the bell), "brightness",
    // "mic", "power", "focus", "night", "saver", "display", "layout" or
    // "unplug".
    property string kind: "volume"
    // 0..100 (volume can go past 100 when set elsewhere); -1 when unknown,
    // which for the mic means its mute state is unknown too.
    property int percent: -1
    property bool muted: false
    // The charging pill's word ("Charging", "On battery", "Charged to"),
    // and whether the battery is plugged in.
    property string powerWord: ""
    property bool plugged: false
    // The focus pill's word ("Focus on", "Focus off"), its detail ("until
    // 15:30", a project's name) and whether focus is on now.
    property string focusWord: ""
    property string focusDetail: ""
    property bool focusOn: false
    // The night light pill's (#252), as the focus pill's: "Night light
    // on", "off at 06:48", and whether it is on now.
    property string nightWord: ""
    property string nightDetail: ""
    property bool nightOn: false
    // The power saver pill (#412): "Power saver on" and "battery at 20%",
    // or the profile back and why.
    property string saverWord: ""
    property string saverDetail: ""
    property string saverGlyph: "leaf"
    // The display pill (#439): the monitor's name and how it sits, or
    // "unplugged"; and the keyboard layout pill: the layout's name and its
    // place in the list.
    property string displayWord: ""
    property string displayDetail: ""
    property bool displayPlugged: true
    property string layoutWord: ""
    property string layoutDetail: ""
    // The unplug pill (#567): "Paused" and "Headphones unplugged".
    property string unplugWord: ""
    property string unplugDetail: ""

    readonly property bool hasLevel: percent >= 0
    readonly property bool isPower: kind === "power"
    readonly property bool isFocus: kind === "focus"
    readonly property bool isNight: kind === "night"
    readonly property bool isSaver: kind === "saver"
    readonly property bool isDisplay: kind === "display"
    readonly property bool isLayout: kind === "layout"
    readonly property bool isUnplug: kind === "unplug"
    // A word and a detail, the focus, night light, power saver, display,
    // layout and unplug pills.
    readonly property bool isWorded: isFocus || isNight || isSaver || isDisplay || isLayout || isUnplug
    readonly property string word: isUnplug ? unplugWord : isLayout ? layoutWord : isDisplay ? displayWord : isSaver ? saverWord : isNight ? nightWord : focusWord
    readonly property string wordDetail: isUnplug ? unplugDetail : isLayout ? layoutDetail : isDisplay ? displayDetail : isSaver ? saverDetail : isNight ? nightDetail : focusDetail
    readonly property bool wordOn: isSaver || isLayout || isUnplug || (isDisplay ? displayPlugged : isNight ? nightOn : focusOn)
    // The mic-mute key has no level to show, only on or muted; the charging
    // pill has its word and figure; the focus and night light pills their
    // word and detail.
    readonly property bool wordOnly: kind === "mic" || isPower || isWorded
    readonly property bool hasAmount: isPower || (isWorded && wordDetail !== "")
    readonly property bool dimmed: isWorded ? !wordOn : !isPower && (muted || !hasLevel)

    implicitWidth: wordOnly ? 2 * Theme.spaceL + glyph.width + row.spacing + value.implicitWidth + (hasAmount ? row.spacing + amount.implicitWidth : 0) : Theme.osdWidth
    implicitHeight: Theme.controlHeight
    radius: height / 2

    Row {
        id: row

        anchors {
            left: parent.left
            right: parent.right
            leftMargin: pill.wordOnly ? Theme.spaceL : Theme.spaceM + Theme.spaceXs / 2
            rightMargin: Theme.spaceL
            verticalCenter: parent.verticalCenter
        }
        spacing: Theme.spaceM

        Glyph {
            id: glyph

            objectName: "glyph"
            anchors.verticalCenter: parent.verticalCenter
            width: Theme.iconSize * 1.25
            height: width
            name: pill.isUnplug ? "pause" : pill.isLayout ? "keyboard" : pill.isDisplay ? "display" : pill.isSaver ? pill.saverGlyph : pill.isNight ? "sunset" : pill.isFocus ? (pill.focusOn ? "moon" : "moon-off") : pill.isPower ? (pill.plugged ? "plug" : "battery") : pill.kind === "brightness" ? "sun" : pill.kind === "mic" ? (pill.muted ? "mic-off" : "mic") : pill.kind === "sounds" ? (pill.muted ? "bell-off" : "bell") : pill.muted ? "mute" : "volume"
            color: pill.dimmed ? Theme.text3 : Theme.foreground
        }

        Rectangle {
            id: track

            objectName: "track"
            visible: !pill.wordOnly
            anchors.verticalCenter: parent.verticalCenter
            width: pill.wordOnly ? 0 : row.width - glyph.width - value.width - 2 * row.spacing
            height: Theme.spaceXs + Theme.spaceXs / 2
            radius: height / 2
            color: Qt.alpha(Theme.muted, 0.9)

            Rectangle {
                id: fill

                objectName: "fill"
                anchors {
                    left: parent.left
                    top: parent.top
                    bottom: parent.bottom
                }
                width: parent.width * Math.min(1, Math.max(0, pill.percent) / 100)
                radius: parent.radius
                color: pill.muted ? Qt.alpha(Theme.text3, 0.55) : Theme.accent

                Behavior on width {
                    NumberAnimation {
                        duration: Theme.motionMove(Theme.motionFast)
                        easing.type: Theme.motionEasing
                    }
                }
            }
        }

        Text {
            id: value

            objectName: "value"
            anchors.verticalCenter: parent.verticalCenter
            // Wide enough for "100%" and "Muted" alike, so the bar never
            // changes length under a held key.
            width: pill.wordOnly ? implicitWidth : Math.max(implicitWidth, metrics.advanceWidth)
            horizontalAlignment: pill.wordOnly ? Text.AlignLeft : Text.AlignRight
            textFormat: Text.PlainText
            text: pill.isWorded ? pill.word : pill.isPower ? pill.powerWord : pill.wordOnly ? (!pill.hasLevel ? "Mic --" : pill.muted ? "Mic muted" : "Mic on") : !pill.hasLevel ? "--" : pill.muted ? "Muted" : pill.percent + "%"
            color: pill.dimmed ? Theme.text3 : Theme.foreground
            font: Theme.withFont(Theme.label, {
                weight: pill.dimmed ? Font.Normal : Font.DemiBold,
                features: { "tnum": 1 }
            })

            TextMetrics {
                id: metrics

                font: value.font
                text: "Muted"
            }
        }

        // The charging pill's charge, or the focus or night light pill's
        // detail, after its word.
        Text {
            id: amount

            objectName: "amount"
            visible: pill.hasAmount
            anchors.verticalCenter: parent.verticalCenter
            textFormat: Text.PlainText
            text: pill.isWorded ? pill.wordDetail : pill.hasLevel ? pill.percent + "%" : "--"
            color: pill.isWorded ? (pill.wordOn ? Theme.text2 : Theme.text3) : pill.plugged ? Theme.ok : Theme.foreground
            font: pill.isWorded ? Theme.hint : Theme.withFont(Theme.label, {
                weight: Font.DemiBold,
                features: { "tnum": 1 }
            })
        }
    }
}
