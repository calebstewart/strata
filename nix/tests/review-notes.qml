// Review notes on diff lines (shell/agents/DiffReview.qml, reviewnotes.js);
// run by nix/tests/review-notes.nix. The diff and notes are synthetic.
import QtQuick
import QtTest
import "../agents"
import "../agents/reviewnotes.js" as Notes
import ".."

Rectangle {
    id: page

    width: 1100
    height: 700
    color: Theme.background

    function ctx(o, n, text) {
        return { kind: "context", old: o, new: n, text: text };
    }
    function removed(o, text) {
        return { kind: "removed", old: o, new: null, text: text };
    }
    function added(n, text) {
        return { kind: "added", old: null, new: n, text: text };
    }

    // Two hunks in a.rs, one in b.rs.
    readonly property var diff: ({
            agent: "claude-code:s",
            branch: "strata/fix",
            base: "abc",
            target: "main",
            commits: 1,
            unmerged: 1,
            behind: 0,
            uncommitted: false,
            stat: { files: 2, insertions: 4, deletions: 1 },
            omittedFiles: 0,
            files: [
                {
                    path: "src/a.rs", status: "modified", binary: false, insertions: 3, deletions: 1, truncated: false,
                    hunks: [
                        { header: "@@ -1,3 +1,4 @@", lines: [ctx(1, 1, "fn a() {"), removed(2, "    let d = 200;"), added(2, "    let d = 450;"), added(3, "    let e = 1;"), ctx(3, 4, "}")] },
                        { header: "@@ -10,1 +11,2 @@", lines: [ctx(10, 11, "x"), added(12, "y")] }
                    ]
                },
                {
                    path: "src/b.rs", status: "modified", binary: false, insertions: 1, deletions: 0, truncated: false,
                    hunks: [{ header: "@@ -5,1 +5,2 @@", lines: [ctx(5, 5, "use b;"), added(6, "use c;")] }]
                }
            ]
        })

    // A note as the `reviewNotes` part has it.
    function note(id, path, lines, text) {
        return { id: id, path: path, lines: lines, more: 0, note: text, location: "", createdAt: 1 };
    }

    property int sends: 0
    property int leaves: 0

    DiffReview {
        id: review

        anchors.fill: parent
        agent: ({ id: "claude-code:s", hosted: true, worktree: "/w", branch: "strata/fix", state: "done", updatedAt: 1, title: "fix" })
        onSendNotes: page.sends++
        onLeave: page.leaves++
    }

    function find(item, pred) {
        if (pred(item))
            return item;
        for (const child of item.children) {
            const found = find(child, pred);
            if (found)
                return found;
        }
        return null;
    }

    function all(item, name, out) {
        for (const child of item.children) {
            if (child.visible && child.objectName === name)
                out.push(child);
            all(child, name, out);
        }
        return out;
    }

    TestCase {
        name: "ReviewNotes"
        when: windowShown

        function initTestCase() {
            StrataState.diff = page.diff;
            review.load();
            tryVerify(() => review.files.length === 2);
        }

        function init() {
            review.notes = [];
            review.selectedPath = "src/a.rs";
            review.pane = "files";
            review.closeEditor();
            review.confirmAction = "";
            review.cancelPullRequest();
            review.resetCursor();
            StrataState.calls = [];
            Reviews.acted = [];
            review.forceActiveFocus();
        }

        // ---- reviewnotes.js ----

        function test_place_finds_a_note_by_its_text() {
            const rows = review.rows;
            const n = page.note(1, "src/a.rs", [removed(2, "    let d = 200;"), added(2, "    let d = 450;")], "x");
            const placed = Notes.place(rows, [n]);
            compare(placed.at[1], [2, 3]);
            compare(placed.ends[3][0].id, 1);
            compare(placed.covered[2], [1]);
            compare(placed.unplaced.length, 0);
            // Changed since: no longer in the diff.
            const gone = page.note(2, "src/a.rs", [added(2, "    let d = 300;")], "x");
            compare(Notes.place(rows, [gone]).unplaced.length, 1);
        }

        function test_place_takes_the_nearest_copy() {
            const rows = [{ kind: "hunk" }, added(3, "same"), ctx(4, 4, "a"), added(40, "same")];
            const n = page.note(1, "f", [added(39, "same")], "x");
            compare(Notes.place(rows, [n]).at[1], [3, 3]);
        }

        function test_step_stops_a_range_at_a_hunk() {
            const rows = review.rows;
            // Row 5 is "}", row 6 the second hunk's header.
            compare(Notes.step(rows, 5, 1, false), 7);
            compare(Notes.step(rows, 5, 1, true), 5);
            compare(Notes.step(rows, 1, -1, false), 1);
        }

        function test_lines_of_a_range() {
            compare(Notes.linesOf(review.rows, 2, 3), [{ kind: "removed", old: 2, text: "    let d = 200;" }, { kind: "added", new: 2, text: "    let d = 450;" }]);
        }

        // ---- The view ----

        function test_files_then_lines() {
            compare(review.pane, "files");
            keyClick(Qt.Key_J);
            compare(review.selectedPath, "src/b.rs");
            keyClick(Qt.Key_K);
            compare(review.selectedPath, "src/a.rs");
            keyClick(Qt.Key_Tab);
            compare(review.pane, "diff");
            compare(review.cursor, 1);
            keyClick(Qt.Key_J);
            compare(review.cursor, 2);
            compare(review.selectedPath, "src/a.rs");
            // Esc: back to the files, then out.
            keyClick(Qt.Key_Escape);
            compare(review.pane, "files");
            const left = page.leaves;
            keyClick(Qt.Key_Escape);
            compare(page.leaves, left + 1);
        }

        function test_a_note_on_a_range() {
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_J);
            keyClick(Qt.Key_J, Qt.ShiftModifier);
            compare([review.lo, review.hi], [2, 3]);
            keyClick(Qt.Key_C);
            verify(review.editing);
            const editor = page.find(review, x => x.objectName === "reviewNoteEditor");
            verify(editor);
            tryVerify(() => editor.activeFocus);
            editor.text = "Use the theme";
            keyClick(Qt.Key_Return);
            verify(!review.editing);
            compare(StrataState.calls.length, 1);
            const call = StrataState.calls[0];
            compare(call.method, "review.note.add");
            compare(call.params.agent, "claude-code:s");
            compare(call.params.note.path, "src/a.rs");
            compare(call.params.note.note, "Use the theme");
            compare(call.params.note.lines, [{ kind: "removed", old: 2, text: "    let d = 200;" }, { kind: "added", new: 2, text: "    let d = 450;" }]);
        }

        function test_esc_cancels_the_editor() {
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_C);
            verify(review.editing);
            const editor = page.find(review, x => x.objectName === "reviewNoteEditor");
            tryVerify(() => editor.activeFocus);
            keyClick(Qt.Key_Escape);
            verify(!review.editing);
            compare(review.pane, "diff");
            compare(StrataState.calls.length, 0);
        }

        function test_a_ranges_stops_at_its_hunk() {
            keyClick(Qt.Key_Tab);
            for (let i = 0; i < 4; i++)
                keyClick(Qt.Key_J);
            compare(review.cursor, 5);
            keyClick(Qt.Key_J, Qt.ShiftModifier);
            compare(review.cursor, 5);
            keyClick(Qt.Key_J);
            compare(review.cursor, 7);
        }

        function test_notes_show_and_are_edited_and_deleted() {
            review.notes = [page.note(7, "src/a.rs", [added(3, "    let e = 1;")], "Drop e"), page.note(8, "src/b.rs", [added(6, "use c;")], "Why c?")];
            tryVerify(() => page.all(review, "reviewNote", []).length === 1);
            compare(page.all(review, "reviewNoteText", [])[0].text, "Drop e");
            verify(page.all(review, "notesStrip", []).length === 1);
            keyClick(Qt.Key_Tab);
            for (let i = 0; i < 3; i++)
                keyClick(Qt.Key_J);
            compare(review.cursor, 4);
            // c on a line with a note edits it.
            keyClick(Qt.Key_C);
            compare(review.editing.id, 7);
            compare(review.draft, "Drop e");
            const editor = page.find(review, x => x.objectName === "reviewNoteEditor");
            tryVerify(() => editor.activeFocus);
            editor.text = "Drop e, it is unused";
            keyClick(Qt.Key_Return);
            compare(StrataState.calls[0].method, "review.note.update");
            compare(StrataState.calls[0].params, { agent: "claude-code:s", id: 7, note: "Drop e, it is unused" });
            keyClick(Qt.Key_D);
            compare(StrataState.calls[1].method, "review.note.remove");
            compare(StrataState.calls[1].params.id, 7);
            // ] n: the next note, in the other file.
            keyClick(Qt.Key_BracketRight);
            keyClick(Qt.Key_N);
            compare(review.selectedPath, "src/b.rs");
            compare(review.cursor, 2);
        }

        // The diff with `n` lines added at the top of a.rs's first hunk, or
        // with its d = 450 line changed.
        function shifted(n, change) {
            const d = JSON.parse(JSON.stringify(page.diff));
            const lines = d.files[0].hunks[0].lines;
            const extra = [];
            for (let i = 0; i < n; i++)
                extra.push(page.added(2 + i, "    // new " + i));
            for (const l of lines) {
                if (l.new !== null && l.new >= 2)
                    l.new += n;
            }
            if (change)
                lines[2].text = "    let d = 999;";
            lines.splice(1, 0, ...extra);
            return d;
        }

        function cleanup() {
            if (StrataState.diff !== page.diff) {
                StrataState.diff = page.diff;
                review.load();
            }
        }

        function test_the_editor_keeps_its_lines_when_the_diff_changes() {
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_J);
            keyClick(Qt.Key_J, Qt.ShiftModifier);
            keyClick(Qt.Key_C);
            const editor = page.find(review, x => x.objectName === "reviewNoteEditor");
            tryVerify(() => editor && editor.activeFocus);
            editor.text = "Use the theme";
            // The agent adds three lines above: the editor and the cursor
            // follow their lines.
            StrataState.diff = shifted(3, false);
            review.load();
            compare([review.editing.lo, review.editing.hi], [5, 6]);
            compare([review.lo, review.hi], [5, 6]);
            compare(review.draft, "Use the theme");
            const moved = page.find(review, x => x.objectName === "reviewNoteEditor" && x.visible);
            tryVerify(() => moved && moved.activeFocus);
            keyClick(Qt.Key_Return);
            compare(StrataState.calls[0].params.note.lines, [{ kind: "removed", old: 2, text: "    let d = 200;" }, { kind: "added", new: 2, text: "    let d = 450;" }]);
        }

        function test_the_editor_keeps_its_draft_when_its_lines_go() {
            keyClick(Qt.Key_Tab);
            keyClick(Qt.Key_J);
            keyClick(Qt.Key_J, Qt.ShiftModifier);
            keyClick(Qt.Key_C);
            let editor = page.find(review, x => x.objectName === "reviewNoteEditor");
            tryVerify(() => editor && editor.activeFocus);
            editor.text = "Use the theme";
            StrataState.diff = shifted(0, true);
            review.load();
            verify(review.editing);
            compare(review.editing.hi, -1);
            editor = page.find(review, x => x.objectName === "reviewNoteEditor" && x.visible);
            verify(editor);
            compare(editor.text, "Use the theme");
            tryVerify(() => editor.activeFocus);
            // Saved, it is pinned to the lines as they were chosen.
            keyClick(Qt.Key_Return);
            compare(StrataState.calls[0].params.note.lines[1].text, "    let d = 450;");
        }

        function test_jumps_go_past_a_stale_note() {
            review.notes = [
                page.note(1, "src/a.rs", [added(3, "    let e = 1;")], "one"),
                page.note(2, "src/a.rs", [added(3, "    gone;")], "stale"),
                page.note(3, "src/b.rs", [added(6, "use c;")], "three")
            ];
            const visit = () => {
                keyClick(Qt.Key_BracketRight);
                keyClick(Qt.Key_N);
                return review.jumpedTo;
            };
            compare([visit(), visit(), visit(), visit()], [1, 2, 3, 1]);
            keyClick(Qt.Key_BracketLeft);
            keyClick(Qt.Key_N);
            compare(review.jumpedTo, 3);
        }

        function test_a_stale_note_is_listed_above_the_file() {
            review.notes = [page.note(9, "src/a.rs", [added(2, "    let d = 999;")], "Gone")];
            tryVerify(() => page.all(review, "staleNote", []).length === 1);
            compare(page.all(review, "reviewNote", []).length, 0);
        }

        function test_merge_asks_once_with_notes_waiting() {
            keyClick(Qt.Key_M);
            compare(Reviews.acted, ["merge"]);
            Reviews.acted = [];
            review.notes = [page.note(7, "src/a.rs", [added(3, "    let e = 1;")], "Drop e")];
            keyClick(Qt.Key_M);
            compare(Reviews.acted, []);
            compare(review.confirmAction, "merge");
            // Another key forgets it.
            keyClick(Qt.Key_J);
            compare(review.confirmAction, "");
            keyClick(Qt.Key_M);
            keyClick(Qt.Key_M);
            compare(Reviews.acted, ["merge"]);
        }

        function test_a_pull_request_is_written_then_sent_with_a_second_o() {
            // Not offered without gh: o does nothing.
            keyClick(Qt.Key_O);
            compare(Reviews.drafted, 0);
            StrataState.diff = Object.assign({}, page.diff, { canPullRequest: true });
            review.load();
            tryVerify(() => review.canPr);
            // The first o writes it and shows it; nothing is sent.
            keyClick(Qt.Key_O);
            compare(Reviews.drafted, 1);
            compare(Reviews.acted, []);
            compare(review.prDraft.title, "Fix it");
            compare(page.all(review, "pullRequestCard", []).length, 1);
            compare(page.all(review, "pullRequestUnseen", []).length, 0);
            // Commits the diff does not show are named.
            keyClick(Qt.Key_Escape);
            Reviews.unseen = { commits: 1, subjects: ["Mine"] };
            keyClick(Qt.Key_O);
            compare(page.all(review, "pullRequestUnseen", [])[0].text, "Includes Mine");
            keyClick(Qt.Key_Escape);
            Reviews.unseen = { commits: 0, subjects: [] };
            keyClick(Qt.Key_O);
            // The second sends it.
            keyClick(Qt.Key_O);
            compare(Reviews.acted, ["pullRequest"]);
            compare(Reviews.params, { draft: 3 });
            compare(review.prDraft, null);
            // Esc only closes the card; another key closes it too.
            const leaves = page.leaves;
            keyClick(Qt.Key_O);
            keyClick(Qt.Key_Escape);
            compare(review.prDraft, null);
            compare(page.leaves, leaves);
            keyClick(Qt.Key_O);
            keyClick(Qt.Key_J);
            compare(review.prDraft, null);
            compare(Reviews.acted, ["pullRequest"]);
            StrataState.diff = page.diff;
            review.load();
        }

        function test_s_sends_the_notes() {
            const before = page.sends;
            keyClick(Qt.Key_S);
            compare(page.sends, before);
            review.notes = [page.note(7, "src/a.rs", [added(3, "    let e = 1;")], "Drop e")];
            keyClick(Qt.Key_S);
            compare(page.sends, before + 1);
        }
    }
}
