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

    // 0 hidden .. 1 shown. The strip slides down from behind the status line
    // as it opens and back up as it closes, like the overlay's shade.
    property real reveal: open ? 1 : 0

    Behavior on reveal {
        NumberAnimation {
            duration: Theme.motionNormal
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

    // Everything below the status line, clipped there, so the strip comes
    // out from behind the line and the line itself never moves: the status
    // line underneath shows through above this.
    Item {
        y: Theme.statusLineHeight
        width: parent.width
        height: parent.height - y
        clip: true

        // The peek at its open position, moved up by all of its height
        // (shadow included) while closed.
        Item {
            y: -Theme.statusLineHeight - (1 - root.reveal) * root.height
            width: parent.width
            height: root.height

            // Its top corners above the screen edge, so only the bottom
            // ones show.
            GlassPanel {
                id: glass

                y: -radius
                width: parent.width
                height: strip.height + radius
            }

            // Labels in full from the start: they slide, never fade.
            TabStrip {
                id: strip

                width: parent.width
                showAll: true
            }
        }
    }
}
