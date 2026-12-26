// Where the scratch panel's terminals sit (ScratchPanel.qml): a FocusScope
// that keeps its last real size in `keptWidth` and `keptHeight`, for the
// terminals to take instead of filling it.
//
// Each time the panel is shown again, Quickshell makes a new layer surface,
// and the window is 0×0 until the compositor configures it. A terminal that
// followed it would shrink to one cell and grow back. QMLTermWidget's
// display keeps only what fits as it shrinks (that one cell), and nothing
// draws the rest again: the pty's size does not change (the display ignores
// a view under 2×2 cells), so tmux does not redraw. The terminal would show
// the first glyph of its first line until the next output.
import QtQuick

FocusScope {
    id: area

    property real keptWidth: 0
    property real keptHeight: 0

    function keep() {
        // Both, or neither: the window's width and height change one at a
        // time, and a size of which one side is the window's 0 is not real.
        if (width > 0 && height > 0) {
            keptWidth = width;
            keptHeight = height;
        }
    }

    onWidthChanged: keep()
    onHeightChanged: keep()
    Component.onCompleted: keep()
}
