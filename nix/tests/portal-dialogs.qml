// The shell's portal dialog handling (shell/portal/dialogs.js); run by
// nix/tests/portal-dialogs.nix. The dialogs are synthetic.
import QtQuick
import QtTest
import "../portal/dialogs.js" as Dialogs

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
}
