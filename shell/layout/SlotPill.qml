// The slot badge (#442): "+2" on a rounded square of glass, the number of side windows
// strata's layout keeps off-screen. Fades to `Theme.slotBadgeFaded` while
// the pointer is over it (`faded`), so the window under it can be read.
//
// Plain values in, so the test draws it offscreen (nix/tests/slot-badge.qml);
// SlotBadge.qml reads them from Hyprland.
import QtQuick
import ".."
import "slot.js" as Slot

GlassPanel {
    id: pill

    property int count: 0
    property bool faded: false

    // Square, widening only for a count too long to fit ("+12").
    implicitWidth: Math.max(implicitHeight, text.implicitWidth + 2 * Theme.spaceS)
    implicitHeight: Theme.controlHeight
    radius: Theme.radiusCard
    opacity: count <= 0 ? 0 : faded ? Theme.slotBadgeFaded : 1

    Behavior on opacity {
        NumberAnimation {
            duration: Theme.motionFast
            easing.type: Theme.motionEasing
        }
    }

    Text {
        id: text

        anchors.centerIn: parent
        text: Slot.label(pill.count)
        textFormat: Text.PlainText
        color: Theme.foreground
        font: Theme.withFont(Theme.label, {
            weight: Font.DemiBold
        })
    }
}
