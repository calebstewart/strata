// strata's logo, the small variant (assets/strata-favicon.svg), drawn in the
// theme's colours so it follows the palette: a background-coloured rounded
// tile with the status line in the first two project colours, over two
// fainter lines in the fifth. Laid out on the SVG's 64-unit grid and
// scaled to the item's width; give it a square size.
import QtQuick

Item {
    id: mark

    // One unit of the SVG's grid. The geometry is the logo's, fixed by the
    // SVG, not a UI size, so it is not taken from Theme tokens.
    readonly property real u: width / 64
    readonly property real tileRadius: 14 * u

    component Bar: Rectangle {
        required property real gx
        required property real gy
        required property real gw
        required property real gh
        x: gx * mark.u
        y: gy * mark.u
        width: gw * mark.u
        height: gh * mark.u
        radius: height / 2
    }

    Rectangle {
        anchors.fill: parent
        radius: mark.tileRadius
        color: Theme.background
    }

    Bar { gx: 10; gy: 12; gw: 26; gh: 8; color: Theme.projectColor(0) }
    Bar { gx: 40; gy: 12; gw: 14; gh: 8; color: Theme.projectColor(1) }
    Bar { gx: 10; gy: 30; gw: 44; gh: 6; color: Theme.projectColor(4); opacity: 0.35 }
    Bar { gx: 10; gy: 44; gw: 30; gh: 6; color: Theme.projectColor(4); opacity: 0.2 }
}
