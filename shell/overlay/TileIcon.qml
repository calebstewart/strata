// A system tile's icon. A filled round icon is a button (it toggles Wi-Fi or
// mutes; the issues after #197 make it respond); a bare one is a label.
//
// `kind`:
//   label     bare, in text2 (brightness, spend, a wired-only network)
//   neutral   a muted fill (volume at rest)
//   on        an accent fill (a radio that is on)
//   off       an outline in subtle (a radio that is off, muted)
//   disabled  an outline in muted, the glyph in subtle (its service is down)
import QtQuick
import ".."

Rectangle {
    id: icon

    property string glyph
    property string kind: "label"

    readonly property bool button: kind !== "label"

    implicitWidth: Theme.tileIconSize
    implicitHeight: Theme.tileIconSize
    radius: Theme.radiusPill
    color: kind === "on" ? Theme.accent : kind === "neutral" ? Theme.muted : "transparent"
    border.width: kind === "off" || kind === "disabled" ? Theme.hairline : 0
    border.color: kind === "disabled" ? Theme.muted : Theme.subtle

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
            default:
                return Theme.text2;
            }
        }
    }
}
