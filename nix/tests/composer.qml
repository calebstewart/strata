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
    SignalSpy { id: modes; target: c; signalName: "cycleMode" }
    SignalSpy { id: cycles; target: c; signalName: "cycle" }
    SignalSpy { id: removes; target: c; signalName: "removeNote" }
    SignalSpy { id: clears; target: c; signalName: "clearNotes" }
    SignalSpy { id: unattaches; target: c; signalName: "removeAttachment" }
    SignalSpy { id: pastes; target: c; signalName: "pasteWanted" }
    SignalSpy { id: picks; target: c; signalName: "pick" }
    SignalSpy { id: pickDeletes; target: c; signalName: "pickDelete" }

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

        function test_a_suggestion_is_taken_with_tab_or_right_and_never_sent() {
            c.text = "";
            c.suggestion = "run the tests";
            verify(c.suggesting);
            submits.clear();
            keyClick(Qt.Key_Tab);
            compare(c.text, "run the tests");
            compare(submits.count, 0);
            verify(!c.suggesting);

            // Emptied again, it stays hidden: it was typed over.
            c.text = "";
            verify(!c.suggesting);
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

            // Switching tabs: a draft restored before the new tab's
            // suggestion arrives does not hide the old tab's for good.
            c.text = "";
            c.suggestion = "for b";
            c.text = "a's draft";
            c.suggestion = "for a";
            c.text = "";
            c.suggestion = "for b";
            verify(c.suggesting);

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
