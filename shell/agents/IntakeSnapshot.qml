// The project tab while its conversation is blank (#149,
// https://github.com/calebstewart/strata/blob/da4d7f5/docs/mockups/intake/project-tab.png): what the orchestrator is given, in
// two columns, a one-line hint, and the project's default mode (#175).
//
//   IN FLIGHT 3                               PARKED IDEAS 2
//   ◜ Toast deny test     working · +84 -12   ● Per-project spend caps     9d
//     Check the toast's Deny path reaches…      Warn, then pause hosted…
//                                               [Resume] [Drop]
//   ──────────────────────────────────────────────────────────────────────
//        Describe something you want to work on, or ask about the project…
//        New sessions in strata start in Auto, the project's default · change
//
// Under the columns, a slot for the project's open GitHub issues
// (IssueList, which the window puts there as this item's child), with a
// hairline above it while `issuesShown`.
//
// The last line is the default for sessions started in the project (from
// here by Start, or from + new), not for this conversation; its link opens
// the window's project-default menu (`defaultModeClicked`).
//
// The rows come from the `intake` part's snapshot (docs/protocol.md,
// "Project intake"), which is the same snapshot the orchestrator read. A
// session's dot, state and title follow the agents part while it is
// there, so a row is never staler than its tab. Parked ideas are #147's:
// the part's own `ideas` when it has them, else the snapshot's; Resume and
// Drop need an idea's `id`, and are left out without one.
//
// Everything here was written by agents or git: plain text only.
import QtQuick
import ".."

