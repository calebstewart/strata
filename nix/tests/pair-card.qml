// The Bluetooth pairing card's keys and calls (shell/bluetooth/
// PairCard.qml) and pairing.js; run by nix/tests/pair-card.nix. The
// requests are synthetic, shaped as the `bluetooth` part has them.
import QtQuick
import QtTest
import ".."
import "../bluetooth"
import "../bluetooth/pairing.js" as Pairing

Item {
    id: top

    width: 640
    height: 420

    Rectangle {
        anchors.fill: parent
        color: "#313244"
    }

    PairCard {
        id: card
    }

    function request(id, kind, extra) {
        return Object.assign({
            id: id,
            kind: kind,
            address: "AA:BB:CC:DD:EE:01",
            name: "Pixel 8",
            icon: "phone",
            code: kind === "confirm" || kind === "displayPasskey" ? "482913" : null,
            entered: kind === "displayPasskey" ? 0 : null,
            since: 100
        }, extra ?? {});
    }

    function set(r, others) {
        StrataState.parts = Object.assign({
            bluetooth: { agent: "registered", pairing: { address: "AA:BB:CC:DD:EE:01", name: "Pixel 8", icon: "phone", since: 90 }, request: r }
        }, others ?? {});
    }

    TestCase {
        name: "PairCard"
        when: windowShown

        function init() {
            StrataState.connected = true;
            StrataState.parts = {};
            card.shownIds = {};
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
            return findChild(card, "pinField");
        }

        function test_a_request_is_shown_once() {
            set(request(1, "confirm"));
            set(request(1, "confirm", { since: 101 }));
            tryCompare(StrataState, "calls", [{ method: "bluetooth.shown", params: { id: 1 } }]);
            wait(20);
            compare(calls("bluetooth.shown"), [{ id: 1 }]);
            verify(card.visible);
            compare(findChild(card, "pairTitle").text, "Pair with Pixel 8");
            compare(findChild(card, "pairMessage").text, "Does this code match the one on Pixel 8?");
        }

        function test_nothing_is_shown_while_locked() {
            set(request(2, "confirm"), { notifications: { locked: true } });
            verify(!card.visible);
            wait(20);
            compare(calls("bluetooth.shown"), []);
            // Unlocked while it is still asked: shown then.
            set(request(2, "confirm"), { notifications: { locked: false } });
            tryVerify(() => calls("bluetooth.shown").length === 1);
            compare(calls("bluetooth.shown"), [{ id: 2 }]);
            verify(card.visible);
        }

        function test_enter_confirms_only_once_armed() {
            set(request(3, "confirm"));
            compare(card.armed, false);
            keyClick(Qt.Key_Return);
            compare(calls("bluetooth.confirm"), []);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(calls("bluetooth.confirm"), [{ id: 3 }]);
            // Once.
            keyClick(Qt.Key_Return);
            compare(calls("bluetooth.confirm").length, 1);
        }

        function test_a_code_to_type_on_the_device_has_nothing_to_confirm() {
            set(request(4, "displayPasskey", { name: "MX Keys", icon: "input-keyboard", entered: 3 }));
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(calls("bluetooth.confirm"), []);
            compare(calls("bluetooth.respond"), []);
            // Nothing to answer, so Enter is Cancel's.
            compare(card.focusIndex, 2);
            compare(findChild(card, "pairMessage").text, "Type this code on MX Keys, then press Enter on it.");
            verify(findChild(card, "pairCode").text.indexOf("482</font> 913") >= 0);
        }

        function test_a_pin_is_sent_once_valid_and_the_field_empties() {
            set(request(5, "pin"));
            tryCompare(card, "armed", true, 2000);
            compare(card.focusIndex, 0);
            keyClick(Qt.Key_Return);
            compare(calls("bluetooth.respond"), []);
            type("0000");
            compare(field().text, "0000");
            keyClick(Qt.Key_Return);
            compare(calls("bluetooth.respond"), [{ id: 5, text: "0000" }]);
            compare(field().text, "");
        }

        function test_a_passkey_takes_digits_only() {
            set(request(6, "passkey"));
            tryCompare(card, "armed", true, 2000);
            type("12a");
            keyClick(Qt.Key_Return);
            compare(calls("bluetooth.respond"), []);
        }

        function test_esc_cancels() {
            set(request(7, "displayPin", { code: "0000" }));
            keyClick(Qt.Key_Escape);
            compare(calls("bluetooth.cancel"), [{}]);
        }

        // A card that opens on Cancel (a code to type on a keyboard) does
        // not take the Enter that started the pairing.
        function test_enter_on_cancel_waits_to_be_armed_too() {
            set(request(11, "displayPasskey"));
            compare(card.focusIndex, 2);
            keyClick(Qt.Key_Return);
            keyClick(Qt.Key_Space);
            compare(calls("bluetooth.cancel"), []);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(calls("bluetooth.cancel"), [{}]);
        }

        function test_tab_to_cancel_and_space_presses_it() {
            set(request(8, "confirm"));
            tryCompare(card, "armed", true, 2000);
            compare(card.focusIndex, 1);
            keyClick(Qt.Key_Tab);
            compare(card.focusIndex, 2);
            keyClick(Qt.Key_Space);
            compare(calls("bluetooth.cancel"), [{}]);
            compare(calls("bluetooth.confirm"), []);
        }

        function test_it_waits_behind_a_polkit_or_portal_card() {
            set(request(9, "confirm"), { polkit: { agent: "registered", other: null, requests: [{ id: 1, since: 50 }] } });
            verify(!card.visible);
            // Still said to be shown: it only waits.
            tryVerify(() => calls("bluetooth.shown").length === 1);
            compare(calls("bluetooth.shown"), [{ id: 9 }]);
            set(request(9, "confirm"), { portalDialogs: [{ id: 2, kind: "access", since: 50 }] });
            verify(!card.visible);
            set(request(9, "confirm"));
            verify(card.visible);
        }

        function test_nothing_without_strata_core() {
            set(request(10, "confirm"));
            StrataState.connected = false;
            verify(!card.visible);
            StrataState.connected = true;
        }

        // pairing.js on its own.
        function test_code_parts() {
            compare(Pairing.codeParts({ kind: "confirm", code: "048213" }), { done: "", rest: "048 213" });
            compare(Pairing.codeParts({ kind: "displayPasskey", code: "482913", entered: 2 }), { done: "48", rest: "2 913" });
            compare(Pairing.codeParts({ kind: "displayPasskey", code: "482913", entered: 4 }), { done: "482 9", rest: "13" });
            compare(Pairing.codeParts({ kind: "displayPasskey", code: "482913", entered: 9 }), { done: "482 913", rest: "" });
            compare(Pairing.codeParts({ kind: "displayPin", code: "1234" }), { done: "", rest: "1234" });
            compare(Pairing.codeParts(null), { done: "", rest: "" });
        }

        function test_valid() {
            verify(Pairing.valid("passkey", "123456"));
            verify(!Pairing.valid("passkey", "1234567"));
            verify(!Pairing.valid("passkey", ""));
            verify(Pairing.valid("pin", "0000"));
            verify(!Pairing.valid("pin", ""));
            verify(!Pairing.valid("pin", "a\nb"));
            verify(!Pairing.valid("confirm", "1"));
        }

        function test_names_and_messages() {
            compare(Pairing.title({ name: "", address: "AA:BB" }), "Pair with AA:BB");
            compare(Pairing.subtitle({ icon: "audio-headset" }), "Bluetooth · headset");
            compare(Pairing.subtitle({ icon: "" }), "Bluetooth");
            compare(Pairing.message({ kind: "pin", name: "Car Kit" }), "Type the PIN for Car Kit. Older devices often use 0000 or 1234.");
            compare(Pairing.ring("pin"), [0, 1, 2]);
            compare(Pairing.ring("confirm"), [1, 2]);
            compare(Pairing.ring("displayPin"), [2]);
            compare(Pairing.nextFocus(2, 1, "pin"), 0);
            compare(Pairing.nextFocus(0, -1, "pin"), 2);
        }

        function test_zz_pictures() {
            set(request(20, "confirm"));
            wait(50);
            grabImage(top).save(Out.dir + "/confirm.png");
            set(request(21, "displayPasskey", { name: "MX Keys", icon: "input-keyboard", entered: 3 }));
            wait(50);
            grabImage(top).save(Out.dir + "/keyboard.png");
            set(request(22, "pin", { name: "Car Kit", icon: "audio-card" }));
            type("00");
            wait(50);
            grabImage(top).save(Out.dir + "/pin.png");
        }
    }
}
