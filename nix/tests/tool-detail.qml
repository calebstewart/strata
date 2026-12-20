// An expanded tool call (shell/agents/ToolDetail.qml); run by
// nix/tests/tool-detail.nix. The calls are synthetic.
import QtQuick
import QtTest
import "../agents"
import "../agents/syntax.js" as Syntax
import ".."

Rectangle {
    width: 700
    height: 900
    color: Theme.background

    // An Edit of a Rust file, as strata-core sends it: two code fields with
    // spans, and a path and a flag that are not code.
    readonly property var editInput: ({
            file_path: "/src/lib.rs",
            old_string: "fn it() {}",
            new_string: "fn it() -> u8 {\n\t\"<b>\"\n}",
            replace_all: false
        })
    readonly property var editCode: [{ field: "old_string", lang: "rs", spans: [[2, "keyword"], [8, ""]] }, { field: "new_string", lang: "rs", spans: [[2, "keyword"], [9, ""], [2, "keyword"], [4, ""], [5, "string"], [2, ""]] }]
    // A Read's output: numbered lines, a note after them.
    readonly property string readOutput: "     1→// lib\n     2→fn x() {}\n\n<note>"
    readonly property var readSpans: [[7, "gutter"], [7, "comment"], [7, "gutter"], [2, "keyword"], [8, ""], [7, ""]]

    Column {
        width: parent.width

        ToolDetail {
            id: edit

            width: parent.width
            input: editInput
            code: editCode
        }

        ToolDetail {
            id: multi

            width: parent.width
            input: ({
                    file_path: "/a.py",
                    edits: [{ old_string: "x = 1", new_string: "x = 2" }, { old_string: "y", new_string: "z", replace_all: true }]
                })
            code: [{ field: "edits.0.old_string", lang: "py" }, { field: "edits.0.new_string", lang: "py" }, { field: "edits.1.old_string", lang: "py" }, { field: "edits.1.new_string", lang: "py" }]
        }

        ToolDetail {
            id: read

            width: parent.width
            input: ({ file_path: "/src/lib.rs" })
            hasOutput: true
            output: readOutput
            outputSpans: readSpans
        }

        TextEdit {
            id: sink

            textFormat: TextEdit.PlainText
        }
    }

    function edits(item, out) {
        for (const child of item.children) {
            if (child instanceof TextEdit && child.visible)
                out.push(child);
            edits(child, out);
        }
        return out;
    }

    // What Ctrl+C on the whole of `edit` puts on the clipboard, as plain text.
    function copied(edit) {
        edit.selectAll();
        edit.copy();
        edit.deselect();
        sink.text = "";
        sink.paste();
        return sink.text;
    }

    TestCase {
        name: "ToolDetail"
        when: windowShown

        function test_code_fields_are_coloured_blocks() {
            compare(edit.blocks.length, 2);
            const shown = edits(edit, []);
            // Two code blocks, then the rest of the input.
            compare(shown.length, 3);
            for (const [i, field] of ["old_string", "new_string"].entries()) {
                compare(shown[i].content, editInput[field]);
                compare(shown[i].textFormat, TextEdit.RichText);
                compare(shown[i].runMarkup, Syntax.markup(editInput[field], editCode[i].spans, Theme));
                compare(copied(shown[i]), editInput[field]);
            }
            verify(shown[1].runMarkup.indexOf("&lt;b&gt;") >= 0, shown[1].runMarkup);
            compare(JSON.parse(shown[2].content), { file_path: "/src/lib.rs", replace_all: false });
            compare(shown[2].textFormat, TextEdit.PlainText);
        }

        function test_copying_gives_the_whole_input() {
            compare(edit.inputText, JSON.stringify(editInput, null, 2));
            compare(JSON.parse(edit.inputText), editInput);
        }

        function test_without_spans_a_field_is_plain() {
            compare(multi.blocks.length, 4);
            const shown = edits(multi, []);
            compare(shown.length, 5);
            for (let i = 0; i < 4; i++)
                compare(shown[i].textFormat, TextEdit.PlainText);
            compare(shown[3].content, "z");
            // An edit with nothing else goes; one with a flag keeps its place.
            compare(JSON.parse(shown[4].content), { file_path: "/a.py", edits: [{}, { replace_all: true }] });
            compare(multi.without({ edits: [{ a: "x" }] }, ["edits.0.a"]), undefined);
            compare(multi.without({ a: "x", b: {} }, ["a"]), { b: {} });
        }

        function test_fields_that_are_not_strings_are_not_code() {
            compare(edit.fieldText({ a: [{ b: "x" }] }, "a.0.b"), "x");
            compare(edit.fieldText({ a: [{ b: 1 }] }, "a.0.b"), null);
            compare(edit.fieldText({ a: "x" }, "a.b"), null);
            compare(edit.fieldText({ a: "x" }, "__proto__"), null);
            compare(edit.fieldText(null, "a"), null);
        }

        function test_read_output_has_its_gutter() {
            // The input is all rest: a Read's path is not code.
            compare(read.blocks.length, 0);
            const shown = edits(read, []);
            compare(shown.length, 2);
            const out = shown[1];
            compare(out.textFormat, TextEdit.RichText);
            verify(out.runMarkup.indexOf("<font color=\"" + Theme.text3 + "\">     1→</font>") >= 0, out.runMarkup);
            compare(copied(out), readOutput);
            // An error is never coloured.
            read.isError = true;
            compare(out.textFormat, TextEdit.PlainText);
            compare(out.text, readOutput);
            read.isError = false;
        }
    }
}
