// The Access card's keys and answers (shell/portal/AccessCard.qml); run by
// nix/tests/access-card.nix. The dialogs are synthetic.
import QtQuick
import QtTest
import ".."
import "../portal"

Item {
    id: top

    width: 640
    height: 420

    Rectangle {
        anchors.fill: parent
        color: "#313244"
    }

    AccessCard {
        id: card

        dialogs: []
    }

    function camera(id, choices) {
        return {
            id: id,
            kind: "access",
            appId: "org.chromium.Chromium",
            parent: "wayland:abc",
            monitor: "eDP-1",
            since: 0,
            body: {
                title: "Allow Chromium to Use the Camera?",
                subtitle: "Chromium wants to access camera devices.",
                body: "Camera access can be changed at any time from the privacy settings.",
                grantLabel: "Allow",
                denyLabel: "Don't Allow",
                icon: "camera-web-symbolic",
                modal: true,
                choices: choices ?? []
            }
        };
    }

    readonly property var remember: ({ id: "remember", label: "Remember this choice", options: [], initial: "true" })
    readonly property var scope: ({ id: "scope", label: "Apply to", options: [{ id: "session", label: "This session" }, { id: "always", label: "Always" }], initial: "always" })

    TestCase {
        name: "AccessCard"
        when: windowShown

        function init() {
            StrataState.connected = true;
            StrataState.calls = [];
            card.dialogs = [];
            card.forceActiveFocus();
        }

        function show(dialogs) {
            card.dialogs = dialogs;
            card.children[0].forceActiveFocus();
        }

        function answers() {
            return StrataState.calls.filter(c => c.method === "portal.dialog.answer").map(c => c.params);
        }

        function test_enter_allows_only_once_armed() {
            show([camera(1)]);
            verify(card.visible);
            compare(card.armed, false);
            keyClick(Qt.Key_Return);
            compare(answers(), []);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 1, response: 0, results: { choices: {} } }]);
        }

        function test_esc_denies_at_once() {
            show([camera(2)]);
            keyClick(Qt.Key_Escape);
            compare(answers(), [{ id: 2, response: 1 }]);
        }

        function test_enter_on_deny_denies() {
            show([camera(3)]);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Tab);
            compare(card.focusIndex, card.denyIndex);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 3, response: 1 }]);
        }

        function test_choices_change_and_are_sent() {
            show([camera(4, [top.remember, top.scope])]);
            compare(card.values, { remember: "true", scope: "always" });
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Space);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Left);
            compare(card.values, { remember: "false", scope: "session" });
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 4, response: 0, results: { choices: { remember: "false", scope: "session" } } }]);
        }

        function test_the_oldest_is_shown_and_a_new_one_starts_fresh() {
            show([camera(5, [top.remember]), camera(6, [top.remember])]);
            compare(card.dialogId, 5);
            card.values = { remember: "false" };
            tryCompare(card, "armed", true, 2000);
            // Answered, it leaves the part, and the next is not yet armed.
            card.dialogs = [camera(6, [top.remember])];
            compare(card.dialogId, 6);
            compare(card.armed, false);
            compare(card.values, { remember: "true" });
            card.dialogs = [];
            verify(!card.visible);
        }

        function test_a_resync_disarms_the_same_id() {
            show([camera(9, [top.remember])]);
            tryCompare(card, "armed", true, 2000);
            card.values = { remember: "false" };
            // strata-core restarted: another dialog under the same id.
            StrataState.resynced();
            compare(card.armed, false);
            compare(card.values, { remember: "true" });
            keyClick(Qt.Key_Return);
            compare(answers(), []);
        }

        function test_no_card_while_disconnected() {
            show([camera(10)]);
            verify(card.visible);
            StrataState.connected = false;
            verify(!card.visible);
            StrataState.connected = true;
            verify(card.visible);
        }

        function test_the_card_draws() {
            show([camera(7, [top.remember, top.scope]), camera(8)]);
            tryCompare(card, "armed", true, 2000);
            wait(100);
            grabImage(top).save(Out.dir + "/card.png");
        }
    }
}
