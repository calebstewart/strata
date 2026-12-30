// Closed sessions on the agent window's + new tab (#234): the project's
// hosted sessions that were closed (Ctrl+W) with their worktree kept, most
// recently closed first, from agent.closed.list. Each row: its title, when
// it was closed, its branch and what is left of it (unmerged commits,
// merged, uncommitted work, the worktree missing, or the transcript only),
// with Reopen and Discard….
//
// The keyboard stays in the reply box: while it is empty, Up and Down
// choose a row (`chosen`), Enter reopens it and Delete asks to discard it
// (AgentWindow and Composer wire those). Titles come from briefs, which
// agents wrote: plain text only.
import QtQuick
import ".."

Column {
    id: root

    // agent.closed.list's `sessions` and `total`.
    property var sessions: []
    property int total: 0
    // The row Up/Down chose, or -1.
    property int chosen: -1
    property real now: Date.now()

    signal reopen(var row)
    signal discard(var row)
    signal choose(int index)

    function age(ms) {
        if (typeof ms !== "number")
            return "";
        const s = Math.max(0, (now - ms) / 1000);
        if (s < 60)
            return "just now";
        if (s < 3600)
            return Math.round(s / 60) + "m ago";
        if (s < 86400)
            return Math.round(s / 3600) + "h ago";
        return Math.round(s / 86400) + "d ago";
    }

    // "2 unmerged commits · uncommitted changes", "merged", "transcript only".
    function leftText(row) {
        if (row.left === "transcriptOnly")
            return "transcript only";
        const out = [];
        if (row.left === "branch")
            out.push("worktree missing");
        const commits = row.commits ?? 0;
        const unmerged = row.unmerged ?? 0;
        if (typeof row.unmerged !== "number")
            out.push("commits not counted");
        else if (unmerged > 0)
            out.push(unmerged + (unmerged === 1 ? " unmerged commit" : " unmerged commits"));
        else if (commits > 0)
            out.push("merged");
        if (row.uncommitted)
            out.push("uncommitted changes");
        if (out.length === 0)
            out.push("no changes");
        return out.join(" · ");
    }

    function leftColor(row) {
        if (row.left === "transcriptOnly")
            return Theme.text3;
        if ((row.unmerged ?? 0) > 0 || row.uncommitted)
            return Theme.warn;
        return Theme.text2;
    }

    visible: sessions.length > 0
    spacing: Theme.spaceS

    Timer {
        interval: 60000
        running: root.visible
        repeat: true
        triggeredOnStart: true
        onTriggered: root.now = Date.now()
    }

    Text {
        textFormat: Text.PlainText
        text: "Closed sessions  " + root.total
        color: Theme.text3
        font: Theme.eyebrow
    }

    Repeater {
        model: root.sessions

        Rectangle {
            id: row

            required property var modelData
            required property int index
            readonly property bool chosen: index === root.chosen

            objectName: "closedSession"
            width: root.width
            height: rowColumn.implicitHeight + 2 * Theme.spaceS
            radius: Theme.radiusRow
            color: chosen || hover.containsMouse ? Theme.surfaceHigh : "transparent"

            MouseArea {
                id: hover

                anchors.fill: parent
                hoverEnabled: true
                onClicked: root.choose(row.index)
                onDoubleClicked: root.reopen(row.modelData)
            }

            Column {
                id: rowColumn

                x: Theme.spaceS
                y: Theme.spaceS
                width: parent.width - 2 * Theme.spaceS
                spacing: Theme.spaceXs

                Item {
                    width: parent.width
                    height: title.implicitHeight

                    Rectangle {
                        id: dot

                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.dotSize
                        height: Theme.dotSize
                        radius: Theme.radiusPill
                        color: "transparent"
                        border.width: Theme.hairline
                        border.color: Theme.text3
                    }

                    Text {
                        id: title

                        x: dot.width + Theme.spaceM
                        width: parent.width - x - closedAge.width - Theme.spaceM
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: row.modelData.title ?? ""
                        color: Theme.foreground
                        font: Theme.body
                    }

                    Text {
                        id: closedAge

                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        textFormat: Text.PlainText
                        text: typeof row.modelData.closedAt === "number" ? "closed " + root.age(row.modelData.closedAt) : "started " + root.age(row.modelData.createdAt)
                        color: Theme.text3
                        font: Theme.hint
                    }
                }

                Row {
                    x: title.x
                    width: parent.width - x
                    spacing: Theme.spaceS

                    Text {
                        id: branch

                        width: Math.min(implicitWidth, parent.width / 2)
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: row.modelData.branch ?? ""
                        color: Theme.text2
                        font: Theme.withFont(Theme.label, {
                            family: Theme.mono
                        })
                    }

                    Text {
                        width: parent.width - branch.width - parent.spacing
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: root.leftText(row.modelData)
                        color: root.leftColor(row.modelData)
                        font: Theme.label
                    }
                }

                Row {
                    x: title.x
                    spacing: Theme.spaceS

                    ChatButton {
                        objectName: "reopen"
                        label: row.chosen ? "Reopen  ⏎" : "Reopen"
                        onClicked: root.reopen(row.modelData)
                    }

                    ChatButton {
                        objectName: "discard"
                        label: row.chosen ? "Discard…  Del" : "Discard…"
                        onClicked: root.discard(row.modelData)
                    }
                }
            }
        }
    }

    Text {
        visible: root.total > root.sessions.length
        textFormat: Text.PlainText
        text: "… and " + (root.total - root.sessions.length) + " more: strata agent closed"
        color: Theme.text3
        font: Theme.hint
    }
}
