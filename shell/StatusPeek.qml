// A peek at the status line's labels on one screen: when the pointer rests on
// the line for Theme.motionDwell, the overlay's tab strip (TabStrip) shows
// under it on glass, with every name in full, the battery and what the
// unread and agent segments mean. StatusLine owns one and decides when it is
// open; leaving the line closes it at once.
//
// For looking only: the surface takes no input at all. The pointer stays on
// the status line underneath, so its hover is what keeps the peek up, and
// clicks reach the windows the labels lie over (Chromium's tabs, say). Never
// keyboard focus.
import Quickshell
import Quickshell.Wayland
import QtQuick
import "overlay"

PanelWindow {
    id: root

    property bool open: false

    // 0 hidden .. 1 shown: the labels and glass fade in and out.
    property real reveal: open ? 1 : 0

    Behavior on reveal {
        NumberAnimation {
            duration: Theme.motionFast
            easing.type: Theme.motionEasing
        }
    }

    visible: open || reveal > 0

    anchors {
        top: true
        left: true
        right: true
    }
    implicitHeight: strip.height + glass.shadowRoom

    // Over windows and the status line, reserving no space, so the strip's
    // line lies exactly over the status line. Its glass is blurred by the
    // layer rules in nix/hm/hyprland.nix (`strata-peek`).
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
    WlrLayershell.namespace: "strata-peek"
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"

    // No input region: see the header.
    mask: Region {}

    // Its top corners above the screen edge, so only the bottom ones show.
    GlassPanel {
        id: glass

        y: -radius
        width: parent.width
        height: strip.height + radius
        opacity: root.reveal
    }

    TabStrip {
        id: strip

        width: root.width
        reveal: root.reveal
        showAll: true
    }
}
