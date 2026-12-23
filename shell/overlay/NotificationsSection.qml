// The Notifications box (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/notifications/overlay.png): a summary
// of the history that opens the notification centre, which is where the
// notifications themselves are read, answered and cleared (#105).
//
//   NOTIFICATIONS  (☾ Focus · until 15:30)  open ›
//   9  from 4 apps · 3 unread
//   [bot] 2  [S] 3  [F] 2  [!] 1
//   Newest:  Dana  are we still on for tomorrow?
//
// One icon and count per app, and per project for agents' notifications
// (the agent mark; the `notifications` part's `apps`, one per centre
// group: those with a critical notification first, then by their newest),
// a critical one's count in red; as many as fit on one line. The heading
// says when focus mode is on for the focused project (FocusBadge, #335). A click on the
// box opens the drawer; a click on an icon opens it scrolled to that group.
//
// Text is plain text: the newest line uses the plain `body`, never markup.
import QtQuick
import ".."
import "../notifications"

Rectangle {
    id: root

    readonly property var notes: StrataState.parts.notifications ?? null
    readonly property int count: notes?.count ?? (notes?.history ?? []).length
    readonly property var apps: notes?.apps ?? []
    readonly property int unread: notes?.unread ?? 0
    readonly property var newest: (notes?.history ?? [])[0] ?? null
    readonly property real iconSize: Theme.spaceXl - Theme.spaceXs

    implicitHeight: content.y + content.implicitHeight + Theme.spaceS
    radius: Theme.radiusCard
    color: Qt.alpha(Theme.surfaceHigh, area.containsMouse ? 0.6 : 0.45)
    clip: true

    MouseArea {
        id: area

        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: NotificationCentre.show("")
    }

    Text {
        id: heading

        x: Theme.spaceM
        y: Theme.spaceM
        color: Theme.text3
        font: Theme.eyebrow
        text: "Notifications"
    }

    // "☾ Focus · until 15:30 +2", while focus mode is on for the focused
    // project (#335).
    FocusBadge {
        anchors.left: heading.right
        anchors.leftMargin: Theme.spaceS
        anchors.verticalCenter: heading.verticalCenter
        maxWidth: openHint.x - x - Theme.spaceS
        notes: StrataState.connected ? root.notes : null
        project: StrataState.hyprland?.activeProject ?? null
    }

    Text {
        id: openHint

        anchors.right: parent.right
        anchors.rightMargin: Theme.spaceM
        anchors.baseline: heading.baseline
        textFormat: Text.PlainText
        color: Theme.accent
        font: Theme.hint
        text: "open ›"
    }

    Column {
        id: content

        anchors {
            top: heading.bottom
            topMargin: Theme.spaceXs
            left: parent.left
            right: parent.right
            leftMargin: Theme.spaceM
            rightMargin: Theme.spaceM
        }
        spacing: Theme.spaceS

        Text {
            visible: root.count === 0
            height: Theme.spaceXl + Theme.spaceXs
            verticalAlignment: Text.AlignVCenter
            color: Theme.text3
            font: Theme.body
            text: "Nothing new"
        }

        // "9  from 4 apps · 3 unread"
        Row {
            visible: root.count > 0
            spacing: Theme.spaceM

            Text {
                id: big

                height: Theme.controlHeight
                fontSizeMode: Text.VerticalFit
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                color: Theme.foreground
                font: Theme.display
                text: root.count
            }

            Text {
                anchors.baseline: big.baseline
                textFormat: Text.PlainText
                color: Theme.text3
                font: Theme.body
                text: {
                    const apps = root.apps.length;
                    const parts = ["from " + apps + (apps === 1 ? " app" : " apps")];
                    if (root.unread > 0)
                        parts.push(root.unread + " unread");
                    return parts.join(" · ");
                }
            }
        }

        // One icon and count per app, as many as fit.
        Flow {
            visible: root.count > 0
            width: parent.width
            height: root.iconSize
            clip: true
            spacing: Theme.spaceM

            Repeater {
                model: root.apps

                Item {
                    id: app

                    required property var modelData
                    readonly property bool agent: modelData.source === "agent"

                    width: appRow.implicitWidth
                    height: appRow.implicitHeight

                    // Opens the drawer at this app.
                    MouseArea {
                        anchors.fill: parent
                        cursorShape: Qt.PointingHandCursor
                        onClicked: NotificationCentre.show(app.modelData.group ?? ("app:" + app.modelData.app))
                    }

                    Row {
                        id: appRow

                        spacing: Theme.spaceXs

                        ToastIcon {
                            width: root.iconSize
                            height: width
                            radius: Theme.radiusChip
                            toast: ({
                                    app: app.modelData.app,
                                    source: app.modelData.source,
                                    appIcon: app.modelData.appIcon,
                                    desktopEntry: app.modelData.desktopEntry
                                })
                            tint: app.modelData.critical ? Theme.error : (app.agent ? Theme.attention : Theme.text2)
                            glyph: app.modelData.critical ? "!" : ""
                            tinted: app.modelData.critical || app.agent
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            textFormat: Text.PlainText
                            color: app.modelData.critical ? Theme.error : Theme.text2
                            font: Theme.hint
                            text: app.modelData.count
                        }
                    }
                }
            }
        }

        // "Newest:  Dana  are we still on for tomorrow?" (the app and the
        // summary for a notification with no body).
        Item {
            readonly property var n: root.newest
            readonly property bool hasBody: !!n?.body

            visible: n !== null
            width: parent.width
            height: newestLead.implicitHeight

            Text {
                id: newestLabel

                textFormat: Text.PlainText
                color: Theme.text3
                font: Theme.body
                text: "Newest:"
            }

            Text {
                id: newestLead

                anchors.left: newestLabel.right
                anchors.leftMargin: Theme.spaceS
                width: Math.min(implicitWidth, (parent.width - x) / 2)
                textFormat: Text.PlainText
                elide: Text.ElideRight
                maximumLineCount: 1
                color: Theme.foreground
                font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
                text: parent.hasBody ? (parent.n?.summary ?? "") : (parent.n?.app ?? "")
            }

            Text {
                anchors.left: newestLead.right
                anchors.leftMargin: Theme.spaceS
                anchors.right: parent.right
                textFormat: Text.PlainText
                elide: Text.ElideRight
                maximumLineCount: 1
                color: Theme.text2
                font: Theme.body
                // One line: a multi-line body would otherwise stop at its
                // first line break with no ellipsis.
                text: String(parent.hasBody ? parent.n.body : (parent.n?.summary ?? "")).replace(/\s+/g, " ")
            }
        }
    }
}
