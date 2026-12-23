// The palette's agent sessions, system toggles and project actions
// (shell/palette/entries.js);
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

    // Every project can be renamed; only a closed one with no windows can be
    // forgotten, after a second Enter. Home is neither.
    function test_project_actions() {
        const list = Entries.projectActions([
            { id: 1, name: "strata", path: "/src/strata", open: true, windows: 2 },
            { id: 2, name: "gone", path: "/src/gone", open: false, windows: 0 },
            { id: 3, name: "parked", path: "/src/parked", open: false, windows: 1 },
            { id: 4, name: "Home", path: "/home/me", open: true, windows: 0, home: true }
        ]);
        compare(keys(list), ["rename:/src/strata", "rename:/src/gone", "forget:/src/gone", "rename:/src/parked"]);
        compare(list[0].label, "Rename strata…");
        compare(list[0].rename.id, 1);
        compare(list[2].label, "Forget gone");
        compare(list[2].confirm, true);
        verify(list[2].confirmHint.indexOf("delete") >= 0);
        compare(list[2].forget.id, 2);
        compare(Entries.projectActions(null), []);
    }
}
