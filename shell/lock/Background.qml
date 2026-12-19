// The lock screen's background: a radial gradient made from the palette
// alone. There is no screen capture and no blur: ext-session-lock hides the
// desktop from the lock client, and capturing it first would put what was
// on screen into this process.
//
// The mockup's `radial-gradient(120% 90% at 30% 20%, ...)`: an ellipse with
// radii of 1.2 widths and 0.9 heights, centred 30% across and 20% down,
// going from the accent blended into `background`, through `background`, to
// a darker crust. QtQuick.Shapes only draws circular gradients, so this one
// is drawn as a circle of the horizontal radius and squashed vertically.
//
// LockSurface loads this file through a Loader, so if it ever failed to load
// the surface would still come up, on flat `background`.
import QtQuick
import QtQuick.Shapes

Item {
    id: root

    // `a` moved `t` of the way towards `b`, opaque.
    function mix(a: color, b: color, t: real): color {
        return Qt.rgba(a.r + (b.r - a.r) * t, a.g + (b.g - a.g) * t, a.b + (b.b - a.b) * t, 1);
    }

    readonly property color glow: mix(Theme.background, Theme.accent, 0.14)
    readonly property color crust: mix(Theme.background, "black", 0.42)

    readonly property real centreX: width * 0.3
    readonly property real centreY: height * 0.2
    readonly property real radiusX: width * 1.2
    readonly property real radiusY: height * 0.9
    // The vertical squash: drawn at radiusX, shown at radiusY.
    readonly property real squash: radiusX > 0 ? radiusY / radiusX : 1

    clip: true

    Shape {
        id: shape

        // Sized and placed so that, once squashed about centreY, it covers
        // the whole screen.
        y: root.centreY - root.centreY / root.squash
        width: root.width
        height: root.height / root.squash

        transform: Scale {
            origin.y: root.centreY - shape.y
            yScale: root.squash
        }

        ShapePath {
            strokeColor: "transparent"
            strokeWidth: 0

            fillGradient: RadialGradient {
                centerX: root.centreX
                centerY: root.centreY - shape.y
                centerRadius: root.radiusX
                focalX: centerX
                focalY: centerY

                GradientStop {
                    position: 0
                    color: root.glow
                }
                GradientStop {
                    position: 0.55
                    color: Theme.background
                }
                GradientStop {
                    position: 1
                    color: root.crust
                }
            }

            startX: 0
            startY: 0

            PathLine {
                x: shape.width
                y: 0
            }
            PathLine {
                x: shape.width
                y: shape.height
            }
            PathLine {
                x: 0
                y: shape.height
            }
            PathLine {
                x: 0
                y: 0
            }
        }
    }
}
