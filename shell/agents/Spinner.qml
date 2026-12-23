// A status dot that turns while something works: three quarters of a ring,
// rotating once every two pulses. Sized like Theme.dotSize unless set.
import QtQuick
import ".."

Item {
    id: spinner

    property color color: Theme.accent
    property bool running: true

    implicitWidth: Theme.dotSize + Theme.hairline * 2
    implicitHeight: implicitWidth

    Canvas {
        id: ring

        anchors.fill: parent
        onPaint: {
            const ctx = getContext("2d");
            ctx.reset();
            const line = Math.max(Theme.hairline * 1.5, width / 5);
            ctx.lineWidth = line;
            ctx.lineCap = "round";
            ctx.strokeStyle = spinner.color;
            ctx.beginPath();
            ctx.arc(width / 2, height / 2, (Math.min(width, height) - line) / 2, 0, Math.PI * 1.5);
            ctx.stroke();
        }

        RotationAnimator on rotation {
            from: 0
            to: 360
            duration: Theme.motionPulse * 2
            loops: Animation.Infinite
            running: spinner.running && spinner.visible && !Theme.reducedMotion
        }
    }

    onColorChanged: ring.requestPaint()
    onWidthChanged: ring.requestPaint()
}
