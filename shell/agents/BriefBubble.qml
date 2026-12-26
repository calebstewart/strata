// The first message of a session started from project intake (#149,
// https://github.com/calebstewart/strata/blob/da4d7f5/docs/mockups/intake/spawned.png): its brief, marked as such, on the right
// like any prompt. A long brief folds to its first line and "… N more
// lines"; a click unfolds it, and folds it again.
//
//   ▎brief · from project intake
//   ▎Goal: the notification drawer can group by project…
//   ▎… 3 more lines
//
// The brief is the user's edit of what the orchestrator proposed, sent as
// a prompt: drawn from the prompt's markdown `blocks` (Markdown.qml) once
// unfolded; folded, and without blocks (an older strata-core), its text
// as plain text, never markup. "N more lines" counts the text's lines.
import QtQuick
import ".."

Rectangle {
    id: bubble

    property string text
    // The prompt's blocks (strata-core's safe markdown); [] for plain text.
    property var blocks: []
    property bool truncated: false
    // Unfolded.
    property bool open: false
    // The widest it may be.
    property real maxWidth: Theme.paletteWidth

    // A click on "… N more lines" (or on an open brief's last line).
    signal toggle
    signal escaped

    readonly property var lines: text.split("\n")
    // Lines after the first that say something.
    readonly property int more: lines.slice(1).filter(l => l.trim() !== "").length
    readonly property bool folds: more > 0
    readonly property string shown: (open || !folds ? text : lines[0]) + (truncated && (open || !folds) ? " …" : "")

    // Drawn from its blocks once unfolded (or with one line only); folded,
    // its first line as plain text, as it reads in the source.
    readonly property bool rendered: blocks.length > 0 && (open || !folds)

    width: Math.min(Math.max(rendered ? markdown.naturalWidth : body.implicitWidth, label.implicitWidth), maxWidth - 2 * Theme.spaceM - bar.width) + 2 * Theme.spaceM + bar.width
    height: column.implicitHeight + 2 * Theme.spaceS
    radius: Theme.radiusCard
    color: Theme.surfaceHigh
    clip: true

    Rectangle {
        id: bar

        width: Theme.hairline * 3
        height: parent.height
        color: Theme.accent
    }

    Column {
        id: column

        x: bar.width + Theme.spaceM
        y: Theme.spaceS
        width: bubble.width - x - Theme.spaceM
        spacing: Theme.spaceXs

        Text {
            id: label

            textFormat: Text.PlainText
            text: "brief · from project intake"
            color: Theme.accent
            font: Theme.hint
        }

        SelectableText {
            id: body

            objectName: "briefText"
            visible: !bubble.rendered
            width: Math.min(implicitWidth, column.width)
            content: bubble.rendered ? "" : bubble.shown
            onEscaped: bubble.escaped()
        }

        Markdown {
            id: markdown

            objectName: "briefMarkdown"
            visible: bubble.rendered
            // As wide as the bubble may be, so the bubble can be as wide
            // as the brief needs.
            width: bubble.maxWidth - 2 * Theme.spaceM - bar.width
            blocks: bubble.rendered ? bubble.blocks : []
            onEscaped: bubble.escaped()
        }

        // The blocks have no " …" of their own.
        Text {
            objectName: "briefCut"
            visible: bubble.rendered && bubble.truncated
            textFormat: Text.PlainText
            text: "Cut short."
            color: Theme.text3
            font: Theme.hint
        }

        Text {
            objectName: "fold"
            visible: bubble.folds
            textFormat: Text.PlainText
            text: bubble.open ? "show less" : "… " + bubble.more + (bubble.more === 1 ? " more line" : " more lines")
            color: Theme.text3
            font: Theme.label

            MouseArea {
                anchors.fill: parent
                cursorShape: Qt.PointingHandCursor
                onClicked: bubble.toggle()
            }
        }
    }
}
