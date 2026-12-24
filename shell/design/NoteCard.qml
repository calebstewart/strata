// A note being written or edited, at its anchor in the design (#129, as in
// https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/design-mode.png): the anchor line (the quote, or the
// element's selector and text), a text box, and Cancel and Save note.
// Ctrl+Enter saves, Esc cancels. A saved note's card also has Remove.
// A new note's card has "Attach crop" (#132): a screenshot of the anchor
// goes with the note; DesignView keeps the choice and takes the crop.
//
// Page text (the anchor line) is plain text, elided. The box takes the
// keyboard when the card opens: it opens only on the user's own click.
import QtQuick

Rectangle {
    id: card

    // The anchor, as DesignPage's `picked` gives it (or a saved note).
    property var anchor: null
    // The saved note's number, or 0 for a new one.
    property int number: 0
    property alias text: edit.text
    // Why the last save or removal failed ("" for none).
    property string error: ""
    property bool busy: false
    // Attach crop is ticked, and the anchor is in view to be cropped.
    property bool cropOn: false
    property bool cropAvailable: true

    readonly property int maxChars: 4096
    readonly property int length: Array.from(edit.text).length
    readonly property bool canSave: !busy && edit.text.trim() !== "" && length <= maxChars

    signal save(string text)
    signal cancel
    signal remove
    signal cropToggled(bool on)

    function focusText() {
        edit.forceActiveFocus();
        edit.cursorPosition = edit.length;
    }

    // The anchor line: “quote”, or the element's “text” and selector.
    function anchorLine(a) {
        if (!a)
            return "";
        const flat = s => String(s ?? "").replace(/\s+/g, " ").trim();
        if (a.kind === "text")
            return "“" + flat(a.quote) + "”";
        const excerpt = flat(a.excerpt);
        return (excerpt !== "" ? "“" + excerpt + "”  " : "") + flat(a.selector);
    }

    implicitWidth: Theme.toastWidth
    implicitHeight: column.implicitHeight + 2 * Theme.spaceM
    radius: Theme.radiusCard
    color: Theme.surface
    border.width: Theme.hairline
    border.color: Theme.attention

    // Clicks on the card stay on the card.
    MouseArea {
        anchors.fill: parent
        onPressed: card.focusText()
    }

    Column {
        id: column

        anchors.fill: parent
        anchors.margins: Theme.spaceM
        spacing: Theme.spaceS

        Text {
            width: parent.width
            elide: Text.ElideRight
            maximumLineCount: 1
            textFormat: Text.PlainText
            text: (card.number > 0 ? card.number + "  " : "") + card.anchorLine(card.anchor)
            color: Theme.text3
            font: Theme.hint
        }

        Rectangle {
            width: parent.width
            height: Math.min(Math.max(edit.contentHeight + 2 * Theme.spaceS, Theme.controlHeight * 1.5), Theme.rowHeight * 4)
            radius: Theme.radiusRow
            color: Theme.background
            border.width: Theme.hairline
            border.color: edit.activeFocus ? Theme.accent : Theme.surfaceHigh

            Flickable {
                id: scroll

                anchors.fill: parent
                anchors.margins: Theme.spaceS
                contentHeight: edit.contentHeight
                boundsBehavior: Flickable.StopAtBounds
                clip: true

                TextEdit {
                    id: edit

                    width: scroll.width
                    wrapMode: TextEdit.Wrap
                    textFormat: TextEdit.PlainText
                    color: Theme.foreground
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.background
                    selectByMouse: true
                    font: Theme.body

                    onCursorRectangleChanged: {
                        if (cursorRectangle.y < scroll.contentY)
                            scroll.contentY = cursorRectangle.y;
                        else if (cursorRectangle.y + cursorRectangle.height > scroll.contentY + scroll.height)
                            scroll.contentY = cursorRectangle.y + cursorRectangle.height - scroll.height;
                    }

                    Keys.onPressed: event => {
                        if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && (event.modifiers & Qt.ControlModifier)) {
                            event.accepted = true;
                            if (card.canSave)
                                card.save(edit.text.trim());
                        } else if (event.key === Qt.Key_Escape) {
                            event.accepted = true;
                            card.cancel();
                        }
                    }
                }

                Text {
                    visible: edit.text === ""
                    width: scroll.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: card.number > 0 ? "The note" : "What should change here?"
                    color: Theme.text3
                    font: Theme.body
                }
            }
        }

        Text {
            visible: card.error !== "" || card.length > card.maxChars
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: card.error !== "" ? card.error : "Too long: " + card.length + " of " + card.maxChars + " characters."
            color: Theme.error
            font: Theme.hint
        }

        // Attach crop: new notes only.
        Row {
            id: cropRow

            objectName: "attachCrop"
            visible: card.number === 0
            spacing: Theme.spaceXs

            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: Theme.iconSize * 0.75
                height: width
                radius: Theme.radiusChip
                color: card.cropOn ? Theme.accent : "transparent"
                border.width: Theme.hairline
                border.color: card.cropOn ? Theme.accent : Theme.text3
                opacity: card.cropAvailable ? 1 : 0.5

                Text {
                    anchors.centerIn: parent
                    visible: card.cropOn
                    textFormat: Text.PlainText
                    text: "✓"
                    color: Theme.background
                    font: Theme.hint
                }
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "Attach crop" + (card.cropOn && !card.cropAvailable ? " · scroll it into view to crop" : "")
                color: card.cropAvailable ? Theme.text2 : Theme.text3
                font: Theme.hint
            }

            TapHandler {
                enabled: !card.busy
                onTapped: card.cropToggled(!card.cropOn)
            }
        }

        Item {
            width: parent.width
            height: buttons.implicitHeight

            DesignButton {
                visible: card.number > 0
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                label: "Remove"
                available: !card.busy
                onClicked: card.remove()
            }

            Row {
                id: buttons

                anchors.right: parent.right
                spacing: Theme.spaceS

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "Ctrl+Enter"
                    color: Theme.text3
                    font: Theme.hint
                }

                DesignButton {
                    label: "Cancel"
                    onClicked: card.cancel()
                }

                DesignButton {
                    label: card.number > 0 ? "Save" : "Save note"
                    primary: true
                    available: card.canSave
                    onClicked: card.save(edit.text.trim())
                }
            }
        }
    }
}
