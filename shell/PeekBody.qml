// What StatusPeek shows: the glass and the overlay's tab strip, sliding down
// from behind the status line, plus the input over the line itself. Split
// from the window so it can be tested without one (nix/tests/peek-body.nix).
//
// The strip is clipped below the status line so it comes out from behind the
// line, and Qt Quick delivers no input outside a clip. So the line's own
// part of the strip (the 3px of colour, which the status line underneath
// shows) cannot be hovered or clicked through the strip; it is taken here,
// above the clip, and handed to the strip as `linePointer` so its label
// lights up with the line.
import QtQuick
import "overlay"

Item {
    id: root

    // 0 hidden .. 1 shown.
    property real reveal: 1
    // The project the pointer is on, on its line or its label; "" when none.
    readonly property string hotProject: strip.hotProject
    readonly property alias layout: strip.layout
    // Height of the strip itself, the part that takes input.
    readonly property real stripHeight: strip.height

    implicitHeight: strip.height + glass.shadowRoom

    // The line, unclipped: one target over the whole width, which finds the
    // project under the pointer. Clicking it switches project, like its
    // label.
    MouseArea {
        id: line

        z: 1
        width: parent.width
        height: Theme.statusLineHeight
        hoverEnabled: true

        // The project whose slot the pointer is on, "" in a gap or off it.
        readonly property string project: {
            if (!containsMouse)
                return "";
            for (let i = 0; i < StatusSegments.projects.length; i++) {
                const x = strip.layout.projectX(i);
                if (mouseX >= x && mouseX < x + strip.layout.projectWidth)
                    return String(StatusSegments.projects[i].id);
            }
            return "";
        }

        onClicked: if (project !== "")
            StrataState.call("project.open", {
                project: project
            })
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
            y: -Theme.statusLineHeight - (1 - Theme.moved(root.reveal)) * root.height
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
                linePointer: line.project
            }
        }
    }
}
