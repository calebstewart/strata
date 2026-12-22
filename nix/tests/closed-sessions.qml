// The + new tab's closed sessions (shell/agents/ClosedSessions.qml); run by
// nix/tests/closed-sessions.nix. The rows are made up.
import QtQuick
import QtTest
import "../agents"
import ".."

Rectangle {
    width: 700
    height: 600
    color: Theme.background

    // Ages are counted from the list's own clock, which starts at Date.now().
    readonly property real now: Date.now()

    ClosedSessions {
        id: list

        width: parent.width
        total: 6
        sessions: [
            {agent: "claude-code:a", title: "<b>Fix</b> the login", branch: "fix-login", closedAt: parent.now - 2 * 3600 * 1000, createdAt: 0, left: "worktree", commits: 2, unmerged: 2, uncommitted: true},
            {agent: "claude-code:b", title: "Merged work", branch: "merged", closedAt: parent.now - 5 * 60 * 1000, createdAt: 0, left: "worktree", commits: 3, unmerged: 0, uncommitted: false},
            {agent: "claude-code:c", title: "Gone dir", branch: "gone-dir", closedAt: null, createdAt: parent.now - 3 * 86400 * 1000, left: "branch", commits: 1, unmerged: 1, uncommitted: false},
            {agent: "claude-code:d", title: "Only talk", branch: "only-talk", closedAt: parent.now - 1000, createdAt: 0, left: "transcriptOnly", commits: null, unmerged: null, uncommitted: false},
            {agent: "claude-code:e", title: "Nothing done", branch: "nothing", closedAt: parent.now, createdAt: 0, left: "worktree", commits: 0, unmerged: 0, uncommitted: false}
        ]
    }

    SignalSpy { id: reopens; target: list; signalName: "reopen" }
    SignalSpy { id: discards; target: list; signalName: "discard" }
    SignalSpy { id: chooses; target: list; signalName: "choose" }

    function all(item, test, out) {
        for (const child of item.children) {
            if (test(child))
                out.push(child);
            all(child, test, out);
        }
        return out;
    }

    function rows() {
        return all(list, c => c.objectName === "closedSession", []);
    }

    // The visible text under `item`, in tree order.
    function texts(item) {
        return all(item, c => c instanceof Text && c.visible && c.text !== "", []).map(t => t.text);
    }

    TestCase {
        name: "ClosedSessions"
        when: windowShown

        function test_each_row_says_when_it_closed_and_what_is_left() {
            const r = rows();
            compare(r.length, 5);
            const shown = r.map(texts);
            compare(shown[0].slice(0, 4), ["<b>Fix</b> the login", "closed 2h ago", "fix-login", "2 unmerged commits · uncommitted changes"]);
            compare(shown[1][3], "merged");
            // Closed before strata kept when: its start instead.
            compare(shown[2].slice(1, 4), ["started 3d ago", "gone-dir", "worktree missing · 1 unmerged commit"]);
            compare(shown[3][3], "transcript only");
            compare(shown[4].slice(1, 4), ["closed just now", "nothing", "no changes"]);
            verify(texts(list).indexOf("Closed sessions  6") >= 0);
            verify(texts(list).indexOf("… and 1 more: strata agent closed") >= 0);
        }

        function test_titles_are_plain_text() {
            const title = all(rows()[0], c => c instanceof Text && c.text === "<b>Fix</b> the login", [])[0];
            compare(title.textFormat, Text.PlainText);
        }

        function test_the_chosen_row_is_marked_and_its_buttons_name_their_keys() {
            list.chosen = 1;
            const labels = rows().map(r => all(r, c => c.objectName === "reopen", [])[0].label);
            compare(labels, ["Reopen", "Reopen  ⏎", "Reopen", "Reopen", "Reopen"]);
            verify(rows()[1].color !== rows()[0].color);
            list.chosen = -1;
        }

        function test_buttons_and_clicks_send_the_row() {
            reopens.clear();
            discards.clear();
            chooses.clear();
            const row = rows()[2];
            mouseClick(all(row, c => c.objectName === "reopen", [])[0]);
            compare(reopens.count, 1);
            compare(reopens.signalArguments[0][0].agent, "claude-code:c");
            mouseClick(all(row, c => c.objectName === "discard", [])[0]);
            compare(discards.count, 1);
            compare(discards.signalArguments[0][0].agent, "claude-code:c");
            mouseClick(row, 5, 5);
            compare(chooses.count, 1);
            compare(chooses.signalArguments[0][0], 2);
        }

        function test_nothing_shows_without_sessions() {
            const before = list.sessions;
            list.sessions = [];
            verify(!list.visible);
            list.sessions = before;
            verify(list.visible);
        }
    }
}
