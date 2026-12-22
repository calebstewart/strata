// The review notes a prompt carried (#239), under its text in the prompt's
// bubble: strata-core reads them back from the prompt's <review-notes>
// block (the `prompt` item's `reviewNotes`), so they show as cards, live
// and after a restart, instead of the block.
//
//   ◧ 2 review notes on strata/fix-lock
//   ┃ 1  shell/lock/LockScreen.qml · line 42
//   ┃ + onUnlocked: fade.start()
//   ┃ Fade out before unlocking, not after
//
// Each card: the note's number, file and lines in a quieter line, the
// first few of its lines as the diff showed them (+ added, − removed),
// then the note in the user's words. The file and lines come from the
// agent's diff, the note from the user: plain text only, never markup.
import QtQuick
import ".."

Column {
    id: root

    // The prompt's `reviewNotes`: {branch, base, notes: [{path, location,
    // lines: [{kind, text}], more, note}]}.
    property var sent: null
    // Lines shown on a card; the rest are counted.
    property int shownLines: 3

    signal escaped

    readonly property var notes: sent?.notes ?? []

    function sign(kind) {
        return kind === "added" ? "+" : kind === "removed" ? "−" : " ";
    }

    spacing: Theme.spaceXs

    Text {
        objectName: "reviewHead"
        width: root.width
        elide: Text.ElideRight
        maximumLineCount: 1
        textFormat: Text.PlainText
        text: "◧ " + root.notes.length + (root.notes.length === 1 ? " review note" : " review notes") + (root.sent?.branch ? " on " + root.sent.branch : "")
        color: Theme.attention
        font: Theme.hint
    }

    Repeater {
        model: root.notes

        delegate: Rectangle {
            id: card

            required property var modelData
            required property int index

            readonly property var lines: modelData.lines ?? []
            readonly property int hidden: Math.max(0, lines.length - root.shownLines) + (modelData.more ?? 0)

            objectName: "sentReviewNote"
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
                    objectName: "reviewAnchor"
                    width: parent.width
                    elide: Text.ElideMiddle
                    maximumLineCount: 1
                    textFormat: Text.PlainText
                    text: (card.index + 1) + "  " + (card.modelData.path ?? "") + " · " + (card.modelData.location ?? "")
                    color: Theme.text3
                    font: Theme.hint
                }

                Rectangle {
                    width: parent.width
                    height: code.implicitHeight + Theme.spaceXs
                    radius: Theme.radiusChip
                    color: Qt.alpha(Theme.surfaceHigh, 0.6)

                    Column {
                        id: code

                        x: Theme.spaceS
                        y: Theme.spaceXs / 2
                        width: parent.width - 2 * x

                        Repeater {
                            model: card.lines.slice(0, root.shownLines)

                            delegate: Text {
                                required property var modelData

                                objectName: "reviewLine"
                                width: code.width
                                elide: Text.ElideRight
                                maximumLineCount: 1
                                textFormat: Text.PlainText
                                text: root.sign(modelData.kind) + " " + String(modelData.text ?? "").replace(/\t/g, "    ")
                                color: modelData.kind === "added" ? Theme.ok : modelData.kind === "removed" ? Theme.error : Theme.text2
                                font: Theme.withFont(Theme.hint, { family: Theme.mono })
                            }
                        }

                        Text {
                            visible: card.hidden > 0
                            textFormat: Text.PlainText
                            text: "+" + card.hidden + " more"
                            color: Theme.text3
                            font: Theme.hint
                        }
                    }
                }

                SelectableText {
                    objectName: "reviewNoteText"
                    width: parent.width
                    content: card.modelData.note ?? ""
                    onEscaped: root.escaped()
                }
            }
        }
    }
}
