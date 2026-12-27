// The polkit card's keys and calls (shell/polkit/PolkitCard.qml); run by
// nix/tests/polkit-card.nix. The requests are synthetic.
import QtQuick
import QtTest
import ".."
import "../polkit"
import "../polkit/polkit.js" as Polkit

Item {
    id: top

    width: 640
    height: 480

    Rectangle {
        anchors.fill: parent
        color: "#313244"
    }

    PolkitCard {
        id: card
    }

    function request(id, extra) {
        return Object.assign({
            id: id,
            actionId: "org.freedesktop.policykit.exec",
            message: "Authentication is needed to run `/run/current-system/sw/bin/nixos-rebuild' as the super user",
            iconName: "",
            program: "pkexec",
            pid: 48213,
            commandLine: "nixos-rebuild switch --flake .#host",
            details: [],
            unit: null,
            identities: [{ uid: 1000, name: "caleb", realName: "Caleb Stewart" }],
            uid: 1000,
            prompt: { text: "Password: ", echo: false },
            checking: false,
            info: "",
            error: "",
            failures: 0,
            maxFailures: 3,
            since: 100
        }, extra ?? {});
    }

    function set(requests, others) {
        StrataState.parts = Object.assign({ polkit: { agent: "registered", other: null, requests: requests } }, others ?? {});
    }

    TestCase {
        name: "PolkitCard"
        when: windowShown

        function init() {
            StrataState.connected = true;
            // The last test's request leaves the screen here: its calls
            // are not this test's.
            StrataState.parts = {};
            card.shownIds = {};
            card.toldOnScreen = -1;
            StrataState.calls = [];
        }

        function calls(method) {
            return StrataState.calls.filter(c => c.method === method).map(c => c.params);
        }

        function type(text) {
            for (const ch of text)
                keyClick(ch);
        }

        function field() {
            return findChild(card, "passwordField");
        }

        function test_each_request_is_shown_once() {
            set([request(1), request(2, { since: 200 })]);
            compare(calls("polkit.shown"), [{ id: 1 }, { id: 2 }]);
            set([request(1, { info: "x" }), request(2, { since: 200 })]);
            compare(calls("polkit.shown").length, 2);
            verify(card.visible);
            compare(card.requestId, 1);
        }

        function test_enter_sends_once_armed_and_empties_the_field() {
            set([request(3)]);
            compare(card.armed, false);
            type("hunter2");
            compare(field().text, "hunter2");
            keyClick(Qt.Key_Return);
            compare(calls("polkit.respond"), []);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(calls("polkit.respond"), [{ id: 3, text: "hunter2" }]);
            compare(field().text, "");
            compare(card.sentLength, 7);
        }

        function test_an_empty_field_sends_nothing() {
            set([request(4)]);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(calls("polkit.respond"), []);
        }

        function test_nothing_is_typed_while_checking() {
            set([request(5, { checking: true })]);
            tryCompare(card, "armed", true, 2000);
            type("abc");
            compare(field().text, "");
            keyClick(Qt.Key_Return);
            compare(calls("polkit.respond"), []);
        }

        function test_esc_cancels() {
            set([request(6)]);
            keyClick(Qt.Key_Escape);
            compare(calls("polkit.cancel"), [{ id: 6 }]);
        }

        function test_esc_cancels_with_no_prompt() {
            set([request(7, { prompt: null, info: "Place your finger on the fingerprint reader" })]);
            verify(findChild(card, "infoPanel").visible);
            keyClick(Qt.Key_Escape);
            compare(calls("polkit.cancel"), [{ id: 7 }]);
        }

        function test_tab_to_cancel_and_space_presses_it() {
            set([request(8)]);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Tab);
            compare(card.focusIndex, 2);
            keyClick(Qt.Key_Space);
            compare(calls("polkit.cancel"), [{ id: 8 }]);
        }

        function test_a_space_in_the_field_is_typed() {
            set([request(9)]);
            type("a b");
            compare(field().text, "a b");
        }

        function test_only_the_request_on_screen_is_visible() {
            set([request(30), request(31, { since: 300 })]);
            compare(calls("polkit.visible"), [{ id: 30, visible: true }]);
            // Locked: out of sight, and back after the unlock.
            set([request(30), request(31, { since: 300 })], { notifications: { locked: true } });
            compare(calls("polkit.visible")[1], { id: 30, visible: false });
            set([request(30), request(31, { since: 300 })], { notifications: { locked: false } });
            compare(calls("polkit.visible")[2], { id: 30, visible: true });
            // The first ends: the next comes on screen.
            set([request(31, { since: 300 })]);
            compare(calls("polkit.visible").slice(3), [{ id: 30, visible: false }, { id: 31, visible: true }]);
            // Behind an older portal card: out of sight.
            set([request(31, { since: 300 })], { portalDialogs: [{ id: 1, kind: "access", since: 50, body: {} }] });
            compare(calls("polkit.visible")[5], { id: 31, visible: false });
        }

        function test_the_lock_hides_the_card_and_drops_what_was_typed() {
            set([request(10)]);
            type("secret");
            set([request(10)], { notifications: { locked: true } });
            verify(!card.visible);
            compare(field().text, "");
            // Still shown, as far as strata-core knows.
            compare(calls("polkit.shown"), [{ id: 10 }]);
            set([request(10)], { notifications: { locked: false } });
            verify(card.visible);
            compare(card.armed, false);
        }

        function test_an_older_portal_card_goes_first() {
            const dialog = { id: 1, kind: "access", since: 50, body: {} };
            set([request(11)], { portalDialogs: [dialog] });
            verify(!card.visible);
            compare(calls("polkit.shown"), [{ id: 11 }]);
            set([request(11)], { portalDialogs: [] });
            verify(card.visible);
            // A newer one waits for this card instead.
            set([request(11)], { portalDialogs: [Object.assign({}, dialog, { since: 500 })] });
            verify(card.visible);
        }

        function test_a_failure_empties_the_field_and_says_so() {
            set([request(12)]);
            type("wrong");
            set([request(12, { failures: 1 })]);
            compare(field().text, "");
            compare(findChild(card, "errorLine").text, "That didn't work. Try again.");
            // PAM's own message wins.
            set([request(12, { failures: 1, error: "Account locked" })]);
            compare(findChild(card, "errorLine").text, "Account locked");
        }

        function test_identities_change_with_the_arrows() {
            const ids = [{ uid: 1000, name: "caleb", realName: "Caleb Stewart" }, { uid: 1001, name: "alex", realName: "" }, { uid: 0, name: "root", realName: "" }];
            set([request(13, { identities: ids })]);
            keyClick(Qt.Key_Backtab);
            compare(card.focusIndex, 3);
            keyClick(Qt.Key_Right);
            compare(calls("polkit.identity"), [{ id: 13, uid: 1001 }]);
            keyClick(Qt.Key_Left);
            compare(calls("polkit.identity")[1], { id: 13, uid: 0 });
        }

        function test_the_command_collapses_while_sharing_and_opens_on_request() {
            const share = { capture: { uses: [{ kind: "screen" }] } };
            set([request(14)]);
            verify(findChild(card, "commandText").visible);
            verify(!findChild(card, "commandToggle").visible);
            set([request(14)], share);
            // Still there, one step away.
            verify(findChild(card, "commandLine").visible);
            verify(!findChild(card, "commandText").visible);
            compare(findChild(card, "commandToggle").text, "Show command ▸");
            // field → Authenticate → Cancel → Show command.
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Tab);
            compare(card.focusIndex, 4);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            verify(findChild(card, "commandText").visible);
            compare(findChild(card, "commandToggle").text, "Hide ▾");
            keyClick(Qt.Key_Space);
            verify(!findChild(card, "commandText").visible);
            // Enter and Space there never authenticate or cancel.
            compare(calls("polkit.respond"), []);
            compare(calls("polkit.cancel"), []);
            keyClick(Qt.Key_Space);
            verify(card.commandOpen);
            // The next request starts closed.
            set([request(16)], share);
            verify(!card.commandOpen);
            verify(!findChild(card, "commandText").visible);
            compare(card.focusIndex, 0);
        }

        // The visible text on the card, walked from `item`.
        function shownText(item) {
            if (!item.visible)
                return [];
            let out = typeof item.text === "string" && item.text !== "" ? [item.text] : [];
            for (let i = 0; i < item.children.length; i++)
                out = out.concat(shownText(item.children[i]));
            return out;
        }

        function test_a_command_named_in_the_message_stays_hidden_while_sharing() {
            const command = "/run/current-system/sw/bin/nixos-rebuild switch --flake /home/caleb/git/stewos";
            // strata-core has put the reference in the command's place.
            const stewos = {
                actionId: "org.stewos.elevate",
                message: "Run as root: the command below in /home/caleb/git/stewos",
                commandLine: command
            };
            set([request(25, stewos)], { capture: { uses: [{ kind: "screen" }] } });
            verify(shownText(card).some(t => t.startsWith("Run as root: the command below")));
            verify(!shownText(card).some(t => t.includes(command)));
            // Show command: the one way to it.
            keyClick(Qt.Key_Backtab);
            compare(card.focusIndex, 4);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            verify(shownText(card).some(t => t.includes(command)));
        }

        function test_a_long_command_shows_in_full() {
            const long = "/run/current-system/sw/bin/nixos-rebuild switch" + " --option substituters https://cache.example.org".repeat(12) + " --flake /home/caleb/git/stewos";
            set([request(26, { message: "Run as root: the command below in /home/caleb/git/stewos", commandLine: long })]);
            const text = findChild(card, "commandText");
            verify(text.visible);
            verify(text.lineCount > 4);
            verify(!text.truncated);
            // The box holds every line.
            verify(findChild(card, "commandLine").height >= text.implicitHeight);
        }

        function test_the_share_ending_leaves_the_toggle() {
            set([request(17)], { capture: { uses: [{ kind: "screen" }] } });
            keyClick(Qt.Key_Backtab);
            compare(card.focusIndex, 4);
            set([request(17)]);
            compare(card.focusIndex, 0);
            verify(findChild(card, "commandText").visible);
        }

        function test_a_unit_job_shows_its_unit() {
            const unit = { name: "tailscaled.service", verb: "restart", description: "Tailscale node agent", transient: false };
            set([request(18, { actionId: "org.freedesktop.systemd1.manage-units", program: "systemctl", commandLine: "", unit: unit })]);
            verify(findChild(card, "unitBox").visible);
            compare(findChild(card, "unitTitle").text, "Tailscale node agent");
            compare(findChild(card, "unitLine").text, "tailscaled.service · restart");
            verify(!findChild(card, "commandLine").visible);
            // Still shown while sharing.
            set([request(18, { commandLine: "", unit: unit })], { capture: { uses: [{ kind: "screen" }] } });
            verify(findChild(card, "unitTitle").visible);
            // Not known yet (or not found): the name and verb alone.
            set([request(19, { commandLine: "", unit: Object.assign({}, unit, { description: "" }) })]);
            verify(!findChild(card, "unitTitle").visible);
            verify(findChild(card, "unitLine").visible);
            set([request(19)]);
            verify(!findChild(card, "unitBox").visible);
        }

        function test_no_card_while_disconnected() {
            set([request(15)]);
            verify(card.visible);
            StrataState.connected = false;
            verify(!card.visible);
            StrataState.connected = true;
        }

        function test_the_card_draws() {
            set([request(20, { details: [["drive", "Samsung T7"]] }), request(21, { since: 300 })]);
            tryCompare(card, "armed", true, 2000);
            type("hunter2");
            wait(100);
            grabImage(top).save(Out.dir + "/polkit.png");
            const ids = [{ uid: 1000, name: "caleb", realName: "Caleb Stewart" }, { uid: 1001, name: "alex", realName: "Alex" }, { uid: 0, name: "root", realName: "" }];
            set([request(22, { identities: ids, program: "gnome-disks", commandLine: "", message: "Authentication is required to mount Samsung T7 (/dev/sda1)" })]);
            wait(100);
            grabImage(top).save(Out.dir + "/identities.png");
            set([request(23, { failures: 1 })]);
            wait(100);
            grabImage(top).save(Out.dir + "/failed.png");
            set([request(24, { prompt: null, info: "Place your finger on the fingerprint reader", commandLine: "", program: "systemctl" })]);
            wait(100);
            grabImage(top).save(Out.dir + "/fingerprint.png");
            const units = { actionId: "org.freedesktop.systemd1.manage-units", commandLine: "", program: "systemctl", pid: 50122 };
            set([request(25, Object.assign({ message: "Authentication is required to restart 'tailscaled.service'.", unit: { name: "tailscaled.service", verb: "restart", description: "Tailscale node agent", transient: false } }, units))]);
            wait(100);
            grabImage(top).save(Out.dir + "/unit.png");
            set([request(26, Object.assign({}, units, { program: "run0", pid: 48213, message: "Authentication is required to start transient unit 'run-p48213-i5512.service'.", unit: { name: "run-p48213-i5512.service", verb: "start", description: "", transient: true } }))]);
            wait(100);
            grabImage(top).save(Out.dir + "/transient.png");
            set([request(27)], { capture: { uses: [{ kind: "screen" }] } });
            wait(100);
            grabImage(top).save(Out.dir + "/sharing.png");
        }
    }

    TestCase {
        name: "PolkitJs"

        function test_prompt_label() {
            const r = request(1);
            compare(Polkit.promptLabel(r), "Password for caleb");
            compare(Polkit.promptLabel(Object.assign({}, r, { prompt: { text: "Enter PIN for token: ", echo: false } })), "Enter PIN for token");
        }

        function test_who() {
            compare(Polkit.who({ program: "pkexec", pid: 3 }), "pkexec · pid 3");
            compare(Polkit.who({ program: "", pid: 3 }), "pid 3");
            compare(Polkit.who({ program: "", pid: null }), "");
        }

        function test_attempt() {
            compare(Polkit.attempt({ failures: 0, maxFailures: 3 }), "");
            compare(Polkit.attempt({ failures: 1, maxFailures: 3 }), "attempt 2 of 3");
        }

        function test_turns() {
            const req = { since: 100 };
            compare(Polkit.polkitWaits(req, [{ since: 100 }]), true);
            compare(Polkit.polkitWaits(req, [{ since: 101 }]), false);
            compare(Polkit.polkitWaits(req, []), false);
            compare(Polkit.portalWaits({ since: 100 }, [req], false), false);
            compare(Polkit.portalWaits({ since: 101 }, [req], false), true);
            // Locked, the polkit card is hidden and does not hold the turn.
            compare(Polkit.portalWaits({ since: 101 }, [req], true), false);
        }

        function test_focus_cycle() {
            compare(Polkit.nextFocus(2, 1, 1), 0);
            compare(Polkit.nextFocus(2, 1, 2), 3);
            compare(Polkit.nextFocus(0, -1, 1), 2);
            // The command's toggle comes before the identities.
            compare(Polkit.nextFocus(2, 1, 2, true), 4);
            compare(Polkit.nextFocus(4, 1, 2, true), 3);
            compare(Polkit.nextFocus(4, 1, 1, true), 0);
            compare(Polkit.nextFocus(0, -1, 1, true), 4);
            // A stop that went: back to the field.
            compare(Polkit.nextFocus(4, 1, 1, false), 0);
        }

        function test_unit_lines() {
            const unit = { name: "a.service", verb: "stop", description: "A", transient: false };
            compare(Polkit.unitTitle({ unit: unit }), "A");
            compare(Polkit.unitLine({ unit: unit }), "a.service · stop");
            compare(Polkit.unitTitle({ unit: Object.assign({}, unit, { transient: true, description: "" }) }), "A new transient unit. strata can't see what it will run.");
            compare(Polkit.unitTitle({ unit: null }), "");
            compare(Polkit.unitLine({}), "");
        }

        function test_stepped_uid() {
            const r = { uid: 1, identities: [{ uid: 1 }, { uid: 2 }] };
            compare(Polkit.steppedUid(r, 1), 2);
            compare(Polkit.steppedUid(r, -1), 2);
            compare(Polkit.steppedUid({ uid: 1, identities: [{ uid: 1 }] }, 1), 1);
        }
    }
}
