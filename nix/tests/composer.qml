// The reply box (shell/agents/Composer.qml); run by nix/tests/composer.nix.
import QtQuick
import QtTest
import "../agents"
import ".."

Rectangle {
    width: 700
    height: 500
    color: Theme.background

    Composer {
        id: c

        anchors.bottom: parent.bottom
        width: parent.width
        height: implicitHeight
        focus: true
        commands: [
            {name: "compact", description: "Clear history but keep a summary", hint: "", kind: "builtin"},
            {name: "context", description: "Show what is using the context window", hint: "", kind: "builtin"},
            {name: "code-review", description: "Review the current diff", hint: "", kind: "skill"},
            {name: "cost", description: "Show this session's cost", hint: "", kind: "builtin"},
            {name: "tools:lint", description: "Lint", hint: "[path]", kind: "plugin"}
        ]
    }

    SignalSpy { id: submits; target: c; signalName: "submit" }
    SignalSpy { id: stops; target: c; signalName: "stop" }
    SignalSpy { id: wanted; target: c; signalName: "commandsWanted" }
    SignalSpy { id: filesWanted; target: c; signalName: "filesWanted" }
    SignalSpy { id: modes; target: c; signalName: "cycleMode" }
    SignalSpy { id: cycles; target: c; signalName: "cycle" }
    SignalSpy { id: removes; target: c; signalName: "removeNote" }
    SignalSpy { id: clears; target: c; signalName: "clearNotes" }
    SignalSpy { id: reviewRemoves; target: c; signalName: "removeReviewNote" }
    SignalSpy { id: reviewClears; target: c; signalName: "clearReviewNotes" }
    SignalSpy { id: unattaches; target: c; signalName: "removeAttachment" }
    SignalSpy { id: pastes; target: c; signalName: "pasteWanted" }
    SignalSpy { id: fits; target: c; signalName: "fitAttachment" }
    SignalSpy { id: scales; target: c; signalName: "scaleWanted" }
    SignalSpy { id: picks; target: c; signalName: "pick" }
    SignalSpy { id: pickDeletes; target: c; signalName: "pickDelete" }
    SignalSpy { id: ctrlSubmits; target: c; signalName: "ctrlSubmit" }
    SignalSpy { id: queuedCancels; target: c; signalName: "cancelQueued" }
    SignalSpy { id: queuedEdits; target: c; signalName: "editQueued" }
    SignalSpy { id: queuedSaves; target: c; signalName: "saveQueued" }
    SignalSpy { id: queuedKeeps; target: c; signalName: "keepQueued" }
    SignalSpy { id: queuedDrafts; target: c; signalName: "queuedDraft" }
    SignalSpy { id: queuedMoves; target: c; signalName: "moveQueued" }
    // As the window does: a move it starts is on its way (queuedSaving).
    property bool moveStarts: true
    Connections {
        target: c
        function onMoveQueued() {
            if (moveStarts)
                c.queuedSaving = true;
        }
    }

    function find(item, test) {
        for (const child of item.children) {
            if (test(child))
                return child;
            const found = find(child, test);
            if (found)
                return found;
        }
        return null;
    }

    // The visible text under `item`, in tree order.
    function texts(item, out) {
        for (const child of item.children) {
            if (!child.visible)
                continue;
            if (child instanceof Text && child.text !== "")
                out.push(child.text);
            texts(child, out);
        }
        return out;
    }

    function edits(item, out) {
        for (const child of item.children) {
            if (child instanceof TextEdit)
                out.push(child);
            edits(child, out);
        }
        return out;
    }

    TestCase {
        name: "Composer"
        when: windowShown

        // The highlighted copies and the editor: the last three TextEdits.
        function layers() {
            return edits(c, []).slice(-3);
        }

        function test_the_highlight_lines_up_with_the_editor() {
            const texts = [
                "/co then check the **Deny** path with `/tmp/strata-toast-test`",
                "plain   spaces\tand a tab   ",
                "line one\nline two\n\n# heading **x**\n- item *em* <b>&amp; \"q\"\n```\ncode  block\n```\nafter",
                "A long line that wraps around the width of the box several times over, with **bold words in the middle of it** and `code spans` and more words, so that wrapping happens at the same places in every layer.",
                "trailing newline\n",
                "**unclosed bold and `unclosed code",
                "accents ünïcödé, a dash — and **bold** fi ffl ligatures AV To kerning"
            ];
            const [shade, bold, edit] = layers();
            for (const t of texts) {
                c.text = t;
                wait(0);
                compare(edit.text, t);
                compare(shade.length, edit.length, JSON.stringify(t));
                for (let i = 0; i <= t.length; i++) {
                    const want = edit.positionToRectangle(i);
                    for (const layer of bold.visible ? [shade, bold] : [shade]) {
                        const got = layer.positionToRectangle(i);
                        verify(Math.abs(got.x - want.x) < 0.5 && Math.abs(got.y - want.y) < 0.5, JSON.stringify(t) + " at " + i + ": " + got + " vs " + want);
                    }
                }
            }
        }

        // Fenced code: coloured by the highlighter's spans, kept where
        // the code did not change while typing, and lined up still.
        function test_fenced_code_is_coloured_by_its_language() {
            const asked = [];
            let answer = null;
            c.highlighter = (blocks, done) => {
                asked.push(blocks);
                answer = done;
            };
            const code = "fn x() {}";
            c.text = "Fix:\n```rust\n" + code + "\n```\nafter";
            // Colours wait for the answer: plain code meanwhile.
            verify(c.highlighted.some(r => r[1] === "fence" && r[0] === code), JSON.stringify(c.highlighted));
            tryVerify(() => asked.length === 1, 2000);
            compare(asked[0], [{lang: "rust", text: code}]);
            answer(null, {spans: [[[2, "keyword"], [1, ""], [1, "function"], [5, ""]]]});
            const styles = c.highlighted.map(r => r[1]);
            verify(styles.indexOf("fence:keyword") >= 0, JSON.stringify(c.highlighted));
            verify(styles.indexOf("fence:function") >= 0);
            compare(c.highlighted.find(r => r[1] === "fence:keyword")[0], "fn");
            // The copy only changes colour: same characters, same places.
            const [shade, bold, edit] = layers();
            wait(0);
            compare(shade.length, edit.length);
            for (let i = 0; i <= c.text.length; i++) {
                const want = edit.positionToRectangle(i);
                const got = shade.positionToRectangle(i);
                verify(Math.abs(got.x - want.x) < 0.5 && Math.abs(got.y - want.y) < 0.5, "at " + i);
            }
            verify(shade.text.indexOf("<i>") < 0, "no italic");
            // Typing at the end keeps the start's colours until it answers.
            c.text = "Fix:\n```rust\n" + code + " // more\n```\nafter";
            compare(c.highlighted.find(r => r[1] === "fence:keyword")[0], "fn");
            tryVerify(() => asked.length === 2, 2000);
            // An unknown language is asked once, then plain.
            answer(null, {spans: [null]});
            c.text = "```nosuch\nabc\n```";
            tryVerify(() => asked.length === 3, 2000);
            answer(null, {spans: [null]});
            c.text = "```nosuch\nabc\n```\n";
            wait(300);
            compare(asked.length, 3);
            verify(c.highlighted.some(r => r[1] === "fence" && r[0] === "abc"));
            // Spans that do not fit the code are not used.
            c.text = "```rust\nlet y = 1;\n```";
            tryVerify(() => asked.length === 4, 2000);
            answer(null, {spans: [[[99, "keyword"]]]});
            verify(!c.highlighted.some(r => r[1].startsWith("fence:")), JSON.stringify(c.highlighted));
            // More blocks than the cache keeps: once all are coloured, no
            // more calls.
            let many = "";
            for (let i = 0; i < 20; i++)
                many += "```rust\nlet v" + i + " = 1;\n```\n";
            answer = null;
            const before = asked.length;
            c.text = many;
            // Sixteen, then the other four.
            for (let round = 0; round < 2; round++) {
                tryVerify(() => answer !== null && asked.length === before + 1 + round, 2000);
                const w = asked[asked.length - 1];
                const done = answer;
                answer = null;
                done(null, {spans: w.map(b => [[b.text.length, ""]])});
            }
            compare(asked[before].length, 16);
            compare(asked[before + 1].length, 4);
            wait(500);
            compare(asked.length, before + 2);
            verify(c.highlighted.filter(r => r[1] === "fence").length === 20, JSON.stringify(c.highlighted.filter(r => r[1] === "fence").length));
            c.highlighter = null;
            c.text = "";
        }

        function test_shift_tab_asks_for_the_next_mode() {
            c.text = "half a reply";
            c.forceActiveFocus();
            const before = cycles.count;
            keyClick(Qt.Key_Backtab, Qt.ShiftModifier);
            compare(modes.count, 1);
            // The text stays; Ctrl+Shift+Tab still moves between tabs.
            compare(c.text, "half a reply");
            keyClick(Qt.Key_Backtab, Qt.ControlModifier | Qt.ShiftModifier);
            compare(modes.count, 1);
            compare(cycles.count, before + 1);
            c.text = "";
        }

        function test_ctrl_enter_is_the_windows_with_shift_for_the_background() {
            c.ctrlSubmits = true;
            c.text = "a reply";
            c.forceActiveFocus();
            const sent = submits.count;
            keyClick(Qt.Key_Return, Qt.ControlModifier);
            keyClick(Qt.Key_Return, Qt.ControlModifier | Qt.ShiftModifier);
            compare(ctrlSubmits.count, 2);
            compare(ctrlSubmits.signalArguments[0][0], false);
            compare(ctrlSubmits.signalArguments[1][0], true);
            compare(submits.count, sent);
            compare(c.text, "a reply");
            c.ctrlSubmits = false;
            c.text = "";
            ctrlSubmits.clear();
        }

        function test_up_down_and_delete_pick_from_a_list_while_the_box_is_empty() {
            c.text = "";
            c.forceActiveFocus();
            picks.clear();
            pickDeletes.clear();
            // Without a list, the keys stay the editor's.
            c.picking = false;
            keyClick(Qt.Key_Down);
            keyClick(Qt.Key_Delete);
            compare(picks.count, 0);
            compare(pickDeletes.count, 0);
            c.picking = true;
            keyClick(Qt.Key_Down);
            keyClick(Qt.Key_Down);
            keyClick(Qt.Key_Up);
            compare(picks.count, 3);
            compare(picks.signalArguments[0][0], 1);
            compare(picks.signalArguments[2][0], -1);
            keyClick(Qt.Key_Delete);
            compare(pickDeletes.count, 1);
            // Typing gives the keys back to the text.
            c.text = "a prompt";
            keyClick(Qt.Key_Up);
            keyClick(Qt.Key_Delete);
            compare(picks.count, 3);
            compare(pickDeletes.count, 1);
            c.picking = false;
            c.text = "";
        }

        function test_the_slash_popup() {
            c.text = "";
            c.forceActiveFocus();
            keyClick("/");
            keyClick("c");
            keyClick("o");
            verify(c.popupOpen);
            verify(wanted.count > 0);
            compare(c.matches.map(m => m.name), ["compact", "context", "code-review", "cost"]);
            keyClick(Qt.Key_Down);
            compare(c.chosen, 1);
            keyClick(Qt.Key_Up);
            keyClick(Qt.Key_Up);
            compare(c.chosen, 3);
            keyClick(Qt.Key_Tab);
            compare(c.text, "/cost ");
            verify(!c.popupOpen);

            // Enter completes while it is open, and sends once it is not.
            c.text = "";
            keyClick("/");
            keyClick("l");
            compare(c.matches.map(m => m.name), ["tools:lint"]);
            keyClick(Qt.Key_Return);
            compare(c.text, "/tools:lint ");
            compare(submits.count, 0);
            keyClick(Qt.Key_Return);
            compare(submits.count, 1);

            // Esc dismisses it without stopping the turn; the next Esc does.
            c.text = "";
            keyClick("/");
            verify(c.popupOpen);
            keyClick(Qt.Key_Escape);
            verify(!c.popupOpen);
            compare(stops.count, 0);
            keyClick("c");
            verify(c.popupOpen);
            keyClick(Qt.Key_Escape);
            keyClick(Qt.Key_Escape);
            compare(stops.count, 1);

            // Nothing matches: closed. No list: a bare / says so.
            c.text = "";
            keyClick("/");
            keyClick("z");
            verify(!c.popupOpen);
            const saved = c.commands;
            c.commands = [];
            c.text = "";
            keyClick("/");
            verify(c.popupOpen);
            c.commands = saved;

            // Not at the start: no popup.
            c.text = "see /cost";
            verify(!c.popupOpen);
        }

        function test_at_mentions_offer_the_worktrees_files() {
            c.files = ["README.md", "docs/agents.md", "shell/overlay/Overlay.qml", "shell/overlay/Tile.qml", "shell/agents/Composer.qml", "tiles/notes.txt"];
            c.text = "";
            c.forceActiveFocus();
            const asked = filesWanted.count;
            keyClick("@");
            verify(c.popupOpen);
            compare(filesWanted.count, asked + 1);
            for (const k of "til")
                keyClick(k);
            // File names first (shortest first), then paths.
            compare(c.matches, ["shell/overlay/Tile.qml", "tiles/notes.txt"]);
            keyClick(Qt.Key_Tab);
            compare(c.text, "@shell/overlay/Tile.qml ");
            verify(!c.popupOpen);
            // Asked once per mention.
            compare(filesWanted.count, asked + 1);

            // Mid-text, after a space; Enter inserts, and what was typed
            // after the caret in the same word is replaced too.
            c.text = "look at @cmpq and";
            const edit = layers()[2];
            edit.cursorPosition = "look at @cmp".length;
            verify(c.popupOpen);
            compare(c.matches, ["shell/agents/Composer.qml"]);
            keyClick(Qt.Key_Return);
            compare(c.text, "look at @shell/agents/Composer.qml and");
            compare(edit.cursorPosition, "look at @shell/agents/Composer.qml ".length);
            compare(submits.count, 0);

            // Not inside a word (an address), not in a /command, and closed
            // when nothing matches.
            c.text = "me@til";
            edit.cursorPosition = edit.length;
            verify(!c.popupOpen);
            c.text = "/compact @til";
            edit.cursorPosition = 4;
            verify(!c.fileMode);
            c.text = "@zzz";
            edit.cursorPosition = edit.length;
            verify(c.fileMode);
            verify(!c.popupOpen);

            // Esc dismisses it; typing on opens it again.
            c.text = "@";
            edit.cursorPosition = 1;
            verify(c.popupOpen);
            const stopped = stops.count;
            keyClick(Qt.Key_Escape);
            verify(!c.popupOpen);
            compare(stops.count, stopped);
            keyClick("r");
            verify(c.popupOpen);
            compare(c.matches[0], "README.md");

            // A path with a space is quoted, so it reads as one path.
            c.files = ["docs/My Notes.md", "docs/agents.md"];
            c.text = "@notes";
            edit.cursorPosition = edit.length;
            compare(c.matches, ["docs/My Notes.md"]);
            keyClick(Qt.Key_Tab);
            compare(c.text, "@\"docs/My Notes.md\" ");
            // A quote typed after the @ is not part of what is matched.
            c.text = "@\"age";
            edit.cursorPosition = edit.length;
            compare(c.matches, ["docs/agents.md"]);
            c.text = "";
            c.files = [];
        }

        function test_at_mentions_offer_sessions_above_files() {
            const edit = layers()[2];
            c.files = ["shell/lock/LockSurface.qml", "lock-footer", "README.md"];
            c.sessions = [
                {agent: "claude-code:a", title: "Lock footer: battery", branch: "lock-footer", state: "waiting_input", review: false, since: Date.now() - 120000},
                {agent: "claude-code:b", title: "Lock clock after resume", branch: "lock-clock-396", state: "running", review: false, since: 0},
                {agent: "claude-code:c", title: "Fingerprint retry", branch: "lockd-fprint", state: "ended", review: false, since: 0, recent: true},
                {agent: "claude-code:d", title: "Weird", branch: "has space", state: "idle", review: false, since: 0},
                {agent: "claude-code:e", title: "Old lock work", branch: "old-lock", state: "ended", review: false, since: 0, recent: false},
                {agent: "claude-code:f", title: "Title pending fix", branch: "title-pending-fix", state: "idle", review: false, since: 0}
            ];
            c.forceActiveFocus();
            // A bare @: open sessions only, then files.
            c.text = "@";
            edit.cursorPosition = 1;
            verify(c.popupOpen);
            compare(c.sessionCount, 3);
            compare(c.matches.slice(0, 3).map(m => m.branch), ["lock-footer", "lock-clock-396", "title-pending-fix"]);
            compare(c.matches.slice(3), c.files);
            // Only a word or branch that starts with what was typed, or
            // contains it, comes before the files: `@til` is a file's.
            c.files = ["shell/lock/LockSurface.qml", "lock-footer", "README.md", "shell/overlay/Tile.qml"];
            c.text = "@til";
            edit.cursorPosition = edit.length;
            compare(c.sessionCount, 0);
            compare(c.matches[0], "shell/overlay/Tile.qml");
            // Typed: ended ones too, after open ones; never a branch a
            // reference cannot name.
            c.text = "@lock";
            edit.cursorPosition = edit.length;
            compare(c.matches.filter(m => typeof m !== "string").map(m => m.branch), ["lock-footer", "lock-clock-396", "lockd-fprint"]);
            compare(c.sessionStateLine(c.matches[0]), "needs you · 2 m");
            // Tab inserts the reference, as text.
            keyClick(Qt.Key_Tab);
            compare(c.text, "@session:lock-footer ");
            verify(!c.popupOpen);
            // A file named like a branch stays a file mention.
            c.text = "@lock-foo";
            edit.cursorPosition = edit.length;
            c.chosen = c.matches.indexOf("lock-footer");
            keyClick(Qt.Key_Tab);
            compare(c.text, "@lock-footer ");
            // `@session:` typed out lists sessions alone, ended ones too.
            c.text = "@session:";
            edit.cursorPosition = edit.length;
            compare(c.matches.map(m => m.branch), ["lock-footer", "lock-clock-396", "title-pending-fix", "lockd-fprint"]);
            c.text = "@session:fpr";
            edit.cursorPosition = edit.length;
            keyClick(Qt.Key_Return);
            compare(c.text, "@session:lockd-fprint ");
            compare(submits.count, 0);

            // Highlighted: in the accent when it names a session, with a
            // wavy underline when not; the text drawn is the text typed.
            c.text = "tell @session:lock-footer. and @session:nope, not me@session:lock-footer";
            const runs = c.runs(c.text);
            compare(runs.map(r => r[0]).join(""), c.text);
            compare(runs.filter(r => r[1] === "sessionRef").map(r => r[0]), ["@session:lock-footer"]);
            compare(runs.filter(r => r[1] === "sessionBad").map(r => r[0]), ["@session:nope"]);
            verify(c.html(runs, false).indexOf("text-underline-style:wave") >= 0);
            // The hint line names one that names nothing, while the caret
            // is in it.
            edit.cursorPosition = c.text.indexOf("nope") + 2;
            compare(c.unresolvedRef, "nope");
            edit.cursorPosition = 3;
            compare(c.unresolvedRef, "");
            // One closed long ago is not offered, but still names a session.
            c.text = "@session:old-lock";
            compare(c.runs(c.text)[0], ["@session:old-lock", "sessionRef"]);
            edit.cursorPosition = edit.length;
            keyClick(" ");
            compare(c.unresolvedRef, "");
            c.text = "@old";
            edit.cursorPosition = edit.length;
            compare(c.sessionCount, 0);
            // In a slash or shell command, nothing is a reference.
            c.text = "/compact @session:nope";
            verify(!c.runs(c.text).some(r => r[1] === "sessionRef" || r[1] === "sessionBad"));
            edit.cursorPosition = edit.length;
            compare(c.unresolvedRef, "");

            c.text = "";
            c.files = [];
            c.sessions = [];
        }

        function test_design_notes_show_above_the_box_and_go_with_enter() {
            c.text = "";
            const bar = find(c, x => x instanceof NotesBar);
            verify(!bar.visible);
            const plain = c.implicitHeight;
            // Page text is shown as typed, never as markup.
            c.notes = [
                {id: 12, kind: "element", note: "Should be secondary\nuntil something changes", selector: "#notif button", tag: "button", excerpt: "Save <b>changes</b>", box: [612, 402, 118, 32], createdAt: 1, sentAt: null},
                {id: 13, kind: "text", note: "Too wordy.", quote: "how we reach you", prefix: "Choose ", suffix: " or", start: ["#notif p", 7], end: ["#notif p", 23], createdAt: 2, sentAt: null}
            ];
            c.notesPath = ".strata/design/settings.html";
            const barTexts = [
                "◧ 2 notes on settings.html", "clear all · Ctrl+Backspace",
                "1", "#notif button", "“Save <b>changes</b>”", "Should be secondary …", "×",
                "2", "“how we reach you”", "Too wordy.", "×"
            ];
            // The bar's ListView builds its delegates when layout settles, a
            // tick or more after the notes land; wait for the rows, not a tick.
            // The wait reads the bar's own state, not barTexts, so a wrong
            // list fails at the compare below with its diff.
            const list = find(bar, x => x instanceof ListView);
            tryVerify(() => bar.visible && list.count === c.notes.length
                && Array.from({length: Math.min(list.count, bar.maxRows)}, (_, i) => i).every(i => list.itemAtIndex(i)));
            verify(c.implicitHeight > plain);
            compare(texts(bar, []), barTexts);
            const all = [];
            (function collect(item) {
                for (const child of item.children) {
                    if (child instanceof Text && child.visible)
                        all.push(child);
                    collect(child);
                }
            })(bar);
            verify(all.every(t => t.textFormat === Text.PlainText));

            // × removes that note.
            const xs = all.filter(t => t.text === "×");
            compare(xs.length, 2);
            mouseClick(xs[1]);
            compare(removes.count, 1);
            compare(removes.signalArguments[0][0], 13);

            // Ctrl+Backspace clears them from an empty box only; in text it
            // deletes a word, as anywhere.
            c.forceActiveFocus();
            c.text = "two words";
            const edit = layers()[2];
            edit.cursorPosition = edit.length;
            keyClick(Qt.Key_Backspace, Qt.ControlModifier);
            compare(clears.count, 0);
            compare(c.text, "two ");
            c.text = "";
            keyClick(Qt.Key_Backspace, Qt.ControlModifier);
            compare(clears.count, 1);

            // Enter sends from the empty box.
            submits.clear();
            c.sendsEmpty = true;
            keyClick(Qt.Key_Return);
            compare(submits.count, 1);
            c.sendsEmpty = false;
            submits.clear();

            c.notes = [];
            tryVerify(() => !bar.visible);
            compare(c.implicitHeight, plain);
        }

        function test_review_notes_show_in_their_own_group() {
            c.text = "";
            const bar = find(c, x => x instanceof NotesBar);
            c.notes = [
                {id: 12, kind: "text", note: "Too wordy.", quote: "how we reach you", prefix: "", suffix: "", start: ["p", 0], end: ["p", 3], createdAt: 1, sentAt: null}
            ];
            c.notesPath = ".strata/design/settings.html";
            c.reviewNotes = [
                {id: 31, path: "shell/lock/Fade.qml", lines: [{kind: "added", new: 19, text: "    duration: <b>450</b>"}], more: 0, new: [19, 20], removed: null, note: "Use the theme", location: "lines 19–20", createdAt: 2},
                {id: 32, path: "src/x.rs", lines: [{kind: "removed", old: 7, text: "gone"}], more: 0, new: null, removed: [7, 7], note: "Why?", location: "old line 7, removed", createdAt: 3}
            ];
            c.reviewBranch = "strata/fix";
            const review = find(bar, x => x.objectName === "reviewNotes");
            const list = find(review, x => x instanceof ListView);
            tryVerify(() => bar.visible && list.count === 2 && list.itemAtIndex(1));
            compare(texts(review, []), [
                "◧ 2 review notes on strata/fix", "clear",
                "1", "Fade.qml:19–20", "“duration: <b>450</b>”", "Use the theme", "×",
                "2", "x.rs:−7", "“gone”", "Why?", "×"
            ]);
            // The first group's clear names the key, for both.
            compare(texts(find(bar, x => x.objectName === "designNotes"), [])[1], "clear · Ctrl+Backspace both");
            const xs = [];
            (function collect(item) {
                for (const child of item.children) {
                    if (child instanceof Text && child.visible && child.text === "×")
                        xs.push(child);
                    collect(child);
                }
            })(review);
            mouseClick(xs[0]);
            compare(reviewRemoves.signalArguments[0][0], 31);
            const clear = (function first(item) {
                for (const child of item.children) {
                    if (child instanceof Text && child.visible && child.text === "clear")
                        return child;
                    const found = first(child);
                    if (found)
                        return found;
                }
                return null;
            })(review);
            mouseClick(clear);
            compare(reviewClears.count, 1);
            // Review notes alone: the bar shows, Ctrl+Backspace clears.
            c.notes = [];
            clears.clear();
            c.forceActiveFocus();
            keyClick(Qt.Key_Backspace, Qt.ControlModifier);
            compare(clears.count, 1);
            c.reviewNotes = [];
            tryVerify(() => !bar.visible);
        }

        function test_attachments_show_as_chips_above_the_box() {
            c.text = "";
            c.forceActiveFocus();
            const plain = c.implicitHeight;
            c.attachments = [
                {id: "a1", name: "Pasted image.png", kind: "image", bytes: 1900000, preview: ""},
                {id: "a2", name: "build.log", kind: "text", bytes: 20480},
                {id: "a3", name: "spec.pdf", kind: "file", bytes: 2200000}
            ];
            const chips = find(c, x => x.attachments !== undefined && x.editable === true);
            // Laid out a frame later, pushing the box down.
            tryVerify(() => chips.visible && chips.height > 0 && c.implicitHeight > plain + chips.height);
            const shown = texts(chips, []);
            verify(shown.includes("Pasted image.png"), shown);
            verify(shown.includes("1.8 MiB"), shown);
            verify(shown.includes("20 KiB · contents"), shown);
            verify(shown.includes("2.1 MiB · path"), shown);

            // × removes that one.
            const xs = [];
            (function collect(item) {
                for (const child of item.children) {
                    if (child instanceof Text && child.visible && child.text === "×")
                        xs.push(child);
                    collect(child);
                }
            })(chips);
            compare(xs.length, 3);
            mouseClick(xs[1]);
            compare(unattaches.count, 1);
            compare(unattaches.signalArguments[0][0], "a2");

            // While a send is on its way, nothing comes off.
            c.readOnly = true;
            tryVerify(() => {
                const shown = [];
                (function collect(item) {
                    for (const child of item.children) {
                        if (child instanceof Text && child.visible && child.text === "×")
                            shown.push(child);
                        collect(child);
                    }
                })(chips);
                return shown.length === 0;
            });
            c.readOnly = false;

            // A late text paste goes where the caret was at Ctrl+V.
            c.text = "ab";
            const edit = layers()[2];
            edit.cursorPosition = 1;
            const at = c.caret();
            compare(at, 1);
            edit.cursorPosition = 2;
            c.pasteText(at);
            compare(edit.cursorPosition, 1);
            c.text = "";

            // Ctrl+V asks the window; nothing is pasted meanwhile.
            pastes.clear();
            keyClick(Qt.Key_V, Qt.ControlModifier);
            compare(pastes.count, 1);
            compare(c.text, "");
            // Not while nothing can be typed.
            c.readOnly = true;
            keyClick(Qt.Key_V, Qt.ControlModifier);
            compare(pastes.count, 1);
            c.readOnly = false;

            c.attachments = [];
            tryVerify(() => !chips.visible);
            compare(c.implicitHeight, plain);
        }

        // #267: an image over the cap asks what to do with it on its chip.
        function test_an_oversized_image_asks_on_its_chip() {
            c.text = "";
            c.forceActiveFocus();
            c.attachments = [
                {id: "big", name: "Screenshot.png", kind: "image", bytes: 6500000, preview: "/nonexistent", oversize: true, pixels: {width: 5120, height: 2880}}
            ];
            const chips = find(c, x => x.attachments !== undefined && x.editable === true);
            tryVerify(() => chips.visible && chips.height > 0);
            let shown = texts(chips, []);
            verify(shown.includes("6.2 MiB · too big"), shown);
            verify(shown.includes("Scale down"), shown);
            verify(shown.includes("Send as path"), shown);
            // No thumbnail: the whole image would be decoded to draw it.
            verify(!find(chips, x => x instanceof Image && x.visible), "a thumbnail");

            fits.clear();
            mouseClick(find(chips, x => x.objectName === "fit-path" && x.visible));
            compare(fits.count, 1);
            compare(fits.signalArguments[0][0], "big");
            compare(fits.signalArguments[0][1], "path");
            mouseClick(find(chips, x => x.objectName === "fit-scaled" && x.visible));
            compare(fits.signalArguments[1][1], "scaled");

            // Ctrl+Shift+S asks the window to scale them all.
            scales.clear();
            keyClick(Qt.Key_S, Qt.ControlModifier | Qt.ShiftModifier);
            compare(scales.count, 1);

            // While it is scaled: no choices.
            c.attachments = [Object.assign({}, c.attachments[0], {fitting: true})];
            tryVerify(() => texts(chips, []).includes("6.2 MiB · scaling…"));
            shown = texts(chips, []);
            verify(!shown.includes("Scale down"), shown);

            // Scaled: an image again, saying so.
            c.attachments = [{id: "big", name: "Screenshot.png", kind: "image", bytes: 1153434, preview: "", pixels: {width: 1568, height: 882}, scaledFrom: {width: 5120, height: 2880}}];
            tryVerify(() => texts(chips, []).includes("1.1 MiB · scaled to 1568×882"));

            c.attachments = [];
            tryVerify(() => !chips.visible);
        }

        function queue() {
            return find(c, x => x.prompts !== undefined && x.maxShown !== undefined);
        }

        function test_queued_replies_wait_in_order_and_open_from_the_keyboard() {
            c.text = "";
            c.forceActiveFocus();
            queuedCancels.clear();
            queuedEdits.clear();
            c.queued = [
                {uuid: "a", text: "also the changelg", truncated: false, midTurn: true, taken: false},
                {uuid: "b", text: "and clippy", truncated: false, midTurn: true, taken: false,
                 attachments: [{id: "x", name: "shot.png", kind: "image", bytes: 10}]}
            ];
            const q = queue();
            tryVerify(() => q.visible && q.height > 0);
            let shown = texts(q, []);
            verify(shown.includes("queued · 2"), shown);
            verify(shown.includes("next"), shown);
            verify(shown.includes("2"), shown);
            verify(shown.includes("and clippy · 1 attachment"), shown);
            // Up in the empty box: the newest.
            keyClick(Qt.Key_Up);
            compare(queuedEdits.count, 1);
            compare(queuedEdits.signalArguments[0][0], "b");
            // Not with text in the box: the editor's own Up.
            c.text = "typing";
            keyClick(Qt.Key_Up);
            compare(queuedEdits.count, 1);
            // Ctrl+Up goes into the list; E edits, Delete withdraws.
            keyClick(Qt.Key_Up, Qt.ControlModifier);
            verify(q.activeFocus);
            compare(q.current, 1);
            keyClick(Qt.Key_Up);
            compare(q.current, 0);
            keyClick(Qt.Key_E);
            compare(queuedEdits.signalArguments[1][0], "a");
            keyClick(Qt.Key_Delete);
            compare(queuedCancels.signalArguments[0][0], "a");
            // Space opens one: its attachments as chips.
            keyClick(Qt.Key_Down);
            keyClick(Qt.Key_Space);
            tryVerify(() => texts(q, []).includes("shot.png"));
            // Down from the newest, back to the box, its text as it was.
            keyClick(Qt.Key_Down);
            verify(!q.activeFocus);
            compare(c.text, "typing");
            c.text = "";
            c.queued = [];
        }

        function test_a_queued_reply_is_edited_in_place() {
            c.text = "";
            c.forceActiveFocus();
            queuedSaves.clear();
            queuedKeeps.clear();
            queuedDrafts.clear();
            queuedCancels.clear();
            c.queued = [
                {uuid: "a", text: "also the changelg", truncated: false, midTurn: true, taken: false, held: true},
                {uuid: "b", text: "and clippy", truncated: false, midTurn: true, taken: false, held: true}
            ];
            const q = queue();
            c.queuedEdit = {uuid: "a", text: "also the changelg"};
            // It opens as an editor, focused, with the whole text.
            let editor = null;
            tryVerify(() => {
                editor = edits(q, []).find(e => e.visible);
                return editor && editor.activeFocus;
            });
            compare(editor.text, "also the changelg");
            compare(editor.textFormat, TextEdit.PlainText);
            let shown = texts(q, []);
            verify(shown.includes("held while you edit"), shown);
            verify(shown.includes("keep"), shown);
            verify(!shown.includes("new line"), shown);
            // Typed: the draft goes to the window; Shift+Enter is a new line.
            keyClick(Qt.Key_Left);
            keyClick(Qt.Key_O);
            compare(queuedDrafts.signalArguments[queuedDrafts.count - 1][0], "also the changelog");
            keyClick(Qt.Key_Return);
            compare(queuedSaves.count, 1);
            compare(queuedSaves.signalArguments[0][0], "a");
            compare(queuedSaves.signalArguments[0][1], "also the changelog");
            // Nothing again while it is on its way.
            c.queuedSaving = true;
            keyClick(Qt.Key_Return);
            keyClick(Qt.Key_Escape);
            compare(queuedSaves.count, 1);
            compare(queuedKeeps.count, 0);
            c.queuedSaving = false;
            keyClick(Qt.Key_Escape);
            compare(queuedKeeps.signalArguments[0][0], "a");
            // Republished mid-turn (a new array, the same replies): the
            // editor stays, with what was typed.
            c.queued = c.queued.map(x => Object.assign({}, x));
            wait(0);
            verify(editor.activeFocus);
            compare(editor.text, "also the changelog");
            // Keys the editor does not take are not the list's.
            keyClick(Qt.Key_Delete, Qt.NoModifier);
            keyClick(Qt.Key_Up);
            keyClick(Qt.Key_Up);
            compare(queuedCancels.count, 0);
            verify(editor.activeFocus);
            // Closed: back to the box.
            c.queuedEdit = null;
            tryVerify(() => !q.activeFocus && layers()[2].activeFocus);
            // Held with no editor open (the shell restarted): Edit and Send.
            shown = texts(q, []);
            verify(shown.includes("↑ send"), shown);
            verify(shown.includes("held"), shown);
            // The queue empties while the list has focus: back to the box.
            keyClick(Qt.Key_Up, Qt.ControlModifier);
            verify(q.activeFocus);
            c.queued = [];
            tryVerify(() => layers()[2].activeFocus);
        }

        function test_a_queued_reply_is_moved_with_alt_or_a_drag() {
            c.text = "";
            c.forceActiveFocus();
            queuedMoves.clear();
            const three = [
                {uuid: "a", text: "one", truncated: false, midTurn: true, taken: false},
                {uuid: "b", text: "two", truncated: false, midTurn: true, taken: false},
                {uuid: "c", text: "three", truncated: false, midTurn: true, taken: false}
            ];
            c.queued = three;
            const q = queue();
            tryVerify(() => q.visible && q.height > 0);
            const order = () => q.ordered.map(p => p.uuid).join("");
            // Alt+Up twice on the newest: shown first at once, focus with
            // it, and sent as one move a moment later.
            keyClick(Qt.Key_Up, Qt.ControlModifier);
            compare(q.current, 2);
            keyClick(Qt.Key_Up, Qt.AltModifier);
            keyClick(Qt.Key_Up, Qt.AltModifier);
            compare(order(), "cab");
            compare(q.current, 0);
            compare(queuedMoves.count, 0);
            tryVerify(() => queuedMoves.count === 1);
            compare(queuedMoves.signalArguments[0][0], "c");
            compare(queuedMoves.signalArguments[0][1], 0);
            // Nothing more while it is on its way; done, shown as the
            // queue is (here, unchanged: the move failed).
            verify(c.queuedSaving);
            keyClick(Qt.Key_Down, Qt.AltModifier);
            wait(400);
            compare(queuedMoves.count, 1);
            c.queuedSaving = false;
            compare(order(), "abc");
            // Up and back: no move.
            q.current = 1;
            keyClick(Qt.Key_Up, Qt.AltModifier);
            keyClick(Qt.Key_Down, Qt.AltModifier);
            wait(400);
            compare(queuedMoves.count, 1);
            compare(order(), "abc");
            // Focus moving on sends the move waiting at once, alone.
            keyClick(Qt.Key_Up, Qt.AltModifier);
            keyClick(Qt.Key_Down);
            compare(queuedMoves.count, 2);
            compare(queuedMoves.signalArguments[1][0], "b");
            compare(queuedMoves.signalArguments[1][1], 0);
            c.queuedSaving = false;
            // One the window does not start (another call on its way) is
            // forgotten: the next goes.
            moveStarts = false;
            keyClick(Qt.Key_Up, Qt.AltModifier);
            tryVerify(() => queuedMoves.count === 3);
            compare(order(), "abc");
            moveStarts = true;
            keyClick(Qt.Key_Escape);

            // A drag of the oldest below the newest: sent at once.
            let row = find(q, x => x.uuid === "a" && x.moving !== undefined);
            const x = row.width - 20, y = row.height / 2;
            mousePress(row, x, y);
            for (let dy = 10; dy <= 3 * row.height; dy += 10)
                mouseMove(row, x, y + dy);
            verify(row.moving);
            mouseRelease(row, x, y + 3 * row.height);
            compare(queuedMoves.count, 4);
            compare(queuedMoves.signalArguments[3][0], "a");
            compare(queuedMoves.signalArguments[3][1], 2);
            compare(order(), "bca");
            // Done: the queue as published, in its new order.
            c.queued = [three[1], three[2], three[0]];
            c.queuedSaving = false;
            compare(order(), "bca");
            verify(!row.moving);
            // The agent takes the one being dragged: the drag ends.
            row = find(q, x => x.uuid === "b" && x.moving !== undefined);
            mousePress(row, x, y);
            for (let dy = 10; dy <= row.height; dy += 10)
                mouseMove(row, x, y + dy);
            verify(q.dragging === "b");
            c.queued = [three[2], three[0]];
            compare(q.dragging, "");
            mouseRelease(q, 1, 1);
            compare(queuedMoves.count, 4);
            // Not while an editor is open.
            c.queuedEdit = {uuid: "c", text: "three"};
            keyClick(Qt.Key_Up, Qt.AltModifier);
            wait(400);
            compare(queuedMoves.count, 4);
            c.queuedEdit = null;
            c.queued = [];
        }

        function test_more_than_three_queued_open_as_a_list() {
            const many = [];
            for (let i = 0; i < 5; i++)
                many.push({uuid: "u" + i, text: "reply " + i, truncated: false, midTurn: true, taken: false});
            c.queued = many;
            const q = queue();
            tryVerify(() => texts(q, []).includes("+2 earlier"));
            let shown = texts(q, []);
            verify(!shown.includes("reply 0"), shown);
            verify(shown.includes("reply 4"), shown);
            verify(!shown.includes("next"), shown);
            q.open = true;
            tryVerify(() => texts(q, []).includes("show fewer"));
            shown = texts(q, []);
            verify(shown.includes("reply 0") && shown.includes("next"), shown);
            c.queued = [];
            verify(!q.open);
        }

        function test_a_suggestion_is_taken_with_tab_or_right_and_never_sent() {
            c.text = "";
            c.suggestion = "run the tests";
            verify(c.suggesting);
            submits.clear();
            keyClick(Qt.Key_Tab);
            compare(c.text, "run the tests");
            compare(submits.count, 0);
            verify(!c.suggesting);

            // Emptied again, it shows again.
            c.text = "";
            verify(c.suggesting);
            // A new one shows, and Right takes it.
            c.suggestion = "commit it";
            verify(c.suggesting);
            keyClick(Qt.Key_Right);
            compare(c.text, "commit it");

            // Typing anything hides it; Tab is then a tab character again.
            c.text = "";
            c.suggestion = "push";
            keyClick("x");
            compare(c.text, "x");
            verify(!c.suggesting);
            keyClick(Qt.Key_Tab);
            compare(c.text, "x\t");

            // Erasing what was typed brings it back, and Tab takes it.
            keyClick(Qt.Key_Backspace);
            keyClick(Qt.Key_Backspace);
            compare(c.text, "");
            verify(c.suggesting);
            keyClick(Qt.Key_Tab);
            compare(c.text, "push");

            // Not offered when nothing can be typed, or when there is none.
            c.text = "";
            c.suggestion = "later";
            c.readOnly = true;
            verify(!c.suggesting);
            c.readOnly = false;
            c.suggestion = "";
            verify(!c.suggesting);
            c.text = "";
        }
    }
}
