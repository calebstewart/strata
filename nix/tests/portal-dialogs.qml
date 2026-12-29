// The shell's portal dialog handling (shell/portal/dialogs.js) and the
// Access card's logic (shell/portal/access.js), and app shortcuts'
// (shell/portal/shortcuts.js), and apps' in the background
// (shell/portal/background.js), and Permissions1's one card
// (shell/portal/permissions.js); run by
// nix/tests/portal-dialogs.nix. The dialogs are synthetic.
import QtQuick
import QtTest
import "../portal/dialogs.js" as Dialogs
import "../portal/access.js" as Access
import "../portal/shortcuts.js" as Shortcuts
import "../portal/background.js" as Background
import "../portal/hyprdialog.js" as HyprDialog
import "../portal/permissions.js" as Batch

TestCase {
    name: "PortalDialogs"

    function dialog(id, kind) {
        return { id: id, kind: kind, appId: "", parent: "", monitor: "eDP-1", since: 0, body: {} };
    }

    function test_unknown_kinds_are_answered_other() {
        const r = Dialogs.step([dialog(1, "access")], [], {});
        compare(r.calls, [{ method: "portal.dialog.answer", params: { id: 1, response: 2 } }]);
        compare(r.handled, { "1": true });
    }

    function test_known_kinds_are_left_to_what_draws_them() {
        const r = Dialogs.step([dialog(1, "access"), dialog(2, "files")], ["access"], {});
        compare(r.calls, [{ method: "portal.dialog.answer", params: { id: 2, response: 2 } }]);
        compare(r.handled, { "2": true });
    }

    function test_each_dialog_is_answered_once() {
        const first = Dialogs.step([dialog(1, "files")], ["access"], {});
        const second = Dialogs.step([dialog(1, "files"), dialog(2, "files")], ["access"], first.handled);
        compare(second.calls, [{ method: "portal.dialog.answer", params: { id: 2, response: 2 } }]);
    }

    function test_ids_no_longer_listed_are_forgotten() {
        const r = Dialogs.step([dialog(2, "files")], [], { "1": true, "2": true });
        compare(r.calls, []);
        compare(r.handled, { "2": true });
        compare(Dialogs.step(null, [], r.handled), { calls: [], handled: {} });
    }

    // What draws a dialog says (#463).

    function test_ids_of_kinds() {
        compare(Dialogs.idsOf([dialog(1, "access"), dialog(2, "appChooser"), dialog(3, "fileChooser")], ["appChooser", "fileChooser"]), [2, 3]);
        compare(Dialogs.idsOf(null, ["access"]), []);
    }

    function test_every_dialog_had_is_taken_and_the_one_on_screen_said() {
        const r = Dialogs.acks([1, 2], 1, {});
        compare(r.calls, [
            { method: "portal.dialog.shown", params: { id: 1 } },
            { method: "portal.dialog.visible", params: { id: 1, visible: true } },
            { method: "portal.dialog.shown", params: { id: 2 } }
        ]);
        compare(r.acked, { "1": { visible: true }, "2": { visible: false } });
    }

    function test_held_back_is_taken_without_visible() {
        // Under the lock, behind another card or the palette in use.
        const r = Dialogs.acks([7], -1, {});
        compare(r.calls, [{ method: "portal.dialog.shown", params: { id: 7 } }]);
    }

    function test_each_is_taken_once_and_visibility_said_as_it_changes() {
        const first = Dialogs.acks([1], -1, {});
        const same = Dialogs.acks([1], -1, first.acked);
        compare(same.calls, []);
        const up = Dialogs.acks([1], 1, same.acked);
        compare(up.calls, [{ method: "portal.dialog.visible", params: { id: 1, visible: true } }]);
        const down = Dialogs.acks([1], -1, up.acked);
        compare(down.calls, [{ method: "portal.dialog.visible", params: { id: 1, visible: false } }]);
    }

    function test_dialogs_no_longer_had_are_dropped_silently() {
        const r = Dialogs.acks([2], 2, { "1": { visible: true }, "2": { visible: false } });
        compare(r.calls, [{ method: "portal.dialog.visible", params: { id: 2, visible: true } }]);
        compare(r.acked, { "2": { visible: true } });
        compare(Dialogs.acks(null, -1, r.acked), { calls: [], acked: {} });
    }

    // Access (#291).

    readonly property var checkbox: ({ id: "remember", label: "Remember", options: [], initial: "true" })
    readonly property var two: ({ id: "scope", label: "Apply to", options: [{ id: "s", label: "Session" }, { id: "a", label: "Always" }], initial: "a" })
    readonly property var five: ({ id: "dev", label: "Camera", options: [1, 2, 3, 4, 5].map(i => ({ id: "c" + i, label: "Cam " + i })), initial: "c1" })

    function test_access_queue_is_the_access_dialogs_in_order() {
        const q = Access.queue([dialog(3, "access"), dialog(4, "files"), dialog(5, "access")]);
        compare(q.map(d => d.id), [3, 5]);
        compare(Access.queue(null), []);
    }

    function test_access_choice_kinds() {
        compare(Access.kindOf(checkbox), "checkbox");
        compare(Access.kindOf(two), "segments");
        compare(Access.kindOf(five), "list");
    }

    function test_access_values_change_as_chosen() {
        const v = Access.initialValues({ choices: [checkbox, two] });
        compare(v, { remember: "true", scope: "a" });
        compare(Access.toggled(v, "remember").remember, "false");
        compare(Access.picked(v, "scope", "s").scope, "s");
        // Stepping wraps both ways; a checkbox toggles.
        compare(Access.stepped(v, two, 1).scope, "s");
        compare(Access.stepped(v, two, -1).scope, "s");
        compare(Access.stepped({ dev: "c5" }, five, 1).dev, "c1");
        compare(Access.stepped(v, checkbox, 1).remember, "false");
        // The original is not changed.
        compare(v, { remember: "true", scope: "a" });
        compare(Access.optionLabel(two, "s"), "Session");
    }

    function test_access_answers() {
        compare(Access.answer(7, true, { remember: "false" }), { id: 7, response: 0, results: { choices: { remember: "false" } } });
        compare(Access.answer(7, false, { remember: "false" }), { id: 7, response: 1 });
    }

    function test_access_header() {
        compare(Access.header("Chromium", "org.chromium.Chromium"), { name: "Chromium", known: true, appId: "org.chromium.Chromium" });
        compare(Access.header("", "org.example.App"), { name: "org.example.App", known: true, appId: "" });
        compare(Access.header("", ""), { name: "An app", known: false, appId: "" });
    }

    function test_the_card_queues_access_shortcuts_and_background() {
        const q = Access.queue([dialog(1, "shortcuts"), dialog(2, "files"), dialog(3, "access"), dialog(4, "background"), dialog(5, "hyprland"), dialog(6, "permissions")]);
        compare(q.map(d => d.id), [1, 3, 4, 5, 6]);
    }

    // Hyprland's dialogs (#456).
    readonly property var frozenBody: ({ title: "Application Not Responding", text: "x", buttons: ["Terminate", "Wait"], window: { class: "gimp", title: "untitled-1.xcf" } })
    readonly property var otherBody: ({ title: "Permission request", text: "x", buttons: ["Deny", "Allow"], window: null })

    function test_hyprland_frozen_buttons_map_to_hyprlands() {
        compare(HyprDialog.buttons(frozenBody).map(b => [b.label, b.index]), [["Force quit", 0], ["Wait", 1]]);
        compare(HyprDialog.firstFocus(frozenBody), 1);
        compare(HyprDialog.buttons(otherBody).map(b => [b.label, b.index]), [["Deny", 0], ["Allow", 1]]);
        compare(HyprDialog.firstFocus(otherBody), -1);
    }

    function test_hyprland_keys() {
        // Esc waits on a frozen window, closes anything else.
        compare(HyprDialog.key(frozenBody, "escape", 0, true, false).result, HyprDialog.wait);
        compare(HyprDialog.key(otherBody, "escape", 1, true, false).result, "close");
        // Enter needs a focused button, an armed card and no auto-repeat.
        compare(HyprDialog.key(otherBody, "enter", -1, true, false).result, null);
        compare(HyprDialog.key(otherBody, "enter", 1, false, false).result, null);
        compare(HyprDialog.key(otherBody, "enter", 1, true, true).result, null);
        compare(HyprDialog.key(otherBody, "enter", 1, true, false).result, 1);
        compare(HyprDialog.key(frozenBody, "space", 0, false, false).result, HyprDialog.terminate);
        // Tab from nothing lands on the first, Shift+Tab on the last.
        compare(HyprDialog.key(otherBody, "tab", -1, true, false).focus, 0);
        compare(HyprDialog.key(otherBody, "backtab", -1, true, false).focus, 1);
        compare(HyprDialog.key(otherBody, "tab", 1, true, false).focus, 0);
    }

    function test_hyprland_markup_keeps_only_bold_italics_and_breaks() {
        compare(HyprDialog.markup("An app <b>obs</b>\n<br/><i>hint</i>"), "An app <b>obs</b><br><br><i>hint</i>");
        compare(HyprDialog.markup("<img src=x> & <a href='y'>z</a>"), "&lt;img src=x&gt; &amp; &lt;a href='y'&gt;z&lt;/a&gt;");
    }

    function test_hyprland_words() {
        compare(HyprDialog.title(frozenBody, "GIMP"), "GIMP isn't responding");
        compare(HyprDialog.bodyText(frozenBody), "");
        compare(HyprDialog.title(otherBody, "Hyprland"), "Permission request");
        compare(HyprDialog.subtitle(otherBody), "");
        compare(HyprDialog.header(frozenBody, "GNU Image Manipulation Program"), { name: "GNU Image Manipulation Program", known: true, appId: "gimp" });
        compare(HyprDialog.header(otherBody, ""), { name: "Hyprland", known: true, appId: "" });
        compare(HyprDialog.answer(3, 1), { id: 3, response: 0, results: { button: 1 } });
        compare(HyprDialog.closed(3), { id: 3, response: 1 });
    }

    // Background (#297): nothing but a deliberate choice stops an app.
    function test_background_starts_on_this_time() {
        compare(Background.buttons[Background.firstFocus].result, Background.once);
        compare(Background.buttons.map(b => b.result), [Background.allow, Background.once, Background.forbid]);
    }

    function test_background_escape_is_this_time() {
        // Even with Stop it focused.
        compare(Background.key("escape", 2, true, false), { focus: 2, result: Background.once });
        compare(Background.key("escape", -1, false, false), { focus: 1, result: Background.once });
    }

    function test_background_enter_needs_the_card_armed() {
        compare(Background.key("enter", 0, false, false).result, null);
        compare(Background.key("enter", 0, true, true).result, null);
        compare(Background.key("enter", 0, true, false).result, Background.allow);
        compare(Background.key("enter", 2, true, false).result, Background.forbid);
        compare(Background.key("space", 2, false, false).result, Background.forbid);
        compare(Background.key("space", 2, false, true).result, null);
    }

    function test_background_tab_moves_round() {
        compare(Background.key("tab", 2, true, false), { focus: 0, result: null });
        compare(Background.key("backtab", 0, true, false), { focus: 2, result: null });
    }

    function test_background_answer_and_text() {
        compare(Background.answer(7, Background.forbid), { id: 7, response: 0, results: { result: 0 } });
        compare(Background.title("Fractal"), "Fractal is running in the background");
    }

    readonly property var body: ({
        persistent: true,
        shortcuts: [
            { id: "ptt", description: "Push to talk", key: "CTRL + SHIFT + M", display: "Ctrl+Shift+M" },
            { id: "mute", description: "Toggle mute", key: "SUPER + M", display: "Super+M", problem: "taken", takenBy: "toggle-mic" },
            { id: "answer", description: "", key: "", display: "" }
        ]
    })

    function test_shortcut_rows_start_as_their_keys_allow() {
        const rows = Shortcuts.initialRows(body);
        compare(rows.map(r => r.on), [true, false, false]);
        compare(rows[1].key, "");
        compare(rows[2].description, "answer");
        compare(Shortcuts.allowed(rows), 1);
        compare(Shortcuts.initialRows(null), []);
    }

    function test_a_taken_key_cannot_be_ticked() {
        let rows = Shortcuts.initialRows(body);
        rows = Shortcuts.toggled(rows, 1);
        compare(rows[1].on, false);
        rows = Shortcuts.toggled(rows, 2);
        compare(rows[2].on, true);
        rows = Shortcuts.toggled(rows, 0);
        compare(rows[0].on, false);
    }

    function test_a_new_key_is_checked() {
        let rows = Shortcuts.initialRows(body);
        rows = Shortcuts.withKey(rows, 1, { key: "CTRL + ALT + M", display: "Ctrl+Alt+M" });
        compare(rows[1].on, true);
        compare(rows[1].key, "CTRL + ALT + M");
        compare(rows[1].problem, "");
        rows = Shortcuts.withKey(rows, 0, { key: "SUPER + Q", display: "Super+Q", problem: "taken", takenBy: "close-window" });
        compare(rows[0].on, false);
        compare(rows[0].key, "");
        compare(Shortcuts.note(rows[0]), "Super+Q is taken by close-window");
    }

    function test_the_answer_carries_the_ticked_ones() {
        let rows = Shortcuts.toggled(Shortcuts.initialRows(body), 2);
        compare(Shortcuts.answer(4, true, rows), { id: 4, response: 0, results: { shortcuts: { ptt: "CTRL + SHIFT + M", answer: "" } } });
        compare(Shortcuts.answer(4, false, rows), { id: 4, response: 1 });
    }

    function test_notes() {
        compare(Shortcuts.note({ problem: "bare", display: "M" }), "M needs Ctrl, Alt or Super");
        compare(Shortcuts.note({ problem: "", key: "", on: false }), "no key suggested");
        compare(Shortcuts.note({ problem: "", key: "", on: true }), "no key: give it one in Keys");
        compare(Shortcuts.note({ problem: "", key: "CTRL + M", on: true }), "");
    }

    function test_a_key_press_becomes_a_combo() {
        compare(Shortcuts.captured(Qt.Key_M, Qt.ControlModifier | Qt.ShiftModifier), { done: true, key: "CTRL + SHIFT + M" });
        compare(Shortcuts.captured(Qt.Key_Q, Qt.MetaModifier), { done: true, key: "SUPER + Q" });
        compare(Shortcuts.captured(Qt.Key_F5, Qt.AltModifier), { done: true, key: "ALT + F5" });
        // Shifted punctuation is its unshifted key, as Hyprland binds it.
        compare(Shortcuts.captured(Qt.Key_Exclam, Qt.ControlModifier | Qt.ShiftModifier), { done: true, key: "CTRL + SHIFT + 1" });
        compare(Shortcuts.captured(Qt.Key_QuoteLeft, Qt.ControlModifier), { done: true, key: "CTRL + grave" });
        compare(Shortcuts.captured(Qt.Key_MicMute, 0), { done: true, key: "XF86AudioMicMute" });
        compare(Shortcuts.captured(Qt.Key_Control, Qt.ControlModifier), { done: false });
        compare(Shortcuts.captured(Qt.Key_Escape, 0), { cancel: true });
        compare(Shortcuts.captured(Qt.Key_unknown, 0), { done: true, key: "" });
        compare(Shortcuts.held(Qt.ControlModifier | Qt.AltModifier), "Ctrl+Alt+…");
    }

    function test_the_keys_list() {
        const list = [
            { name: 1, appId: "org.signal.Signal", id: "ptt", description: "Push to talk", display: "Ctrl+Shift+M", state: "bound", stored: true },
            { name: 2, appId: "org.signal.Signal", id: "answer", description: "Answer call", display: null, state: "nokey", stored: true },
            { name: 3, appId: "", id: "play", description: "Play", display: "Super+P", state: "bound", stored: false },
            { name: 4, appId: "org.signal.Signal", id: "mute", description: "Mute", display: "Ctrl+Alt+M", state: "taken", takenBy: "lock", stored: true },
            { name: 5, appId: "org.signal.Signal", id: "video", description: "Video", display: "Ctrl+Alt+V", state: "unregistered", stored: true }
        ];
        const rows = Shortcuts.entries(list, { "org.signal.Signal": "Signal" });
        compare(rows.map(r => r.label), ["Answer call", "Play", "Mute", "Push to talk", "Video"]);
        compare(rows[0].hint, "Signal · no key");
        compare(rows[1].hint, "an app with no id · this session only · Super+P");
        compare(rows[2].hint, "Signal · Ctrl+Alt+M taken by lock");
        compare(rows[3].key, "app-shortcut:1");
        compare(rows[4].hint, "Signal · Ctrl+Alt+V not working: not registered with Hyprland");
        compare(Shortcuts.forApp(list, "").map(s => s.name), [3]);
    }

    // #588: a denial that does not bind the app is said not to.
    function test_advisory_note() {
        compare(Access.advisoryNote({ advisory: true }), "Not enforced if denied");
        compare(Access.advisoryNote({ advisory: false }), "");
        // A strata-core that does not say.
        compare(Access.advisoryNote({}), "");
        compare(Access.advisoryNote(null), "");
        const rows = Batch.initialRows({ items: [{ id: "camera", advisory: true }, { id: "commands", advisory: false }, { id: "x" }] });
        compare(rows.map(r => r.advisory), [true, false, false]);
        // Ticking a row keeps it.
        compare(Batch.toggled(rows, 0)[0].advisory, true);
    }

    // Permissions1: an app's permissions on one card.
    readonly property var batchBody: ({
        items: [{ id: "projects", name: "Projects", lines: ["a", "b"] }, { id: "attention", lines: ["c"] }, { id: 7 }],
        granted: [{ id: "commands", name: "Palette commands", by: "nix" }, { id: "x", by: "stored" }]
    })

    function test_batch_rows_start_ticked() {
        const rows = Batch.initialRows(batchBody);
        compare(rows.map(r => [r.id, r.name, r.on]), [["projects", "Projects", true], ["attention", "attention", true], ["7", "7", true]]);
        compare(rows[0].lines, ["a", "b"]);
        compare(rows[2].lines, []);
        compare(Batch.initialRows({}), []);
        compare(Batch.lockedRows(batchBody), [{ id: "commands", name: "Palette commands", state: "Set in Nix" }, { id: "x", name: "x", state: "Allowed" }]);
    }

    function test_batch_answers() {
        let rows = Batch.initialRows(batchBody);
        rows = Batch.toggled(rows, 1);
        compare(Batch.allowed(rows), 2);
        compare(Batch.answer(4, Batch.allow, rows), { id: 4, response: 0, results: { answer: "allow", allowed: ["projects", "7"] } });
        compare(Batch.answer(4, Batch.deny, rows), { id: 4, response: 0, results: { answer: "deny" } });
        // Not now is a cancel: nothing stored.
        compare(Batch.answer(4, Batch.dismiss, rows), { id: 4, response: 1 });
        compare(Batch.toggled(rows, 9), rows);
    }

    // An overlay tile's id has a colon (#577): opaque here, sent back as is.
    function test_batch_tiles() {
        const rows = Batch.initialRows({
            items: [{ id: "tiles:vpn", name: "Overlay tile “<b>VPN</b>”", lines: ["Toggle with a menu"] }, { id: "tiles:cpu", name: "Overlay tile “cpu”", lines: ["Information only"] }]
        });
        compare(rows[0].name, "Overlay tile “<b>VPN</b>”");
        compare(Batch.answer(4, Batch.allow, Batch.toggled(rows, 1)), { id: 4, response: 0, results: { answer: "allow", allowed: ["tiles:vpn"] } });
        compare(Batch.lockedRows({ granted: [{ id: "tiles:fan", name: "Overlay tile “Fan”", by: "stored" }] }), [{ id: "tiles:fan", name: "Overlay tile “Fan”", state: "Allowed" }]);
    }

    function test_batch_buttons() {
        let rows = Batch.initialRows(batchBody);
        compare(Batch.buttons(rows).map(b => [b.label, b.available]), [["Allow 3", true], ["Deny all", true], ["Not now", true]]);
        rows = rows.map(r => Object.assign({}, r, { on: false }));
        compare(Batch.buttons(rows)[0].label, "Allow none");
        compare(Batch.buttons(rows)[0].available, false);
    }

    function test_batch_keys() {
        const rows = Batch.initialRows(batchBody);
        // Esc is Not now, whatever has focus.
        compare(Batch.key("escape", 4, rows, false, false).result, Batch.dismiss);
        // Enter: nothing until armed, nor on auto-repeat; then Allow.
        compare(Batch.key("enter", -1, rows, false, false).result, null);
        compare(Batch.key("enter", -1, rows, true, true).result, null);
        compare(Batch.key("enter", -1, rows, true, false).result, Batch.allow);
        compare(Batch.key("enter", 0, rows, true, false).result, Batch.allow);
        // On a button, that button.
        compare(Batch.key("enter", 4, rows, true, false).result, Batch.deny);
        compare(Batch.key("enter", 5, rows, true, false).result, Batch.dismiss);
        // Space ticks a row, presses a button.
        const r = Batch.key("space", 1, rows, false, false);
        compare(r.rows[1].on, false);
        compare(r.result, null);
        compare(Batch.key("space", 5, rows, false, false).result, Batch.dismiss);
        compare(Batch.key("space", 1, rows, false, true).rows, rows);
        // Allow with none ticked does nothing.
        const none = rows.map(x => Object.assign({}, x, { on: false }));
        compare(Batch.key("enter", -1, none, true, false).result, null);
        compare(Batch.key("space", 3, none, true, false).result, null);
        // Tab through the rows and the three buttons, and around.
        compare(Batch.key("tab", -1, rows, false, false).focus, 0);
        compare(Batch.key("tab", 5, rows, false, false).focus, 0);
        compare(Batch.key("backtab", -1, rows, false, false).focus, 5);
        compare(Batch.key("down", -1, rows, false, false).focus, 0);
        compare(Batch.key("down", 2, rows, false, false).focus, 2);
        compare(Batch.key("up", 1, rows, false, false).focus, 0);
        compare(Batch.key("up", 4, rows, false, false).focus, 4);
    }
}
