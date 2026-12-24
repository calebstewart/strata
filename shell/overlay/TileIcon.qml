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
//   waiting   the accent fill, faded, in a ring of the accent (an external
//             toggle clicked, until its app says it changed, #367)
//
// The icon is `glyph`, else `glyphPath` (SVG path data), else `image` (a
// theme icon's file), drawn in the glyph's colour whatever its own.
//
// `host` is the overlay (Overlay.qml) or null: a press holds the shade
// through a release of the key (pointerPressed / pointerReleased).
import QtQuick
import QtQuick.Effects
import ".."

Rectangle {
    id: icon

    property string glyph
    property string glyphPath
    property string image
    property string kind: "label"
    property var host: null

    readonly property bool button: kind !== "label"
    // Takes clicks: a button whose service is up.
    readonly property bool clickable: button && kind !== "disabled" && kind !== "waiting"
    readonly property alias pressed: area.pressed
    readonly property bool imaged: !glyphIcon.known && glyphPath === "" && image !== ""
    readonly property color glyphColor: {
        switch (kind) {
        case "on":
        case "waiting":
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

    signal clicked

    implicitWidth: Theme.tileIconSize
    implicitHeight: Theme.tileIconSize
    radius: Theme.radiusPill
    color: {
        const base = kind === "on" ? Theme.accent : kind === "waiting" ? Qt.alpha(Theme.accent, 0.4) : kind === "neutral" ? Theme.muted : kind === "live" ? Qt.alpha(Theme.error, 0.22) : "transparent";
        return pressed && base !== "transparent" ? Qt.darker(base, 1.18) : base;
    }
    border.width: kind === "off" || kind === "disabled" ? Theme.hairline : kind === "waiting" ? 2 * Theme.hairline : 0
    border.color: kind === "disabled" ? Theme.muted : kind === "waiting" ? Theme.accent : Theme.subtle
    scale: pressed ? 0.88 : 1

    Behavior on scale {
        NumberAnimation {
            duration: Theme.motionMove(Theme.motionFast)
            easing.type: Theme.motionEasing
        }
    }

    Glyph {
        id: glyphIcon

        anchors.centerIn: parent
        visible: !icon.imaged
        name: icon.glyph
        path: icon.glyphPath
        color: icon.glyphColor
    }

    // A theme icon, as a mask in the glyph's colour.
    Image {
        id: themed

        anchors.centerIn: parent
        width: Theme.iconSize
        height: Theme.iconSize
        visible: false
        source: icon.imaged ? icon.image : ""
        sourceSize: Qt.size(width * 2, height * 2)
        fillMode: Image.PreserveAspectFit
        asynchronous: true
    }
    MultiEffect {
        anchors.fill: themed
        visible: icon.imaged && themed.status === Image.Ready
        source: themed
        brightness: 1
        colorization: 1
        colorizationColor: icon.glyphColor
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
