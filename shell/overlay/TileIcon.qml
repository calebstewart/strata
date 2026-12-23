// A system tile's icon. A filled round icon is a button: it emits `clicked`
// (volume mutes; Wi-Fi and Bluetooth toggle their radio) and shrinks while
// pressed. A bare one is a label and takes no clicks, nor does a disabled one.
//
// `kind`:
//   label     bare, in text2 (brightness, spend, a wired-only network)
//   neutral   a muted fill (volume at rest)
//   on        an accent fill (a radio that is on)
//   off       an outline in subtle (a radio that is off, muted)
//   disabled  an outline in muted, the glyph in subtle (its service is down)
//   live      a red tint, the glyph in red (the mic, while an app reads it)
//
// `host` is the overlay (Overlay.qml) or null: a press holds the shade
// through a release of the key (pointerPressed / pointerReleased).
import QtQuick
import ".."

Rectangle {
    id: icon

    property string glyph
    property string kind: "label"
    property var host: null

    readonly property bool button: kind !== "label"
    // Takes clicks: a button whose service is up.
    readonly property bool clickable: button && kind !== "disabled"
    readonly property alias pressed: area.pressed

    signal clicked

    implicitWidth: Theme.tileIconSize
    implicitHeight: Theme.tileIconSize
    radius: Theme.radiusPill
    color: {
        const base = kind === "on" ? Theme.accent : kind === "neutral" ? Theme.muted : kind === "live" ? Qt.alpha(Theme.error, 0.22) : "transparent";
        return pressed && base !== "transparent" ? Qt.darker(base, 1.18) : base;
    }
    border.width: kind === "off" || kind === "disabled" ? Theme.hairline : 0
    border.color: kind === "disabled" ? Theme.muted : Theme.subtle
    scale: pressed ? 0.88 : 1

    Behavior on scale {
        NumberAnimation {
            duration: Theme.motionMove(Theme.motionFast)
            easing.type: Theme.motionEasing
        }
    }

    Glyph {
        anchors.centerIn: parent
        name: icon.glyph
        color: {
            switch (icon.kind) {
            case "on":
                return Theme.background;
            case "neutral":
                return Theme.foreground;
            case "off":
                return Theme.text3;
            case "disabled":
                return Theme.subtle;
            case "live":
                return Theme.error;
            default:
                return Theme.text2;
            }
        }
    }

    MouseArea {
        id: area

        anchors.fill: parent
        enabled: icon.clickable
        cursorShape: Qt.PointingHandCursor
        onPressed: icon.host?.pointerPressed()
        onReleased: icon.host?.pointerReleased()
        onCanceled: icon.host?.pointerReleased()
        onClicked: icon.clicked()
    }
}
