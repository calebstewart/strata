// The shell's portal dialog handling (shell/portal/dialogs.js) and the
// Access card's logic (shell/portal/access.js); run by
// nix/tests/portal-dialogs.nix. The dialogs are synthetic.
import QtQuick
import QtTest
import "../portal/dialogs.js" as Dialogs
import "../portal/access.js" as Access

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

    function test_known_kinds_are_shown() {
        const r = Dialogs.step([dialog(1, "access"), dialog(2, "files")], ["access"], {});
        compare(r.calls, [
            { method: "portal.dialog.shown", params: { id: 1 } },
            { method: "portal.dialog.answer", params: { id: 2, response: 2 } }
        ]);
    }

    function test_each_dialog_is_acted_on_once() {
        const first = Dialogs.step([dialog(1, "access")], ["access"], {});
        const second = Dialogs.step([dialog(1, "access"), dialog(2, "access")], ["access"], first.handled);
        compare(second.calls, [{ method: "portal.dialog.shown", params: { id: 2 } }]);
    }

    function test_ids_no_longer_listed_are_forgotten() {
        const r = Dialogs.step([dialog(2, "access")], ["access"], { "1": true, "2": true });
        compare(r.calls, []);
        compare(r.handled, { "2": true });
        compare(Dialogs.step(null, [], r.handled), { calls: [], handled: {} });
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
}
