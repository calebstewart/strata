// The "Delete…" confirm (shell/agents/DeleteConfirm.qml); run by
// nix/tests/delete-confirm.nix. The sessions are synthetic.
import QtQuick
import QtTest
import "../agents"
import ".."

Rectangle {
    id: root

    width: 900
    height: 600
    color: Theme.background

    // As the agent window has them: from state, filtered, then a Repeater.
    property var parts: JSON.parse('{"agents":[{"id":"s1","name":"fix-bug","title":"Fix the bug","hosted":true,"worktree":"/tmp/wt","branch":"fix-bug"}]}')
    readonly property var sessions: parts.agents.filter(a => a.hosted)
    property var tabData: null

    Repeater {
        model: root.sessions

        Item {
            required property var modelData

            Component.onCompleted: root.tabData = modelData
        }
    }

    SessionMenu {
        id: menu

        onPicked: (action, a) => {
            if (action === "delete")
                confirm.show(a);
        }
    }

    DeleteConfirm {
        id: confirm
    }

    SignalSpy {
        id: failures

        target: confirm
        signalName: "failed"
    }

    TestCase {
        name: "DeleteConfirm"
        when: windowShown

        function init() {
            confirm.close();
            if (confirm.diffWait !== undefined)
                confirm.diffWait = 10000;
            StrataState.calls = [];
        }

        // Opens the confirm as the tab menu does, and finds its agent.diff.
        function open() {
            verify(root.tabData !== null);
            menu.show(root.tabData, Qt.point(10, 10));
            menu.pick(menu.items.findIndex(i => i.action === "delete"));
            verify(confirm.open);
            const calls = StrataState.calls.filter(c => c.method === "agent.diff");
            compare(calls.length, 1);
            compare(calls[0].params.id, "s1");
            return calls[0];
        }

        function deleteButton() {
            return findLabel(confirm, ["Delete", "Looking…", "Deleting…"]);
        }

        function findLabel(item, labels) {
            for (const child of item.children) {
                if (child.label !== undefined && labels.indexOf(child.label) >= 0)
                    return child;
                const found = findLabel(child, labels);
                if (found)
                    return found;
            }
            return null;
        }

        function test_waits_for_the_diff() {
            open();
            verify(!confirm.ready);
            compare(deleteButton().label, "Looking…");
            verify(!deleteButton().enabled);
            confirm.remove();
            compare(StrataState.calls.filter(c => c.method === "agent.discard").length, 0);
        }

        // #178: the answer for a session from the tabs was dropped, and
        // Delete never woke up.
        function test_answer_enables_delete() {
            const call = open();
            call.callback(null, { files: [{ path: "a.txt", status: "untracked", uncommitted: true }], unmerged: 2, target: "main" });
            verify(confirm.diff !== null);
            verify(confirm.ready);
            compare(confirm.losses.length, 2);
            compare(deleteButton().label, "Delete");
            verify(deleteButton().enabled);
            mouseClick(deleteButton());
            const discards = StrataState.calls.filter(c => c.method === "agent.discard");
            compare(discards.length, 1);
            compare(discards[0].params.id, "s1");
        }

        function test_error_enables_delete() {
            const call = open();
            call.callback({ code: -32000, message: "the worktree /tmp/wt is gone" }, null);
            verify(confirm.ready);
            compare(confirm.error, "the worktree /tmp/wt is gone");
            verify(deleteButton().enabled);
        }

        // Not counted is not none, and the branch that goes may not be the
        // one the worktree is on.
        function test_uncounted_and_elsewhere() {
            const call = open();
            call.callback(null, { files: [], commits: 0, unmerged: null, checkedOut: { branch: "other" } });
            compare(confirm.losses.length, 1);
            verify(confirm.losses[0].indexOf("could not count") >= 0);
            verify(confirm.elsewhere.indexOf("the branch other,") >= 0);
        }

        // No answer at all: after the timeout it is as if it failed.
        function test_timeout_enables_delete() {
            confirm.diffWait = 100;
            const call = open();
            tryVerify(() => confirm.ready, 2000);
            verify(confirm.error !== "");
            verify(deleteButton().enabled);
            // The answer comes after all: what is lost is shown after all.
            call.callback(null, { files: [], unmerged: 3, target: "main" });
            compare(confirm.error, "");
            compare(confirm.unmerged, 3);
        }

        // Tab while Delete is still looking stays on Cancel: Esc and Enter
        // still cancel, and Delete does not take the keyboard when it wakes.
        function test_tab_while_looking() {
            const call = open();
            keyClick(Qt.Key_Tab);
            verify(confirm.open);
            call.callback(null, { files: [], unmerged: 0 });
            verify(!deleteButton().activeFocus);
            keyClick(Qt.Key_Return);
            verify(!confirm.open);
            compare(StrataState.calls.filter(c => c.method === "agent.discard").length, 0);
            StrataState.calls = [];
            open();
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_Escape);
            verify(!confirm.open);
        }

        // An answer for an earlier opening is not this one's.
        function test_stale_answer_ignored() {
            const first = open();
            confirm.close();
            StrataState.calls = [];
            open();
            first.callback(null, { files: [], unmerged: 0 });
            verify(!confirm.ready);
        }

        // Esc while Deleting…, then Delete… again: the first agent.discard's
        // answer does not close the second confirm, and a failure is told.
        function test_late_discard_answer() {
            open().callback(null, { files: [], unmerged: 0 });
            mouseClick(deleteButton());
            const discard = StrataState.calls.filter(c => c.method === "agent.discard")[0];
            verify(discard !== undefined);
            compare(deleteButton().label, "Deleting…");
            keyClick(Qt.Key_Escape);
            verify(!confirm.open);
            StrataState.calls = [];
            open();
            failures.clear();
            discard.callback({ code: -32000, message: "worktree is busy" }, null);
            verify(confirm.open);
            compare(deleteButton().label, "Looking…");
            compare(failures.count, 1);
            compare(failures.signalArguments[0][0], "worktree is busy");
        }

        // Cancel keeps the keyboard: Enter cancels.
        function test_enter_cancels() {
            const call = open();
            call.callback(null, { files: [], unmerged: 0 });
            keyClick(Qt.Key_Return);
            verify(!confirm.open);
            compare(StrataState.calls.filter(c => c.method === "agent.discard").length, 0);
        }
    }
}
