// The slot badge's pill (#442): "+2" on glass, the number of side windows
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

    implicitWidth: Math.max(implicitHeight, text.implicitWidth + 2 * Theme.spaceM)
    implicitHeight: Theme.controlHeight
    radius: height / 2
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
