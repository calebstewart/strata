// The overlay's show, hide and pinned rules (shell/overlay/OverlayState.qml);
// run by nix/tests/overlay-state.nix. `overlay` has a short hold delay in
// place of one a home sets; `instant` keeps the default, 0, which shows on
// the press itself; `press`/`release` are the held key, `pointer*`/`interact`/`pin` what
// a tile reports, and `close` Escape, focus loss or the `close` IPC call.
import QtQuick
import QtTest
import "../overlay"

Item {
    id: top

    OverlayState {
        id: overlay

        holdDelay: 50
        maxVisible: 300
    }

    OverlayState {
        id: instant

        maxVisible: 300
    }

    TestCase {
        name: "OverlayState"

        function init() {
            overlay.close();
            instant.close();
        }

        function held() {
            overlay.press();
            tryCompare(overlay, "shown", true);
        }

        function test_holdDelay() {
            overlay.press();
            compare(overlay.shown, false);
            tryCompare(overlay, "shown", true);
            overlay.release();
            compare(overlay.shown, false);
        }

        function test_chordNeverShows() {
            overlay.press();
            overlay.release();
            wait(overlay.holdDelay * 2);
            compare(overlay.shown, false);
        }

        function test_releaseMidDragWaitsForButton() {
            held();
            overlay.pointerPressed();
            overlay.release();
            compare(overlay.shown, true);
            overlay.interact();
            overlay.pointerReleased();
            tryCompare(overlay, "shown", false);
        }

        function test_heldAgainDuringDragStays() {
            held();
            overlay.pointerPressed();
            overlay.release();
            overlay.press();
            overlay.pointerReleased();
            wait(overlay.holdDelay * 2);
            compare(overlay.shown, true);
            overlay.release();
            compare(overlay.shown, false);
        }

        function test_clickThatPinsAsButtonComesUpKeepsShade() {
            held();
            overlay.pointerPressed();
            overlay.release();
            // A list opens on the click, as the button comes up.
            overlay.pointerReleased();
            overlay.pin();
            wait(0);
            compare(overlay.shown, true);
            compare(overlay.pinned, true);
        }

        function test_clickWithoutDragHidesOnRelease() {
            held();
            overlay.pointerPressed();
            overlay.pointerReleased();
            overlay.release();
            compare(overlay.shown, false);
        }

        function test_interactionRestartsSafetyTimeout() {
            held();
            for (let i = 0; i < 4; i++) {
                wait(overlay.maxVisible / 2);
                overlay.interact();
            }
            compare(overlay.shown, true);
            tryCompare(overlay, "shown", false, overlay.maxVisible * 3);
        }

        function test_safetyTimeoutUnpinned() {
            held();
            tryCompare(overlay, "shown", false, overlay.maxVisible * 3);
        }

        function test_pinnedIgnoresKeyAndTimeout() {
            held();
            overlay.pin();
            overlay.release();
            compare(overlay.shown, true);
            overlay.press();
            overlay.release();
            wait(overlay.maxVisible * 2);
            compare(overlay.shown, true);
            compare(overlay.pinned, true);
        }

        // interact() restarts the safety timer by hand; pinning afterwards
        // must still stop it.
        function test_pinAfterInteractStopsTimeout() {
            held();
            overlay.interact();
            overlay.pointerPressed();
            overlay.pin();
            overlay.release();
            overlay.pointerReleased();
            wait(overlay.maxVisible * 2);
            compare(overlay.shown, true);
            compare(overlay.pinned, true);
        }

        function test_closeEndsPinned() {
            held();
            overlay.pin();
            overlay.release();
            overlay.close();
            compare(overlay.shown, false);
            compare(overlay.pinned, false);
            // The next hold is the glance again.
            held();
            compare(overlay.pinned, false);
            overlay.release();
            compare(overlay.shown, false);
        }

        function test_pinNeedsShade() {
            overlay.pin();
            compare(overlay.pinned, false);
            overlay.pointerPressed();
            compare(overlay.pointerDown, false);
        }

        function test_closeDuringHoldDelay() {
            overlay.press();
            overlay.close();
            wait(overlay.holdDelay * 2);
            compare(overlay.shown, false);
        }

        function test_openAndToggle() {
            overlay.show();
            compare(overlay.shown, true);
            overlay.toggle();
            compare(overlay.shown, false);
            overlay.toggle();
            compare(overlay.shown, true);
        }

        function test_showingBeforeShown() {
            let seen = null;
            const f = () => seen = overlay.shown;
            overlay.showing.connect(f);
            overlay.show();
            overlay.showing.disconnect(f);
            compare(seen, false);
        }
    
        // No delay is the default, and the press shows the shade before it
        // returns: no timer tick in between.
        function test_noDelayShowsOnPress() {
            compare(instant.holdDelay, 0);
            instant.press();
            compare(instant.shown, true);
            instant.release();
            compare(instant.shown, false);
        }

        function test_noDelayShowingBeforeShown() {
            let seen = null;
            const f = () => seen = instant.shown;
            instant.showing.connect(f);
            instant.press();
            instant.showing.disconnect(f);
            compare(seen, false);
            compare(instant.shown, true);
        }

        function test_noDelayPressWhileShownKeepsIt() {
            let showings = 0;
            const f = () => showings++;
            instant.showing.connect(f);
            instant.press();
            instant.press();
            instant.showing.disconnect(f);
            compare(showings, 1);
            compare(instant.shown, true);
        }

        function test_noDelayReleaseMidDragWaitsForButton() {
            instant.press();
            instant.pointerPressed();
            instant.release();
            compare(instant.shown, true);
            instant.pointerReleased();
            tryCompare(instant, "shown", false);
        }

        function test_noDelayHeldAgainDuringDragStays() {
            instant.press();
            instant.pointerPressed();
            instant.release();
            instant.press();
            instant.pointerReleased();
            wait(0);
            compare(instant.shown, true);
            instant.release();
            compare(instant.shown, false);
        }

        function test_noDelayPinnedIgnoresKey() {
            instant.press();
            instant.pin();
            instant.release();
            instant.press();
            instant.release();
            compare(instant.shown, true);
            compare(instant.pinned, true);
            instant.close();
            compare(instant.shown, false);
        }

        // A close while the key is still down (a chord moved focus) stays
        // closed until the next press.
        function test_noDelayCloseWhileHeld() {
            instant.press();
            instant.close();
            wait(50);
            compare(instant.shown, false);
            instant.release();
            instant.press();
            compare(instant.shown, true);
        }
    }
}
