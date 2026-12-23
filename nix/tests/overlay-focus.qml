// Focus mode in the overlay's Notifications box (shell/overlay/FocusBadge);
// run by nix/tests/overlay-focus.nix. `badge` gets the `notifications` part
// and the focused project the way NotificationsSection feeds it.
import QtQuick
import QtTest
import "../overlay"
import ".."

Rectangle {
    width: 400
    height: 100
    color: Theme.background

    FocusBadge {
        id: badge

        x: 20
        y: 20
    }

    TestCase {
        name: "FocusBadge"
        when: windowShown

        function child(name) {
            return findChild(badge, name);
        }

        function init() {
            badge.notes = null;
            badge.project = null;
            badge.maxWidth = Infinity;
        }

        function test_a_narrow_heading_elides_the_label() {
            badge.project = 3;
            badge.notes = { focus: ["3", "5"], focusUntil: {} };
            const full = badge.implicitWidth;
            compare(badge.width, full);
            badge.maxWidth = full - 30;
            compare(badge.width, full - 30);
            const label = child("label");
            verify(label.truncated);
            verify(label.width < label.implicitWidth);
            // The count stays, inside the pill.
            const others = child("others");
            verify(others.visible);
            verify(others.mapToItem(badge, others.width, 0).x <= badge.width);
        }

        function test_timed_focus_says_until_when() {
            const end = new Date(2026, 11, 23, 15, 30).getTime();
            badge.project = 3;
            badge.notes = { focus: ["3"], focusUntil: { "3": end } };
            verify(badge.visible);
            compare(badge.until, end);
            compare(child("label").text, "Focus · until " + Qt.formatTime(new Date(end), Theme.clockFormat));
            verify(!child("others").visible);
            verify(badge.width > 0);
        }

        function test_focus_without_a_timer() {
            badge.project = 3;
            badge.notes = { focus: ["3"], focusUntil: { "3": null } };
            verify(badge.visible);
            compare(badge.until, null);
            compare(child("label").text, "Focus · until turned off");
            // No focusUntil at all reads the same.
            badge.notes = { focus: ["3"] };
            compare(child("label").text, "Focus · until turned off");
        }

        function test_numeric_ids_match() {
            badge.project = 3;
            badge.notes = { focus: [3], focusUntil: {} };
            verify(badge.visible);
        }

        function test_off_shows_nothing() {
            badge.project = 3;
            badge.notes = { focus: [], focusUntil: {} };
            verify(!badge.visible);
        }

        function test_other_projects_are_counted() {
            badge.project = 3;
            badge.notes = { focus: ["3", "5", "8"], focusUntil: {} };
            compare(badge.others, 2);
            verify(child("others").visible);
            compare(child("others").text, "+2");
        }

        function test_only_other_projects_in_focus_shows_nothing() {
            badge.project = 3;
            badge.notes = { focus: ["5", "8"], focusUntil: {} };
            verify(!badge.visible);
            compare(badge.others, 0);
        }

        function test_no_focused_project_shows_nothing() {
            badge.notes = { focus: ["3"], focusUntil: {} };
            verify(!badge.visible);
        }

        function test_core_down_shows_nothing() {
            badge.project = 3;
            badge.notes = null;
            verify(!badge.visible);
        }

        function test_a_timer_running_out_hides_it() {
            badge.project = 3;
            badge.notes = { focus: ["3"], focusUntil: { "3": Date.now() + 60000 } };
            verify(badge.visible);
            // strata-core drops the project when its time is up.
            badge.notes = { focus: [], focusUntil: {} };
            verify(!badge.visible);
        }
    }
}
