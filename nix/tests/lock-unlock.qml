// The lock screen's unlock wait (shell/lock/UnlockSequence.qml); run by
// nix/tests/lock-unlock.nix. shell.qml unlocks on `finished`, so what is
// checked is when that fires: never before the delay, exactly once per
// begin(), never after cancel(), at once in safe mode (delay 0), and with
// `unlocking` still true while it runs, so Auth never comes back on between
// the authenticated attempt and the unlock. The gate (Hyprland drawing the
// desktop under the lock, for the desktop fade) holds the fade's start, and
// a gate that never opens is given up on.
import QtQuick
import QtTest
import "../lock"

Item {
    id: top

    property int finishes: 0
    property var unlockingDuringFinish: []

    UnlockSequence {
        id: sequence

        delay: 150
        onFinished: {
            top.finishes += 1;
            top.unlockingDuringFinish.push(unlocking);
        }
    }

    TestCase {
        name: "UnlockSequence"

        function init() {
            sequence.cancel();
            sequence.delay = 150;
            sequence.gate = true;
            sequence.gateTimeout = 300;
            top.finishes = 0;
            top.unlockingDuringFinish = [];
        }

        function test_waitsForTheDelay() {
            const started = Date.now();
            sequence.begin();
            compare(sequence.unlocking, true);
            compare(sequence.fading, true);
            compare(top.finishes, 0);
            wait(80);
            compare(top.finishes, 0, "finished before the delay");
            tryCompare(top, "finishes", 1, 1000);
            verify(Date.now() - started >= 150, "finished after " + (Date.now() - started) + " ms");
            compare(sequence.unlocking, false);
            compare(top.unlockingDuringFinish, [true]);
        }

        function test_finishesOnce() {
            sequence.begin();
            wait(100);
            // A second authenticated signal neither restarts the clock nor
            // unlocks twice.
            sequence.begin();
            tryCompare(top, "finishes", 1, 1000);
            wait(300);
            compare(top.finishes, 1);
        }

        function test_cancelNeverFinishes() {
            sequence.begin();
            wait(50);
            sequence.cancel();
            compare(sequence.unlocking, false);
            wait(300);
            compare(top.finishes, 0);
            // A later authentication starts a whole new wait.
            sequence.begin();
            tryCompare(top, "finishes", 1, 1000);
        }

        function test_gateHoldsTheFade() {
            sequence.gate = false;
            sequence.begin();
            compare(sequence.unlocking, true);
            compare(sequence.fading, false);
            wait(100);
            compare(sequence.fading, false);
            const opened = Date.now();
            sequence.gate = true;
            compare(sequence.fading, true);
            tryCompare(top, "finishes", 1, 1000);
            verify(Date.now() - opened >= 150, "the fade got only " + (Date.now() - opened) + " ms");
        }

        function test_gateThatNeverOpensIsGivenUp() {
            sequence.gate = false;
            sequence.gateTimeout = 100;
            sequence.begin();
            tryCompare(sequence, "fading", true, 1000);
            tryCompare(top, "finishes", 1, 1000);
        }

        function test_cancelWhileGated() {
            sequence.gate = false;
            sequence.begin();
            sequence.cancel();
            sequence.gate = true;
            compare(sequence.fading, false);
            wait(500);
            compare(top.finishes, 0);
        }

        function test_safeModeFinishesAtOnce() {
            sequence.delay = 0;
            sequence.begin();
            compare(top.finishes, 1);
            compare(sequence.unlocking, false);
            compare(top.unlockingDuringFinish, [true]);
        }
    }
}
