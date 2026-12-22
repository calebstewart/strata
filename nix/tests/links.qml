// Web addresses in text (shell/agents/links.js, SelectableText.qml); run by
// nix/tests/links.nix. The text is synthetic.
import QtQuick
import QtTest
import "../agents"
import "../agents/links.js" as Links
import "../agents/syntax.js" as Syntax
import ".."

Rectangle {
    width: 700
    height: 500
    color: Theme.background

    Column {
        width: parent.width

        SelectableText {
            id: plain

            width: parent.width
        }

        SelectableText {
            id: narrow

            width: 120
            wrapMode: TextEdit.WrapAnywhere
        }

        SelectableText {
            id: rich

            width: parent.width
            rich: true
        }

        // A kept tab's conversation, not shown.
        Item {
            visible: false
            width: parent.width
            height: hidden.height

            SelectableText {
                id: hidden

                width: parent.width
            }
        }

        TextEdit {
            id: sink

            textFormat: TextEdit.PlainText
        }
    }

    function urls(text) {
        return Links.find(text).map(r => r.url);
    }

    // The characters of markup: its tags dropped and entities read.
    function chars(markup) {
        sink.text = "";
        const t = Qt.createQmlObject("import QtQuick; TextEdit { textFormat: TextEdit.RichText }", sink);
        t.text = markup;
        const out = t.getText(0, t.length);
        t.destroy();
        return out;
    }

    function copied(edit) {
        edit.selectAll();
        edit.copy();
        edit.deselect();
        sink.text = "";
        sink.paste();
        return sink.text;
    }

    // The middle of character `c` of `edit`.
    function middle(edit, c) {
        const a = edit.positionToRectangle(c);
        const b = edit.positionToRectangle(c + 1);
        return Qt.point(b.y === a.y ? (a.x + b.x) / 2 : a.x + 1, a.y + a.height / 2);
    }

    TestCase {
        name: "Links"
        when: windowShown

        function cleanup() {
            Modifiers.ctrl = false;
            plain.content = "";
            narrow.content = "";
            rich.content = "";
        }

        function test_find() {
            compare(urls("see https://e.org/a."), ["https://e.org/a"]);
            compare(urls("(https://e.org/a_(b)), then"), ["https://e.org/a_(b)"]);
            compare(urls("[https://e.org/x]"), ["https://e.org/x"]);
            compare(urls("\"https://e.org/q?a=1&b=2\" and 'https://e.org/s'!"), ["https://e.org/q?a=1&b=2", "https://e.org/s"]);
            compare(urls("`https://e.org/c` <https://e.org/d>"), ["https://e.org/c", "https://e.org/d"]);
            compare(urls("HTTP://E.ORG and http://x.y:8080/p;q"), ["HTTP://E.ORG", "http://x.y:8080/p;q"]);
            compare(urls("is it https://e.org/?;:!*"), ["https://e.org/"]);
            // Not run on from a word, nothing after the scheme, other schemes.
            compare(urls("xhttps://e.org https:// https:/// ftp://e.org file:///etc mailto:a@b.c"), []);
            // Line breaks and separators end one.
            compare(urls("https://a.org\nhttps://b.org\u2028c"), ["https://a.org", "https://b.org"]);
            const r = Links.find("ab https://e.org/x. cd")[0];
            compare([r.start, r.end], [3, 18]);
            compare(Links.at([r], 3), "https://e.org/x");
            compare(Links.at([r], 17), "https://e.org/x");
            compare(Links.at([r], 18), "");
            verify(Links.has("x HTTPS://y"));
            verify(!Links.has("no address"));
        }

        function test_mark_only_adds_tags() {
            const open = "<u><font color=\"#123456\">";
            const close = "</font></u>";
            compare(Links.mark("go to https://e.org/a. ok", "#123456"), "go to " + open + "https://e.org/a" + close + ". ok");
            // Entities stay whole, inside an address and around it.
            compare(Links.mark("&lt;https://e.org/?a=1&amp;b=2&gt;", "#123456"), "&lt;" + open + "https://e.org/?a=1&amp;b=2" + close + "&gt;");
            // A line break ends one.
            compare(Links.mark("https://a.org<br>x", "#123456"), open + "https://a.org" + close + "<br>x");
            // A tag inside one: closed and opened again around it.
            compare(Links.mark("https://e.org/<b>x</b>/y", "#123456"), open + "https://e.org/" + close + "<b>" + open + "x" + close + "</b>" + open + "/y" + close);
            // Links are left alone; nothing else to mark is "".
            compare(Links.mark("<a href=\"https://e.org\">https://e.org</a>", "#123456"), "");
            compare(Links.mark("<a href=\"https://e.org\">https://e.org</a> or https://f.org", "#123456"), "<a href=\"https://e.org\">https://e.org</a> or " + open + "https://f.org" + close);
            compare(Links.mark("no address", "#123456"), "");
            // Syntax-coloured code: the same characters.
            const code = "curl \"https://e.org/i.sh\" # https://e.org/docs";
            const m = Syntax.markup(code, [[4, "function"], [1, ""], [20, "string"], [1, ""], [20, "comment"]], Theme);
            const marked = Links.mark(m, Theme.accent);
            verify(marked !== "");
            compare(chars(marked), chars(m));
        }

        function test_plain_text_with_an_address() {
            const text = "a <b>tag</b> & https://e.org/x?a=1&b=2 then\n\tmore";
            plain.content = text;
            // Rich, so Ctrl changes only the text; the characters are the
            // content's, never read as markup.
            compare(plain.textFormat, TextEdit.RichText);
            compare(plain.getText(0, plain.length).replace(/\u2029|\u2028/g, "\n"), text);
            const before = copied(plain);
            compare(before, text);
            plain.select(4, 20);
            const selected = plain.selectedText;
            Modifiers.ctrl = true;
            compare(plain.drawn, plain.ctrlMarkup);
            verify(plain.ctrlMarkup.indexOf("<u><font color=") >= 0, plain.ctrlMarkup);
            compare(plain.selectionStart, 4);
            compare(plain.selectionEnd, 20);
            compare(plain.selectedText, selected);
            compare(copied(plain), before);
            plain.select(20, 4);
            Modifiers.ctrl = false;
            compare(plain.selectionStart, 4);
            compare(plain.selectionEnd, 20);
            compare(plain.cursorPosition, 4);
            compare(copied(plain), before);
        }

        function test_hidden_text_is_not_marked() {
            hidden.content = "see https://e.org/h";
            Modifiers.ctrl = true;
            verify(hidden.ctrlMarkup !== "");
            compare(hidden.drawn, hidden.restMarkup);
            hidden.content = "";
        }

        function test_text_without_an_address_never_changes() {
            plain.content = "no address <here>";
            compare(plain.textFormat, TextEdit.PlainText);
            compare(plain.text, "no address <here>");
            Modifiers.ctrl = true;
            compare(plain.text, "no address <here>");
            compare(plain.ctrlMarkup, "");
        }

        function test_the_address_at_a_point() {
            const text = "see https://e.org/a. now";
            plain.content = text;
            const start = text.indexOf("https");
            const p = middle(plain, start + 3);
            compare(plain.addressAt(p.x, p.y), "https://e.org/a");
            const q = middle(plain, start + 14);
            compare(plain.addressAt(q.x, q.y), "https://e.org/a");
            // The full stop after it, a word before it, past the line's end.
            const dot = middle(plain, start + 15);
            compare(plain.addressAt(dot.x, dot.y), "");
            const word = middle(plain, 1);
            compare(plain.addressAt(word.x, word.y), "");
            compare(plain.addressAt(plain.width - 2, p.y), "");
            // Only with Ctrl does hovering count.
            compare(plain.hoveredAddress, "");
        }

        function test_a_wrapped_address() {
            const url = "https://ci.example.org/builds/2026/strata/run/88413/log";
            narrow.content = "log: " + url + " end";
            const first = middle(narrow, 6);
            const last = middle(narrow, 5 + url.length - 2);
            verify(last.y > first.y, "the address does not wrap");
            compare(narrow.addressAt(first.x, first.y), url);
            compare(narrow.addressAt(last.x, last.y), url);
        }

        function test_markup_links_and_addresses() {
            rich.content = "a link <a href=\"https://e.org/l\">https://e.org/l</a> and <b>https://e.org/t</b>.";
            compare(rich.textFormat, TextEdit.RichText);
            const shown = rich.getText(0, rich.length);
            compare(shown, "a link https://e.org/l and https://e.org/t.");
            const l = middle(rich, shown.indexOf("e.org/l"));
            compare(rich.addressAt(l.x, l.y), "https://e.org/l");
            const t = middle(rich, shown.indexOf("e.org/t"));
            compare(rich.addressAt(t.x, t.y), "https://e.org/t");
            Modifiers.ctrl = true;
            compare(rich.getText(0, rich.length), shown);
            // The written-out one is marked; the link is as it was.
            compare(rich.drawn, rich.ctrlMarkup);
            verify(rich.ctrlMarkup.indexOf("<u><font color=\"" + Theme.accent + "\">https://e.org/t</font></u>") >= 0, rich.ctrlMarkup);
            verify(rich.ctrlMarkup.indexOf("<u><font color=\"" + Theme.accent + "\">https://e.org/l") < 0, rich.ctrlMarkup);
        }

        function test_text_running_on_from_a_link_is_not_an_address() {
            rich.content = "<a href=\"https://e.org\">https://e.org</a>/admin";
            const shown = rich.getText(0, rich.length);
            compare(shown, "https://e.org/admin");
            const link = middle(rich, 3);
            compare(rich.addressAt(link.x, link.y), "https://e.org");
            const after = middle(rich, shown.indexOf("admin"));
            compare(rich.addressAt(after.x, after.y), "");
            compare(rich.ctrlMarkup, "");
        }

        function test_a_carriage_return_stays_plain() {
            plain.content = "https://e.org\r\nx";
            compare(plain.textFormat, TextEdit.PlainText);
            compare(plain.ctrlMarkup, "");
        }

        function test_unsafe_markup_stays_text() {
            rich.content = "<img src=\"https://e.org/i.png\"> https://e.org/x";
            compare(rich.asMarkup, false);
            compare(rich.getText(0, rich.length), "<img src=\"https://e.org/i.png\"> https://e.org/x");
            Modifiers.ctrl = true;
            compare(rich.getText(0, rich.length), "<img src=\"https://e.org/i.png\"> https://e.org/x");
        }
    }
}