Item {
    id: root

    // The intake part's snapshot (null while it is being built).
    property var snapshot: null
    // Parked ideas: [{id, title, brief, touchedAt}].
    property var ideas: []
    // The agents part, for the sessions' live state.
    property var agents: []
    // The clock ages count from.
    property real now: Date.now()
    // The project's name, and its default mode as named ("": none, so
    // Claude Code's settings decide).
    property string projectName: ""
    property string defaultMode: ""
    // The issue list is in the slot under the columns.
    property bool issuesShown: false
    default property alias issueContent: issueSlot.data

    signal openSession(string agent)
    signal resumeIdea(var id)
    signal dropIdea(var id)
    signal defaultModeClicked(Item link)

    readonly property var sessions: snapshot ? snapshot.sessions ?? [] : []
    readonly property int sessionsTotal: snapshot ? snapshot.sessionsTotal ?? sessions.length : 0
    readonly property int ideasTotal: Math.max(ideas.length, snapshot ? snapshot.ideasTotal ?? 0 : 0)

    implicitHeight: columns.height + (issuesShown ? issueSlot.height + 2 * Theme.spaceL : 0) + hint.implicitHeight + Theme.spaceS + modeLine.implicitHeight + 4 * Theme.spaceL

    function live(agentId) {
        return agents.find(a => a.id === agentId) ?? null;
    }

    function firstLine(s) {
        return (s ?? "").split("\n")[0].trim();
    }

    // "working", "needs you", "done · review"...
    function stateWord(state, review) {
        return ({
                running: "working",
                needs_permission: "needs you",
                waiting_input: "needs you",
                done: review ? "done · review" : "done",
                failed: "failed",
                idle: "idle"
            })[state] ?? (state ?? "");
    }

    function stateColor(state) {
        return ({
                running: Theme.accent,
                needs_permission: Theme.attention,
                waiting_input: Theme.attention,
                done: Theme.ok,
                failed: Theme.error
            })[state] ?? Theme.text3;
    }

    // 3m, 5h, 9d.
    function age(ms) {
        if (typeof ms !== "number")
            return "";
        const s = Math.max(0, (now - ms) / 1000);
        if (s < 3600)
            return Math.max(1, Math.round(s / 60)) + "m";
        if (s < 86400)
            return Math.round(s / 3600) + "h";
        return Math.round(s / 86400) + "d";
    }

    Row {
        id: columns

        y: Theme.spaceL
        width: parent.width
        height: Math.max(flight.implicitHeight, parked.implicitHeight)

        // In flight.
        Column {
            id: flight

            width: parent.width * 0.58
            leftPadding: Theme.spaceL + Theme.spaceXs
            rightPadding: Theme.spaceL
            spacing: Theme.spaceM

            Text {
                textFormat: Text.PlainText
                text: "In flight  " + root.sessionsTotal
                color: Theme.text3
                font: Theme.eyebrow
            }

            Text {
                visible: root.sessions.length === 0
                width: flight.width - flight.leftPadding - flight.rightPadding
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.snapshot ? "No sessions yet." : "Reading the project…"
                color: Theme.text3
                font: Theme.label
            }

            Repeater {
                model: root.sessions

                Item {
                    id: session

                    required property var modelData
                    readonly property var agent: root.live(modelData.agent)
                    readonly property string state: agent ? agent.state : modelData.state
                    readonly property var diff: modelData.diff ?? null
                    readonly property string brief: root.firstLine(modelData.brief)

                    objectName: "session"
                    width: flight.width - flight.leftPadding - flight.rightPadding
                    height: sessionCol.implicitHeight

                    Rectangle {
                        anchors.fill: parent
                        anchors.margins: -Theme.spaceXs
                        radius: Theme.radiusRow
                        color: sessionArea.containsMouse && !!session.agent ? Qt.alpha(Theme.surfaceHigh, 0.5) : "transparent"
                    }

                    Column {
                        id: sessionCol

                        width: parent.width
                        spacing: Theme.spaceXs

                        Item {
                            width: parent.width
                            height: sessionTitle.implicitHeight

                            Item {
                                id: sessionDot

                                anchors.verticalCenter: parent.verticalCenter
                                width: sessionSpin.implicitWidth
                                height: sessionSpin.implicitHeight

                                Spinner {
                                    id: sessionSpin

                                    anchors.centerIn: parent
                                    visible: session.state === "running"
                                    running: visible
                                    color: root.stateColor(session.state)
                                }

                                Rectangle {
                                    visible: session.state !== "running"
                                    anchors.centerIn: parent
                                    width: Theme.dotSize
                                    height: Theme.dotSize
                                    radius: Theme.radiusPill
                                    color: root.stateColor(session.state)
                                }
                            }

                            Text {
                                id: sessionTitle

                                x: sessionDot.width + Theme.spaceM
                                width: parent.width - x - sessionState.width - Theme.spaceM
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                text: session.agent ? (session.agent.title || session.agent.name || session.modelData.title) : session.modelData.title
                                color: Theme.foreground
                                font: Theme.body
                            }

                            Row {
                                id: sessionState

                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: Theme.spaceXs

                                Text {
                                    textFormat: Text.PlainText
                                    text: root.stateWord(session.state, !!session.agent && session.agent.awaitingReview === true) + (session.diff ? " ·" : "")
                                    color: Theme.text3
                                    font: Theme.hint
                                }

                                Text {
                                    visible: !!session.diff
                                    textFormat: Text.PlainText
                                    text: session.diff ? "+" + (session.diff.insertions ?? 0) : ""
                                    color: Theme.ok
                                    font: Theme.hint
                                }

                                Text {
                                    visible: !!session.diff
                                    textFormat: Text.PlainText
                                    text: session.diff ? "-" + (session.diff.deletions ?? 0) : ""
                                    color: Theme.error
                                    font: Theme.hint
                                }
                            }
                        }

                        Text {
                            visible: session.brief !== ""
                            x: sessionTitle.x
                            width: parent.width - x
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: session.brief
                            color: Theme.text2
                            font: Theme.label
                        }
                    }

                    // A click switches to its tab (while it has one).
                    MouseArea {
                        id: sessionArea

                        anchors.fill: parent
                        hoverEnabled: true
                        enabled: !!session.agent
                        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onClicked: root.openSession(session.modelData.agent)
                    }
                }
            }

            Text {
                visible: root.sessionsTotal > root.sessions.length
                textFormat: Text.PlainText
                text: "and " + (root.sessionsTotal - root.sessions.length) + " more"
                color: Theme.text3
                font: Theme.hint
            }
        }

        Rectangle {
            width: Theme.hairline
            height: parent.height
            color: Theme.surfaceHigh
        }

        // Parked ideas.
        Column {
            id: parked

            width: parent.width - flight.width - Theme.hairline
            leftPadding: Theme.spaceL
            rightPadding: Theme.spaceL + Theme.spaceXs
            spacing: Theme.spaceM

            Text {
                textFormat: Text.PlainText
                text: "Parked ideas  " + root.ideasTotal
                color: Theme.text3
                font: Theme.eyebrow
            }

            Text {
                visible: root.ideas.length === 0
                width: parked.width - parked.leftPadding - parked.rightPadding
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "None. Park a conversation to come back to it later."
                color: Theme.text3
                font: Theme.label
            }

            Repeater {
                model: root.ideas

                Column {
                    id: idea

                    required property var modelData
                    readonly property bool actionable: modelData.id !== undefined && modelData.id !== null

                    objectName: "idea"
                    width: parked.width - parked.leftPadding - parked.rightPadding
                    spacing: Theme.spaceXs

                    Item {
                        width: parent.width
                        height: ideaTitle.implicitHeight

                        Rectangle {
                            id: ideaDot

                            anchors.verticalCenter: parent.verticalCenter
                            width: Theme.dotSize
                            height: Theme.dotSize
                            radius: Theme.radiusPill
                            color: Theme.warn
                        }

                        Text {
                            id: ideaTitle

                            x: ideaDot.width + Theme.spaceM
                            width: parent.width - x - ideaAge.width - Theme.spaceM
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: idea.modelData.title ?? ""
                            color: Theme.foreground
                            font: Theme.body
                        }

                        Text {
                            id: ideaAge

                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            textFormat: Text.PlainText
                            text: root.age(idea.modelData.touchedAt ?? idea.modelData.createdAt)
                            color: Theme.text3
                            font: Theme.hint
                        }
                    }

                    Text {
                        visible: text !== ""
                        x: ideaTitle.x
                        width: parent.width - x
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: root.firstLine(idea.modelData.brief)
                        color: Theme.text2
                        font: Theme.label
                    }

                    Row {
                        visible: idea.actionable
                        x: ideaTitle.x
                        spacing: Theme.spaceS

                        ChatButton {
                            objectName: "resume"
                            label: "Resume"
                            onClicked: root.resumeIdea(idea.modelData.id)
                        }

                        ChatButton {
                            objectName: "drop"
                            label: "Drop"
                            onClicked: root.dropIdea(idea.modelData.id)
                        }
                    }
                }
            }
        }
    }

    // The open issues: a hairline, then the slot.
    Rectangle {
        visible: root.issuesShown
        y: columns.y + columns.height + Theme.spaceL
        width: parent.width
        height: Theme.hairline
        color: Theme.surfaceHigh
    }

    Item {
        id: issueSlot

        visible: root.issuesShown
        y: columns.y + columns.height + 2 * Theme.spaceL
        width: parent.width
        height: childrenRect.height
    }

    Rectangle {
        anchors.bottom: hint.top
        anchors.bottomMargin: Theme.spaceL
        width: parent.width
        height: Theme.hairline
        color: Theme.surfaceHigh
    }

    Text {
        id: hint

        anchors.bottom: modeLine.top
        anchors.bottomMargin: Theme.spaceS
        x: Theme.spaceL + Theme.spaceXs
        width: parent.width - 2 * x
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        text: root.issuesShown ? "Describe something you want to work on, ask about the project, or pick an issue above. Nothing carries over from earlier conversations except what is listed above." : "Describe something you want to work on, or ask about the project. Nothing carries over from earlier conversations except what is listed above."
        color: Theme.text3
        font: Theme.label
    }

    // The project's default mode for new sessions, and where it is changed.
    // Never wider than the hint: the label elides first, so the link always
    // shows (a long project name, a narrow window).
    Row {
        id: modeLine

        objectName: "defaultModeLine"
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Theme.spaceL
        anchors.horizontalCenter: parent.horizontalCenter
        spacing: 0

        Text {
            objectName: "defaultMode"
            width: Math.max(0, Math.min(implicitWidth, hint.width - modeLink.implicitWidth))
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: {
                const where = "New sessions in " + (root.projectName || "this project");
                return root.defaultMode === "" ? where + " follow Claude Code's settings · " : where + " start in " + root.defaultMode + ", the project's default · ";
            }
            color: Theme.text3
            font: Theme.hint
        }

        Text {
            id: modeLink

            objectName: "defaultModeLink"
            textFormat: Text.PlainText
            text: root.defaultMode === "" ? "set a project default" : "change"
            color: modeArea.containsMouse ? Theme.foreground : Theme.text3
            font: Theme.hint

            MouseArea {
                id: modeArea

                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.defaultModeClicked(modeLink)
            }
        }
    }
}
