// The lock screen's volume and brightness pill (shell/lock/LockPill.qml); run
// by nix/tests/lock-osd.nix. `osd` stands in for LockOsd.qml with the values
// it gives each lock surface; `here` and `there` are two screens' pills.
import QtQuick
import QtTest
import ".."

Rectangle {
    width: 800
    height: 200
    color: Theme.background

    QtObject {
        id: osd

        property string kind: "volume"
        property bool shown: false
        property int percent: 45
        property bool muted: false
        property string screenName: ""
    }

    LockPill {
        id: here

        osd: osd
        screenName: "DP-1"
    }

    LockPill {
        id: there

        x: 400
        osd: osd
        screenName: "eDP-1"
    }

    LockPill {
        id: none

        y: 100
        screenName: "DP-1"
    }

    TestCase {
        name: "LockPill"
        when: windowShown

        function init() {
            osd.shown = false;
            osd.kind = "volume";
            osd.percent = 45;
            osd.muted = false;
            osd.screenName = "";
            tryCompare(here, "visible", false, 2000);
            tryCompare(there, "visible", false, 2000);
        }

        function find(pill, name) {
            const item = findChild(pill, name);
            verify(item, name);
            return item;
        }

        function test_shows_only_on_the_picked_screen() {
            osd.screenName = "DP-1";
            osd.shown = true;
            compare(here.shown, true);
            compare(there.shown, false);
            tryCompare(here.children[0], "opacity", 1, 2000);
            compare(there.visible, false);
            compare(find(here, "value").text, "45%");
        }

        function test_follows_the_level() {
            osd.screenName = "eDP-1";
            osd.shown = true;
            osd.kind = "brightness";
            osd.percent = 70;
            compare(there.shown, true);
            compare(find(there, "glyph").name, "sun");
            compare(find(there, "value").text, "70%");
            osd.kind = "volume";
            osd.muted = true;
            compare(find(there, "glyph").name, "mute");
            compare(find(there, "value").text, "Muted");
        }

        function test_fades_out_when_it_goes() {
            osd.screenName = "DP-1";
            osd.shown = true;
            tryCompare(here.children[0], "opacity", 1, 2000);
            osd.shown = false;
            compare(here.shown, false);
            tryCompare(here, "visible", false, 2000);
        }

        function test_moves_to_the_next_screen() {
            osd.screenName = "DP-1";
            osd.shown = true;
            osd.screenName = "eDP-1";
            compare(here.shown, false);
            compare(there.shown, true);
        }

        function test_nothing_without_the_lock_osd() {
            osd.screenName = "DP-1";
            osd.shown = true;
            compare(none.shown, false);
            compare(none.visible, false);
        }

        // A surface whose screen has no name yet never matches an unnamed pick.
        function test_unnamed_screens_never_match() {
            here.screenName = "";
            osd.shown = true;
            compare(here.shown, false);
            here.screenName = "DP-1";
        }
    }
}
