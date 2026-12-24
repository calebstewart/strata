// A history as a line (with a fill under it) or as bars, newest at the
// right, for the system monitor's charts. `values` are drawn against
// `max`: 0..1 shares by default. A short history fills in from the right.
import QtQuick

Canvas {
    id: spark

    property var values: []
    property real max: 1
    property color color: "white"
    property bool fill: true
    // Bars instead of a line, the newest brightest.
    property bool bars: false
    // How many values the width holds.
    property int slots: 60

    onValuesChanged: requestPaint()
    onMaxChanged: requestPaint()
    onColorChanged: requestPaint()
    onWidthChanged: requestPaint()
    onHeightChanged: requestPaint()

    onPaint: {
        const ctx = getContext("2d");
        ctx.reset();
        const v = values ?? [];
        if (v.length === 0 || width <= 0 || height <= 0)
            return;
        const step = width / Math.max(1, slots - 1);
        const y = x => height - Math.max(0, Math.min(1, x / (max > 0 ? max : 1))) * height;
        const x0 = width - (v.length - 1) * step;
        if (bars) {
            const w = Math.max(1, width / slots - 1);
            for (let i = 0; i < v.length; i++) {
                ctx.globalAlpha = 0.25 + 0.75 * (i + 1) / v.length;
                ctx.fillStyle = color;
                const top = y(v[i]);
                ctx.fillRect(width - (v.length - i) * (width / slots), top, w, height - top);
            }
            return;
        }
        ctx.beginPath();
        ctx.moveTo(x0, y(v[0]));
        for (let i = 1; i < v.length; i++)
            ctx.lineTo(x0 + i * step, y(v[i]));
        ctx.lineWidth = 1.5;
        ctx.strokeStyle = color;
        ctx.stroke();
        if (fill && v.length > 1) {
            ctx.lineTo(width, height);
            ctx.lineTo(x0, height);
            ctx.closePath();
            ctx.globalAlpha = 0.18;
            ctx.fillStyle = color;
            ctx.fill();
        }
    }
}
