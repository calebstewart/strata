// A finished agent's changes, in its agent window
// (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/diff-review.png): what its branch and worktree hold
// against the commit the worktree was made from (agent.diff), files on the
// left and the selected file's hunks on the right, and what to do with the
// branch below: merge, rebase, pull request, discard or dismiss (Reviews).
//
// Review notes (#239): a hosted agent's lines take notes, which go to it
// with the next prompt (strata-core adds them as a <review-notes> block:
// docs/protocol.md, "Review notes"). The view has two panes: the files
// (where it opens) and the diff, which has a line cursor. A note is pinned
// to the line under the cursor, or to a range of lines in one hunk; it
// shows as a card under its last line, and its lines get a mauve edge.
// Notes are placed by their lines' text, so one whose lines the agent has
// since changed is listed above the file as no longer in the diff (it is
// still sent as written). While notes wait, a strip above the actions says
// so, with Send now; merge, rebase and dismiss ask once before going on.
//
//   Tab h l ← →      files or diff
//   ↑ ↓ (j k)        previous and next file, or line in the diff
//   J K, Shift+↑ ↓   stretch the line cursor into a range (diff)
//   c, Enter         a note on the line or range (or edit the line's note)
//   e d              edit or delete the note under the cursor
//   ] n, [ n         next or previous note, across files
//   s                send the notes now, and show the conversation
//   PgUp PgDn Space  scroll the file
//   m r z            merge, rebase, dismiss (twice with notes waiting)
//   o o              push and open a pull request (#246): the first o
//                    writes it and shows it, the second sends it; any
//                    other key cancels. Only when gh is signed in.
//   x x              discard the work (worktree and branch)
//   Esc              back to the files, then to the conversation
//   Ctrl+Tab         next tab (Ctrl+Shift+Tab the previous one)
//
// In the note editor: Enter saves, Shift+Enter starts a new line, Esc
// cancels. With the mouse: a click on a line moves the cursor there,
// Shift+click stretches it, and the + on a hovered line opens the editor.
//
// Merge and rebase refuse a dirty checkout or a conflict, and never force;
// the reason shows above the buttons. A pull request is refused the same
// way, and its text (a model's, from strata-core) is plain text too. Everything in the diff is the agent's
// text, shown as plain text (strata-core has removed control and bidi
// characters). A line's `spans`, when strata-core sends them, colour it by
// syntax (syntax.js) under the added and removed tints; without them it is
// one colour, as from an older strata-core.
import QtQuick
import ".."
import "syntax.js" as Syntax
import "reviewnotes.js" as Notes

