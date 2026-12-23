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

    PowerState {
        id: power
    }

    SignalSpy {
        id: powerChanged

        target: power
        signalName: "changed"
    }

    // The charging pill (#244): when it shows and what it says.
    TestCase {
        name: "PowerState"

        function reading(fields) {
            return Object.assign({ present: true, known: true, percent: 64, full: false, charging: false, chargingNow: false, pluggedIn: false }, fields);
        }

        function charging(percent) {
            return reading({ percent: percent, charging: true, chargingNow: true, pluggedIn: true });
        }

        function init() {
            power.battery = { present: false };
            power.power = null;
            power.wasPlugged = null;
            power.charging = false;
            power.event = "";
            powerChanged.clear();
        }

        function test_the_first_reading_shows_nothing() {
            power.battery = charging(50);
            compare(powerChanged.count, 0);
            power.battery = reading({ percent: 50 });
            compare(powerChanged.count, 1);
            compare(power.event, "unplugged");
            compare(power.word, "On battery");
            compare(power.percent, 50);
            verify(!power.plugged);
        }

        function test_plugging_in_then_charging_updates_in_place() {
            power.battery = reading({});
            // UPower's pending charge, then charging, a moment later.
            power.battery = reading({ charging: true, pluggedIn: true });
            compare(powerChanged.count, 1);
            compare(power.event, "plugged");
            compare(power.word, "Charging");
            verify(power.plugged);
            power.battery = charging(64);
            compare(powerChanged.count, 1);
            compare(power.word, "Charging");
        }

        function test_charged_once_at_full() {
            power.battery = reading({});
            power.battery = charging(90);
            power.battery = charging(99);
            power.battery = reading({ percent: 100, full: true, pluggedIn: true });
            compare(powerChanged.count, 2);
            compare(power.event, "charged");
            compare(power.word, "Charged");
            compare(power.percent, 100);
            // Full again (UPower re-reports it): once per charge.
            power.battery = reading({ percent: 100, full: true, pluggedIn: true });
            power.battery = reading({ percent: 99, full: true, pluggedIn: true });
            compare(powerChanged.count, 2);
        }

        function test_charged_to_the_limit() {
            power.power = { profiles: null, charge: { enabled: true, end: 80, once: false } };
            power.battery = charging(70);
            power.battery = charging(79);
            power.battery = reading({ percent: 80, charging: true, pluggedIn: true });
            compare(powerChanged.count, 1);
            compare(power.event, "charged");
            compare(power.word, "Charged to");
            compare(power.percent, 80);
        }

        function test_plugged_in_at_the_limit_is_held_and_never_charged() {
            power.power = { profiles: null, charge: { enabled: true, end: 80, once: false } };
            power.battery = reading({ percent: 81 });
            power.battery = reading({ percent: 81, charging: true, pluggedIn: true });
            compare(power.event, "plugged");
            compare(power.word, "Plugged in · held at");
            compare(power.percent, 80);
            power.battery = reading({ percent: 80, charging: true, pluggedIn: true });
            compare(powerChanged.count, 1);
        }

        function test_plugging_in_and_out_above_the_limit() {
            // The limit turned on at 97%. The battery takes no charge and
            // reads as discharging either way: only the adapter changes.
            power.power = { profiles: null, charge: { enabled: true, end: 80, once: false } };
            power.battery = reading({ percent: 97 });
            power.battery = reading({ percent: 97, pluggedIn: true });
            compare(powerChanged.count, 1);
            compare(power.event, "plugged");
            compare(power.word, "Plugged in · not charging");
            compare(power.percent, 97);
            verify(power.plugged);
            power.battery = reading({ percent: 97 });
            compare(powerChanged.count, 2);
            compare(power.event, "unplugged");
            compare(power.word, "On battery");
            compare(power.percent, 97);
            // Running down to the limit while plugged in is no charge.
            power.battery = reading({ percent: 97, pluggedIn: true });
            power.battery = reading({ percent: 80, pluggedIn: true });
            compare(powerChanged.count, 3);
            compare(power.word, "Plugged in · held at");
        }

        function test_an_unknown_state_is_not_an_unplug() {
            power.battery = charging(64);
            // UPower's display device recomputing: state 0, neither
            // charging nor full.
            power.battery = reading({ known: false });
            power.battery = charging(64);
            compare(powerChanged.count, 0);
            // Nor is it a first reading.
            power.wasPlugged = null;
            power.battery = reading({ known: false });
            compare(power.wasPlugged, null);
            power.battery = charging(64);
            power.battery = reading({});
            compare(powerChanged.count, 1);
            compare(power.event, "unplugged");
        }

        function test_no_battery_no_pill() {
            power.battery = { present: false };
            power.battery = { present: false, pluggedIn: true };
            compare(powerChanged.count, 0);
        }
    }

    TestCase {
        name: "OsdPowerPill"
        when: windowShown

        function test_a_glyph_a_word_and_the_charge() {
            pill.kind = "power";
            pill.percent = 64;
            pill.powerWord = "Charging";
            pill.plugged = true;
            const glyph = findChild(pill, "glyph");
            const value = findChild(pill, "value");
            const amount = findChild(pill, "amount");
            compare(glyph.name, "plug");
            compare(value.text, "Charging");
            compare(value.color, Theme.foreground);
            verify(amount.visible);
            compare(amount.text, "64%");
            compare(amount.color, Theme.ok);
            verify(!findChild(pill, "track").visible);
            verify(pill.width < Theme.osdWidth);
            verify(pill.width >= value.implicitWidth + amount.implicitWidth + glyph.width);

            pill.powerWord = "On battery";
            pill.plugged = false;
            compare(glyph.name, "battery");
            compare(amount.color, Theme.foreground);

            pill.kind = "volume";
            verify(!amount.visible);
        }
    }
}
