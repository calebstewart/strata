// The design notes a prompt carried (#159), under its text in the prompt's
// bubble: strata-core reads them back from the prompt's <design-notes>
// block (the `prompt` item's `designNotes`), so they show as cards, live and
// after a restart, instead of the block.
//
//   ◧ 2 notes on Settings · rev 2
//   ┃ 1  “Save changes”  #notif .actions > button
//   ┃ Should be secondary until something changes
//   ┃ 2  “how we reach you when a deploy fails”
//   ┃ Too wordy. Just “Choose how we notify you.”
//
// Each card is styled like the design window's note card (NoteCard.qml):
// what the note is pinned to in a quieter line (the quoted text, or the
// element's text and selector), then the note in the user's words.
// Everything but the numbers comes from the page or the user: plain text
// only, never markup.
import QtQuick
import ".."

Column {
    id: root

    // The prompt's `designNotes`: {design?, title?, file, rev, notes:
    // [{kind, target, excerpt?, note}]}. A block sent before designs were
    // tracked has no title: its file's name shows instead.
    property var sent: null

    signal escaped

    readonly property var notes: sent?.notes ?? []

    function fileName(p) {
        const parts = String(p ?? "").split("/").filter(s => s);
        return parts.length > 0 ? parts[parts.length - 1] : "";
    }

    // What a note is pinned to, on one line: “quote”, or the element's
    // “text” and selector.
    function anchorLine(n) {
        const flat = s => String(s ?? "").replace(/\s+/g, " ").trim();
        // An answer (#132): its question; the note is what was picked.
        if (n.kind === "answer")
            return "Answer · " + flat(n.target);
        if (n.kind === "text")
            return "“" + flat(n.target) + "”";
        const excerpt = flat(n.excerpt);
        return (excerpt !== "" ? "“" + excerpt + "”  " : "") + flat(n.target);
    }

    spacing: Theme.spaceXs

    Text {
        objectName: "notesHead"
        width: root.width
        elide: Text.ElideRight
        maximumLineCount: 1
        textFormat: Text.PlainText
        text: "◧ " + root.notes.length + (root.notes.length === 1 ? " note on " : " notes on ") + (root.sent?.title || root.fileName(root.sent?.file)) + (root.sent?.rev !== undefined ? " · rev " + root.sent.rev : "")
        color: Theme.attention
        font: Theme.hint
    }

    Repeater {
        model: root.notes

        delegate: Rectangle {
            id: card

            required property var modelData
            required property int index

            objectName: "sentNote"
            width: root.width
            height: column.implicitHeight + 2 * Theme.spaceS
            radius: Theme.radiusRow
            color: Theme.surface
            border.width: Theme.hairline
            border.color: Qt.alpha(Theme.attention, 0.45)

            Column {
                id: column

                x: Theme.spaceM
                y: Theme.spaceS
                width: card.width - 2 * Theme.spaceM
                spacing: Theme.spaceXs

                Text {
                    objectName: "noteAnchor"
                    width: parent.width
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    textFormat: Text.PlainText
                    text: (card.index + 1) + "  " + root.anchorLine(card.modelData)
                    color: Theme.text3
                    font: Theme.hint
                }

                SelectableText {
                    objectName: "noteText"
                    width: parent.width
                    content: card.modelData.note ?? ""
                    onEscaped: root.escaped()
                }
            }
        }
    }
}
