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
