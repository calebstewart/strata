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
import QtQuick
import ".."

TextEdit {
    id: edit

    property bool rich: false
    property color linkColor: Theme.accent
    // The text as it is shown: markup when `rich`, plain text otherwise.
    property string content: ""
    signal escaped

    // Markup that is only strata-core's tags, without attributes: b, i, s,
    // code, br, Markdown.qml's `<font color="#...">` for code, and links as
    // `<a href="http(s)://...">` or mailto. Anything else (it should never
    // happen) is shown as plain text, tags and all.
    function safe(markup) {
        const m = String(markup ?? "");
        return !/<(?!\/?(b|i|s|code)>|br>|font color="#[0-9a-fA-F]{6,8}">|\/font>|a href="(https?:\/\/|mailto:)[^"<>]*">|\/a>)/.test(m);
    }

    readonly property bool asMarkup: rich && safe(content)

    readOnly: true
    selectByMouse: true
    activeFocusOnPress: true
    persistentSelection: false
    wrapMode: TextEdit.Wrap
    textFormat: asMarkup ? TextEdit.RichText : TextEdit.PlainText
    text: asMarkup ? content.replace(/<a href=/g, "<a style=\"color:" + linkColor + "\" href=") : content
    color: Theme.foreground
    selectionColor: Theme.accent
    selectedTextColor: Theme.background
    font: Theme.body

    Keys.onEscapePressed: {
        deselect();
        edit.escaped();
    }

    HoverHandler {
        cursorShape: edit.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.IBeamCursor
    }
}
