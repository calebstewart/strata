// A hosted agent's mark: a robot head (antenna, ears, two eyes and a mouth)
// in one colour, `color`, the eyes and mouth cut out so whatever is behind
// shows through (ToastIcon's tinted tile). Laid out on a 64-unit grid and
// scaled to the item's width; give it a square size. ToastIcon draws it in
// Theme.attention (Theme.error when critical) for agents' notifications.
import QtQuick
import QtQuick.Shapes
import ".."

Item {
    id: mark

    property color color: Theme.attention

    // One unit of the grid. The geometry is the mark's, not a UI size, so
    // it is not taken from Theme tokens.
    readonly property real u: width / 64
    readonly property real headRadius: 10 * u
    readonly property real mouthRadius: 1.75 * u

    component Part: Rectangle {
        required property real gx
        required property real gy
        required property real gw
        required property real gh
        x: gx * mark.u
        y: gy * mark.u
        width: gw * mark.u
        height: gh * mark.u
        radius: Math.min(width, height) / 2
        color: mark.color
        antialiasing: true
    }

    // Antenna and its ball.
    Part { gx: 30; gy: 8; gw: 4; gh: 11 }
    Part { gx: 27.5; gy: 3.5; gw: 9; gh: 9 }
    // Ears.
    Part { gx: 9; gy: 29; gw: 5; gh: 12 }
    Part { gx: 50; gy: 29; gw: 5; gh: 12 }

    // The head, with the eyes and mouth as holes (odd-even fill).
    Shape {
        anchors.fill: parent
        preferredRendererType: Shape.CurveRenderer

        ShapePath {
            strokeWidth: -1
            fillColor: mark.color
            fillRule: ShapePath.OddEvenFill

            PathRectangle {
                x: 14 * mark.u
                y: 18 * mark.u
                width: 36 * mark.u
                height: 34 * mark.u
                radius: mark.headRadius
            }
            PathAngleArc {
                centerX: 25 * mark.u
                centerY: 33 * mark.u
                radiusX: 4.5 * mark.u
                radiusY: radiusX
                startAngle: 0
                sweepAngle: 360
            }
            PathAngleArc {
                centerX: 39 * mark.u
                centerY: 33 * mark.u
                radiusX: 4.5 * mark.u
                radiusY: radiusX
                startAngle: 0
                sweepAngle: 360
            }
            PathRectangle {
                x: 25 * mark.u
                y: 43 * mark.u
                width: 14 * mark.u
                height: 3.5 * mark.u
                radius: mark.mouthRadius
            }
        }
    }
}
