// The agent host's chip and popover (shell/agents/HostChip.qml,
// HostPopover.qml); run by nix/tests/host-chip.nix.
import QtQuick
import QtTest
import "../agents"
import ".."

Rectangle {
    id: root

    width: 900
    height: 600
    color: Theme.background

    readonly property string oldBuild: "/nix/store/0123456789abcdfghijklmnpqrsvwxyz-strata-sidecar-0.1.0"
    readonly property string newBuild: "/nix/store/zyxwvsrqpnmlkjihgfdcba9876543210-strata-sidecar-0.1.0"

    function host(stale, gaveUp) {
        StrataState.parts = {
            agentHost: {
                attached: true,
                build: oldBuild,
                expected: newBuild,
                stale: stale,
                gaveUp: gaveUp,
                notice: !stale ? null : gaveUp ? "Agent host is out of date, and restarting it did not update it: see journalctl --user -u strata-sidecar" : "Agent host is out of date: restarts when agents are idle"
            }
        };
    }

    Row {
        x: 400
        y: 20

        HostChip {
            id: chip

            onClicked: pop.toggle(chip)
        }
    }

    HostPopover {
        id: pop

        keyboard: false
    }

    SignalSpy {
        id: closes

        target: pop
        signalName: "closed"
    }

    TestCase {
        name: "HostChip"
        when: windowShown

        function init() {
            pop.close();
            pop.peeking = false;
            chip.compact = false;
            closes.clear();
            root.host(false, false);
        }

        function test_hidden_while_up_to_date() {
            verify(!chip.visible);
            StrataState.parts = {};
            verify(!chip.visible);
        }

        function test_stale_is_quiet_and_folds_to_its_spinner() {
            root.host(true, false);
            verify(chip.visible);
            verify(!chip.gaveUp);
            compare(chip.label, "host restarts when idle");
            verify(!chip.iconOnly);
            const full = chip.width;
            fuzzyCompare(chip.fullWidth, full, 1);
            chip.compact = true;
            verify(chip.iconOnly);
            compare(chip.label, "");
            verify(chip.width < full / 4, "folded to " + chip.width + " from " + full);
            // Folded, it measures what it would take unfolded.
            fuzzyCompare(chip.fullWidth, full, 1);
        }

        function test_failed_keeps_a_short_label() {
            root.host(true, true);
            verify(chip.gaveUp);
            compare(chip.label, "host update failed");
            chip.compact = true;
            verify(!chip.iconOnly);
            compare(chip.label, "update failed");
        }

        function test_gave_up_counts_only_while_stale() {
            root.host(false, true);
            verify(!chip.gaveUp);
            verify(!pop.gaveUp);
        }

        function test_a_click_opens_the_popover_and_another_closes_it() {
            root.host(true, true);
            waitForRendering(chip);
            mouseClick(chip);
            verify(pop.open);
            verify(pop.gaveUp);
            // Hung under the chip, right edges aligned.
            const corner = chip.mapToItem(pop, chip.width, chip.height);
            compare(pop.at.x, corner.x);
            compare(pop.at.y, corner.y);
            // The outside area takes the next press, the chip's own too.
            mouseClick(chip);
            verify(!pop.open);
            compare(closes.count, 1);
        }

        function test_it_closes_once_the_host_is_up_to_date() {
            root.host(true, false);
            pop.show(chip);
            verify(pop.open);
            root.host(false, false);
            verify(!pop.open);
            compare(closes.count, 1);
        }

        function test_peek_is_a_tooltip_without_the_outside_area() {
            root.host(true, false);
            waitForRendering(chip);
            pop.peek(chip, true);
            verify(pop.visible);
            verify(!pop.open);
            // The click still reaches the chip.
            mouseClick(chip);
            verify(pop.open);
        }

        function test_builds_read_apart() {
            compare(pop.buildName(root.oldBuild), "strata-sidecar-0.1.0 (0123456)");
            compare(pop.buildName(root.newBuild), "strata-sidecar-0.1.0 (zyxwvsr)");
            compare(pop.buildName(null), "none reported");
            compare(pop.buildName("/opt/strata-sidecar"), "strata-sidecar");
        }
    }
}
