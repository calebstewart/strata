// The palette's agent sessions, system toggles, project actions and
// desktop apps with their actions (shell/palette/entries.js);
// run by nix/tests/palette-entries.nix. The agents and devices are synthetic.
import QtQuick
import QtTest
import "../palette/entries.js" as Entries

TestCase {
    name: "PaletteEntries"

    function agent(id, state, extra) {
        return Object.assign({ id: id, title: "Agent " + id, project: 1, projectId: 1, projectName: "strata", state: state, hosted: true, intake: false }, extra ?? {});
    }

    readonly property var agents: [
        agent("a", "running"),
        agent("b", "needs_permission"),
        agent("c", "idle", { hosted: false, projectId: null, title: "", name: "shell" }),
        agent("d", "idle", { intake: true }),
        agent("e", "done", { project: null, projectId: null })
    ]

    function keys(list) {
        return list.map(e => e.key);
    }

    // Every agent with a project, waiting first; intake conversations have
    // their own entry, and an agent in no project nowhere to go.
    function test_every_session_waiting_first() {
        const list = Entries.sessions(agents);
        compare(keys(list), ["go:b", "go:a", "go:c"]);
        compare(list[0].label, "Go to Agent b");
        compare(list[0].kind, "agent");
        compare(list[0].hint, "strata · needs you");
        compare(list[1].hint, "strata · running");
        compare(Entries.sessions(null), []);
    }

    // A hosted agent opens its tab; a terminal one its project.
    function test_where_a_session_goes() {
        const list = Entries.sessions(agents);
        compare(list[0].goTo, { project: 1, agent: "b" });
        compare(list[2].goTo, { project: 1 });
        compare(list[2].label, "Go to shell");
    }

    readonly property var off: ({
            focus: { project: 2, name: "stewos", on: false },
            wifi: { present: true, enabled: false, pending: "" },
            bluetooth: { present: true, enabled: false, pending: "" },
            output: { present: true, muted: true },
            mic: { present: true, muted: true }
        })

    function labels(list) {
        return list.map(e => e.label);
    }

    function flipped(s) {
        return {
            focus: Object.assign({}, s.focus, { on: !s.focus.on }),
            wifi: Object.assign({}, s.wifi, { enabled: !s.wifi.enabled }),
            bluetooth: Object.assign({}, s.bluetooth, { enabled: !s.bluetooth.enabled }),
            output: Object.assign({}, s.output, { muted: !s.output.muted }),
            mic: Object.assign({}, s.mic, { muted: !s.mic.muted })
        };
    }

    // Labelled by what they will do, under one key whichever way they go.
    function test_toggles_say_what_they_will_do() {
        const a = Entries.toggles(off);
        compare(labels(a), ["Turn focus mode on for stewos", "Turn Wi-Fi on", "Turn Bluetooth on", "Unmute output", "Unmute mic"]);
        const b = Entries.toggles(flipped(off));
        compare(labels(b), ["Turn focus mode off for stewos", "Turn Wi-Fi off", "Turn Bluetooth off", "Mute output", "Mute mic"]);
        compare(keys(a), keys(b));
        compare(a[0].toggle, { what: "focus", project: 2, on: true });
        compare(b[1].toggle, { what: "wifi", on: false });
        compare(b[3].toggle, { what: "output", muted: true });
    }

    // Nothing to toggle, or already switching: no entry.
    function test_absent_or_switching_toggles_are_left_out() {
        const s = {
            focus: null,
            wifi: { present: true, enabled: true, pending: "off" },
            bluetooth: { present: false, enabled: false, pending: "" },
            output: { present: true, muted: false },
            mic: { present: false, muted: false }
        };
        compare(keys(Entries.toggles(s)), ["toggle:output"]);
        s.bluetooth = { present: true, enabled: false, pending: "", blocked: true };
        compare(keys(Entries.toggles(s)), ["toggle:output"], "rfkill-blocked Bluetooth");
        compare(Entries.toggles({}), []);
    }

    // "Pair a Bluetooth device…" (#438): only while the adapter is on, not
    // switching, and strata-core's agent is registered.
    function test_pairing_needs_bluetooth_on_and_the_agent() {
        const s = {
            focus: null,
            bluetooth: { present: true, enabled: true, pending: "", agent: "registered" }
        };
        let list = Entries.toggles(s);
        compare(keys(list), ["toggle:bluetooth", "bluetooth-pair"]);
        compare(list[1].label, "Pair a Bluetooth device…");
        verify(list[1].bluetoothPair);
        verify(list[1].extra.includes("headphones"));
        s.bluetooth = { present: true, enabled: true, pending: "", agent: "unavailable" };
        compare(keys(Entries.toggles(s)), ["toggle:bluetooth"], "no agent");
        s.bluetooth = { present: true, enabled: false, pending: "", agent: "registered" };
        compare(keys(Entries.toggles(s)), ["toggle:bluetooth"], "adapter off");
        s.bluetooth = { present: true, enabled: true, pending: "off", agent: "registered" };
        compare(keys(Entries.toggles(s)), [], "turning off");
    }

    // "Join Wi-Fi network…" (#432): only while the radio is on, not
    // switching, and strata-core is there to join.
    function test_joining_needs_wifi_on_and_strata_core() {
        const s = {
            focus: null,
            wifi: { present: true, enabled: true, pending: "", join: true }
        };
        let list = Entries.toggles(s);
        compare(keys(list), ["toggle:wifi", "wifi-join"]);
        compare(list[1].label, "Join Wi-Fi network…");
        verify(list[1].wifiList);
        verify(list[1].extra.includes("password"));
        s.wifi = { present: true, enabled: true, pending: "", join: false };
        compare(keys(Entries.toggles(s)), ["toggle:wifi"], "no strata-core");
        s.wifi = { present: true, enabled: false, pending: "", join: true };
        compare(keys(Entries.toggles(s)), ["toggle:wifi"], "radio off");
        s.wifi = { present: true, enabled: true, pending: "off", join: true };
        compare(keys(Entries.toggles(s)), [], "turning off");
    }

    function vpnConn(uuid, name, state, extra) {
        return Object.assign({ uuid: uuid, name: name, kind: "WireGuard", lastUsed: 0, state: state, pending: "", error: "" }, extra ?? {});
    }

    // VPN (#354): one entry per saved connection, saying what it will do,
    // under one key per uuid whichever way it goes; up first, then the one
    // used last, then by name.
    function test_vpn_toggles_say_what_they_will_do() {
        const vpn = {
            networkManager: true,
            connections: [
                vpnConn("h", "home-wg", "off", { lastUsed: 10 }),
                vpnConn("w", "work", "activated", { kind: "OpenVPN" }),
                vpnConn("b", "backup", "off", { lastUsed: 10, error: "needs a password" }),
                vpnConn("o", "old", "off")
            ]
        };
        const list = Entries.toggles({ vpn: vpn });
        compare(keys(list), ["toggle:vpn:w", "toggle:vpn:b", "toggle:vpn:h", "toggle:vpn:o"]);
        compare(labels(list), ["Disconnect VPN work", "Connect VPN backup", "Connect VPN home-wg", "Connect VPN old"]);
        compare(list[0].toggle, { what: "vpn", uuid: "w", on: false });
        compare(list[2].toggle, { what: "vpn", uuid: "h", on: true });
        compare(list[0].hint, "OpenVPN · connected");
        compare(list[1].hint, "WireGuard · needs a password");
        compare(list[2].hint, "WireGuard · off");
        for (const word of ["vpn", "wireguard", "openvpn", "connect", "disconnect", "tunnel"])
            verify(list[0].extra.includes(word), word);
        vpn.connections = [vpnConn("w", "work", "off")];
        compare(keys(Entries.toggles({ vpn: vpn })), ["toggle:vpn:w"], "same key once off");
    }

    // No strata-core, no NetworkManager, or a connection on its way up or
    // down: no entry for it.
    function test_vpn_toggles_absent_or_switching_are_left_out() {
        compare(Entries.toggles({ vpn: null }), []);
        compare(Entries.toggles({ vpn: { networkManager: false, connections: [vpnConn("h", "home-wg", "off")] } }), []);
        compare(Entries.toggles({ vpn: { networkManager: true, connections: [] } }), []);
        const vpn = {
            networkManager: true,
            connections: [
                vpnConn("a", "a", "activating"),
                vpnConn("b", "b", "deactivating"),
                vpnConn("c", "c", "off", { pending: "up" }),
                vpnConn("d", "d", "activated", { pending: "down" }),
                vpnConn("e", "e", "off")
            ]
        };
        compare(keys(Entries.toggles({ vpn: vpn })), ["toggle:vpn:e"]);
    }

    // Power (#244): the other profiles, and the charge limit's actions.
    function test_power_offers_the_other_profiles_and_the_limit_actions() {
        compare(Entries.power(null), []);
        compare(Entries.power({ profiles: null, charge: null }), []);
        const profiles = { active: "balanced", available: ["power-saver", "balanced", "performance"], degraded: "", holds: [], previous: "balanced" };
        let list = Entries.power({ profiles: profiles, charge: { enabled: true, end: 80, once: false } });
        compare(keys(list), ["power:power-saver", "power:performance", "charge:once", "charge:off"]);
        compare(list.map(e => e.label), ["Power saver", "Performance", "Charge to 100% once", "Turn off charge limit"]);
        compare(list[0].hint, "power mode · now balanced");
        compare(list[0].powerCall, { method: "power.setProfile", params: { profile: "power-saver" } });
        compare(list[2].powerCall, { method: "power.setChargeLimit", params: { mode: "once" } });
        verify(list[0].extra.includes("saver"));

        list = Entries.power({ profiles: null, charge: { enabled: false, end: 80, once: true } });
        compare(keys(list), ["charge:keep"]);
        compare(list[0].powerCall.params, { mode: "on" });
        list = Entries.power({ profiles: null, charge: { enabled: false, end: 85, once: false } });
        compare(list.map(e => e.label), ["Limit charge to 85%"]);
    }

    // Every project can be renamed and set to open with something; an open
    // one can be closed, at once; only a closed one with no windows can be
    // forgotten, after a second Enter. Home is none of these.
    function test_project_actions() {
        const list = Entries.projectActions([
            { id: 1, name: "strata", path: "/src/strata", open: true, windows: 2 },
            { id: 2, name: "gone", path: "/src/gone", open: false, windows: 0 },
            { id: 3, name: "parked", path: "/src/parked", open: false, windows: 1 },
            { id: 4, name: "Home", path: "/home/me", open: true, windows: 0, home: true }
        ]);
        compare(keys(list), ["first-open:/src/strata", "rename:/src/strata", "close:/src/strata", "first-open:/src/gone", "rename:/src/gone", "forget:/src/gone", "first-open:/src/parked", "rename:/src/parked"]);
        // What it opens with (#365), every project but Home.
        compare(list[0].label, "strata opens with…");
        compare(list[0].opensFor.id, 1);
        compare(list[1].label, "Rename strata…");
        compare(list[1].rename.id, 1);
        // Closing only hides: no second Enter.
        compare(list[2].label, "Close strata");
        compare(list[2].hint, "project.close");
        compare(list[2].close.id, 1);
        verify(!list[2].confirm);
        compare(list[5].label, "Forget gone");
        compare(list[5].confirm, true);
        verify(list[5].confirmHint.indexOf("delete") >= 0);
        compare(list[5].forget.id, 2);
        // An open project with no windows still holds a slot and a colour.
        compare(keys(Entries.projectActions([{ id: 5, name: "empty", path: "/src/empty", open: true, windows: 0 }])), ["first-open:/src/empty", "rename:/src/empty", "close:/src/empty"]);
        compare(Entries.projectActions(null), []);
    }

    // A project row's hint; a closed project says what it still holds,
    // since closing stops nothing.
    function test_project_hint() {
        compare(Entries.projectHint({ id: 1, active: true, open: true, monitor: "DP-1" }, agents), "active");
        compare(Entries.projectHint({ id: 1, open: true, monitor: "DP-2" }, agents), "on DP-2");
        compare(Entries.projectHint({ id: 4, home: true, open: true }, agents), "home");
        compare(Entries.projectHint({ id: 1, open: true, windows: 3 }, agents), "open");
        // Agents a, b and c are project 1's (c in a terminal); d is its intake.
        compare(Entries.projectHint({ id: 1, open: false, windows: 4 }, agents), "closed · 4 hidden · 3 agents");
        compare(Entries.projectHint({ id: 1, open: false, windows: 0 }, [agent("a", "running")]), "closed · 1 agent");
        compare(Entries.projectHint({ id: 2, open: false, windows: 0 }, agents), "closed");
        compare(Entries.projectHint({ id: 2, open: false, windows: 1 }, null), "closed · 1 hidden");
    }

    // What approving a design asks for (#386): the two settings each
    // follow-up does not have, the other carried as it is. Not Home.
    function test_approve_actions() {
        const list = Entries.approveActions([
            { id: 1, name: "strata", path: "/src/strata", approvePullRequest: false, approveCodeReview: null },
            { id: 4, name: "Home", path: "/home/me", home: true }
        ]);
        compare(keys(list), ["approve:pr:true:/src/strata", "approve:pr:null:/src/strata", "approve:review:true:/src/strata", "approve:review:false:/src/strata"]);
        compare(list[0].label, "Approving a design in strata: ask for a pull request");
        compare(list[0].hint, "now off");
        compare(list[0].powerCall, { method: "project.approve", params: { project: 1, pullRequest: true, codeReview: null } });
        compare(list[1].powerCall.params, { project: 1, pullRequest: null, codeReview: null });
        compare(list[3].label, "Approving a design in strata: don't ask for code review");
        compare(list[3].hint, "now the default");
        compare(list[3].powerCall.params, { project: 1, pullRequest: false, codeReview: false });
        // An older daemon's projects have neither: both default.
        compare(Entries.approveActions([{ id: 2, name: "x", path: "/x" }]).length, 4);
        compare(Entries.approveActions(null), []);
    }

    // Timed focus mode (#248).
    function clock(ms) {
        return "@" + ms;
    }

    function test_a_timed_focus_says_when_it_ends() {
        const f = { project: 2, name: "stewos", on: true, untilHint: "on until 15:30 · 42 min left" };
        compare(Entries.toggles({ focus: f })[0].hint, "on until 15:30 · 42 min left");
        compare(Entries.toggles({ focus: Object.assign({}, f, { untilHint: "" }) })[0].hint, "focus mode on");
        // While on, no timed entries: the toggle turns it off.
        compare(Entries.focusTimed(f, 0, clock), []);
        compare(Entries.focusTimed(null, 0, clock), []);
    }

    function test_focus_for_an_hour_or_a_while() {
        const t = Entries.focusTimed({ project: 2, name: "stewos", on: false }, 1000, clock);
        compare(labels(t), ["Turn focus mode on for stewos for 1 hour", "Turn focus mode on for stewos for…"]);
        compare(t[0].focusCall, { project: 2, minutes: 60 });
        compare(t[0].hint, "until @3601000");
        compare(t[1].focusFor, { project: 2, name: "stewos" });
    }

    function test_focus_durations() {
        const target = { project: 2, name: "stewos" };
        const rows = q => Entries.focusDurations(target, q, 0, clock).map(r => r.entry);
        compare(labels(rows("")), ["For 15 min", "For 30 min", "For 1 hour", "For 2 hours", "For 4 hours", "For 8 hours"]);
        compare(rows("")[2].focusCall, { project: 2, minutes: 60 });
        compare(rows("")[0].hint, "until @900000");
        // A typed duration first, the presets below it.
        compare(labels(rows("45m")), ["For 45 min", "For 15 min", "For 30 min", "For 1 hour", "For 2 hours", "For 4 hours", "For 8 hours"]);
        compare(labels(rows("1h30m")).slice(0, 2), ["For 1 h 30 min", "For 15 min"]);
        // A preset typed is not listed twice.
        compare(labels(rows("2h")), ["For 2 hours", "For 15 min", "For 30 min", "For 1 hour", "For 4 hours", "For 8 hours"]);
        // Other text filters the presets.
        compare(labels(rows("hour")), ["For 1 hour", "For 2 hours", "For 4 hours", "For 8 hours"]);
        compare(rows("tomorrow"), []);
    }

    function test_durations_parse_as_the_cli_does() {
        compare(Entries.parseMinutes("90"), 90);
        compare(Entries.parseMinutes("90m"), 90);
        compare(Entries.parseMinutes(" 2H "), 120);
        compare(Entries.parseMinutes("1h30m"), 90);
        compare(Entries.parseMinutes("30m1h"), 90);
        compare(Entries.parseMinutes("1h30"), null);
        compare(Entries.parseMinutes("2x"), null);
        compare(Entries.parseMinutes("0"), null);
        compare(Entries.parseMinutes("h"), null);
        compare(Entries.parseMinutes("1d"), null);
        compare(Entries.parseMinutes(""), null);
        compare(Entries.parseMinutes(String(7 * 24 * 60)), 7 * 24 * 60);
        compare(Entries.parseMinutes(String(7 * 24 * 60 + 1)), null);
    }

    function test_night_light_says_what_turning_it_does() {
        compare(Entries.nightLight(null, ""), []);
        compare(Entries.nightLight({ available: false, on: false }, ""), []);
        let list = Entries.nightLight({ available: true, on: true }, "back on tomorrow at 16:32");
        compare(list.length, 1);
        compare(list[0].label, "Turn night light off");
        compare(list[0].hint, "back on tomorrow at 16:32");
        compare(list[0].powerCall, { method: "nightLight.set", params: { on: false } });
        list = Entries.nightLight({ available: true, on: false }, "");
        compare(list[0].label, "Turn night light on");
        compare(list[0].hint, "night light off");
        compare(list[0].powerCall.params, { on: true });
        // One key both ways, so frecency follows the toggle.
        compare(list[0].key, "toggle:night-light");
    }

    // Location (#431): one switch over every app, while GeoClue has the
    // agent.
    function test_location_turns_off_and_on() {
        compare(Entries.location(null), []);
        compare(Entries.location({ available: false, enabled: true }), []);
        let list = Entries.location({ available: true, enabled: true, inUse: true });
        compare(list.length, 1);
        compare(list[0].label, "Turn location off");
        compare(list[0].hint, "location on · in use");
        compare(list[0].powerCall, { method: "location.set", params: { enabled: false } });
        list = Entries.location({ available: true, enabled: false, inUse: false });
        compare(list[0].label, "Turn location on");
        compare(list[0].hint, "location off");
        compare(list[0].key, "toggle:location");
    }

    function mon(name, model, extra) {
        return Object.assign({ name: name, model: model, scale: 1, disabled: false, mirrorOf: null, focused: false, changed: null }, extra ?? {});
    }

    // Display (#439): the laptop alone only scales; a projector beside it
    // mirrors the focused one, goes left or right, and turns off.
    function test_display_changes_until_unplugged() {
        compare(Entries.display(null), []);
        compare(Entries.display({ available: false, monitors: [mon("eDP-1", "Panel", { focused: true })] }), []);
        let list = Entries.display({ available: true, monitors: [mon("eDP-1", "Panel", { focused: true, scale: 1.25 })] });
        compare(keys(list), ["display:scale-1:eDP-1", "display:scale-1.5:eDP-1", "display:scale-2:eDP-1", "display:copy-rule:eDP-1"]);
        compare(list[0].label, "Scale Panel to 1×");
        compare(list[0].hint, "now 1.25× · until unplugged");
        compare(list[0].powerCall, { method: "display.set", params: { monitor: "eDP-1", scale: 1 } });
        compare(list[3].powerCall, { method: "display.copyRule", params: { monitor: "eDP-1" } });

        const laptop = mon("eDP-1", "Panel", { focused: true });
        list = Entries.display({ available: true, monitors: [laptop, mon("HDMI-A-1", "EB-W49")] });
        const projector = list.filter(e => e.key.endsWith(":HDMI-A-1"));
        compare(keys(projector).slice(0, 4), ["display:mirror:HDMI-A-1", "display:off:HDMI-A-1", "display:left:HDMI-A-1", "display:right:HDMI-A-1"]);
        compare(projector[0].label, "Mirror Panel on EB-W49");
        compare(projector[0].powerCall, { method: "display.set", params: { monitor: "HDMI-A-1", placement: "mirror" } });
        compare(projector[1].label, "Turn off EB-W49");
        // The focused screen never mirrors or goes off.
        const own = keys(list.filter(e => e.key.endsWith(":eDP-1")));
        verify(own.indexOf("display:mirror:eDP-1") < 0);
        verify(own.indexOf("display:off:eDP-1") < 0);
        verify(own.indexOf("display:left:eDP-1") >= 0);

        // Mirroring: no mirror again, and it can be set back.
        list = Entries.display({ available: true, monitors: [laptop, mon("HDMI-A-1", "EB-W49", { mirrorOf: "eDP-1", changed: { placement: "mirror", mirror: "eDP-1", scale: null } })] });
        const k = keys(list);
        verify(k.indexOf("display:mirror:HDMI-A-1") < 0);
        verify(k.indexOf("display:reset:HDMI-A-1") >= 0);
        compare(list.find(e => e.key === "display:reset:HDMI-A-1").label, "Set EB-W49 back");

        // Turned off by strata: only back on.
        list = Entries.display({ available: true, monitors: [laptop, mon("HDMI-A-1", "", { disabled: true, changed: { placement: "off", mirror: null, scale: null } })] });
        const off = list.filter(e => e.key.endsWith(":HDMI-A-1"));
        compare(keys(off), ["display:reset:HDMI-A-1"]);
        // No model: its connector.
        compare(off[0].label, "Turn HDMI-A-1 back on");
        // Turned off some other way: nothing.
        list = Entries.display({ available: true, monitors: [laptop, mon("HDMI-A-1", "", { disabled: true })] });
        compare(list.filter(e => e.key.endsWith(":HDMI-A-1")), []);
    }

    // Keyboard layouts (#439): each but the active one, with more than one.
    function test_keyboard_layouts() {
        compare(Entries.keyboard(null), []);
        compare(Entries.keyboard({ layouts: [{ code: "us", variant: "", name: "English (US)" }], active: 0 }), []);
        const list = Entries.keyboard({
            active: 0,
            layouts: [{ code: "us", variant: "", name: "English (US)" }, { code: "de", variant: "nodeadkeys", name: null }, { code: "fr", variant: "", name: "French" }]
        });
        compare(keys(list), ["keyboard:layout:1", "keyboard:layout:2"]);
        compare(list[0].label, "Keyboard layout: de (nodeadkeys)");
        compare(list[1].label, "Keyboard layout: French");
        compare(list[0].hint, "now English (US)");
        compare(list[1].powerCall, { method: "keyboard.setLayout", params: { index: 2 } });
    }

    // Screen recording (#434): start one, cancel its pick, stop it.
    function test_recording_starts_cancels_and_stops() {
        compare(Entries.recording(null, 0), []);
        compare(Entries.recording({ state: "stopping" }, 0), []);
        let list = Entries.recording({ state: "idle", started: null, audio: "none" }, 0);
        compare(list.length, 1);
        compare(list[0].label, "Record the screen…");
        // The sound step comes first (#494).
        compare(list[0].recordSound, true);
        compare(list[0].powerCall, undefined);
        list = Entries.recording({ state: "picking", started: null }, 0);
        compare(list[0].label, "Cancel the recording");
        compare(list[0].powerCall.method, "recording.stop");
        list = Entries.recording({ state: "recording", started: 1000 }, 1000 + 62 * 1000);
        compare(list[0].label, "Stop recording");
        compare(list[0].hint, "recording · 1:02");
        compare(list[0].powerCall, { method: "recording.stop", params: {} });
        // One key every way, as the toggles have.
        compare(list[0].key, "toggle:recording");
        list = Entries.recording({ state: "recording", started: 1000, audio: "both" }, 1000 + 62 * 1000);
        compare(list[0].hint, "recording · 1:02 · mic and system sound");
    }

    // The sound to record (#494): the four, the setting marked default,
    // each starting the recording with it.
    function test_record_sounds_offer_the_four_and_mark_the_default() {
        let rows = Entries.recordSounds({ state: "idle", audio: "mic" }, "");
        compare(rows.map(r => r.entry.label), ["No sound", "Microphone", "System sound", "Microphone and system sound"]);
        compare(rows[1].entry.hint, "default · your default input");
        compare(rows[0].entry.hint, "video only");
        compare(rows[3].entry.powerCall, { method: "recording.start", params: { audio: "both" } });
        compare(Entries.recordSoundDefault({ state: "idle", audio: "mic" }), "mic");
        // No part, or an audio it does not know: none.
        compare(Entries.recordSoundDefault(null), "none");
        compare(Entries.recordSoundDefault({ audio: "loud" }), "none");
        rows = Entries.recordSounds(null, "micro");
        compare(rows.map(r => r.entry.label), ["Microphone", "Microphone and system sound"]);
    }

    function test_elapsed_reads_as_a_clock() {
        compare(Entries.elapsedText(0), "0:00");
        compare(Entries.elapsedText(42 * 1000), "0:42");
        compare(Entries.elapsedText(725 * 1000), "12:05");
        compare(Entries.elapsedText(3723 * 1000), "1:02:03");
        compare(Entries.elapsedText(-5), "0:00");
    }

    function app(id, extra) {
        return Object.assign({ id: id, name: id, genericName: "", comment: "", keywords: [], icon: id + "-icon",
            noDisplay: false, workingDirectory: "", runInTerminal: false, actions: [] }, extra ?? {});
    }

    readonly property var desktop: [
        app("firefox", { name: "Firefox", genericName: "Web Browser", keywords: ["web"], actions: [
            { id: "new-window", name: "New Window", icon: "", execString: "firefox --new-window %u" },
            { id: "new-private-window", name: "New Private Window", icon: "private", execString: "firefox --private-window %u" }] }),
        app("art.calebstew.NixOSUpdateManager", { name: "NixOS Updates", noDisplay: true, workingDirectory: "/var/empty", runInTerminal: true, actions: [
            { id: "check", name: "Check for updates", icon: "", execString: "nixos-update-manager check" }] }),
        app("helper", { noDisplay: true }),
        app("dbus-only", { name: "DBus", actions: [
            { id: "x", name: "X", icon: "", execString: "" },
            { id: "", name: "No id", icon: "", execString: "a" },
            { id: "y", name: "", icon: "", execString: "b" }] })
    ]

    function row(list, key) {
        return list.find(e => e.key === key);
    }

    // Each entry, then its actions; a hidden entry only its actions, and
    // an action with no Exec, id or name is left out.
    function test_apps_list_each_entry_then_its_actions() {
        compare(keys(Entries.apps(desktop, [], null)), ["firefox", "firefox/new-window", "firefox/new-private-window",
            "art.calebstew.NixOSUpdateManager/check", "dbus-only"]);
    }

    // An action row launches its own Exec under the entry's id, never
    // through `app` (that would run the entry's Exec).
    function test_action_rows_label_kind_and_launch() {
        const list = Entries.apps(desktop, [], null);
        const r = row(list, "firefox/new-private-window");
        compare(r.kind, "app");
        compare(r.label, "Firefox: New Private Window");
        compare(r.icon, "private");
        compare(r.app, undefined);
        compare(r.desktopAction.exec, "firefox --private-window %u");
        compare(r.desktopAction.name, "firefox");
        compare(r.desktopAction.cwd, undefined);
        compare(r.desktopAction.terminal, false);
        compare(r.desktopAction.label, "Firefox: New Private Window");
        compare(row(list, "firefox/new-window").icon, "firefox-icon");
    }

    function test_hidden_entry_lists_its_actions_not_itself() {
        const list = Entries.apps(desktop, [], null);
        const r = row(list, "art.calebstew.NixOSUpdateManager/check");
        compare(r.label, "NixOS Updates: Check for updates");
        compare(r.desktopAction.cwd, "/var/empty");
        compare(r.desktopAction.terminal, true);
        compare(r.desktopAction.name, "art.calebstew.NixOSUpdateManager");
        compare(row(list, "art.calebstew.NixOSUpdateManager"), undefined);
    }

    function test_entry_row_is_unchanged() {
        const r = row(Entries.apps(desktop, [], null), "firefox");
        compare(r.kind, "app");
        compare(r.icon, "firefox-icon");
        compare(r.label, "Firefox");
        compare(r.extra, "Web Browser" + " " + "" + " " + "web");
        compare(r.hint, "Web Browser");
        verify(r.app === desktop[0]);
        compare(Entries.apps(desktop, [], n => "img:" + n)[0].icon, "img:firefox-icon");
    }

    function test_hide_actions_by_desktop_id() {
        compare(keys(Entries.apps(desktop, ["firefox", "art.calebstew.NixOSUpdateManager.desktop"], null)), ["firefox", "dbus-only"]);
        verify(row(Entries.apps(desktop, ["Firefox"], null), "firefox/new-window") !== undefined);
        compare(Entries.apps(null, null, null), []);
        compare(keys(Entries.apps(desktop, undefined, null)).length, 5);
    }
}
