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

        // strata's own sound level (#425): the bell, the bar, the percent.
        function test_sounds_is_a_bell() {
            verify(state.show("sounds"));
            compare(state.kind, "sounds");
            pill.kind = "sounds";
            pill.percent = 65;
            pill.muted = false;
            compare(find("glyph").name, "bell");
            compare(find("value").text, "65%");
            compare(find("track").visible, true);
            compare(pill.width, Theme.osdWidth);
            pill.muted = true;
            compare(find("glyph").name, "bell-off");
            compare(find("value").text, "Muted");
            tryCompare(find("fill"), "width", find("track").width * 0.65);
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
            power.charged = false;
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

        function test_charged_to_the_limit_once_while_the_firmware_flips() {
            power.power = { profiles: null, charge: { enabled: true, end: 80, once: false } };
            power.battery = reading({ percent: 70 });
            power.battery = charging(70);
            power.battery = charging(79);
            power.battery = reading({ percent: 79, charging: true, pluggedIn: true });
            compare(powerChanged.count, 2);
            compare(power.event, "charged");
            // Held at the limit, the battery reads charging, discharging and
            // pending charge in turn, every few seconds: no pill.
            for (let i = 0; i < 3; i++) {
                power.battery = charging(79);
                power.battery = reading({ percent: 79, pluggedIn: true });
                power.battery = reading({ percent: 80, charging: true, pluggedIn: true });
            }
            compare(powerChanged.count, 2);
            // Plugged in again after an unplug: charged again, once.
            power.battery = reading({ percent: 79 });
            power.battery = charging(79);
            power.battery = reading({ percent: 80, charging: true, pluggedIn: true });
            compare(powerChanged.count, 5);
            compare(power.event, "charged");
            power.battery = charging(79);
            power.battery = reading({ percent: 80, charging: true, pluggedIn: true });
            compare(powerChanged.count, 5);
        }

        function test_charged_at_full_once_through_a_top_up() {
            power.battery = reading({});
            power.battery = charging(99);
            power.battery = reading({ percent: 100, full: true, pluggedIn: true });
            compare(powerChanged.count, 2);
            // A top-up: charging a moment, full again.
            power.battery = charging(99);
            power.battery = reading({ percent: 100, full: true, pluggedIn: true });
            compare(powerChanged.count, 2);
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

    FocusState {
        id: focus

        names: ({ "1": "strata", "2": "dotfiles" })
    }

    SignalSpy {
        id: focusChanged

        target: focus
        signalName: "changed"
    }

    SignalSpy {
        id: chipSeen

        target: focus
        signalName: "chipSeen"
    }

    // The focus pill (#248): when it shows and what it says.
    TestCase {
        name: "FocusState"

        function part(focusList, until) {
            return { focus: focusList, focusUntil: until ?? {}, history: [] };
        }

        function init() {
            focus.notes = null;
            focus.current = 1;
            focus.chipProject = "";
            focus.chipAt = 0;
            focusChanged.clear();
            chipSeen.clear();
        }

        function test_the_first_part_shows_nothing() {
            focus.notes = part(["1"]);
            compare(focusChanged.count, 0);
            // Nor does strata-core coming back with focus already on.
            focus.notes = null;
            focus.notes = part(["1", "2"]);
            compare(focusChanged.count, 0);
        }

        function test_on_and_off_for_the_focused_project() {
            focus.notes = part([]);
            const until = new Date(2026, 11, 23, 15, 30).getTime();
            focus.notes = part(["1"], { "1": until });
            compare(focusChanged.count, 1);
            verify(focus.active);
            compare(focus.word, "Focus on");
            compare(focus.detail, "until " + Qt.formatTime(new Date(until), Theme.clockFormat));
            // The timer runs out.
            focus.notes = part([]);
            compare(focusChanged.count, 2);
            verify(!focus.active);
            compare(focus.word, "Focus off");
            compare(focus.detail, "");
            focus.notes = part(["1"]);
            compare(focus.detail, "until turned off");
        }

        function test_another_project_is_named() {
            focus.notes = part([]);
            focus.notes = part(["2"]);
            compare(focusChanged.count, 1);
            compare(focus.project, "2");
            compare(focus.detail, "dotfiles · until turned off");
            focus.notes = part([]);
            compare(focus.detail, "dotfiles");
        }

        function test_other_changes_show_nothing() {
            focus.notes = part(["1"], { "1": 5000 });
            focus.notes = Object.assign(part(["1"], { "1": 5000 }), { unread: 3 });
            compare(focusChanged.count, 0);
            // A timed focus started again: its end moved.
            focus.notes = part(["1"], { "1": 9000 });
            compare(focusChanged.count, 1);
        }

        function test_not_for_the_centre_s_own_chip() {
            focus.notes = part([]);
            focus.chipProject = "1";
            focus.chipAt = Date.now();
            focus.notes = part(["1"]);
            compare(focusChanged.count, 0);
            compare(chipSeen.count, 1);
            // The mark is spent (the host clears it): the next change to
            // the same project, from the bind, the CLI or a timer, shows.
            focus.chipProject = "";
            focus.notes = part([]);
            compare(focusChanged.count, 1);
            // Another project's change shows despite a mark.
            focus.chipProject = "1";
            focus.chipAt = Date.now();
            focus.notes = part(["2"]);
            compare(focusChanged.count, 2);
            // A stale mark (the chip's call failed long ago) skips nothing.
            focus.chipAt = Date.now() - 10000;
            focus.notes = part(["1", "2"]);
            compare(focusChanged.count, 3);
        }

        function test_the_state_shows_focus() {
            state.suppressed = false;
            state.hide();
            verify(state.show("focus"));
            compare(state.kind, "focus");
            verify(state.shown);
            state.hide();
        }
    }

    TestCase {
        name: "OsdFocusPill"
        when: windowShown

        function test_a_moon_a_word_and_the_detail() {
            pill.kind = "focus";
            pill.focusWord = "Focus on";
            pill.focusDetail = "until 15:30";
            pill.focusOn = true;
            const glyph = findChild(pill, "glyph");
            const value = findChild(pill, "value");
            const amount = findChild(pill, "amount");
            compare(glyph.name, "moon");
            compare(value.text, "Focus on");
            compare(value.color, Theme.foreground);
            verify(amount.visible);
            compare(amount.text, "until 15:30");
            verify(!findChild(pill, "track").visible);
            verify(pill.width < Theme.osdWidth);

            pill.focusWord = "Focus off";
            pill.focusDetail = "";
            pill.focusOn = false;
            compare(glyph.name, "moon-off");
            compare(value.color, Theme.text3);
            verify(!amount.visible);
            pill.kind = "volume";
        }
    }

    NightLightState {
        id: night
    }

    SignalSpy {
        id: nightChanged

        target: night
        signalName: "changed"
    }

    // The night light pill (#252): when it shows and what it says.
    TestCase {
        name: "NightLightState"

        function part(on, extra) {
            return Object.assign({ available: true, on: on, temperature: 4000, schedule: null, scheduled: false, held: false, next: null, nextIfToggled: null, error: null }, extra ?? {});
        }

        function init() {
            night.part = null;
            night.now = new Date(2026, 11, 22, 12, 0).getTime();
            nightChanged.clear();
        }

        function test_the_first_part_shows_nothing() {
            night.part = part(true);
            compare(nightChanged.count, 0);
            // Nor does strata-core coming back with it on.
            night.part = null;
            night.part = part(true);
            compare(nightChanged.count, 0);
        }

        function test_on_and_off_with_what_comes_next() {
            night.part = part(false);
            const sunrise = new Date(2026, 11, 23, 6, 48).getTime();
            night.part = part(true, { scheduled: true, next: sunrise });
            compare(nightChanged.count, 1);
            verify(night.on);
            compare(night.word, "Night light on");
            compare(night.detail, "off tomorrow at " + Qt.formatTime(new Date(sunrise), Theme.clockFormat));
            const sunset = new Date(2026, 11, 22, 16, 31).getTime();
            night.part = part(false, { scheduled: true, next: sunset });
            compare(nightChanged.count, 2);
            verify(!night.on);
            compare(night.word, "Night light off");
            compare(night.detail, "on at " + Qt.formatTime(new Date(sunset), Theme.clockFormat));
            // No schedule: the word alone.
            night.part = part(true);
            compare(night.detail, "");
        }

        function test_other_changes_show_nothing() {
            night.part = part(true, { next: 5000 });
            night.part = part(true, { next: 9000, held: true });
            compare(nightChanged.count, 0);
        }

        function test_hyprsunset_down_is_passed_over() {
            // strata-core's first part, before it has asked hyprsunset.
            night.part = part(false, { available: false });
            night.part = part(true);
            compare(nightChanged.count, 0);
            // Down while the schedule turns it off: nothing to see then,
            // and the pill when hyprsunset is back and the screen changes.
            night.part = part(false, { available: false });
            compare(nightChanged.count, 0);
            night.part = part(false);
            compare(nightChanged.count, 1);
            verify(!night.on);
        }
    }

    TestCase {
        name: "OsdNightPill"
        when: windowShown

        function test_a_sunset_a_word_and_the_detail() {
            pill.kind = "night";
            pill.nightWord = "Night light on";
            pill.nightDetail = "off at 06:48";
            pill.nightOn = true;
            const glyph = findChild(pill, "glyph");
            const value = findChild(pill, "value");
            const amount = findChild(pill, "amount");
            compare(glyph.name, "sunset");
            compare(value.text, "Night light on");
            compare(value.color, Theme.foreground);
            verify(amount.visible);
            compare(amount.text, "off at 06:48");
            verify(!findChild(pill, "track").visible);

            pill.nightWord = "Night light off";
            pill.nightDetail = "";
            pill.nightOn = false;
            compare(value.color, Theme.text3);
            verify(!amount.visible);
            pill.kind = "volume";
        }
    }

    PowerSaverState {
        id: saver
    }

    SignalSpy {
        id: saverChanged

        target: saver
        signalName: "changed"
    }

    // The power saver pill (#412): when it shows and what it says.
    TestCase {
        name: "PowerSaverState"

        function part(event) {
            return { profiles: null, charge: null, autoSaver: event ?? null };
        }

        function init() {
            saver.part = null;
            saverChanged.clear();
        }

        function test_the_first_part_shows_nothing() {
            saver.part = part({ seq: 3, event: "on", profile: "power-saver", reason: "low", percent: 20 });
            compare(saverChanged.count, 0);
            // Nor does strata-core coming back.
            saver.part = null;
            saver.part = part({ seq: 1, event: "on", profile: "power-saver", reason: "low", percent: 20 });
            compare(saverChanged.count, 0);
        }

        function test_on_and_back() {
            saver.part = part(null);
            saver.part = part({ seq: 1, event: "on", profile: "power-saver", reason: "low", percent: 20 });
            compare(saverChanged.count, 1);
            compare(saver.word, "Power saver on");
            compare(saver.detail, "battery at 20%");
            compare(saver.glyph, "leaf");
            // The same event again (another part change) shows nothing.
            saver.part = Object.assign(part({ seq: 1, event: "on", profile: "power-saver", reason: "low", percent: 20 }), { charge: { enabled: true, end: 80, once: false } });
            compare(saverChanged.count, 1);

            saver.part = part({ seq: 2, event: "restored", profile: "balanced", reason: "plugged", percent: 18 });
            compare(saverChanged.count, 2);
            compare(saver.word, "Balanced");
            compare(saver.detail, "plugged in");
            compare(saver.glyph, "gauge");

            saver.part = part({ seq: 3, event: "restored", profile: "performance", reason: "recovered", percent: 25 });
            compare(saver.word, "Performance");
            compare(saver.detail, "battery at 25%");
            compare(saver.glyph, "bolt");
        }
    }

    TestCase {
        name: "OsdSaverPill"
        when: windowShown

        function test_a_leaf_a_word_and_the_detail() {
            pill.kind = "saver";
            pill.saverWord = "Power saver on";
            pill.saverDetail = "battery at 20%";
            pill.saverGlyph = "leaf";
            const glyph = findChild(pill, "glyph");
            const value = findChild(pill, "value");
            const amount = findChild(pill, "amount");
            compare(glyph.name, "leaf");
            compare(value.text, "Power saver on");
            compare(value.color, Theme.foreground);
            verify(amount.visible);
            compare(amount.text, "battery at 20%");
            verify(!findChild(pill, "track").visible);
            pill.kind = "volume";
        }
    }

    UnplugState {
        id: unplug
    }

    SignalSpy {
        id: unplugChanged

        target: unplug
        signalName: "changed"
    }

    // The unplug pill (#567): players paused as their output went away.
    TestCase {
        name: "UnplugState"

        function part(event) {
            return { unplugPaused: event ?? null };
        }

        function init() {
            unplug.part = null;
            unplugChanged.clear();
        }

        function test_the_first_part_shows_nothing() {
            unplug.part = part({ seq: 2, device: "Headphones", reason: "unplugged", players: ["Spotify"] });
            compare(unplugChanged.count, 0);
            unplug.part = null;
            unplug.part = part({ seq: 1, device: "Headphones", reason: "unplugged", players: ["Spotify"] });
            compare(unplugChanged.count, 0);
        }

        function test_each_pause_shows_once() {
            unplug.part = part(null);
            unplug.part = part({ seq: 1, device: "Headphones", reason: "unplugged", players: ["Spotify"] });
            compare(unplugChanged.count, 1);
            compare(unplug.word, "Paused");
            compare(unplug.detail, "Headphones unplugged");
            unplug.part = part({ seq: 1, device: "Headphones", reason: "unplugged", players: ["Spotify"] });
            compare(unplugChanged.count, 1);
            unplug.part = part({ seq: 2, device: "WH-1000XM4", reason: "disconnected", players: ["Firefox"] });
            compare(unplugChanged.count, 2);
            compare(unplug.detail, "WH-1000XM4 disconnected");
        }
    }

    TestCase {
        name: "OsdUnplugPill"
        when: windowShown

        function test_a_pause_glyph_a_word_and_the_device() {
            pill.kind = "unplug";
            pill.unplugWord = "Paused";
            pill.unplugDetail = "Headphones unplugged";
            const glyph = findChild(pill, "glyph");
            const value = findChild(pill, "value");
            const amount = findChild(pill, "amount");
            compare(glyph.name, "pause");
            compare(value.text, "Paused");
            compare(value.color, Theme.foreground);
            verify(amount.visible);
            compare(amount.text, "Headphones unplugged");
            verify(!findChild(pill, "track").visible);
            pill.kind = "volume";
        }

        function test_the_state_holds_it_as_long_as_the_charging_pill() {
            verify(state.show("unplug"));
            compare(state.kind, "unplug");
            verify(state.shown);
            compare(state.holdTimer.interval, state.powerHold);
            state.hide();
            state.kind = "";
        }
    }

    DisplayState {
        id: disp
    }

    SignalSpy {
        id: dispChanged

        target: disp
        signalName: "changed"
    }

    // The display pill (#439): a monitor plugged in or unplugged.
    TestCase {
        name: "DisplayState"

        function mon(name, model, extra) {
            return Object.assign({ name: name, description: "Make " + model, model: model, width: 1920, height: 1080, scale: 1, x: 0, y: 0, disabled: false, mirrorOf: null, focused: false, changed: null }, extra ?? {});
        }

        readonly property var laptop: mon("eDP-1", "Panel", { width: 2256, height: 1504, scale: 1.25, focused: true })

        function init() {
            disp.part = null;
            dispChanged.clear();
        }

        function test_the_first_part_shows_nothing() {
            disp.part = { available: true, monitors: [laptop, mon("HDMI-A-1", "EB-W49", { x: 1805 })] };
            compare(dispChanged.count, 0);
            disp.part = null;
            disp.part = { available: true, monitors: [laptop, mon("HDMI-A-1", "EB-W49", { x: 1805 })] };
            compare(dispChanged.count, 0);
        }

        function test_plugged_in_then_unplugged() {
            disp.part = { available: true, monitors: [laptop] };
            disp.part = { available: true, monitors: [laptop, mon("HDMI-A-1", "EB-W49", { x: 1805 })] };
            compare(dispChanged.count, 1);
            verify(disp.plugged);
            compare(disp.word, "EB-W49");
            compare(disp.detail, "extended right · 1920×1080 · scale 1");
            disp.part = { available: true, monitors: [laptop] };
            compare(dispChanged.count, 2);
            verify(!disp.plugged);
            compare(disp.word, "EB-W49");
            compare(disp.detail, "unplugged");
        }

        function test_how_it_sits() {
            disp.part = { available: true, monitors: [laptop] };
            disp.part = { available: true, monitors: [laptop, mon("DP-1", "", { x: -1920 })] };
            // No model: its connector.
            compare(disp.word, "DP-1");
            compare(disp.detail, "extended left · 1920×1080 · scale 1");
            disp.part = { available: true, monitors: [laptop] };
            disp.part = { available: true, monitors: [laptop, mon("HDMI-A-1", "TV", { mirrorOf: "eDP-1" })] };
            compare(disp.detail, "mirroring Panel");
        }

        function test_turned_off_is_still_there() {
            disp.part = { available: true, monitors: [laptop, mon("HDMI-A-1", "EB-W49", { x: 1805 })] };
            disp.part = { available: true, monitors: [laptop, mon("HDMI-A-1", "EB-W49", { x: 1805, disabled: true })] };
            disp.part = { available: true, monitors: [laptop, mon("HDMI-A-1", "EB-W49", { x: 1805, scale: 2 })] };
            compare(dispChanged.count, 0);
        }
    }

    LayoutState {
        id: layout
    }

    SignalSpy {
        id: layoutChanged

        target: layout
        signalName: "changed"
    }

    // The keyboard layout pill (#439).
    TestCase {
        name: "LayoutState"

        function part(active, name) {
            return { keyboard: "kb", active: active, name: name, layouts: [{ code: "us", variant: "", name: "English (US)" }, { code: "de", variant: "", name: active === 1 ? name : null }] };
        }

        function init() {
            layout.part = null;
            layoutChanged.clear();
        }

        function test_a_switch_shows_the_layout() {
            layout.part = part(0, "English (US)");
            compare(layoutChanged.count, 0);
            layout.part = part(1, "German");
            compare(layoutChanged.count, 1);
            compare(layout.word, "German");
            compare(layout.detail, "de · 2 of 2");
            // The same layout again: nothing.
            layout.part = part(1, "German");
            compare(layoutChanged.count, 1);
        }

        function test_one_layout_shows_nothing() {
            layout.part = { keyboard: "kb", active: 0, name: "English (US)", layouts: [{ code: "us", variant: "", name: "English (US)" }] };
            layout.part = { keyboard: "kb", active: 0, name: "English (US)", layouts: [{ code: "us", variant: "", name: "English (US)" }] };
            compare(layoutChanged.count, 0);
            // Coming back after strata-core was down shows nothing either.
            layout.part = part(1, "German");
            compare(layoutChanged.count, 0);
        }
    }

    TestCase {
        name: "OsdDisplayPill"
        when: windowShown

        function test_a_monitor_a_word_and_the_detail() {
            const glyph = findChild(pill, "glyph");
            const value = findChild(pill, "value");
            const amount = findChild(pill, "amount");
            pill.kind = "display";
            pill.displayWord = "EB-W49";
            pill.displayDetail = "unplugged";
            pill.displayPlugged = false;
            compare(glyph.name, "display");
            compare(value.text, "EB-W49");
            // Unplugged reads dim.
            compare(value.color, Theme.text3);
            compare(amount.text, "unplugged");
            pill.displayPlugged = true;
            compare(value.color, Theme.foreground);
            verify(!findChild(pill, "track").visible);
            pill.kind = "layout";
            pill.layoutWord = "German";
            pill.layoutDetail = "de · 2 of 2";
            compare(glyph.name, "keyboard");
            compare(value.text, "German");
            compare(amount.text, "de · 2 of 2");
            pill.kind = "volume";
        }

        function test_the_kinds_are_known() {
            verify(state.show("display"));
            verify(state.show("layout"));
            state.hide();
        }
    }
}
