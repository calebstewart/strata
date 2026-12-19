// The Notifications box: the history from the `notifications` state part,
// newest first, one line each: the summary in bold and the body after it (or
// the app and the summary, for a notification with no body), cut short.
//
// Left click opens it, as a click on its toast does: its default action
// while the sender still listens, otherwise its project. Right click or the
// close mark dismisses it and takes it out of the history
// (`notifications.remove`).
//
// Bodies are plain text: strata-core does not advertise markup yet, so a
// body is never rendered as StyledText or RichText.
//
// `unreadIds` is captured by the overlay when it opens; those entries carry
// a cyan dot for as long as it stays open.
import QtQuick
import ".."

Box {
    id: root

    property var unreadIds: []

    function open(n) {
        if ((n.actions ?? []).some(a => a.key === "default"))
            StrataState.call("notifications.invoke", { id: n.id, action: "default" }, err => {
                if (err)
                    console.warn("strata overlay: notifications.invoke failed:", err.message);
            });
        else if (n.project !== null && n.project !== undefined)
            StrataState.call("project.open", { project: String(n.project) });
    }

    function remove(n) {
        StrataState.call("notifications.remove", { id: n.id }, err => {
            if (err)
                console.warn("strata overlay: notifications.remove failed:", err.message);
        });
    }

    title: "Notifications"
    emptyText: "Nothing new"
    rows: StrataState.parts.notifications?.history ?? []

    delegate: Item {
        id: line

        required property var modelData
        readonly property bool hasBody: !!modelData.body

        width: root.listWidth
        height: root.rowHeight

        MouseArea {
            id: area

            anchors.fill: parent
            hoverEnabled: true
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            cursorShape: Qt.PointingHandCursor
            onClicked: mouse => {
                if (mouse.button === Qt.LeftButton)
                    root.open(line.modelData);
                else
                    root.remove(line.modelData);
            }
        }

        Rectangle {
            id: dot

            visible: root.unreadIds.indexOf(line.modelData.id) >= 0
            anchors.verticalCenter: parent.verticalCenter
            width: visible ? Theme.dotSize : 0
            height: Theme.dotSize
            radius: Theme.radiusPill
            color: Theme.notify
        }

        Text {
            id: lead

            anchors {
                left: dot.right
                leftMargin: dot.visible ? Theme.spaceS : 0
                verticalCenter: parent.verticalCenter
            }
            width: Math.min(implicitWidth, (close.x - x) / 2)
            textFormat: Text.PlainText
            elide: Text.ElideRight
            maximumLineCount: 1
            color: line.modelData.urgency === "critical" ? Theme.error : Theme.foreground
            font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
            text: line.hasBody ? (line.modelData.summary ?? "") : (line.modelData.app ?? "")
        }

        Text {
            anchors {
                left: lead.right
                leftMargin: Theme.spaceS
                right: close.left
                rightMargin: Theme.spaceS
                verticalCenter: parent.verticalCenter
            }
            textFormat: Text.PlainText
            elide: Text.ElideRight
            maximumLineCount: 1
            color: Theme.text2
            font: Theme.body
            // One line: a multi-line body would otherwise stop at its first
            // line break with no ellipsis.
            text: String(line.hasBody ? line.modelData.body : (line.modelData.summary ?? "")).replace(/\s+/g, " ")
        }

        // The close mark, on hover.
        Text {
            id: close

            anchors {
                right: parent.right
                verticalCenter: parent.verticalCenter
            }
            opacity: area.containsMouse || closeArea.containsMouse ? 1 : 0
            color: closeArea.containsMouse ? Theme.foreground : Theme.text3
            font: Theme.body
            text: "✕"

            MouseArea {
                id: closeArea

                anchors {
                    fill: parent
                    margins: -Theme.spaceXs
                }
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.remove(line.modelData)
            }
        }
    }
}
