// The overlay tab strip's hovered project (shell/overlay/TabStrip.qml); run
// by nix/tests/tab-strip.nix. The projects are synthetic.
import QtQuick
import QtTest
import "../overlay"
import ".."

Item {
    id: top

    width: 600
    height: 200

    TabStrip {
        id: strip

        width: parent.width
        showAll: true
    }

    TestCase {
        name: "TabStrip"
        when: windowShown

        function init() {
            StatusSegments.projects = [
                { id: 1, name: "a", color: 0, active: true, open: true },
                { id: 2, name: "b", color: 1, active: false, open: true },
                { id: 3, name: "c", color: 2, active: false, open: true }
            ];
            mouseMove(top, -5, -5);
        }

        function slotX(i) {
            return strip.layout.projectX(i) + strip.layout.projectWidth / 2;
        }

        function test_hotProjectFollowsPointer() {
            compare(strip.hotProject, "");
            // On the coloured line itself, the part the peek clips from view.
            mouseMove(strip, slotX(1), Theme.statusLineHeight / 2);
            compare(strip.hotProject, "2");
            // Onto another project: the highlight moves.
            mouseMove(strip, slotX(2), Theme.statusLineHeight / 2);
            compare(strip.hotProject, "3");
            // On the label below the line: the same project.
            mouseMove(strip, slotX(0), strip.labelTop + 2);
            compare(strip.hotProject, "1");
            // Off the strip: cleared.
            mouseMove(top, -5, -5);
            compare(strip.hotProject, "");
        }

        function test_gapIsNoProject() {
            mouseMove(strip, slotX(1), Theme.statusLineHeight / 2);
            compare(strip.hotProject, "2");
            mouseMove(strip, strip.layout.projectX(1) - strip.layout.gap / 2, Theme.statusLineHeight / 2);
            compare(strip.hotProject, "");
        }
    }
}
