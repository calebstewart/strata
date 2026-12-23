// The overlay tab strip's hovered project (shell/overlay/TabStrip.qml); run
// by nix/tests/tab-strip.nix. The projects are synthetic.
import QtQuick
import QtTest
import "../overlay"
import ".."
import "../capture.js" as Capture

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
            StatusSegments.captureUses = [];
            StatusSegments.captureQuiet = false;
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

        function use(kind, app, extra) {
            return Object.assign({
                kind: kind,
                app: app,
                class: null,
                project: null,
                device: null,
                muted: false,
                target: null
            }, extra || {});
        }

        function test_captureLabels() {
            compare(Capture.label([use("mic", "Discord")]), "Microphone: Discord");
            compare(Capture.label([use("mic", "Discord"), use("camera", "Discord")]), "Camera, mic: Discord");
            compare(Capture.label([use("mic", "Discord"), use("screen", "Firefox")]), "Screen: Firefox · Mic: Discord");
            compare(Capture.label([use("mic", "Discord"), use("mic", "OBS")]), "Microphone: Discord, OBS");
            compare(Capture.label([use("screen", null)]), "Screen shared");
            compare(Capture.label([use("screen", null), use("mic", "Discord")]), "Screen shared · Mic: Discord");
            compare(Capture.label([use("mic", "Discord", { muted: true })]), "Microphone (muted): Discord");
            // One of two mics live: not muted.
            compare(Capture.label([use("mic", "Discord", { muted: true }), use("mic", "Discord")]), "Microphone: Discord");
            compare(Capture.label([use("mic", "Discord", { muted: true }), use("camera", "Discord")]), "Camera, mic (muted): Discord");
            compare(Capture.label([]), "");
        }

        function test_captureQuietOnlyForMutedMics() {
            verify(!Capture.quiet([]));
            verify(Capture.quiet([use("mic", "a", { muted: true })]));
            verify(!Capture.quiet([use("mic", "a", { muted: true }), use("camera", "a")]));
            verify(!Capture.quiet([use("mic", "a")]));
        }

        function test_shareRowsNameWhatIsShared() {
            const projects = [{ id: 1, name: "strata", color: 0 }];
            const rows = Capture.rows([
                use("mic", "Discord"),
                use("camera", "Discord", { device: "Webcam" }),
                use("screen", "Firefox", { target: { project: 1 } })
            ], projects);
            compare(rows.map(r => [r.kind, r.app, r.detail]), [["Screen", "Firefox", "strata"], ["Camera", "Discord", "Webcam"]]);
            compare(rows[0].project.id, 1);
            const target = t => Capture.target(t, projects).text;
            compare(target({ window: "Notes", class: "obsidian", project: null }), "Notes");
            compare(target({ screen: "DP-2" }), "DP-2");
            compare(target({ region: "eDP-1" }), "a region of eDP-1");
            compare(target(null), "");
            compare(Capture.rows([use("screen", null)], projects)[0].app, "An app");
            compare(Capture.micApps([use("mic", "Discord"), use("mic", null), use("camera", "Zoom")]), "Discord");
        }

        function captureLabel() {
            for (const child of strip.children) {
                for (const c of child.children) {
                    if (c.objectName === "captureLabel")
                        return c;
                }
            }
            return null;
        }

        function test_captureSegmentIsLastWithItsLabel() {
            verify(!captureLabel().parent.visible);
            compare(strip.layout.captureWidth, 0);
            StatusSegments.captureUses = [use("mic", "Discord")];
            const label = captureLabel();
            verify(label.parent.visible);
            compare(label.text, "Microphone: Discord");
            compare(label.color, Theme.error);
            // Flush against the right edge, as wide as the other fixed
            // segments, and the projects make room.
            compare(strip.layout.captureX + strip.layout.captureWidth, strip.width);
            compare(strip.layout.captureWidth, strip.layout.fixedWidth);
            verify(strip.layout.projectX(2) + strip.layout.projectWidth <= strip.layout.captureX);
        }

        function test_gapIsNoProject() {
            mouseMove(strip, slotX(1), Theme.statusLineHeight / 2);
            compare(strip.hotProject, "2");
            mouseMove(strip, strip.layout.projectX(1) - strip.layout.gap / 2, Theme.statusLineHeight / 2);
            compare(strip.hotProject, "");
        }
    }
}