FocusScope {
    id: root

    // The agent, as in the agents part.
    required property var agent
    // Its unsent review notes (the `reviewNotes` part's entry).
    property var notes: []
    // Send now can go (the window's call: nothing else is being sent).
    property bool canSend: true

    property var diff: null
    property bool loading: false
    property string error: ""
    // The last action's outcome, or why it was refused.
    property string status: ""
    property bool statusError: false
    property bool confirmDiscard: false
    // merge, rebase or dismiss pressed once with notes waiting.
    property string confirmAction: ""
    // The pull request written and shown (agent.pullRequest.draft), for the
    // second o; and whether it is being written. A cancel bumps the token,
    // so a draft that arrives after it is dropped.
    property var prDraft: null
    property bool prWriting: false
    property int prToken: 0
    // The selected file, by path, so a reload keeps it.
    property string selectedPath: ""
    // Which pane has the keys: "files" or "diff".
    property string pane: "files"
    // The line cursor (a row of `rows`), and where a range began (-1: none).
    property int cursor: -1
    property int anchor: -1
    // The note editor: {id (0 for a new note), path, lines (what the note
    // is pinned to, as review.note.add takes them), more, lo, hi (its rows
    // now; -1 when they are no longer in the diff)}, or null; and what is
    // typed in it.
    property var editing: null
    property string draft: ""
    // `]` or `[` pressed, waiting for its `n`.
    property string bracket: ""
    // The note `] n` last went to (its id), and where the cursor was then:
    // the next jump goes on from it while the cursor stays.
    property int jumpedTo: 0
    property string jumpPath: ""
    property int jumpCursor: -1
    // The rows before the last change, and their file: a reload of the
    // same file keeps the cursor and the editor on their lines.
    property var lastRows: []
    property string lastPath: ""

    signal leave
    signal cycle(int delta)
    // Send now: the notes, on their own.
    signal sendNotes

    readonly property string agentId: agent ? agent.id : ""
    readonly property var files: diff ? diff.files ?? [] : []
    readonly property int current: Math.max(0, files.findIndex(f => f.path === selectedPath))
    readonly property var file: files.length > 0 ? files[current] : null
    readonly property string target: diff && diff.target ? diff.target : "its checkout's branch"
    readonly property bool working: !!agent && ["running", "needs_permission", "waiting_input"].indexOf(agent.state) >= 0
    readonly property bool acting: Reviews.busy(agentId)
    // Notes go through agent.prompt: a hosted agent's only.
    readonly property bool notable: !!agent && agent.hosted === true
    readonly property bool inDiff: pane === "diff"
    // gh is signed in to github.com and origin is there.
    readonly property bool canPr: !!diff && diff.canPullRequest === true
    // The pull request last opened from the branch, if any.
    readonly property var pr: diff && diff.pullRequest ? diff.pullRequest : agent && agent.pullRequest ? agent.pullRequest : null

    // The selected file's notes, and where they are on its rows.
    readonly property var fileNotes: file ? notes.filter(n => n.path === file.path) : []
    readonly property var placed: Notes.place(rows, fileNotes)
    // The range under the cursor: [lo, hi] rows.
    readonly property int lo: anchor < 0 ? cursor : Math.min(anchor, cursor)
    readonly property int hi: anchor < 0 ? cursor : Math.max(anchor, cursor)

    // Loaded again when shown, for another agent, or when the agent changes.
    readonly property string loadKey: visible && agent && agent.worktree ? agent.id + "@" + agent.updatedAt : ""
    onLoadKeyChanged: {
        if (loadKey)
            load();
    }
    onAgentIdChanged: {
        diff = null;
        selectedPath = "";
        status = "";
        confirmDiscard = false;
        confirmAction = "";
        cancelPullRequest();
        pane = "files";
        closeEditor();
        cursor = -1;
        anchor = -1;
    }
    // Another file: the cursor starts on its first line. The same file
    // again (the agent changed something): the cursor, its range and the
    // editor stay on their lines, wherever those are now.
    onRowsChanged: {
        const path = file ? file.path : "";
        if (path !== lastPath) {
            resetCursor();
        } else {
            const c = relocate(lastRows, cursor);
            const a = relocate(lastRows, anchor);
            cursor = c >= 0 ? c : Notes.lineAt(rows, 0, 1);
            anchor = c >= 0 && a >= 0 && a !== c && sameHunk(a, c) ? a : -1;
            if (editing)
                placeEditor();
        }
        lastRows = rows;
        lastPath = path;
    }

    function resetCursor() {
        anchor = -1;
        cursor = Notes.lineAt(rows, 0, 1);
        if (editing && (!file || editing.path !== file.path))
            closeEditor();
    }

    // Row `i` of `before` on the rows now: the same line, nearest its
    // number; -1 if it is gone.
    function relocate(before, i) {
        if (i < 0 || !Notes.isLine(before[i]))
            return -1;
        const at = Notes.place(rows, [{
                    id: -1,
                    lines: [before[i]],
                    more: 0
                }]).at[-1];
        return at ? at[0] : -1;
    }

    // The editor's rows, found again by its lines.
    function placeEditor() {
        const e = editing;
        const at = Notes.place(rows, [{
                    id: -1,
                    lines: e.lines,
                    more: e.more ?? 0
                }]).at[-1];
        editing = Object.assign({}, e, {
            lo: at ? at[0] : -1,
            hi: at ? at[1] : -1
        });
    }

    function load() {
        const id = agentId;
        if (!id)
            return;
        loading = true;
        StrataState.call("agent.diff", { id: id }, (err, result) => {
            if (id !== agentId)
                return;
            loading = false;
            error = err ? err.message : "";
            if (!err) {
                diff = result;
                const files = result?.files ?? [];
                if (!files.some(f => f.path === selectedPath))
                    selectedPath = files.length > 0 ? files[0].path : "";
            }
        });
    }

    function selectFile(i) {
        if (i < 0 || i >= files.length)
            return;
        selectedPath = files[i].path;
        fileList.positionViewAtIndex(i, ListView.Contain);
        hunks.positionViewAtBeginning();
    }

    // Scrolls the file a screen down (1) or up (-1).
    function page(direction) {
        const top = hunks.originY - hunks.topMargin;
        const bottom = hunks.originY + hunks.contentHeight + hunks.bottomMargin - hunks.height;
        hunks.contentY = Math.max(top, Math.min(hunks.contentY + direction * hunks.height * 0.9, Math.max(top, bottom)));
    }

    function showRow(i) {
        if (i >= 0)
            hunks.positionViewAtIndex(i, ListView.Contain);
    }

    // ---- The line cursor ----

    function enterDiff() {
        if (!Notes.isLine(rows[cursor]))
            cursor = Notes.lineAt(rows, 0, 1);
        if (cursor < 0)
            return;
        pane = "diff";
        showRow(cursor);
    }

    function leaveDiff() {
        pane = "files";
        anchor = -1;
    }

    // Moves the cursor a line; `extend` stretches the range.
    function moveCursor(dir, extend) {
        if (extend && anchor < 0)
            anchor = cursor;
        else if (!extend)
            anchor = -1;
        cursor = Notes.step(rows, cursor, dir, extend);
        if (anchor === cursor)
            anchor = -1;
        showRow(cursor);
    }

    // A click on row `i`: the cursor there, or the range stretched to it.
    function clickRow(i, extend) {
        // The editor keeps its place (and its draft) until saved or
        // cancelled.
        if (!Notes.isLine(rows[i]) || editing)
            return;
        pane = "diff";
        keys.forceActiveFocus();
        if (extend && cursor >= 0 && sameHunk(cursor, i)) {
            if (anchor < 0)
                anchor = cursor;
            cursor = i;
        } else {
            anchor = -1;
            cursor = i;
        }
        if (anchor === cursor)
            anchor = -1;
    }

    // No hunk header between rows `a` and `b`.
    function sameHunk(a, b) {
        for (let i = Math.min(a, b); i <= Math.max(a, b); i++) {
            if (rows[i].kind === "hunk")
                return false;
        }
        return true;
    }

    // The note over row `i` (the last pinned, if several), or null.
    function noteAt(i) {
        const ids = placed.covered[i] ?? [];
        if (ids.length === 0)
            return null;
        const id = ids[ids.length - 1];
        return fileNotes.find(n => n.id === id) ?? null;
    }

    // ---- Notes ----

    // The editor for the range under the cursor; on a single line that has
    // a note, for that note.
    function noteHere() {
        if (!notable || cursor < 0)
            return;
        const existing = anchor < 0 ? noteAt(cursor) : null;
        if (existing) {
            editNote(existing);
            return;
        }
        editing = {
            id: 0,
            path: file.path,
            lines: Notes.linesOf(rows, lo, hi),
            more: 0,
            lo: lo,
            hi: hi
        };
        draft = "";
        showRow(hi);
    }

    function editNote(n) {
        const at = placed.at[n.id];
        if (!at)
            return;
        editing = {
            id: n.id,
            path: n.path,
            lines: n.lines ?? [],
            more: n.more ?? 0,
            lo: at[0],
            hi: at[1]
        };
        draft = n.note ?? "";
        showRow(at[1]);
    }

    function closeEditor() {
        editing = null;
        draft = "";
        keys.forceActiveFocus();
    }

    function saveNote() {
        const e = editing;
        const text = draft.trim();
        if (!e || !agent)
            return;
        if (!text) {
            closeEditor();
            return;
        }
        const id = agentId;
        const done = err => {
            if (err) {
                statusError = true;
                status = err.message;
            }
        };
        if (e.id)
            StrataState.call("review.note.update", {
                agent: id,
                id: e.id,
                note: text
            }, done);
        else
            StrataState.call("review.note.add", {
                agent: id,
                note: {
                    path: e.path,
                    lines: e.lines,
                    note: text
                }
            }, done);
        anchor = -1;
        closeEditor();
    }

    function deleteNote(n) {
        if (!n || !agent)
            return;
        StrataState.call("review.note.remove", {
            agent: agentId,
            id: n.id
        }, err => {
            if (err) {
                statusError = true;
                status = err.message;
            }
        });
    }

    // The next (1) or previous (-1) note, in the order they go to the
    // agent; across files.
    function jumpNote(dir) {
        if (notes.length === 0)
            return;
        // On from the last jump while the cursor is where it left it (a
        // note no longer in the diff, or one of several on a line, has no
        // line of its own to start from); else from the note under the
        // cursor.
        const stayed = jumpedTo !== 0 && cursor === jumpCursor && file && file.path === jumpPath && Notes.number(notes, jumpedTo) > 0;
        const here = stayed ? notes.find(n => n.id === jumpedTo) : noteAt(cursor);
        let at = here ? Notes.number(notes, here.id) - 1 : dir > 0 ? -1 : notes.length;
        at = (at + dir + notes.length) % notes.length;
        const n = notes[at];
        const i = files.findIndex(f => f.path === n.path);
        if (i < 0)
            return;
        if (i !== current)
            selectFile(i);
        pane = "diff";
        anchor = -1;
        const where = placed.at[n.id];
        cursor = where ? where[0] : Notes.lineAt(rows, 0, 1);
        showRow(where ? where[1] : 0);
        jumpedTo = n.id;
        jumpCursor = cursor;
        jumpPath = n.path;
    }

    // ---- Actions ----

    function act(action) {
        if (!agent || !agent.worktree)
            return;
        cancelPullRequest();
        if (action === "discard" && !confirmDiscard) {
            confirmDiscard = true;
            return;
        }
        confirmDiscard = false;
        // Notes still waiting: merge, rebase or dismiss asks once.
        if (action !== "discard" && notes.length > 0 && confirmAction !== action) {
            confirmAction = action;
            return;
        }
        confirmAction = "";
        const started = Reviews.act(action, agent, (err, message) => {
            statusError = !!err;
            status = err ? err.message : message;
            if (!err && action !== "discard")
                load();
        });
        if (started) {
            status = "";
            statusError = false;
        }
    }

    // `o`: the first writes the pull request and shows it; the second, once
    // it is shown, pushes and opens it.
    function pullRequest() {
        if (!agent || !agent.worktree || !canPr || working)
            return;
        confirmDiscard = false;
        confirmAction = "";
        if (prDraft) {
            const shown = prDraft.draft;
            prDraft = null;
            const started = Reviews.act("pullRequest", agent, (err, message) => {
                statusError = !!err;
                status = err ? err.message : message;
                if (!err)
                    load();
            }, { draft: shown });
            if (started) {
                status = "";
                statusError = false;
            }
            return;
        }
        if (prWriting || acting)
            return;
        const token = ++prToken;
        const started = Reviews.draft(agent, (err, d) => {
            if (token !== prToken)
                return;
            prWriting = false;
            if (err) {
                statusError = true;
                status = err.message;
            } else {
                prDraft = d;
            }
        });
        if (started) {
            prWriting = true;
            status = "";
            statusError = false;
        }
    }

    function cancelPullRequest() {
        prToken++;
        prWriting = false;
        prDraft = null;
    }

    function send() {
        if (notes.length === 0 || !canSend)
            return;
        confirmAction = "";
        sendNotes();
    }

    function handleKey(event) {
        const ctrl = event.modifiers & Qt.ControlModifier;
        const shift = event.modifiers & Qt.ShiftModifier;
        const mods = event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier);
        const key = event.key;
        if (key !== Qt.Key_X)
            confirmDiscard = false;
        // The pull request card: o sends it, Esc only closes it, and any
        // other key closes it and goes on.
        if (key !== Qt.Key_O && key !== Qt.Key_Shift && (prDraft || prWriting)) {
            cancelPullRequest();
            if (key === Qt.Key_Escape)
                return true;
        }
        const actionKey = ({
                [Qt.Key_M]: "merge",
                [Qt.Key_R]: "rebase",
                [Qt.Key_Z]: "dismiss"
            })[key];
        if (actionKey !== confirmAction && key !== Qt.Key_Shift)
            confirmAction = "";
        // `]` or `[`, then `n`.
        const pending = bracket;
        if (key !== Qt.Key_Shift)
            bracket = "";
        if (pending !== "" && !mods && key === Qt.Key_N) {
            jumpNote(pending === "]" ? 1 : -1);
            return true;
        }
        if (ctrl && key === Qt.Key_Tab)
            cycle(1);
        else if (ctrl && key === Qt.Key_Backtab)
            cycle(-1);
        else if (key === Qt.Key_Escape) {
            if (inDiff && anchor >= 0)
                anchor = -1;
            else if (inDiff)
                leaveDiff();
            else
                leave();
        } else if (!mods && (key === Qt.Key_Tab || key === Qt.Key_Backtab))
            inDiff ? leaveDiff() : enterDiff();
        else if (!mods && !shift && (key === Qt.Key_L || key === Qt.Key_Right))
            enterDiff();
        else if (!mods && !shift && (key === Qt.Key_H || key === Qt.Key_Left))
            leaveDiff();
        else if (!mods && (key === Qt.Key_Down || key === Qt.Key_J))
            inDiff ? moveCursor(1, !!shift) : selectFile(current + 1);
        else if (!mods && (key === Qt.Key_Up || key === Qt.Key_K))
            inDiff ? moveCursor(-1, !!shift) : selectFile(current - 1);
        else if (key === Qt.Key_PageDown || (!mods && key === Qt.Key_Space))
            page(1);
        else if (key === Qt.Key_PageUp)
            page(-1);
        else if (mods || event.isAutoRepeat)
            return false;
        else if (key === Qt.Key_BracketRight || key === Qt.Key_BracketLeft)
            bracket = key === Qt.Key_BracketRight ? "]" : "[";
        else if (inDiff && notable && (key === Qt.Key_C || key === Qt.Key_Return || key === Qt.Key_Enter))
            noteHere();
        else if (inDiff && key === Qt.Key_E && noteAt(cursor))
            editNote(noteAt(cursor));
        else if (inDiff && key === Qt.Key_D && noteAt(cursor))
            deleteNote(noteAt(cursor));
        else if (key === Qt.Key_S && notes.length > 0)
            send();
        else if (key === Qt.Key_M)
            act("merge");
        else if (key === Qt.Key_R)
            act("rebase");
        else if (key === Qt.Key_O && canPr)
            pullRequest();
        else if (key === Qt.Key_Z)
            act("dismiss");
        else if (key === Qt.Key_X)
            act("discard");
        else
            return false;
        return true;
    }

    // The selected file as rows: its hunks' headers and lines, and what is
    // not shown.
    readonly property var rows: {
        const f = file;
        if (!f)
            return [];
        const out = [];
        for (const h of f.hunks ?? []) {
            out.push({
                kind: "hunk",
                text: h.header
            });
            for (const l of h.lines ?? [])
                out.push(l);
        }
        if (f.binary)
            out.push({
                kind: "info",
                text: "A binary file: its contents are not shown."
            });
        else if (f.truncated)
            out.push({
                kind: "info",
                text: "Cut short: the rest is in " + (agent ? agent.worktree : "the worktree") + "/" + f.path + "."
            });
        else if (out.length === 0)
            out.push({
                kind: "info",
                text: f.status === "renamed" ? "Renamed from " + f.oldPath + ", unchanged." : "No lines changed."
            });
        return out;
    }

    function statusLetter(f) {
        return ({
                added: "A",
                deleted: "D",
                modified: "M",
                renamed: "R",
                copied: "C",
                typeChanged: "T",
                untracked: "?"
            })[f.status] ?? "M";
    }

    function plural(n, word) {
        return n + " " + word + (n === 1 ? "" : "s");
    }

    function verb(action) {
        return ({
                merge: "merge",
                rebase: "rebase",
                dismiss: "dismiss the review"
            })[action] ?? action;
    }

    function letter(action) {
        return ({
                merge: "m",
                rebase: "r",
                dismiss: "z"
            })[action] ?? "";
    }

    TextMetrics {
        id: digits

        font: Theme.hint
        text: "00000"
    }

    // Holds the keyboard while the view is shown.
    Item {
        id: keys

        focus: true
        Keys.onPressed: event => {
            event.accepted = root.handleKey(event);
        }
    }

    // lock-footer → main · 2 commits · +48 −11 in 3 files · main is 1 ahead
    Item {
        id: summary

        width: parent.width
        height: Theme.rowHeight

        Text {
            x: Theme.spaceL + Theme.spaceXs
            width: parent.width - 2 * x
            anchors.verticalCenter: parent.verticalCenter
            elide: Text.ElideRight
            textFormat: Text.PlainText
            color: root.error ? Theme.error : Theme.text3
            font: Theme.hint
            text: {
                if (root.error)
                    return root.error;
                const d = root.diff;
                if (!d)
                    return root.loading ? "Loading the changes…" : "";
                const parts = [d.branch + " → " + root.target, root.plural(d.commits, "commit"), "+" + d.stat.insertions + " −" + d.stat.deletions + " in " + root.plural(d.stat.files, "file")];
                if (d.checkedOut)
                    parts.unshift(d.checkedOut.branch ? "on the branch " + d.checkedOut.branch : "on no branch");
                if (d.behind > 0)
                    parts.push(root.target + " is " + root.plural(d.behind, "commit") + " ahead");
                if (d.uncommitted)
                    parts.push("not all committed");
                if (root.pr)
                    parts.push("PR #" + root.pr.number);
                return parts.join(" · ");
            }
        }

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: Theme.hairline
            color: Theme.surfaceHigh
        }
    }

    // A note's card: its number, the user's text, and e / d.
    component NoteCard: Rectangle {
        id: card

        property var note: null
        property bool stale: false

        height: cardText.implicitHeight + 2 * Theme.spaceXs
        radius: Theme.radiusRow
        color: Qt.alpha(Theme.attention, 0.06)
        border.width: Theme.hairline
        border.color: Qt.alpha(Theme.attention, 0.45)

        Rectangle {
            id: cardPin

            x: Theme.spaceS
            y: Theme.spaceXs + (cardNumber.implicitHeight - height) / 2
            width: cardNumber.implicitHeight
            height: width
            radius: Theme.radiusPill
            color: Theme.attention

            Text {
                id: cardNumber

                anchors.centerIn: parent
                textFormat: Text.PlainText
                text: card.note ? String(Notes.number(root.notes, card.note.id)) : ""
                color: Theme.background
                font: Theme.withFont(Theme.hint, { weight: Font.DemiBold })
            }
        }

        Text {
            id: cardText

            objectName: "reviewNoteText"
            anchors.left: cardPin.right
            anchors.leftMargin: Theme.spaceS
            anchors.right: cardKeys.left
            anchors.rightMargin: Theme.spaceS
            y: Theme.spaceXs
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: card.note ? (card.stale ? (card.note.location ?? "") + ": " : "") + (card.note.note ?? "") : ""
            color: Theme.foreground
            font: Theme.hint
        }

        Row {
            id: cardKeys

            anchors.right: parent.right
            anchors.rightMargin: Theme.spaceS
            y: Theme.spaceXs
            spacing: Theme.spaceS

            Text {
                visible: !card.stale
                textFormat: Text.PlainText
                text: "e edit · d delete"
                color: Theme.text3
                font: Theme.hint
            }

            Text {
                textFormat: Text.PlainText
                text: "×"
                color: cardRemove.containsMouse ? Theme.foreground : Theme.text3
                font: Theme.hint

                MouseArea {
                    id: cardRemove

                    anchors.fill: parent
                    anchors.margins: -Theme.spaceXs
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.deleteNote(card.note)
                }
            }
        }
    }

    // Files on the left, the selected one's hunks on the right.
    Item {
        anchors.top: summary.bottom
        anchors.bottom: footer.top
        width: parent.width

        ListView {
            id: fileList

            width: Math.min(parent.width * 0.3, Theme.paletteWidth * 0.36)
            height: parent.height
            topMargin: Theme.spaceS
            bottomMargin: Theme.spaceS
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: root.files

            delegate: Rectangle {
                id: entry

                required property var modelData
                required property int index
                readonly property int noteCount: root.notes.filter(n => n.path === modelData.path).length

                x: Theme.spaceS
                width: fileList.width - 2 * Theme.spaceS
                height: entryColumn.implicitHeight + 2 * Theme.spaceS
                radius: Theme.radiusRow
                color: index === root.current ? Theme.surfaceHigh : "transparent"
                border.width: index === root.current && !root.inDiff ? Theme.hairline : 0
                border.color: Qt.alpha(Theme.accent, 0.6)

                Text {
                    id: letter

                    x: Theme.spaceS
                    y: Theme.spaceS
                    textFormat: Text.PlainText
                    text: root.statusLetter(entry.modelData)
                    color: entry.modelData.status === "added" || entry.modelData.status === "untracked" ? Theme.ok : entry.modelData.status === "deleted" ? Theme.error : Theme.text3
                    font: Theme.hint
                }

                Text {
                    id: entryNotes

                    visible: entry.noteCount > 0
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceS
                    y: Theme.spaceS
                    textFormat: Text.PlainText
                    text: "◧ " + entry.noteCount
                    color: Theme.attention
                    font: Theme.hint
                }

                Column {
                    id: entryColumn

                    anchors.left: letter.right
                    anchors.leftMargin: Theme.spaceS
                    anchors.right: entryNotes.visible ? entryNotes.left : parent.right
                    anchors.rightMargin: Theme.spaceS
                    y: Theme.spaceS

                    Text {
                        width: parent.width
                        elide: Text.ElideLeft
                        textFormat: Text.PlainText
                        text: entry.modelData.path
                        color: entry.index === root.current ? Theme.foreground : Theme.text2
                        font: Theme.hint
                    }

                    Row {
                        spacing: Theme.spaceS

                        Text {
                            textFormat: Text.PlainText
                            text: entry.modelData.binary ? "binary" : "+" + entry.modelData.insertions
                            color: entry.modelData.binary ? Theme.text3 : Theme.ok
                            font: Theme.hint
                        }

                        Text {
                            visible: entry.modelData.deletions > 0
                            textFormat: Text.PlainText
                            text: "−" + entry.modelData.deletions
                            color: Theme.error
                            font: Theme.hint
                        }

                        Text {
                            visible: entry.modelData.uncommitted === true
                            textFormat: Text.PlainText
                            text: entry.modelData.status === "untracked" ? "new, not added" : "not committed"
                            color: Theme.warn
                            font: Theme.hint
                        }
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    onClicked: {
                        root.leaveDiff();
                        root.selectFile(entry.index);
                        keys.forceActiveFocus();
                    }
                }
            }
        }

        Text {
            visible: !!root.diff && root.files.length === 0
            x: fileList.width + Theme.spaceL
            y: Theme.spaceL
            width: parent.width - x - Theme.spaceL
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: "No changes: the branch is where it started, and nothing is uncommitted."
            color: Theme.text2
            font: Theme.body
        }

        Rectangle {
            x: fileList.width
            width: Theme.hairline
            height: parent.height
            color: Theme.surfaceHigh
        }

        // The diff pane has the keys: an accent edge along it.
        Rectangle {
            visible: root.inDiff
            x: fileList.width
            width: 2 * Theme.hairline
            height: parent.height
            color: Theme.accent
        }

        ListView {
            id: hunks

            x: fileList.width + Theme.spaceM
            width: parent.width - x - Theme.spaceM
            height: parent.height
            topMargin: Theme.spaceS
            bottomMargin: Theme.spaceS
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: root.rows

            header: Column {
                width: hunks.width
                spacing: Theme.spaceXs
                bottomPadding: root.file ? Theme.spaceS : 0

                Text {
                    id: fileTitle

                    visible: !!root.file
                    width: parent.width
                    elide: Text.ElideMiddle
                    textFormat: Text.PlainText
                    text: !root.file ? "" : root.file.oldPath ? root.file.oldPath + " → " + root.file.path : root.file.path
                    color: Theme.foreground
                    font: Theme.withFont(Theme.hint, { weight: Font.DemiBold })
                }

                // Notes whose lines the diff no longer has.
                Text {
                    visible: root.placed.unplaced.length > 0
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: "No longer in the diff (still sent as written):"
                    color: Theme.text3
                    font: Theme.hint
                }

                // The editor, when the lines it was opened on are no
                // longer in the diff: what is typed stays, and saving pins
                // it to the lines as they were chosen.
                Loader {
                    active: !!root.editing && root.editing.hi < 0 && !!root.file && root.editing.path === root.file.path
                    visible: active
                    width: parent.width
                    sourceComponent: editorComponent
                }

                Repeater {
                    model: root.placed.unplaced

                    delegate: NoteCard {
                        required property var modelData

                        objectName: "staleNote"
                        width: hunks.width
                        note: modelData
                        stale: true
                    }
                }
            }

            footer: Text {
                visible: !!root.diff && root.diff.omittedFiles > 0
                width: hunks.width
                topPadding: Theme.spaceS
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.diff ? root.plural(root.diff.omittedFiles, "more file") + " not listed: too many to show." : ""
                color: Theme.warn
                font: Theme.hint
            }

            delegate: Item {
                id: line

                required property var modelData
                required property int index

                readonly property string kind: modelData.kind
                readonly property bool numbered: kind === "context" || kind === "added" || kind === "removed"
                // The line coloured by syntax; "" to draw it plain.
                readonly property string coloured: numbered && modelData.spans ? Syntax.markup(modelData.text, modelData.spans, Theme) : ""
                readonly property bool atCursor: root.inDiff && index === root.cursor
                readonly property bool inRange: root.inDiff && root.anchor >= 0 && index >= root.lo && index <= root.hi
                readonly property bool pinned: (root.placed.covered[index] ?? []).length > 0
                readonly property var ending: root.placed.ends[index] ?? []
                readonly property bool editorHere: !!root.editing && root.editing.hi === index

                width: hunks.width
                height: body.height + (below.visible ? below.height : 0)

                Rectangle {
                    id: body

                    width: parent.width
                    height: content.implicitHeight + (line.kind === "hunk" ? Theme.spaceXs : 0)
                    radius: line.kind === "hunk" ? Theme.radiusChip : 0
                    color: line.kind === "added" ? Qt.alpha(Theme.ok, 0.09) : line.kind === "removed" ? Qt.alpha(Theme.error, 0.09) : line.kind === "hunk" ? Qt.alpha(Theme.accent, 0.07) : "transparent"
                    border.width: line.atCursor ? Theme.hairline : 0
                    border.color: Theme.accent

                    // A range, or a note's lines: an edge at the left.
                    Rectangle {
                        visible: line.inRange || line.pinned
                        width: 2 * Theme.hairline
                        height: parent.height
                        color: line.inRange ? Theme.accent : Theme.attention
                    }

                    Text {
                        id: oldNo

                        visible: line.numbered
                        width: digits.advanceWidth
                        horizontalAlignment: Text.AlignRight
                        textFormat: Text.PlainText
                        text: line.modelData.old ?? ""
                        color: Theme.muted
                        font: Theme.hint
                    }

                    Text {
                        id: newNo

                        visible: line.numbered
                        anchors.left: oldNo.right
                        anchors.leftMargin: Theme.spaceXs
                        width: digits.advanceWidth
                        horizontalAlignment: Text.AlignRight
                        textFormat: Text.PlainText
                        text: line.modelData.new ?? ""
                        color: Theme.muted
                        font: Theme.hint
                    }

                    Text {
                        id: sign

                        visible: line.numbered
                        anchors.left: newNo.right
                        anchors.leftMargin: Theme.spaceS
                        textFormat: Text.PlainText
                        text: line.kind === "added" ? "+" : line.kind === "removed" ? "−" : " "
                        color: line.kind === "added" ? Theme.ok : Theme.error
                        font: Theme.hint
                    }

                    Text {
                        id: content

                        x: line.numbered ? sign.x + sign.implicitWidth + Theme.spaceS : Theme.spaceXs
                        y: line.kind === "hunk" ? Theme.spaceXs / 2 : 0
                        width: line.width - x - Theme.spaceXs
                        wrapMode: Text.WrapAnywhere
                        textFormat: line.coloured !== "" ? Text.RichText : Text.PlainText
                        text: line.coloured !== "" ? line.coloured : line.kind === "note" ? "\\ " + line.modelData.text : line.modelData.text
                        color: line.kind === "hunk" ? Theme.accent : line.kind === "info" ? Theme.warn : line.kind === "note" ? Theme.text3 : line.numbered && line.kind !== "context" ? Theme.foreground : Theme.text2
                        font: Theme.hint
                    }

                    MouseArea {
                        id: lineMouse

                        anchors.fill: parent
                        enabled: line.numbered
                        hoverEnabled: true
                        onClicked: mouse => root.clickRow(line.index, !!(mouse.modifiers & Qt.ShiftModifier))
                    }

                    // On a hovered line: + opens the editor for it (or for
                    // the range it is in).
                    Rectangle {
                        visible: line.numbered && root.notable && !root.editing && (lineMouse.containsMouse || plusMouse.containsMouse)
                        width: plusText.implicitHeight
                        height: width
                        radius: Theme.radiusChip
                        color: Theme.accent

                        Text {
                            id: plusText

                            anchors.centerIn: parent
                            textFormat: Text.PlainText
                            text: "+"
                            color: Theme.background
                            font: Theme.withFont(Theme.hint, { weight: Font.DemiBold })
                        }

                        MouseArea {
                            id: plusMouse

                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: {
                                if (!line.inRange)
                                    root.clickRow(line.index, false);
                                root.pane = "diff";
                                root.noteHere();
                            }
                        }
                    }
                }

                // The notes that end here, and the editor.
                Column {
                    id: below

                    visible: line.ending.length > 0 || line.editorHere
                    y: body.height
                    x: Theme.spaceL * 2 + 2 * digits.advanceWidth
                    width: parent.width - x
                    spacing: Theme.spaceXs
                    topPadding: Theme.spaceXs
                    bottomPadding: Theme.spaceXs

                    Repeater {
                        model: line.ending

                        delegate: NoteCard {
                            required property var modelData

                            objectName: "reviewNote"
                            visible: !(root.editing && root.editing.id === modelData.id)
                            width: below.width
                            note: modelData
                        }
                    }

                    Loader {
                        active: line.editorHere
                        width: below.width
                        sourceComponent: editorComponent
                    }
                }
            }
        }
    }

    // The note editor, under the range's last line.
    Component {
        id: editorComponent

        Rectangle {
            id: editor

            height: editorColumn.implicitHeight + 2 * Theme.spaceS
            radius: Theme.radiusRow
            color: Theme.surface
            border.width: Theme.hairline
            border.color: Theme.accent

            Column {
                id: editorColumn

                x: Theme.spaceM
                y: Theme.spaceS
                width: parent.width - 2 * x
                spacing: Theme.spaceXs

                Text {
                    width: parent.width
                    elide: Text.ElideMiddle
                    textFormat: Text.PlainText
                    text: {
                        const e = root.editing;
                        if (!e)
                            return "";
                        const lines = e.lines ?? [];
                        const num = r => r ? (r.new ?? r.old) : "";
                        const first = lines[0];
                        const last = lines[lines.length - 1];
                        const where = lines.length <= 1 ? "line " + num(first) : "lines " + num(first) + "–" + num(last);
                        const gone = e.hi < 0 ? " (no longer in the diff)" : "";
                        return (e.id ? "Edit the note on " : "Note on ") + e.path + " " + where + gone;
                    }
                    color: Theme.text3
                    font: Theme.hint
                }

                TextEdit {
                    id: editorText

                    objectName: "reviewNoteEditor"
                    width: parent.width
                    wrapMode: TextEdit.Wrap
                    textFormat: TextEdit.PlainText
                    color: Theme.foreground
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.background
                    selectByMouse: true
                    font: Theme.hint
                    text: root.draft
                    onTextChanged: root.draft = text
                    // Focused once it is in place: it may replace another
                    // editor (its lines moved) that still has the keys.
                    Component.onCompleted: {
                        cursorPosition = length;
                        Qt.callLater(() => {
                            if (root.editing)
                                forceActiveFocus();
                        });
                    }
                    Keys.onPressed: event => {
                        if (event.key === Qt.Key_Escape) {
                            root.closeEditor();
                            event.accepted = true;
                        } else if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !(event.modifiers & Qt.ShiftModifier)) {
                            root.saveNote();
                            event.accepted = true;
                        }
                    }

                    Text {
                        visible: editorText.length === 0
                        textFormat: Text.PlainText
                        text: "What should the agent change here?"
                        color: Theme.text3
                        font: Theme.hint
                    }
                }

                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignRight
                    textFormat: Text.PlainText
                    text: "Enter save · Shift+Enter new line · Esc cancel"
                    color: Theme.text3
                    font: Theme.hint
                }
            }
        }
    }

    // Why an action was refused, or what it did; the notes waiting; then
    // the actions.
    Column {
        id: footer

        anchors.bottom: parent.bottom
        width: parent.width

        Rectangle {
            width: parent.width
            height: Theme.hairline
            color: Theme.surfaceHigh
        }

        // ◧ 2 review notes go with your next reply   s Send now   or Esc…
        Rectangle {
            objectName: "notesStrip"
            visible: root.notes.length > 0
            width: parent.width
            height: visible ? stripRow.implicitHeight + 2 * Theme.spaceS : 0
            color: Qt.alpha(Theme.attention, 0.05)

            Row {
                id: stripRow

                x: Theme.spaceL + Theme.spaceXs
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceM

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "◧ " + root.plural(root.notes.length, "review note") + (root.notes.length === 1 ? " goes" : " go") + " with your next reply"
                    color: Theme.attention
                    font: Theme.hint
                }

                ChatButton {
                    anchors.verticalCenter: parent.verticalCenter
                    label: "s  Send now"
                    available: root.canSend
                    onClicked: root.send()
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "or Esc to write a reply with them"
                    color: Theme.text3
                    font: Theme.hint
                }
            }
        }

        // The pull request, written and shown before it is sent: where it
        // goes, its title and the start of its body.
        Item {
            objectName: "pullRequestCard"
            visible: root.prWriting || !!root.prDraft
            width: parent.width
            height: visible ? prCard.height + Theme.spaceS : 0

            Rectangle {
                id: prCard

                x: Theme.spaceL + Theme.spaceXs
                y: Theme.spaceS
                width: parent.width - 2 * x
                height: prColumn.implicitHeight + 2 * Theme.spaceS
                radius: Theme.radiusRow
                color: Qt.alpha(Theme.warn, 0.06)
                border.width: Theme.hairline
                border.color: Theme.warn

                Column {
                    id: prColumn

                    readonly property var d: root.prDraft

                    x: Theme.spaceM
                    y: Theme.spaceS
                    width: parent.width - 2 * x
                    spacing: Theme.spaceXs

                    Text {
                        width: parent.width
                        wrapMode: Text.Wrap
                        textFormat: Text.PlainText
                        text: prColumn.d ? Reviews.confirmText(prColumn.d) : root.pr ? "Push " + (root.agent ? root.agent.branch : "the branch") + " to its pull request, or open a new one?" : "Push " + (root.agent ? root.agent.branch : "the branch") + " to origin and open a pull request into " + root.target + "?"
                        color: Theme.warn
                        font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
                    }

                    Text {
                        objectName: "pullRequestUnseen"
                        visible: text !== ""
                        width: parent.width
                        wrapMode: Text.Wrap
                        textFormat: Text.PlainText
                        text: Reviews.unseenText(prColumn.d)
                        color: Theme.error
                        font: Theme.label
                    }

                    Text {
                        visible: !prColumn.d || !!prColumn.d.title
                        width: parent.width
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: prColumn.d ? prColumn.d.title : "Writing the pull request…"
                        color: prColumn.d ? Theme.foreground : Theme.text3
                        font: Theme.label
                    }

                    Text {
                        visible: !!prColumn.d && !!prColumn.d.body
                        width: parent.width
                        wrapMode: Text.Wrap
                        maximumLineCount: 5
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: prColumn.d && prColumn.d.body ? prColumn.d.body : ""
                        color: Theme.text2
                        font: Theme.hint
                    }

                    Text {
                        width: parent.width
                        wrapMode: Text.Wrap
                        textFormat: Text.PlainText
                        text: {
                            const d = prColumn.d;
                            const n = root.notes.length;
                            const parts = [];
                            if (d && d.title && d.written === false)
                                parts.push("No text could be written: this is the session's title and brief");
                            if (d)
                                parts.push(d.repo);
                            if (n > 0)
                                parts.push(root.plural(n, "review note") + " not sent");
                            parts.push(d ? "press o again to " + (d.existing ? "push" : "open it on GitHub") + ", Esc to cancel" : "Esc to cancel");
                            return parts.join(" · ");
                        }
                        color: Theme.text3
                        font: Theme.hint
                    }
                }
            }
        }

        Text {
            visible: text !== ""
            width: parent.width
            leftPadding: Theme.spaceL + Theme.spaceXs
            rightPadding: Theme.spaceL + Theme.spaceXs
            topPadding: Theme.spaceS
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: {
                const n = root.notes.length;
                if (root.confirmDiscard)
                    return "Press x again to discard " + (root.agent ? root.agent.branch : "the branch") + " and its worktree, with everything in them" + (n > 0 ? ", and " + root.plural(n, "unsent review note") : "") + ".";
                if (root.confirmAction !== "")
                    return root.plural(n, "review note") + " not sent. Press " + root.letter(root.confirmAction) + " again to " + root.verb(root.confirmAction) + " anyway, or s to send them.";
                if (root.prWriting || root.prDraft)
                    return "";
                if (root.acting)
                    return "Working…";
                if (root.status)
                    return root.status;
                if (root.working)
                    return (root.agent.title || root.agent.name) + " is still working: merge and rebase wait until it is done.";
                return "";
            }
            color: root.confirmDiscard || (root.status && root.statusError && !root.acting && root.confirmAction === "") ? Theme.error : root.confirmAction !== "" ? Theme.warn : Theme.text2
            font: Theme.label
        }

        Item {
            width: parent.width
            height: actions.implicitHeight + 2 * Theme.spaceM

            Flow {
                id: actions

                x: Theme.spaceL + Theme.spaceXs
                width: parent.width - 2 * x - hint.implicitWidth - Theme.spaceM
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceS

                ChatButton {
                    label: "m  Merge into " + root.target
                    primary: true
                    tone: Theme.ok
                    available: !root.acting && !root.working
                    onClicked: root.act("merge")
                }

                ChatButton {
                    label: "r  Rebase onto " + root.target
                    available: !root.acting && !root.working
                    onClicked: root.act("rebase")
                }

                ChatButton {
                    visible: root.canPr
                    label: root.prDraft ? "o  Pull request: sure?" : root.prWriting ? "o  Pull request: writing…" : root.pr ? "o  Update or open a pull request…" : "o  Pull request into " + root.target + "…"
                    tone: Theme.accent
                    primary: !!root.prDraft
                    available: !root.working && (!!root.prDraft || !root.acting)
                    onClicked: root.pullRequest()
                }

                // The pull request last opened, in the browser.
                ChatButton {
                    visible: !!root.pr
                    label: "↗ PR #" + (root.pr ? root.pr.number : "")
                    onClicked: {
                        if (root.pr && /^https:\/\/github\.com\//.test(root.pr.url))
                            Qt.openUrlExternally(root.pr.url);
                    }
                }

                ChatButton {
                    label: root.confirmDiscard ? "x  Discard: sure?" : "x  Discard…"
                    available: !root.acting
                    onClicked: root.act("discard")
                }

                ChatButton {
                    label: "z  Dismiss"
                    available: !root.acting
                    onClicked: root.act("dismiss")
                }
            }

            Text {
                id: hint

                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: {
                    if (!root.inDiff)
                        return "j k file · Tab lines · Esc conversation";
                    if (!root.notable)
                        return "j k line · Tab files · notes need a hosted session · Esc";
                    return "j k line · J K range · c note · Tab files · Esc";
                }
                color: Theme.text3
                font: Theme.hint
            }
        }
    }
}
