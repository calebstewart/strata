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

    PromptReviewNotes {
        id: review

        y: 300
        width: 500
        sent: ({
                branch: "strata/fix",
                base: "abc",
                notes: [
                    { path: "shell/lock/Fade.qml", location: "lines 19–22", lines: [
                            { kind: "added", text: "<b>duration</b>: 450" },
                            { kind: "removed", text: "duration: 200" },
                            { kind: "context", text: "\tid: fade" },
                            { kind: "added", text: "easing: 0.8" }
                        ], more: 1, note: "Use <i>Theme</i>" }
                ]
            })
    }

    // A block from a tracked design names it: its title is the header.
    PromptNotes {
        id: titled

        y: 750
        width: 500
        sent: ({
                design: 12,
                title: "Settings <b>page</b>",
                file: ".strata/design/settings.html",
                rev: 3,
                notes: [{ kind: "text", target: "q", note: "n" }]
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

        function test_a_tracked_design_is_named_by_its_title() {
            compare(all(titled, "notesHead", [])[0].text, "◧ 1 note on Settings <b>page</b> · rev 3");
            compare(all(titled, "notesHead", [])[0].textFormat, Text.PlainText);
        }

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

        function test_each_review_note_is_a_card() {
            compare(all(review, "reviewHead", [])[0].text, "◧ 1 review note on strata/fix");
            compare(all(review, "sentReviewNote", []).length, 1);
            compare(all(review, "reviewAnchor", [])[0].text, "1  shell/lock/Fade.qml · lines 19–22");
            // The first three lines, signed; the rest counted.
            const lines = all(review, "reviewLine", []);
            compare(lines.map(l => l.text), ["+ <b>duration</b>: 450", "− duration: 200", "      id: fade"]);
            for (const l of lines)
                compare(l.textFormat, Text.PlainText);
            const note = all(review, "reviewNoteText", [])[0];
            compare(note.content, "Use <i>Theme</i>");
            compare(note.textFormat, TextEdit.PlainText);
            verify(review.height > 0);
        }

        function test_without_notes_nothing_shows() {
            compare(all(none, "sentNote", []).length, 0);
        }
    }
}
