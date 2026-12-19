// Notification history, from the `notifications` state part, grouped by app
// and project: one card per (app, project), newest group first, with its
// latest few entries and how many more it holds. Absent part or empty
// history: nothing is drawn. Entries that were unread when the overlay
// opened carry a cyan dot; `unreadIds` is captured by the overlay before it
// marks everything read, so the dots survive for as long as it stays open.
import QtQuick
import ".."

Column {
    id: root

    property var unreadIds: []

    // Bounded so the overlay never needs to scroll: the part carries the
    // newest 50, and `notifications.list` has the rest.
    readonly property int maxGroups: 5
    readonly property int perGroup: 3

    readonly property var history: StrataState.parts.notifications?.history ?? []

    // [{key, app, projectName, time, total, unread, items}], in the order of
    // each group's newest entry.
    readonly property var groups: {
        const out = [];
        const byKey = {};
        for (const n of history) {
            const key = JSON.stringify([n.app, n.project ?? null]);
            let g = byKey[key];
            if (!g) {
                g = {
                    key: key,
                    app: n.app ?? "",
                    projectName: n.projectName ?? n.project ?? null,
                    time: n.time,
                    total: 0,
                    unread: 0,
                    items: []
                };
                byKey[key] = g;
                out.push(g);
            }
            g.total++;
            if (unreadIds.indexOf(n.id) >= 0)
                g.unread++;
            if (g.items.length < perGroup)
                g.items.push(n);
        }
        return out.slice(0, maxGroups);
    }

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
    spacing: Theme.spaceS

    SectionTitle {
        text: "Notifications"
    }

    Repeater {
        model: root.groups

        Rectangle {
            id: group

            required property var modelData

            width: root.width
            implicitHeight: groupBody.implicitHeight + Theme.spaceM + Theme.spaceS
            radius: Theme.radiusRow
            color: Theme.surfaceHigh

            Column {
                id: groupBody

                anchors {
                    left: parent.left
                    right: parent.right
                    verticalCenter: parent.verticalCenter
                    leftMargin: Theme.spaceM
                    rightMargin: Theme.spaceM
                }
                spacing: Theme.spaceS

                // App · project, then the new count and the newest entry's age.
                Item {
                    width: parent.width
                    height: heading.implicitHeight

                    Text {
                        id: heading

                        textFormat: Text.PlainText
                        width: parent.width - meta.implicitWidth - Theme.spaceS
                        color: Theme.foreground
                        font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
                        elide: Text.ElideRight
                        text: group.modelData.app + (group.modelData.projectName ? " · " + group.modelData.projectName : "")
                    }
                    Text {
                        id: meta

                        textFormat: Text.PlainText
                        anchors.right: parent.right
                        color: group.modelData.unread > 0 ? Theme.notify : Theme.text3
                        font: Theme.hint
                        text: (group.modelData.unread > 0 ? group.modelData.unread + " new · " : "") + root.ago(group.modelData.time)
                    }
                }

                Repeater {
                    model: group.modelData.items

                    Item {
                        id: entry

                        required property var modelData

                        width: groupBody.width
                        implicitHeight: lines.implicitHeight

                        Rectangle {
                            visible: root.unreadIds.indexOf(entry.modelData.id) >= 0
                            y: Theme.spaceXs
                            width: Theme.dotSize
                            height: width
                            radius: Theme.radiusPill
                            color: Theme.notify
                        }

                        Column {
                            id: lines

                            anchors {
                                left: parent.left
                                right: parent.right
                                leftMargin: Theme.spaceM
                            }
                            spacing: 0

                            Text {
                                textFormat: Text.PlainText
                                width: parent.width
                                color: entry.modelData.urgency === "critical" ? Theme.error : Theme.foreground
                                font: Theme.body
                                elide: Text.ElideRight
                                text: entry.modelData.summary ?? ""
                            }
                            Text {
                                textFormat: Text.PlainText
                                visible: !!entry.modelData.body
                                width: parent.width
                                color: Theme.text2
                                font: Theme.body
                                elide: Text.ElideRight
                                maximumLineCount: 1
                                text: entry.modelData.body ?? ""
                            }
                        }
                    }
                }

                Text {
                    textFormat: Text.PlainText
                    visible: group.modelData.total > group.modelData.items.length
                    leftPadding: Theme.spaceM
                    color: Theme.text3
                    font: Theme.hint
                    text: "+" + (group.modelData.total - group.modelData.items.length) + " more"
                }
            }
        }
    }
}
