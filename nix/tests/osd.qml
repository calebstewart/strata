// The volume and brightness pill (shell/osd); run by nix/tests/osd.nix.
// `state` is driven the way Osd.qml drives it (the `show` IPC call, the
// overlay opening), with a short hold standing in for the real one; `pill`
// gets the plain values Osd.qml reads from PipeWire and the backlight.
import QtQuick
import QtTest
import "../osd"
import ".."

Rectangle {
    width: 400
    height: 200
    color: Theme.background

    OsdState {
        id: state

        hold: 150
    }

    SignalSpy {
        id: showing

        target: state
        signalName: "showing"
    }

    OsdPill {
        id: pill

        x: 20
        y: 20
    }

    TestCase {
        name: "OsdState"

        function init() {
            state.suppressed = false;
            state.hide();
            state.kind = "";
            showing.clear();
        }

        function test_a_key_shows_it_then_it_goes() {
            verify(state.show("volume"));
            compare(state.shown, true);
            compare(state.kind, "volume");
            compare(showing.count, 1);
            tryCompare(state, "shown", false, 1000);
        }

        function test_a_held_key_keeps_it_up() {
            state.show("volume");
            for (let i = 0; i < 5; i++) {
                wait(60);
                state.show("volume");
                compare(state.shown, true);
            }
            // Picked its screen once, not per key.
            compare(showing.count, 1);
            tryCompare(state, "shown", false, 1000);
        }

        function test_another_kind_swaps_in_place() {
            state.show("volume");
            state.show("brightness");
            compare(state.kind, "brightness");
            compare(state.shown, true);
            compare(showing.count, 1);
            state.show("mic");
            compare(state.kind, "mic");
        }

        function test_unknown_kind_is_ignored() {
            verify(!state.show("treble"));
            compare(state.shown, false);
            compare(state.kind, "");
        }

        function test_not_while_the_overlay_is_open() {
            state.show("volume");
            state.suppressed = true;
            compare(state.shown, false);
            verify(state.show("volume"));
            compare(state.shown, false);
            state.suppressed = false;
            compare(state.shown, false);
            state.show("volume");
            compare(state.shown, true);
        }
    }

    TestCase {
        name: "OsdPill"
        when: windowShown

        function find(name) {
            const item = findChild(pill, name);
            verify(item, name);
            return item;
        }

        function test_volume_shows_glyph_bar_and_percent() {
            pill.kind = "volume";
            pill.percent = 62;
            pill.muted = false;
            compare(find("glyph").name, "volume");
            compare(find("value").text, "62%");
            compare(find("track").visible, true);
            tryCompare(find("fill"), "width", find("track").width * 0.62);
            compare(pill.width, Theme.osdWidth);
            compare(pill.height, Theme.controlHeight);
        }

        function test_muted_keeps_the_level_and_reads_muted() {
            pill.kind = "volume";
            pill.percent = 40;
            pill.muted = true;
            compare(find("glyph").name, "mute");
            compare(find("value").text, "Muted");
            compare(find("value").color, Theme.text3);
            tryCompare(find("fill"), "width", find("track").width * 0.4);
        }

        function test_brightness() {
            pill.kind = "brightness";
            pill.percent = 100;
            pill.muted = false;
            compare(find("glyph").name, "sun");
            compare(find("value").text, "100%");
            tryCompare(find("fill"), "width", find("track").width);
        }

        function test_the_bar_keeps_its_length() {
            pill.kind = "volume";
            pill.muted = false;
            pill.percent = 5;
            const w = find("track").width;
            pill.percent = 100;
            compare(find("track").width, w);
            pill.muted = true;
            compare(find("track").width, w);
        }

        function test_over_100_fills_the_bar() {
            pill.kind = "volume";
            pill.muted = false;
            pill.percent = 130;
            compare(find("value").text, "130%");
            tryCompare(find("fill"), "width", find("track").width);
        }

        function test_unknown_level() {
            pill.kind = "volume";
            pill.muted = false;
            pill.percent = -1;
            compare(find("value").text, "--");
            tryCompare(find("fill"), "width", 0);
        }

        function test_mic_is_a_word() {
            pill.kind = "mic";
            pill.percent = 80;
            pill.muted = false;
            compare(find("glyph").name, "mic");
            compare(find("value").text, "Mic on");
            compare(find("track").visible, false);
            pill.muted = true;
            compare(find("glyph").name, "mic-off");
            compare(find("value").text, "Mic muted");
            verify(pill.width < Theme.osdWidth);
        }

        function test_mic_unknown_does_not_guess() {
            pill.kind = "mic";
            pill.percent = -1;
            pill.muted = false;
            compare(find("value").text, "Mic --");
            compare(find("value").color, Theme.text3);
        }
    }
}
