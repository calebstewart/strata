// Code coloured by syntax (shell/agents/syntax.js); run by
// nix/tests/syntax.nix. The code is synthetic.
import QtQuick
import QtTest
import "../agents"
import "../agents/syntax.js" as Syntax
import ".."

Rectangle {
    width: 700
    height: 500
    color: Theme.background

    // Tabs, a no-break space, a paragraph and a line separator, an empty
    // line, leading and doubled spaces, markup characters, and a character
    // outside the BMP (two UTF-16 units).
    readonly property string code: "fn main() {\n\tlet s = \"<b>&amp;\u00a0x\"; // a \u2029b\u2028c\n\n    x  \"y\" \uD83D\uDE00\n}"
    // Covering `code` exactly: the lengths add up to code.length.
    readonly property var spans: [[2, "keyword"], [1, ""], [4, "function"], [6, ""], [3, "keyword"], [5, ""], [12, "string"], [2, ""], [9, "comment"], [9, ""], [3, "string"], [5, ""]]

    Column {
        width: parent.width

        Markdown {
            id: md

            width: parent.width
            blocks: [{ type: "code", lang: "rust", text: code, spans: spans }]
        }

        SelectableText {
            id: plain

            width: parent.width
            content: code
        }

        SelectableText {
            id: coloured

            width: parent.width
        }

        TextEdit {
            id: sink

            textFormat: TextEdit.PlainText
        }
    }

    function edits(item, out) {
        for (const child of item.children) {
            if (child instanceof TextEdit)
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
        name: "Syntax"
        when: windowShown

        function test_the_spans_cover_the_code() {
            compare(spans.reduce((n, s) => n + s[0], 0), code.length);
        }

        function test_markup_escapes_every_character() {
            const m = Syntax.markup("a<b>&\"c\"\nd", [[1, "keyword"], [9, ""]], Theme);
            compare(m, "<span style=\"white-space:pre-wrap\"><font color=\"" + Theme.syntaxKeyword + "\">a</font>&lt;b&gt;&amp;&quot;c&quot;<br>d</span>");
            // Comments are italic too; a diff's roles take the status colours.
            compare(Syntax.markup("#x", [[2, "comment"]], Theme), "<span style=\"white-space:pre-wrap\"><i><font color=\"" + Theme.syntaxComment + "\">#x</font></i></span>");
            const diff = Syntax.markup("+-@1", [[1, "added"], [1, "removed"], [1, "hunk"], [1, "gutter"]], Theme);
            for (const c of [Theme.ok, Theme.error, Theme.accent, Theme.text3])
                verify(diff.indexOf("<font color=\"" + c + "\">") >= 0, diff);
        }

        function test_bad_spans_are_plain() {
            const bad = [
                undefined,
                null,
                "spans",
                [],
                [[3, "keyword"]],
                [[5, "keyword"]],
                [[1.5, "keyword"], [2.5, ""]],
                [[-1, "keyword"], [5, ""]],
                [["4", "keyword"]],
                [[4, "bold"]],
                [[4, "__proto__"]],
                [[4, "<b>"]],
                [[4]],
                [[4, ""], [0]],
                [4, "keyword"]
            ];
            for (const s of bad)
                compare(Syntax.markup("abcd", s, Theme), "", JSON.stringify(s));
            coloured.content = "abcd";
            coloured.runs = [[3, "keyword"]];
            compare(coloured.textFormat, TextEdit.PlainText);
            compare(coloured.text, "abcd");
            coloured.runs = [[4, "keyword"]];
            compare(coloured.textFormat, TextEdit.RichText);
            // Markup is never coloured: `runs` is for plain text.
            coloured.rich = true;
            compare(coloured.runMarkup, "");
            coloured.rich = false;
            coloured.runs = null;
            compare(coloured.textFormat, TextEdit.PlainText);
        }

        function test_a_code_block_with_spans_draws_coloured() {
            const edit = edits(md, []).find(e => e.runs !== undefined && e.runs !== null);
            verify(edit, "no coloured code block");
            compare(edit.textFormat, TextEdit.RichText);
            compare(edit.runMarkup, Syntax.markup(code, spans, Theme));
            verify(edit.runMarkup.indexOf("<font color=\"" + Theme.syntaxKeyword + "\">fn</font>") >= 0, edit.runMarkup);
            // Every character of the code is one character of the document,
            // in order: what is drawn, and selected, is the code. A line
            // break is the document's line separator.
            const lines = t => t.replace(/\u2028/g, "\n");
            compare(edit.length, code.length);
            compare(lines(edit.getText(0, edit.length)), lines(code));
            edit.selectAll();
            compare(lines(edit.selectedText), lines(code));
            edit.deselect();
            // It is laid out as the same text drawn plain.
            compare(edit.lineCount, plain.lineCount);
        }

        function test_copying_gives_the_code() {
            const edit = edits(md, []).find(e => e.runs !== undefined && e.runs !== null);
            const got = copied(edit);
            // As the same text drawn plain: Qt's plain text writes a
            // no-break space as a space and a separator as a newline.
            compare(got, copied(plain));
            compare(got, code.replace(/\u00a0/g, " ").replace(/[\u2028\u2029]/g, "\n"));
            // Without those, exactly the code.
            const simple = "if x {\n\treturn  \"<a>\";\n}\n";
            coloured.content = simple;
            coloured.runs = [[2, "keyword"], [6, ""], [6, "keyword"], [2, ""], [5, "string"], [4, ""]];
            compare(coloured.textFormat, TextEdit.RichText);
            compare(copied(coloured), simple);
        }
    }
}
