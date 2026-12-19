// Notification history, from the `notifications` state part. Absent part or
// empty history: nothing is drawn. Entries that were unread when the overlay
// opened carry a cyan dot; `unreadIds` is captured by the overlay before it
// marks everything read, so the dots survive for as long as it stays open.
import QtQuick
import ".."

Column {
    id: root

    property var unreadIds: []

    readonly property var history: (StrataState.parts.notifications?.history ?? []).slice(0, 8)

    function ago(ms) {
        const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
        if (s < 60)
            return "now";
        if (s < 3600)
            return Math.floor(s / 60) + "m";
        if (s < 86400)
            return Math.floor(s / 3600) + "h";
        return Math.floor(s / 86400) + "d";
    }

    visible: history.length > 0
    spacing: 8 * Theme.scale

    SectionTitle {
        text: "Notifications"
    }

    Repeater {
        model: root.history

        Rectangle {
            required property var modelData

            width: root.width
            implicitHeight: body.implicitHeight + 20 * Theme.scale
            radius: 8 * Theme.scale
            color: Theme.surfaceHigh

            Rectangle {
                visible: root.unreadIds.indexOf(modelData.id) >= 0
                x: 6 * Theme.scale
                y: 12 * Theme.scale
                width: 6 * Theme.scale
                height: width
                radius: width / 2
                color: Theme.notify
            }

            Column {
                id: body

                anchors {
                    left: parent.left
                    right: parent.right
                    verticalCenter: parent.verticalCenter
                    leftMargin: 18 * Theme.scale
                    rightMargin: 12 * Theme.scale
                }
                spacing: 2 * Theme.scale

                Text {
                    textFormat: Text.PlainText
                    width: parent.width
                    color: Theme.subtle
                    font.pixelSize: 11 * Theme.scale
                    elide: Text.ElideRight
                    text: modelData.app + (modelData.project ? " · " + (modelData.projectName ?? modelData.project) : "") + " · " + root.ago(modelData.time)
                }
                Text {
                    textFormat: Text.PlainText
                    width: parent.width
                    color: modelData.urgency === "critical" ? Theme.error : Theme.foreground
                    font.pixelSize: 14 * Theme.scale
                    elide: Text.ElideRight
                    text: modelData.summary
                }
                Text {
                    textFormat: Text.PlainText
                    visible: !!modelData.body
                    width: parent.width
                    color: Theme.subtle
                    font.pixelSize: 12 * Theme.scale
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    text: modelData.body ?? ""
                }
            }
        }
    }
}
