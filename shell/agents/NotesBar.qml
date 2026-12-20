// The unsent design notes of the selected session (#130), above the reply
// box, which joins it (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/design-mode.png):
//
//   ◧ 2 notes on settings.html                    clear all · Ctrl+Backspace
//   (1) button.primary "Save changes"  Should be secondary until…          ×
//   (2) "how we reach you when a deploy fails"  Too wordy. Just…            ×
//
// Each row: the note's number (as the design window's pins and the
// <design-notes> block count them: the unsent notes, oldest first), what it
// is pinned to (an element's selector and its text, or the quoted text), and
// the note. × removes one (design.note.remove), "clear all" every one
// (design.note.clear); the window makes the calls.
//
// Everything here but the numbers comes from the page or the user, through
// strata-core: plain text only, one line each, never markup.
import QtQuick
import ".."

Rectangle {
    id: bar

    // The design's unsent notes (the `designs` part's `notes`).
    property var notes: []
    // The design's file, relative to the worktree.
    property string path: ""
    // Ctrl+Backspace would clear them now (the reply box is empty).
    property bool clearKey: false

    // × on a note: its id.
    signal remove(int id)
    signal clear

    // Rows shown before the list scrolls.
    readonly property int maxRows: 4
    readonly property real lineHeight: Theme.rowHeight * 0.7

    function fileName(p) {
        const parts = (p ?? "").split("/").filter(s => s);
        return parts.length > 0 ? parts[parts.length - 1] : "";
    }

    // What a note is pinned to: [lead, rest] (the selector, then the
    // element's text quoted; or the quoted text).
    function anchor(n) {
        if (n.kind === "text")
            return ["", "“" + (n.quote ?? "") + "”"];
        return [n.selector ?? n.tag ?? "", n.excerpt ? "“" + n.excerpt + "”" : ""];
    }

    // One line of a note: its first line.
    function firstLine(s) {
        const text = s ?? "";
        const at = text.indexOf("\n");
        return at < 0 ? text : text.slice(0, at) + " …";
    }

    implicitHeight: column.implicitHeight + 2 * Theme.spaceS
    radius: Theme.radiusRow
    // Square below, where the reply box joins it.
    bottomLeftRadius: 0
    bottomRightRadius: 0
    color: Qt.alpha(Theme.attention, 0.06)
    border.width: Theme.hairline
    border.color: Qt.alpha(Theme.attention, 0.45)

    Column {
        id: column

        x: Theme.spaceM
        y: Theme.spaceS
        width: parent.width - 2 * x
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
                text: "◧ " + bar.notes.length + (bar.notes.length === 1 ? " note on " : " notes on ") + bar.fileName(bar.path)
                color: Theme.attention
                font: Theme.hint
            }

            Text {
                id: clearText

                anchors.right: parent.right
                textFormat: Text.PlainText
                text: "clear all" + (bar.clearKey ? " · Ctrl+Backspace" : "")
                color: clearArea.containsMouse ? Theme.foreground : Theme.text3
                font: Theme.hint

                MouseArea {
                    id: clearArea

                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: bar.clear()
                }
            }
        }

        ListView {
            id: list

            width: parent.width
            height: Math.min(count, bar.maxRows) * bar.lineHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            interactive: count > bar.maxRows
            model: bar.notes

            delegate: Item {
                id: row

                required property var modelData
                required property int index
                readonly property var pinned: bar.anchor(modelData)

                width: list.width
                height: bar.lineHeight

                // The number, as the design window's pin shows it.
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
                    width: visible ? Math.min(implicitWidth, row.width * 0.3) : 0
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
                    width: visible ? Math.min(implicitWidth, row.width * 0.35) : 0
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
                    text: bar.firstLine(row.modelData.note)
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
                        onClicked: bar.remove(row.modelData.id)
                    }
                }
            }
        }
    }
}
