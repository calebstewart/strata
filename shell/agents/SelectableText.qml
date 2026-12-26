// Text that can be selected with the mouse, within itself: a read-only
// TextEdit. Double-click selects a word and triple-click a paragraph (Qt's
// own); Ctrl+C copies the selection as plain text, and only that key (or a
// copy button) writes the clipboard.
//
// Clicking into it gives it the keyboard so Ctrl+C reaches it; Esc, or
// clicking anywhere else (the reply box, another message), takes the
// selection and the keyboard away. `escaped` tells the window to hand the
// keyboard back to the reply box. Selecting does not scroll or flick: the
// wheel still goes to the conversation.
//
// `rich` is for strata-core's markup subset only (Markdown.qml). Rich text
// can read HTML and load images, so it is never given anything but that
// subset: see `safe`.
//
// `runs` colours plain `content` by syntax: strata-core's spans for it
// ([[len, role], ...]). Only their lengths and role names are read; the
// text itself is escaped character by character in syntax.js, never passed
// through `safe`, and each character stays one character of what is drawn,
// so selecting and copying are as for plain text. Spans that do not fit the
// text are ignored and the text is drawn plain.
//
// Web addresses (#225): a link, or an http(s) address written out as text
// (links.js finds them in what is drawn), opens on Ctrl+click and only
// then: a plain click, a drag, a double- or triple-click only select. While
// Ctrl is held (Modifiers.ctrl) the addresses written out as text are
// underlined in the accent, links already are, and the pointer over either is
// a hand; otherwise it is an I-beam. For that, text with an address is
// always rich (plain text escaped as syntax.js does, one character for one),
// and keeps a second copy with the addresses marked (links.js `mark`, which
// only adds tags between characters); Ctrl swaps which one is drawn and
// keeps the selection, so the characters, the selection and what is copied
// never change. Text without an address never changes with Ctrl.
//
// `refs` are other ranges that act on Ctrl+click as addresses do (a sent
// prompt's session references): [{start, end, ...}] in `content`'s
// characters. Ctrl+click on one is `refActivated(ref)`; `hoveredRef` is the
// one under the pointer, with or without Ctrl. Drawing them is the
// caller's (`runs`).
import QtQuick
import ".."
import "syntax.js" as Syntax
import "links.js" as Links

