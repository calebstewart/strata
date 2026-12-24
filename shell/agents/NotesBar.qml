// The unsent notes of the selected session, above the reply box, which
// joins it (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/design-mode.png): its design's notes
// (#130), then the notes pinned to lines of its diff in Changes (#239),
// each group under its own header.
//
//   ◧ 2 notes on settings.html                    clear all · Ctrl+Backspace
//   (1) button.primary "Save changes"  Should be secondary until…          ×
//   (2) "how we reach you when a deploy fails"  Too wordy. Just…            ×
//   ◧ 1 review note on strata/fix-lock                                  clear
//   (1) Fade.qml:19–20  "visible: opacity > 0"  Hide it once faded…       ×
//
// Each row: the note's number (as the design window's pins and the
// <design-notes> block count them, or the Changes view's cards and the
// <review-notes> block: the unsent notes, oldest first), what it is pinned
// to (an element's selector and its text, the quoted text, or a file's
// line and its text), and the note. An answer to a question in the design
// (#132) shows as `? <question>` and what was picked. × removes one (design.note.remove,
// review.note.remove), "clear" a group (design.note.clear,
// review.note.clear); the window makes the calls.
//
// Everything here but the numbers comes from the page, the diff or the
// user, through strata-core: plain text only, one line each, never markup.
import QtQuick
import ".."

