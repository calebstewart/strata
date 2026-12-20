// A peek at the status line's labels on one screen: when the pointer rests on
// the line for Theme.motionDwell, the overlay's tab strip (TabStrip) slides
// down under it on glass, with every name in full, the battery and what the
// unread and agent segments mean. Clicking a project's label switches to it.
// StatusLine owns one and decides when it is open.
//
// Input: while open, the surface takes the pointer over the strip, the line
// included, so the labels can be clicked; the windows they lie over
// (Chromium's tabs, say) cannot be until it closes. The peek stays up while
// the pointer is on the line or on the strip (`hovered`), and closes once it
// has been off both for Theme.motionFast. Closed or sliding up, it takes no
// input at all. Never keyboard focus.
import Quickshell
import Quickshell.Wayland
import QtQuick
import "overlay"

PanelWindow {
    id: root

    property bool open: false
    // The pointer is on the open strip (StatusLine keeps the peek up for it).
    readonly property bool hovered: hover.hovered

    // The project the pointer is on in the open strip, "" when none: the
    // status line underneath brightens its segment, as this surface has
    // taken the pointer from it.
    readonly property string hotProject: open ? strip.hotProject : ""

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

    // See the header: the strip while open, nothing otherwise (not even
    // while it slides up, so it never catches a click meant for a window).
    mask: open ? openMask : closedMask

    Region {
        id: openMask

        item: inputArea
    }

    Region {
        id: closedMask
    }

    // The open strip, from the top of the screen: the line and the labels,
    // not the shadow below them.
    Item {
        id: inputArea

        width: parent.width
        height: strip.height
    }

    HoverHandler {
        id: hover
    }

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
