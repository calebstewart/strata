// The design notes a sent prompt carried (shell/agents/PromptNotes.qml);
// run by nix/tests/prompt-notes.nix. The notes are synthetic.
import QtQuick
import QtTest
import "../agents"
import ".."

Rectangle {
    width: 700
    height: 900
    color: Theme.background

    PromptNotes {
        id: notes

        width: 500
        sent: ({
                file: ".strata/design/settings.html",
                rev: 2,
                notes: [
                    { kind: "element", target: "#notif .actions > button", excerpt: "Save <b>changes</b>", note: "Should be secondary\nuntil something changes" },
                    { kind: "text", target: "how we reach\nyou", note: "<i>Too</i> wordy" }
                ]
            })
    }

    PromptNotes {
        id: none

        y: 600
        width: 500
    }

    function all(item, name, out) {
        for (const child of item.children) {
            if (!child.visible)
                continue;
            if (child.objectName === name)
                out.push(child);
            all(child, name, out);
        }
        return out;
    }

    TestCase {
        name: "PromptNotes"
        when: windowShown

        function test_each_note_is_a_card() {
            compare(all(notes, "notesHead", [])[0].text, "◧ 2 notes on settings.html · rev 2");
            compare(all(notes, "sentNote", []).length, 2);
            const anchors = all(notes, "noteAnchor", []);
            compare(anchors[0].text, "1  “Save <b>changes</b>”  #notif .actions > button");
            compare(anchors[1].text, "2  “how we reach you”");
            const texts = all(notes, "noteText", []);
            compare(texts[0].content, "Should be secondary\nuntil something changes");
            compare(texts[1].content, "<i>Too</i> wordy");
            verify(texts[1].height > 0);
            verify(notes.height > 0);
        }

        function test_page_and_user_text_stay_plain() {
            for (const t of all(notes, "noteAnchor", []))
                compare(t.textFormat, Text.PlainText);
            for (const t of all(notes, "noteText", []))
                compare(t.textFormat, TextEdit.PlainText);
        }

        function test_without_notes_nothing_shows() {
            compare(all(none, "sentNote", []).length, 0);
        }
    }
}
