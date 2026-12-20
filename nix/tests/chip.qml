// The notification centre's Chip as a toggle (shell/notifications/Chip.qml);
// run by nix/tests/notification-centre.nix.
import QtQuick
import QtTest
import "../notifications"
import ".."

TestCase {
    name: "Chip"
    width: 300
    height: 100
    visible: true
    when: windowShown

    // Never under the pointer, so its colours are the resting ones.
    Chip {
        id: resting

        x: 10
        y: 60
        active: false
        label: "Focus mode"
    }

    // The one the pointer visits.
    Chip {
        id: chip

        x: 150
        y: 20
        label: "Focus mode"
        description: "Focus mode for strata: off. Click to turn on."
    }

    SignalSpy { id: clicks; target: chip; signalName: "clicked" }

    function init() {
        resting.checked = false;
        chip.checked = false;
    }

    function test_off_is_outlined() {
        compare(resting.label, "Focus mode");
        compare(resting.color.a, 0);
        compare(resting.border.color, Theme.muted);
    }

    function test_on_is_filled_with_the_accent() {
        resting.checked = true;
        compare(resting.label, "Focus mode");
        compare(resting.color, Theme.accent);
        compare(resting.border.color, Theme.accent);
    }

    // Order matters: once the pointer is over the chip the offscreen
    // platform never reports it leaving.
    function test_hover_feedback_in_both_states() {
        mouseMove(chip, 2, 2);
        tryVerify(() => chip.hovered);
        compare(chip.color, Theme.surfaceHigh);
        chip.checked = true;
        compare(chip.color, Theme.hovered(Theme.accent));
    }

    function test_name_and_clicks() {
        compare(chip.Accessible.name, "Focus mode for strata: off. Click to turn on.");
        mouseClick(chip);
        compare(clicks.count, 1);
        chip.active = false;
        mouseClick(chip);
        compare(clicks.count, 1);
    }
}
