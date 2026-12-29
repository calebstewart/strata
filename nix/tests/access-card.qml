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

    function shortcuts(id, persistent) {
        return {
            id: id,
            kind: "shortcuts",
            appId: "org.chromium.Chromium",
            parent: "",
            monitor: "eDP-1",
            since: 0,
            body: {
                persistent: persistent !== false,
                shortcuts: [
                    { id: "ptt", description: "Push to talk", preferred: "CTRL+SHIFT+m", key: "CTRL + SHIFT + M", display: "Ctrl+Shift+M" },
                    { id: "mute", description: "Toggle mute", preferred: "LOGO+m", key: "SUPER + M", display: "Super+M", problem: "taken", takenBy: "toggle-mic" },
                    { id: "answer", description: "Answer call", preferred: "", key: "", display: "" }
                ]
            }
        };
    }

    function background(id, appId) {
        return {
            id: id,
            kind: "background",
            appId: appId ?? "org.gnome.Fractal",
            parent: "",
            monitor: "eDP-1",
            since: 0,
            body: {
                name: "Fractal"
            }
        };
    }

    // Hyprland's dialogs (#456): one about a frozen window, or another.
    function frozen(id) {
        return {
            id: id,
            kind: "hyprland",
            appId: "gimp",
            parent: "",
            monitor: "eDP-1",
            since: 0,
            body: {
                title: "Application Not Responding",
                appTitle: "",
                text: "An application untitled-1.xcf - gimp is not responding.\nWhat do you want to do with it?",
                buttons: ["Terminate", "Wait"],
                window: { address: "0x1", class: "gimp", title: "untitled-1.xcf", pid: 42 }
            }
        };
    }

    function permission(id) {
        return {
            id: id,
            kind: "hyprland",
            appId: "",
            parent: "",
            monitor: null,
            since: 0,
            body: {
                title: "Permission request",
                appTitle: "",
                text: "An application <b>obs</b> is trying to capture your screen.\n\nDo you want to allow it to?<br/><br/><i>Hint: rules go in the Hyprland config.</i>",
                buttons: ["Deny", "Allow and remember", "Allow once"],
                window: null
            }
        };
    }

    // Permissions1: an app's permissions on one card.
    function batch(id, granted) {
        return {
            id: id,
            kind: "permissions",
            appId: "org.chromium.Chromium",
            parent: "",
            monitor: "eDP-1",
            since: 0,
            body: {
                title: "Let Chromium use these?",
                subtitle: "You can change each one later in the palette’s Permissions.",
                items: [
                    { id: "projects", name: "Projects", lines: ["Names and folders of your projects, and which one is in front", "Open a terminal in a project"] },
                    { id: "attention", name: "Asking for your attention", lines: ["When Chromium marks something urgent, the status line pulses."] }
                ],
                granted: granted ?? []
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
            StrataState.replies = {};
            StrataState.parts = {};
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

        // The items under item that are on screen and read text.
        function drawn(item, text) {
            let found = item.visible && item.height > 0 && item.text === text ? [item] : [];
            for (let i = 0; i < item.children.length; i++)
                found = found.concat(drawn(item.children[i], text));
            return found;
        }

        // #588: a host app's question says a denial is not enforced, and is
        // answered as any other.
        function test_a_host_apps_card_says_a_denial_is_not_enforced() {
            show([camera(60)]);
            compare(drawn(card, "Not enforced if denied").length, 0);
            const host = camera(61);
            host.body.advisory = true;
            show([host]);
            tryVerify(() => drawn(card, "Not enforced if denied").length === 1);
            // The frontend's own words stay.
            compare(card.bodyText, "Camera access can be changed at any time from the privacy settings.");
            keyClick(Qt.Key_Escape);
            compare(answers(), [{ id: 61, response: 1 }]);
        }

        // Permissions1's card says it on the rows it is true of, not on top.
        function test_a_batch_row_says_a_denial_is_not_enforced() {
            show([batch(62)]);
            compare(drawn(card, "Not enforced if denied").length, 0);
            const host = batch(63);
            host.body.items[0].advisory = true;
            show([host]);
            compare(card.grantRows.map(r => r.advisory), [true, false]);
            // One note, in the column headed by the marked row's name.
            tryVerify(() => drawn(card, "Not enforced if denied").length === 1);
            const column = drawn(card, "Not enforced if denied")[0].parent;
            compare(drawn(column, "Projects").length, 1);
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

        function test_an_older_polkit_request_goes_first() {
            // #359: one exclusive card at a time, the older first.
            StrataState.parts = { polkit: { requests: [{ id: 1, since: -1 }] } };
            show([camera(40)]);
            verify(!card.visible);
            StrataState.parts = {};
            verify(card.visible);
            compare(card.armed, false);
            keyClick(Qt.Key_Return);
            compare(answers(), []);
            // Not while the screen is locked: the polkit card is hidden.
            StrataState.parts = { polkit: { requests: [{ id: 1, since: -1 }] }, notifications: { locked: true } };
            verify(card.visible);
        }

        function test_no_card_while_disconnected() {
            show([camera(10)]);
            verify(card.visible);
            StrataState.connected = false;
            verify(!card.visible);
            StrataState.connected = true;
            verify(card.visible);
        }

        function calls(method) {
            return StrataState.calls.filter(c => c.method === method).map(c => c.params);
        }

        // #463: what the card says to strata-core.
        function acks() {
            wait(0);
            return StrataState.calls.filter(c => c.method === "portal.dialog.shown" || c.method === "portal.dialog.visible");
        }

        function test_the_queue_is_taken_and_the_one_on_screen_said() {
            show([camera(50), camera(51)]);
            compare(acks(), [
                { method: "portal.dialog.shown", params: { id: 50 } },
                { method: "portal.dialog.visible", params: { id: 50, visible: true } },
                { method: "portal.dialog.shown", params: { id: 51 } }
            ]);
            // Answered: the next is on screen, and nothing is taken twice.
            StrataState.calls = [];
            card.dialogs = [camera(51)];
            compare(acks(), [{ method: "portal.dialog.visible", params: { id: 51, visible: true } }]);
            StrataState.calls = [];
            card.dialogs = [camera(51)];
            compare(acks(), []);
        }

        function test_a_card_waiting_behind_polkit_is_taken_not_visible() {
            StrataState.parts = { polkit: { requests: [{ id: 1, since: -1 }] } };
            show([camera(52)]);
            compare(acks(), [{ method: "portal.dialog.shown", params: { id: 52 } }]);
            StrataState.calls = [];
            StrataState.parts = {};
            compare(acks(), [{ method: "portal.dialog.visible", params: { id: 52, visible: true } }]);
        }

        function test_a_card_under_the_lock_is_taken_not_visible() {
            StrataState.parts = { notifications: { locked: true } };
            show([camera(53)]);
            compare(acks(), [{ method: "portal.dialog.shown", params: { id: 53 } }]);
            StrataState.calls = [];
            StrataState.parts = {};
            compare(acks(), [{ method: "portal.dialog.visible", params: { id: 53, visible: true } }]);
            StrataState.calls = [];
            StrataState.parts = { notifications: { locked: true } };
            compare(acks(), [{ method: "portal.dialog.visible", params: { id: 53, visible: false } }]);
        }

        function test_a_resync_takes_the_queue_again() {
            show([camera(54)]);
            StrataState.calls = [];
            StrataState.resynced();
            compare(acks(), [
                { method: "portal.dialog.shown", params: { id: 54 } },
                { method: "portal.dialog.visible", params: { id: 54, visible: true } }
            ]);
        }

        function test_shortcuts_are_listed_with_what_is_taken() {
            show([shortcuts(20)]);
            compare(card.isShortcuts, true);
            compare(card.title, "Chromium wants keys that work everywhere");
            compare(card.rows.map(r => r.on), [true, false, false]);
            compare(card.grantLabel, "Allow 1");
            // The taken one cannot be ticked; the keyless one can.
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Space);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Space);
            compare(card.rows.map(r => r.on), [true, false, true]);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Tab);
            compare(card.focusIndex, card.grantIndex);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 20, response: 0, results: { shortcuts: { ptt: "CTRL + SHIFT + M", answer: "" } } }]);
        }

        function test_enter_on_a_shortcut_takes_a_new_key() {
            show([shortcuts(21)]);
            StrataState.replies = { "shortcuts.check": { key: "CTRL + ALT + M", display: "Ctrl+Alt+M" } };
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Return);
            compare(card.capturing, 1);
            compare(calls("shortcuts.capture"), [{ on: true }]);
            // Enter while taking a key is the key, not Allow.
            keyClick(Qt.Key_M, Qt.ControlModifier | Qt.AltModifier);
            compare(card.capturing, -1);
            compare(calls("shortcuts.capture"), [{ on: true }, { on: false }]);
            compare(calls("shortcuts.check"), [{ key: "CTRL + ALT + M" }]);
            compare(card.rows[1].on, true);
            compare(card.rows[1].display, "Ctrl+Alt+M");
            compare(answers(), []);
        }

        function test_esc_while_taking_a_key_keeps_the_old_one() {
            show([shortcuts(22)]);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Return);
            compare(card.capturing, 0);
            keyClick(Qt.Key_Escape);
            compare(card.capturing, -1);
            compare(card.rows[0].display, "Ctrl+Shift+M");
            compare(answers(), []);
            // Esc again denies, and ends nothing twice.
            keyClick(Qt.Key_Escape);
            compare(answers(), [{ id: 22, response: 1 }]);
            compare(calls("shortcuts.capture"), [{ on: true }, { on: false }]);
        }

        function test_a_capture_strata_core_ended_lets_keys_back() {
            show([shortcuts(24)]);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Return);
            compare(card.capturing, 0);
            StrataState.event("shortcuts.captureEnded", {});
            compare(card.capturing, -1);
            compare(card.rows[0].display, "Ctrl+Shift+M");
            // Not ended a second time from here.
            compare(calls("shortcuts.capture"), [{ on: true }]);
        }

        function test_an_app_with_no_id_is_told_so() {
            show([shortcuts(23, false)]);
            compare(card.bodyText, "This app has no id, so these last only until it quits.");
        }

        function test_the_shortcuts_card_draws() {
            show([shortcuts(24)]);
            tryCompare(card, "armed", true, 2000);
            wait(100);
            grabImage(top).save(Out.dir + "/shortcuts.png");
        }

        function test_background_starts_on_this_time() {
            show([background(30)]);
            compare(card.title, "Fractal is running in the background");
            compare(card.focusIndex, 1);
            // Not armed yet: Enter does nothing.
            keyClick(Qt.Key_Return);
            compare(answers(), []);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 30, response: 0, results: { result: 2 } }]);
        }

        function test_background_esc_is_this_time_even_on_stop() {
            show([background(31)]);
            keyClick(Qt.Key_Tab);
            compare(card.focusIndex, 2);
            keyClick(Qt.Key_Escape);
            compare(answers(), [{ id: 31, response: 0, results: { result: 2 } }]);
        }

        function test_background_stop_and_allow_are_chosen() {
            show([background(32)]);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 32, response: 0, results: { result: 0 } }]);

            StrataState.calls = [];
            show([background(33)]);
            keyClick(Qt.Key_Backtab);
            compare(card.focusIndex, 0);
            keyClick(Qt.Key_Space);
            compare(answers(), [{ id: 33, response: 0, results: { result: 1 } }]);
        }

        // The hint never covers a button: beside the row with room, or under
        // it. Checked at the real width and with a hint far too long for it.
        function hintClear() {
            const buttons = findChild(card, "cardButtons");
            const hint = findChild(card, "cardHint");
            const besideRow = hint.x >= buttons.x + buttons.width;
            const underRow = hint.y >= buttons.y + buttons.height;
            return besideRow || underRow;
        }

        function test_the_hint_never_covers_the_buttons() {
            show([background(35)]);
            wait(50);
            verify(hintClear());
            const hint = findChild(card, "cardHint");
            hint.text = "A hint much too long to sit beside three buttons on this card, whatever the font";
            wait(50);
            verify(hintClear());
            show([camera(36)]);
            wait(50);
            verify(hintClear());
        }

        function test_the_background_card_draws() {
            show([background(34)]);
            tryCompare(card, "armed", true, 2000);
            wait(100);
            grabImage(top).save(Out.dir + "/background.png");
        }

        function test_a_frozen_window_starts_on_wait() {
            show([frozen(40)]);
            compare(card.title, "gimp isn't responding");
            compare(card.subtitle, "\u201cuntitled-1.xcf\u201d stopped answering. It may still recover.");
            compare(card.focusIndex, 1);
            keyClick(Qt.Key_Return);
            compare(answers(), []);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 40, response: 0, results: { button: 1 } }]);
        }

        function test_a_frozen_window_esc_waits_even_on_force_quit() {
            show([frozen(41)]);
            keyClick(Qt.Key_Tab);
            compare(card.focusIndex, 0);
            keyClick(Qt.Key_Escape);
            compare(answers(), [{ id: 41, response: 0, results: { button: 1 } }]);
        }

        function test_force_quit_answers_terminate() {
            show([frozen(42)]);
            keyClick(Qt.Key_Backtab);
            keyClick(Qt.Key_Space);
            compare(answers(), [{ id: 42, response: 0, results: { button: 0 } }]);
        }

        function test_another_dialog_has_no_focus_and_esc_closes() {
            show([permission(43)]);
            compare(card.title, "Permission request");
            compare(card.head.name, "Hyprland");
            compare(card.focusIndex, -1);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(answers(), []);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 43, response: 0, results: { button: 1 } }]);

            StrataState.calls = [];
            show([permission(44)]);
            keyClick(Qt.Key_Escape);
            compare(answers(), [{ id: 44, response: 1 }]);
        }

        function test_the_hyprland_cards_draw() {
            show([frozen(45)]);
            tryCompare(card, "armed", true, 2000);
            wait(100);
            grabImage(top).save(Out.dir + "/frozen.png");
            show([permission(46)]);
            wait(100);
            grabImage(top).save(Out.dir + "/hyprland.png");
        }

        function test_batch_esc_is_not_now() {
            show([batch(50)]);
            compare(card.title, "Let Chromium use these?");
            keyClick(Qt.Key_Escape);
            compare(answers(), [{ id: 50, response: 1 }]);
        }

        function test_batch_enter_allows_the_ticked_rows_once_armed() {
            show([batch(51)]);
            keyClick(Qt.Key_Down);
            keyClick(Qt.Key_Down);
            compare(card.focusIndex, 1);
            keyClick(Qt.Key_Space);
            compare(card.grantRows[1].on, false);
            compare(card.batchButtons[0].label, "Allow 1");
            keyClick(Qt.Key_Return);
            compare(answers(), []);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 51, response: 0, results: { answer: "allow", allowed: ["projects"] } }]);
        }

        function test_batch_deny_all_and_none_ticked() {
            show([batch(52)]);
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Space);
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Space);
            // Nothing ticked: Allow does nothing.
            compare(card.batchButtons[0].label, "Allow none");
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Return);
            compare(answers(), []);
            // Deny all.
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 52, response: 0, results: { answer: "deny" } }]);
        }

        function test_the_batch_card_draws() {
            const d = batch(53, [{ id: "commands", name: "Palette commands", by: "nix" }]);
            d.body.items[0].advisory = true;
            show([d]);
            compare(card.lockedRows, [{ id: "commands", name: "Palette commands", state: "Set in Nix" }]);
            tryCompare(card, "armed", true, 2000);
            wait(100);
            grabImage(top).save(Out.dir + "/permissions.png");
        }

        // An overlay tile's row (#577): its id goes back as it came.
        function test_a_batch_tile_row() {
            const d = batch(54, [{ id: "tiles:fan", name: "Overlay tile “Fan”", by: "stored" }]);
            d.body.items = [{ id: "tiles:vpn", name: "Overlay tile “VPN”", lines: ["Toggle with a menu"] }];
            show([d]);
            compare(card.lockedRows[0].name, "Overlay tile “Fan”");
            tryCompare(card, "armed", true, 2000);
            keyClick(Qt.Key_Return);
            compare(answers(), [{ id: 54, response: 0, results: { answer: "allow", allowed: ["tiles:vpn"] } }]);
        }

        function test_the_card_draws() {
            const host = camera(7, [top.remember, top.scope]);
            host.body.advisory = true;
            show([host, camera(8)]);
            tryCompare(card, "armed", true, 2000);
            wait(100);
            grabImage(top).save(Out.dir + "/card.png");
        }
    }
}
