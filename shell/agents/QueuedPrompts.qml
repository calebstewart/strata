// Replies sent while the agent was mid-turn, waiting for it to take them:
// under the conversation, above the reply box, shaped like your prompts in
// it but hollow:
//
//                         queued  ×  ╭────────────────────────────╮
//                                    │ Also update the changelog… │
//                                    ╰────────────────────────────╯
//
// Each is one of the agent's queued prompts (`live.queued`) that it has not
// taken yet. Once it takes one (into its turn, or as a turn of its own) the
// row leaves, and the conversation shows it as any prompt a moment later.
// × withdraws one (agent.prompt.cancel; the window makes the call). One the
// session ended without taking comes back into the reply box
// (AgentWindow.restoreUnsent).
//
// The text is the user's own, through strata-core: plain text only, never
// markup, at most two lines here. What was attached to one (#235) is
// counted after it ("· 2 attachments"), never shown.
import QtQuick
import ".."

Column {
    id: root

    // What to show: `live.queued` entries not taken yet, oldest first.
    property var prompts: []

    // × on a prompt: its uuid.
    signal cancel(string uuid)

    // The newest this many show; a line counts the rest.
    readonly property int maxShown: 3
    readonly property var shown: prompts.slice(-maxShown)

    spacing: Theme.spaceXs

    Text {
        visible: root.prompts.length > root.maxShown
        anchors.right: parent.right
        textFormat: Text.PlainText
        text: "+" + (root.prompts.length - root.maxShown) + " more queued"
        color: Theme.text3
        font: Theme.hint
    }

    Repeater {
        model: root.shown

        delegate: Item {
            id: row

            required property var modelData

            width: root.width
            height: bubble.height

            Row {
                anchors.right: bubble.left
                anchors.rightMargin: Theme.spaceS
                anchors.verticalCenter: bubble.verticalCenter
                spacing: Theme.spaceS

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "queued"
                    color: Theme.text3
                    font: Theme.hint
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "×"
                    color: cancelArea.containsMouse ? Theme.foreground : Theme.text3
                    font: Theme.label

                    MouseArea {
                        id: cancelArea

                        anchors.fill: parent
                        anchors.margins: -Theme.spaceXs
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.cancel(row.modelData.uuid)
                    }
                }
            }

            Rectangle {
                id: bubble

                anchors.right: parent.right
                width: Math.min(label.implicitWidth, row.width * 0.8 - 2 * Theme.spaceM) + 2 * Theme.spaceM
                height: label.height + 2 * Theme.spaceS
                radius: Theme.radiusCard
                color: "transparent"
                border.width: Theme.hairline
                border.color: Theme.surfaceHigh

                Text {
                    id: label

                    x: Theme.spaceM
                    y: Theme.spaceS
                    width: Math.min(implicitWidth, row.width * 0.8 - 2 * Theme.spaceM)
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: {
                        const n = (row.modelData.attachments ?? []).length;
                        const said = (row.modelData.text ?? "") + (row.modelData.truncated ? " …" : "");
                        const counted = n === 0 ? "" : n === 1 ? "1 attachment" : n + " attachments";
                        return said === "" ? counted : counted === "" ? said : said + " · " + counted;
                    }
                    color: Theme.text2
                    font: Theme.body
                }
            }
        }
    }
}