TextEdit {
    id: edit

    property bool rich: false
    property color linkColor: Theme.accent
    // The text as it is drawn: markup when `rich`, plain text otherwise.
    property string content: ""
    // Syntax spans for plain `content`; null for none.
    property var runs: null
    // Ranges that act on Ctrl+click, and the one under the pointer.
    property var refs: []
    readonly property var hoveredRef: pointer.hovered && refs.length > 0 ? refAt(pointer.point.position.x, pointer.point.position.y) : null
    signal escaped
    signal refActivated(var ref)

    // Markup that is only strata-core's tags, without attributes: b, i, s,
    // code, br, Markdown.qml's `<font color="#...">` for code, and links as
    // `<a href="http(s)://...">` or mailto. Anything else (it should never
    // happen) is drawn as plain text, tags and all.
    function safe(markup) {
        const m = String(markup ?? "");
        return !/<(?!\/?(b|i|s|code)>|br>|font color="#[0-9a-fA-F]{6,8}">|\/font>|a href="(https?:\/\/|mailto:)[^"<>]*">|\/a>)/.test(m);
    }

    readonly property bool asMarkup: rich && safe(content)
    readonly property string runMarkup: !rich && runs ? Syntax.markup(content, runs, Theme) : ""
    // It may show a web address.
    readonly property bool hasAddress: Links.has(content)
    // The rich text drawn without Ctrl; "" to show `content` as plain text.
    readonly property string restMarkup: {
        if (runMarkup !== "")
            return runMarkup;
        if (asMarkup)
            return content.replace(/<a href=/g, "<a style=\"color:" + linkColor + "\" href=");
        // Not with a carriage return, which rich text would read otherwise
        // (strata-core removes them anyway).
        if (hasAddress && content.indexOf("\r") < 0)
            return "<span style=\"white-space:pre-wrap\">" + Syntax.escape(content) + "</span>";
        return "";
    }
    // The same with the addresses written out as text marked, for while
    // Ctrl is held; "" when there are none.
    readonly property string ctrlMarkup: hasAddress && restMarkup !== "" ? Links.mark(restMarkup, Theme.accent) : ""
    // Marked only while it can be seen (`visible` is false under a hidden
    // parent too: the conversations of the other tabs are kept) in the
    // window that has the keyboard, so Ctrl changes one window, the one
    // whose keys it is.
    property bool inActiveWindow: Window.active
    readonly property string drawn: Modifiers.ctrl && visible && inActiveWindow && ctrlMarkup !== "" ? ctrlMarkup : restMarkup !== "" ? restMarkup : content

    // The address under the pointer while Ctrl is held, or "".
    readonly property string hoveredAddress: Modifiers.ctrl && pointer.hovered ? addressAt(pointer.point.position.x, pointer.point.position.y) : ""

    readOnly: true
    selectByMouse: true
    activeFocusOnPress: true
    persistentSelection: false
    wrapMode: TextEdit.Wrap
    // Set by show(), with the text, never bound: changing it parses the text
    // already there again in the new format.
    textFormat: TextEdit.PlainText
    color: Theme.foreground
    selectionColor: Theme.accent
    selectedTextColor: Theme.background
    font: Theme.body

    // `addresses`: the addresses in the text as drawn ([{start, end, url}]),
    // found when first asked for after the text changes. Kept in an object
    // that does not notify, as it is filled in from a binding.
    readonly property var found: ({
            addresses: null
        })

    // The character at a point, or -1 when the point is on none (past the
    // end of a line, between lines).
    function charAt(x, y) {
        const p = positionAt(x, y);
        for (const c of [p, p - 1]) {
            if (c < 0 || c >= length)
                continue;
            const a = positionToRectangle(c);
            const b = positionToRectangle(c + 1);
            // The last character of a line: about half as wide as high.
            const right = b.y === a.y ? b.x : a.x + a.height / 2;
            if (y >= a.y && y < a.y + a.height && x >= Math.min(a.x, right) && x < Math.max(a.x, right))
                return c;
        }
        return -1;
    }

    // Whether character `c` is part of a link.
    function linked(c) {
        const a = positionToRectangle(c);
        const b = positionToRectangle(c + 1);
        return linkAt(b.y === a.y ? (a.x + b.x) / 2 : a.x + 1, a.y + a.height / 2) !== "";
    }

    // The web address at a point: a link's own, else one written out as
    // text (anywhere on it, on any of the lines it wraps over); "" for none.
    // As for marking, text that runs on from a link is not an address of its
    // own (`<https://e.org>/admin` opens only https://e.org, from the link).
    function addressAt(x, y) {
        const link = linkAt(x, y);
        if (link !== "")
            return link;
        if (!hasAddress)
            return "";
        const c = charAt(x, y);
        if (c < 0)
            return "";
        if (found.addresses === null)
            found.addresses = Links.find(getText(0, length)).filter(r => {
                for (let k = r.start; k < r.end; k++)
                    if (linked(k))
                        return false;
                return true;
            });
        return Links.at(found.addresses, c);
    }

    // The range of `refs` at a point, or null.
    function refAt(x, y) {
        const c = charAt(x, y);
        if (c < 0)
            return null;
        return refs.find(r => c >= r.start && c < r.end) ?? null;
    }

    // Opens an address in the browser. strata-core only links these, and
    // links.js only finds http and https; check again all the same.
    function open(address) {
        if (/^(https?:\/\/|mailto:)/i.test(address))
            Qt.openUrlExternally(address);
    }

    // Shows `drawn`. Into rich text, the text is emptied first, so nothing
    // meant as plain text is ever read as markup. When only Ctrl changed it,
    // the characters are the same, so the selection is put back as it was,
    // the same way round.
    property string shownRest: ""
    property string shownContent: ""
    function show() {
        const same = shownRest === restMarkup && shownContent === content;
        const start = selectionStart;
        const end = selectionEnd;
        const cursor = cursorPosition;
        const format = restMarkup !== "" ? TextEdit.RichText : TextEdit.PlainText;
        if (format !== textFormat) {
            text = "";
            textFormat = format;
        }
        text = drawn;
        shownRest = restMarkup;
        shownContent = content;
        found.addresses = null;
        if (same && start !== end && end <= length)
            select(cursor === start ? end : start, cursor);
    }
    onDrawnChanged: show()
    Component.onCompleted: show()

    // From each move: Ctrl may have been pressed while another window had
    // the keyboard.
    function noteModifiers(modifiers) {
        const ctrl = (modifiers & Qt.ControlModifier) !== 0;
        if (Modifiers.ctrl !== ctrl)
            Modifiers.ctrl = ctrl;
    }

    Keys.onEscapePressed: {
        deselect();
        edit.escaped();
    }

    HoverHandler {
        id: pointer

        cursorShape: edit.hoveredAddress !== "" || (Modifiers.ctrl && edit.hoveredRef !== null) ? Qt.PointingHandCursor : Qt.IBeamCursor
        onPointChanged: edit.noteModifiers(point.modifiers)
    }

    // Ctrl+click: alongside the TextEdit's own press (it still places the
    // cursor), and only a tap, not a drag; once for a double or triple one.
    TapHandler {
        acceptedButtons: Qt.LeftButton
        acceptedModifiers: Qt.ControlModifier
        gesturePolicy: TapHandler.DragThreshold
        onTapped: point => {
            if (tapCount !== 1)
                return;
            const address = edit.addressAt(point.position.x, point.position.y);
            if (address !== "") {
                edit.open(address);
                return;
            }
            const ref = edit.refAt(point.position.x, point.position.y);
            if (ref !== null)
                edit.refActivated(ref);
        }
    }
}
