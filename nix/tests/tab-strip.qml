// The overlay tab strip's hovered project (shell/overlay/TabStrip.qml); run
// by nix/tests/tab-strip.nix. The projects are synthetic.
import QtQuick
import QtTest
import "../overlay"
import ".."
import "../capture.js" as Capture
import "../power.js" as Power

Item {
    id: top

    width: 600
    height: 200

    TabStrip {
        id: strip

        width: parent.width
        showAll: true
    }

    // A laptop's line (1280px), where one fixed slot is 128px.
    TabStrip {
        id: laptop

        y: 100
        width: 1280
        showAll: true
    }

    TestCase {
        name: "TabStrip"
        when: windowShown

        function init() {
            StatusSegments.captureUses = [];
            StatusSegments.captureQuiet = false;
            Battery.present = false;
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
            // The location (#431), last, named when it could be.
            compare(Capture.label([use("location", "Maps")]), "Location: Maps");
            compare(Capture.label([use("location", null)]), "Location in use");
            compare(Capture.label([use("location", "Firefox"), use("mic", "Discord")]), "Mic: Discord · Location: Firefox");
            compare(Capture.label([use("location", "Firefox"), use("location", "Maps")]), "Location: Firefox, Maps");
            // strata's own recording (#434) first, with how long it has run.
            const rec = use("screen", "strata", { recording: 1000 });
            compare(Capture.label([rec], 1000 + 42 * 1000), "Recording 0:42");
            compare(Capture.label([rec]), "Recording");
            compare(Capture.label([use("mic", "Discord"), rec], 1000 + 3723 * 1000), "Recording 1:02:03 · Microphone: Discord");
            compare(Capture.rows([rec], [])[0].kind, "Recording");
            verify(Capture.rows([rec], [])[0].recording);
            verify(!Capture.rows([use("screen", "Firefox")], [])[0].recording);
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

        function captureLabel(on) {
            for (const child of (on || strip).children) {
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

        // The label of the battery segment: the FixedLabel with a "%".
        function batteryLabel(on) {
            for (const child of on.children) {
                for (const c of child.children) {
                    if (c instanceof Text && c.text.indexOf("%") >= 0)
                        return c;
                }
            }
            return null;
        }

        function test_aLongCaptureLabelTakesTheBatterySlotWhole() {
            Battery.present = true;
            StatusSegments.captureUses = [use("screen", "Firefox"), use("mic", "Discord")];
            const label = captureLabel(laptop);
            compare(label.text, "Screen: Firefox · Mic: Discord");
            // Too long for one slot, so not cut short: it reaches left into
            // the battery's slot, whose label steps aside.
            verify(label.implicitWidth > laptop.layout.captureWidth - 2 * Theme.spaceM);
            compare(label.width, label.implicitWidth);
            verify(!label.truncated);
            compare(laptop.captureCovers, "battery");
            verify(!batteryLabel(laptop).visible);
            // Its right end stays in its own slot; its left in the battery's.
            const left = label.parent.x + label.x;
            verify(left >= laptop.layout.batteryX + Theme.spaceM);
            fuzzyCompare(left + label.width, laptop.layout.captureX + laptop.layout.captureWidth - Theme.spaceM, 1);
        }

        function test_aShortCaptureLabelLeavesTheBatteryLabel() {
            Battery.present = true;
            StatusSegments.captureUses = [use("camera", "Zed")];
            const label = captureLabel(laptop);
            verify(label.implicitWidth <= laptop.layout.captureWidth - 2 * Theme.spaceM);
            compare(label.x, Theme.spaceM);
            compare(laptop.captureCovers, "");
            verify(batteryLabel(laptop).visible);
        }

        function test_withNoNeighbourALongLabelIsCutShort() {
            StatusSegments.captureUses = [use("camera", "Discord"), use("mic", "Signal")];
            // No battery, no agent, no unread: nothing to take; cut short.
            compare(laptop.captureNeighbour, "");
            compare(laptop.captureCovers, "");
            verify(captureLabel(laptop).truncated);
        }

        function test_countsEndWithTodaysFocusedTime() {
            const p = { id: 2, terminals: 3, windows: 1 };
            // Without strata-core: the counts alone.
            StrataState.connected = false;
            compare(strip.counts(p), "3 term · 1 win");
            StrataState.parts = { projectTime: { day: "2026-12-23", seconds: { "2": 5520, "3": 59, "4": 2400 } } };
            StrataState.connected = true;
            compare(strip.counts(p), "3 term · 1 win · 1h 32m");
            // Under a minute shows nothing; minutes alone under an hour; a
            // project with no windows still shows its time.
            compare(strip.counts({ id: 3, terminals: 1, windows: 0 }), "1 term");
            compare(strip.counts({ id: 4, terminals: 0, windows: 0 }), "40m");
            compare(strip.counts({ id: 5, terminals: 0, windows: 0 }), "idle");
            compare(strip.focused(3600), "1h 00m");
            StrataState.connected = false;
            StrataState.parts = {};
        }

        function test_gapIsNoProject() {
            mouseMove(strip, slotX(1), Theme.statusLineHeight / 2);
            compare(strip.hotProject, "2");
            mouseMove(strip, strip.layout.projectX(1) - strip.layout.gap / 2, Theme.statusLineHeight / 2);
            compare(strip.hotProject, "");
        }
    }

    // The battery's label with the charge limit and the profile (#244).
    TestCase {
        name: "BatteryLabel"

        function battery(fields) {
            return Object.assign({ percent: 78, full: false, charging: false, chargingNow: false, pluggedIn: false, timeToFull: 0, timeToEmpty: 18600 }, fields);
        }

        function part(active, charge) {
            return { profiles: active ? { active: active } : null, charge: charge ?? null };
        }

        function test_the_profile_only_when_not_balanced() {
            compare(Power.peekLabel(battery({}), null), "78% · 5h 10m");
            compare(Power.peekLabel(battery({}), part("balanced")), "78% · 5h 10m");
            compare(Power.peekLabel(battery({}), part("power-saver")), "78% · 5h 10m · power saver");
            compare(Power.peekLabel(battery({ percent: 8, timeToEmpty: 840 }), part("performance")), "8% · 14 min left · performance");
        }

        function test_held_at_the_limit_and_charging_to_full_once() {
            const limit = { enabled: true, end: 80, once: false };
            compare(Power.peekLabel(battery({ percent: 80, charging: true, pluggedIn: true }), part("balanced", limit)), "80% · held at limit");
            // Pending charge under the limit is about to charge, not held.
            compare(Power.peekLabel(battery({ percent: 50, charging: true, pluggedIn: true }), part("balanced", limit)), "50% · charging");
            compare(Power.peekLabel(battery({ percent: 64, charging: true, chargingNow: true, pluggedIn: true, timeToFull: 3900 }), part(null, limit)), "64% · full in 1h 5m");
            const once = { enabled: false, end: 80, once: true };
            compare(Power.peekLabel(battery({ percent: 91, charging: true, chargingNow: true, pluggedIn: true, timeToFull: 1500 }), part(null, once)), "91% · full in 25 min · to 100%");
            compare(Power.peekLabel(battery({ percent: 100, charging: false, full: true, pluggedIn: true }), part(null, once)), "100% · full");
            // Above the limit (turned on at 97%): plugged in, the battery
            // neither charging nor full, it may even read as discharging.
            compare(Power.peekLabel(battery({ percent: 97, pluggedIn: true, timeToEmpty: 0 }), part(null, limit)), "97% · above limit");
            compare(Power.peekLabel(battery({ percent: 97, timeToEmpty: 30000 }), part(null, limit)), "97% · 8h 20m");
            verify(Power.held(battery({ percent: 79, pluggedIn: true }), part(null, limit)));
            verify(!Power.held(battery({ percent: 79, pluggedIn: true, chargingNow: true }), part(null, limit)));
            verify(!Power.held(battery({ percent: 79, pluggedIn: true }), part(null, once)));
        }
    }
}