Rectangle {
    id: bar

    // The design's unsent notes (the `designs` part's `notes`).
    property var notes: []
    // The design's file, relative to the worktree.
    property string path: ""
    // The session's unsent review notes (the `reviewNotes` part), and its
    // branch.
    property var reviewNotes: []
    property string branch: ""
    // Ctrl+Backspace would clear them now (the reply box is empty).
    property bool clearKey: false

    // × on a note: its id.
    signal remove(int id)
    signal removeReview(int id)
    // "clear" on a group.
    signal clear
    signal clearReview

    // Rows shown before a group's list scrolls.
    readonly property int maxRows: 4
    readonly property real lineHeight: Theme.rowHeight * 0.7
    readonly property bool both: notes.length > 0 && reviewNotes.length > 0

    function fileName(p) {
        const parts = (p ?? "").split("/").filter(s => s);
        return parts.length > 0 ? parts[parts.length - 1] : "";
    }

    // What a design note is pinned to: [lead, rest] (the selector, then
    // the element's text quoted; or the quoted text).
    function anchor(n) {
        if (n.kind === "answer")
            return ["?", n.label || n.question || ""];
        if (n.kind === "text")
            return ["", "“" + (n.quote ?? "") + "”"];
        return [n.selector ?? n.tag ?? "", n.excerpt ? "“" + n.excerpt + "”" : ""];
    }

    // What a review note is pinned to: [file:line, its first line quoted].
    function reviewAnchor(n) {
        const span = r => r[0] === r[1] ? String(r[0]) : r[0] + "–" + r[1];
        const where = n.new ? span(n.new) : n.removed ? "−" + span(n.removed) : "";
        const first = (n.lines ?? []).length > 0 ? n.lines[0].text.trim() : "";
        return [fileName(n.path) + (where ? ":" + where : ""), first ? "“" + first + "”" : ""];
    }

    // One line of a note: its first line.
    function firstLine(s) {
        const text = s ?? "";
        const at = text.indexOf("\n");
        return at < 0 ? text : text.slice(0, at) + " …";
    }

    function plural(n, one, many) {
        return n + " " + (n === 1 ? one : many);
    }

    implicitHeight: column.implicitHeight + 2 * Theme.spaceS
    radius: Theme.radiusRow
    // Square below, where the reply box joins it.
    bottomLeftRadius: 0
    bottomRightRadius: 0
    color: Qt.alpha(Theme.attention, 0.06)
    border.width: Theme.hairline
    border.color: Qt.alpha(Theme.attention, 0.45)

    // One group: its header (with "clear") and its rows.
    component Group: Column {
        id: group

        property var model: []
        property string title: ""
        // The first group's "clear" names Ctrl+Backspace.
        property bool first: false
        property var anchorOf: n => ["", ""]

        signal removed(int id)
        signal cleared

        visible: model.length > 0
        spacing: Theme.spaceXs

        Item {
            width: parent.width
            height: head.implicitHeight

            Text {
                id: head

                anchors.left: parent.left
                anchors.right: clearText.left
                anchors.rightMargin: Theme.spaceM
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: group.title
                color: Theme.attention
                font: Theme.hint
            }

            Text {
                id: clearText

                anchors.right: parent.right
                textFormat: Text.PlainText
                text: (bar.both ? "clear" : "clear all") + (bar.clearKey && group.first ? (bar.both ? " · Ctrl+Backspace both" : " · Ctrl+Backspace") : "")
                color: clearArea.containsMouse ? Theme.foreground : Theme.text3
                font: Theme.hint

                MouseArea {
                    id: clearArea

                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: group.cleared()
                }
            }
        }

        ListView {
            id: list

            width: group.width
            height: Math.min(count, bar.maxRows) * bar.lineHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            interactive: count > bar.maxRows
            model: group.model

            delegate: Item {
                id: row

                required property var modelData
                required property int index
                readonly property var pinned: group.anchorOf(modelData)

                width: list.width
                height: bar.lineHeight

                // The number, as the design window's pin (or the Changes
                // view's card) shows it.
                Rectangle {
                    id: pin

                    anchors.verticalCenter: parent.verticalCenter
                    width: number.implicitHeight
                    height: width
                    radius: Theme.radiusPill
                    color: Theme.attention

                    Text {
                        id: number

                        anchors.centerIn: parent
                        textFormat: Text.PlainText
                        text: String(row.index + 1)
                        color: Theme.background
                        font: Theme.withFont(Theme.hint, { weight: Font.DemiBold })
                    }
                }

                Text {
                    id: lead

                    visible: text !== ""
                    anchors.left: pin.right
                    anchors.leftMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    width: text !== "" ? Math.min(implicitWidth, row.width * 0.3) : 0
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    textFormat: Text.PlainText
                    text: row.pinned[0]
                    color: Theme.foreground
                    font: Theme.withFont(Theme.hint, { family: Theme.mono })
                }

                Text {
                    id: quoted

                    visible: text !== ""
                    anchors.left: lead.visible ? lead.right : pin.right
                    anchors.leftMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    width: text !== "" ? Math.min(implicitWidth, row.width * 0.35) : 0
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    textFormat: Text.PlainText
                    text: row.pinned[1]
                    color: Theme.text2
                    font: Theme.hint
                }

                Text {
                    anchors.left: quoted.visible ? quoted.right : lead.visible ? lead.right : pin.right
                    anchors.leftMargin: Theme.spaceS
                    anchors.right: remove.left
                    anchors.rightMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    textFormat: Text.PlainText
                    text: row.modelData.kind === "answer" ? (row.modelData.values ?? []).join(", ") : bar.firstLine(row.modelData.note)
                    color: Theme.foreground
                    font: Theme.hint
                }

                Text {
                    id: remove

                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "×"
                    color: removeArea.containsMouse ? Theme.foreground : Theme.text3
                    font: Theme.label

                    MouseArea {
                        id: removeArea

                        anchors.fill: parent
                        anchors.margins: -Theme.spaceXs
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: group.removed(row.modelData.id)
                    }
                }
            }
        }
    }

    Column {
        id: column

        x: Theme.spaceM
        y: Theme.spaceS
        width: parent.width - 2 * x
        spacing: Theme.spaceS

        Group {
            objectName: "designNotes"
            width: column.width
            model: bar.notes
            first: true
            title: "◧ " + bar.plural(bar.notes.length, "note", "notes") + " on " + bar.fileName(bar.path)
            anchorOf: n => bar.anchor(n)
            onRemoved: id => bar.remove(id)
            onCleared: bar.clear()
        }

        Group {
            objectName: "reviewNotes"
            width: column.width
            model: bar.reviewNotes
            first: bar.notes.length === 0
            title: "◧ " + bar.plural(bar.reviewNotes.length, "review note", "review notes") + (bar.branch ? " on " + bar.branch : "")
            anchorOf: n => bar.reviewAnchor(n)
            onRemoved: id => bar.removeReview(id)
            onCleared: bar.clearReview()
        }
    }
}
