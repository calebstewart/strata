// A project's agent window (docs/mockups/phase3/agent-window.png): tabs for
// the project's hosted sessions, the selected one's conversation, and a
// reply box.
//
// A normal window (an xdg toplevel, not a layer surface), so Hyprland tiles
// it on the project's workspace like a terminal, and hides and shows it
// with the project. AgentWindows decides when it exists; closing it (the
// bind, or closing the window) never stops an agent.
//
// The keyboard: the reply box has it whenever the window has focus, as any
// text window would. Nothing here moves focus when a message arrives: only
// the user's own clicks and keys do (a tab, "Deny and say why…").
//
//   Enter          send the reply (a follow-up prompt, queued by the agent
//                  if it is mid-turn), answer its question, or start the
//                  new agent on the + new tab
//   Shift+Enter    a new line
//   Esc            interrupt the turn
//   Ctrl+Tab       next tab (Ctrl+Shift+Tab the previous one)
//
// Conversation | Changes in the header switches a session with a worktree to
// its diff review (DiffReview, docs/mockups/phase3/diff-review.png), which
// takes the keyboard until Esc brings the conversation back. The inbox's
// `d` opens the window there (AgentWindows.review).
import Quickshell
import QtQuick
import ".."

FloatingWindow {
    id: win

    // The project's id (AgentWindows.projects).
    required property var modelData
    readonly property int projectId: modelData
    readonly property var project: AgentWindows.project(projectId)

    // The project's sessions: its hosted agents, and those handed off to a
    // terminal (shown as such, read-only), oldest first.
    readonly property var sessions: (StrataState.parts.agents ?? []).filter(a => a.projectId === projectId && (a.hosted || typeof a.handedOffAt === "number"))

    // The selected tab: an agent's id, or "new". A selection whose agent has
    // not reached the agents part yet (just spawned) or has left it falls
    // back to the newest session.
    readonly property string selectedId: {
        const s = AgentWindows.selected[String(projectId)];
        if (s === "new")
            return "new";
        if (s && sessions.some(a => a.id === s))
            return s;
        return sessions.length > 0 ? sessions[sessions.length - 1].id : "new";
    }
    readonly property var agent: sessions.find(a => a.id === selectedId) ?? null
    readonly property bool handedOff: !!agent && !agent.hosted
    // The selected session's changes show instead of its conversation.
    readonly property bool reviewing: !!agent && !!agent.worktree && AgentWindows.reviewing[String(projectId)] === agent.id

    // What the selected agent waits on, by request id (as a string).
    readonly property var pending: {
        const out = {};
        for (const r of StrataState.parts.agentRequests ?? [])
            if (agent && r.agent === agent.id)
                out[String(r.id)] = r;
        return out;
    }
    // A question the reply box can answer: one that asks one thing.
    readonly property var question: {
        for (const id in pending) {
            const r = pending[id];
            if (r.kind === "question" && (r.questions ?? []).length === 1)
                return r;
        }
        return null;
    }
    readonly property bool busy: !!agent && ["running", "needs_permission", "waiting_input"].indexOf(agent.state) >= 0

    // Half-typed replies, per tab, so switching tabs never sends one to
    // the wrong agent.
    property var drafts: ({})
    property string draftFor: ""
    property string status: ""
    property bool sending: false

    onSelectedIdChanged: {
        if (draftFor !== "")
            drafts[draftFor] = reply.text;
        reply.text = drafts[selectedId] ?? "";
        draftFor = selectedId;
        status = "";
    }
    Component.onCompleted: {
        draftFor = selectedId;
        if (reviewing)
            review.forceActiveFocus();
    }

    // Only the user's own keys and clicks change this, so the keyboard
    // follows it.
    onReviewingChanged: reviewing ? review.forceActiveFocus() : reply.forceActiveFocus()

    function showChanges(on) {
        if (agent)
            AgentWindows.setReviewing(projectId, agent.id, on);
    }

    title: AgentWindows.title(projectId)
    color: Theme.background
    // Only a floating window uses these; tiled, Hyprland sizes it.
    implicitWidth: Theme.paletteWidth
    implicitHeight: Theme.paletteWidth * 0.75

    // The compositor closed it (the close-window bind): forget it, so the
    // bind opens a fresh one.
    onClosed: AgentWindows.close(projectId)

    function stateColor(a) {
        if (!a.hosted)
            return Theme.muted;
        switch (a.state) {
        case "needs_permission":
        case "waiting_input":
            return Theme.attention;
        case "running":
            return Theme.accent;
        case "done":
            return Theme.ok;
        case "failed":
            return Theme.error;
        default:
            return Theme.text3;
        }
    }

    function stateLabel(a) {
        if (!a.hosted)
            return "handed off to a terminal";
        return ({
                needs_permission: "needs you",
                waiting_input: "needs you",
                running: "running",
                done: a.awaitingReview === true ? "done · review" : "done",
                failed: "failed",
                idle: "idle"
            })[a.state] ?? a.state;
    }

    // The tail of a path: `strata-wt/flaky-test`.
    function shortPath(path) {
        const parts = (path ?? "").split("/").filter(s => s);
        return parts.slice(-2).join("/");
    }

    function selectTab(id) {
        AgentWindows.select(projectId, id);
        // The user picked it: the reply box (or its review) is where they
        // type next.
        (reviewing ? review : reply).forceActiveFocus();
    }

    function cycle(delta) {
        const ids = sessions.map(a => a.id).concat(["new"]);
        const at = Math.max(0, ids.indexOf(selectedId));
        selectTab(ids[(at + delta + ids.length) % ids.length]);
    }

    // A send from tab `tab` finished. The user may have switched tabs while
    // it was in flight: clear the draft of the tab that sent, not the one
    // shown now, so nothing is lost or sent twice.
    function done(tab, err) {
        sending = false;
        if (err) {
            status = err.message;
            return false;
        }
        drafts[tab] = "";
        if (selectedId === tab)
            reply.text = "";
        status = "";
        return true;
    }

    function send() {
        const text = reply.text.trim();
        const tab = selectedId;
        if (!text || sending)
            return;
        if (tab === "new") {
            if (!project)
                return;
            sending = true;
            StrataState.call("agent.spawn", { cwd: project.path, prompt: text }, (err, result) => {
                if (done(tab, err))
                    AgentWindows.select(projectId, result.agent);
            });
        } else if (!agent || handedOff) {
            return;
        } else if (question) {
            sending = true;
            StrataState.call("agent.request.answer", { id: question.id, text: text }, (err, result) => {
                if (done(tab, err) && result && !result.answered)
                    status = "That question was already answered.";
            });
        } else {
            sending = true;
            StrataState.call("agent.prompt", { id: agent.id, prompt: text }, err => done(tab, err));
        }
    }

    function interrupt() {
        if (!agent || handedOff || !busy)
            return;
        StrataState.call("agent.interrupt", { id: agent.id }, err => {
            if (err)
                status = err.message;
        });
    }

    Rectangle {
        anchors.fill: parent
        color: Theme.background

        // Tabs: the project, each session with its state dot, + new.
        Rectangle {
            id: tabBar

            width: parent.width
            height: Theme.controlHeight + Theme.spaceS
            color: Theme.surface

            Flickable {
                anchors.fill: parent
                anchors.leftMargin: Theme.spaceM
                anchors.rightMargin: Theme.spaceM
                contentWidth: tabs.implicitWidth
                flickableDirection: Flickable.HorizontalFlick
                boundsBehavior: Flickable.StopAtBounds
                clip: true

                Row {
                    id: tabs

                    height: parent.height
                    spacing: Theme.spaceXs

                    Row {
                        anchors.verticalCenter: parent.verticalCenter
                        rightPadding: Theme.spaceM
                        spacing: Theme.spaceS

                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Theme.dotSize
                            height: Theme.dotSize
                            radius: Theme.radiusPill
                            color: win.project && typeof win.project.color === "number" ? Theme.projectColor(win.project.color) : Theme.subtle
                        }

                        Text {
                            anchors.verticalCenter: parent.verticalCenter
                            textFormat: Text.PlainText
                            text: (win.project ? win.project.name : "") + " · agents"
                            color: Theme.text3
                            font: Theme.hint
                        }
                    }

                    Repeater {
                        model: win.sessions

                        Rectangle {
                            id: tab

                            required property var modelData
                            readonly property bool on: modelData.id === win.selectedId

                            anchors.verticalCenter: parent.verticalCenter
                            width: tabRow.implicitWidth + 2 * Theme.spaceM
                            height: tabRow.implicitHeight + 2 * Theme.spaceXs
                            radius: Theme.radiusRow
                            color: on ? Theme.surfaceHigh : tabArea.containsMouse ? Qt.alpha(Theme.surfaceHigh, 0.5) : "transparent"

                            Row {
                                id: tabRow

                                anchors.centerIn: parent
                                spacing: Theme.spaceS

                                Rectangle {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: Theme.dotSize
                                    height: Theme.dotSize
                                    radius: Theme.radiusPill
                                    color: win.stateColor(tab.modelData)
                                }

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    textFormat: Text.PlainText
                                    text: tab.modelData.name
                                    color: tab.on ? Theme.foreground : Theme.text2
                                    font: Theme.label
                                }
                            }

                            MouseArea {
                                id: tabArea

                                anchors.fill: parent
                                hoverEnabled: true
                                onClicked: win.selectTab(tab.modelData.id)
                            }
                        }
                    }

                    Rectangle {
                        id: newTab

                        readonly property bool on: win.selectedId === "new"

                        anchors.verticalCenter: parent.verticalCenter
                        width: newLabel.implicitWidth + 2 * Theme.spaceM
                        height: newLabel.implicitHeight + 2 * Theme.spaceXs
                        radius: Theme.radiusRow
                        color: on ? Theme.surfaceHigh : "transparent"
                        border.width: Theme.hairline
                        border.color: Theme.muted

                        Text {
                            id: newLabel

                            anchors.centerIn: parent
                            textFormat: Text.PlainText
                            text: "+ new"
                            color: newTab.on ? Theme.foreground : Theme.text3
                            font: Theme.label
                        }

                        MouseArea {
                            anchors.fill: parent
                            onClicked: win.selectTab("new")
                        }
                    }
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }
        }

        // The session: its name, worktree and state.
        Item {
            id: header

            anchors.top: tabBar.bottom
            width: parent.width
            height: Theme.controlHeight + Theme.spaceS

            Row {
                anchors.left: parent.left
                anchors.leftMargin: Theme.spaceL + Theme.spaceXs
                anchors.right: viewSwitch.left
                anchors.rightMargin: Theme.spaceM
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceM
                clip: true

                Text {
                    id: who

                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: win.agent ? win.agent.name : "New agent in " + (win.project ? win.project.name : "")
                    color: Theme.foreground
                    font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: win.agent ? (win.agent.worktree ? "worktree " + win.shortPath(win.agent.worktree) : win.shortPath(win.agent.cwd)) : "starts in a new worktree and branch"
                    color: Theme.text3
                    font: Theme.hint
                }
            }

            // Conversation | Changes, for a session with a worktree.
            Rectangle {
                id: viewSwitch

                visible: !!win.agent && !!win.agent.worktree
                anchors.right: stateRow.left
                anchors.rightMargin: Theme.spaceM
                anchors.verticalCenter: parent.verticalCenter
                width: visible ? views.implicitWidth + 2 * Theme.hairline + Theme.spaceXs : 0
                height: views.implicitHeight + 2 * Theme.hairline + Theme.spaceXs
                radius: Theme.radiusRow
                color: "transparent"
                border.width: Theme.hairline
                border.color: Theme.surfaceHigh

                Row {
                    id: views

                    anchors.centerIn: parent
                    spacing: Theme.hairline

                    Repeater {
                        model: [
                            {
                                label: "Conversation",
                                changes: false
                            },
                            {
                                label: "Changes",
                                changes: true
                            }
                        ]

                        Rectangle {
                            id: view

                            required property var modelData
                            readonly property bool on: win.reviewing === modelData.changes

                            width: viewLabel.implicitWidth + 2 * Theme.spaceS
                            height: viewLabel.implicitHeight + Theme.spaceXs
                            radius: Theme.radiusChip
                            color: on ? Theme.surfaceHigh : viewArea.containsMouse ? Qt.alpha(Theme.surfaceHigh, 0.5) : "transparent"

                            Text {
                                id: viewLabel

                                anchors.centerIn: parent
                                textFormat: Text.PlainText
                                text: view.modelData.label
                                color: view.on ? Theme.foreground : Theme.text3
                                font: Theme.label
                            }

                            MouseArea {
                                id: viewArea

                                anchors.fill: parent
                                hoverEnabled: true
                                onClicked: win.showChanges(view.modelData.changes)
                            }
                        }
                    }
                }
            }

            Row {
                id: stateRow

                visible: !!win.agent
                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceS

                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.dotSize
                    height: Theme.dotSize
                    radius: Theme.radiusPill
                    color: win.agent ? win.stateColor(win.agent) : "transparent"
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: win.agent ? win.stateLabel(win.agent) : ""
                    color: win.agent ? win.stateColor(win.agent) : Theme.text3
                    font: Theme.hint
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }
        }

        Conversation {
            id: conversation

            visible: !!win.agent && !win.reviewing
            anchors.top: header.bottom
            anchors.bottom: replyBar.top
            width: parent.width
            agentId: win.agent ? win.agent.id : ""
            pending: win.pending
            onRequestReleased: reply.forceActiveFocus()
        }

        DiffReview {
            id: review

            visible: win.reviewing
            anchors.top: header.bottom
            anchors.bottom: parent.bottom
            width: parent.width
            agent: win.reviewing ? win.agent : null
            onLeave: win.showChanges(false)
            onCycle: delta => win.cycle(delta)
        }

        // The + new tab: what happens when you press Enter.
        Text {
            visible: !win.agent
            anchors.top: header.bottom
            anchors.topMargin: Theme.spaceXl
            x: Theme.spaceL + Theme.spaceXs
            width: parent.width - 2 * x
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: win.selectedId === "new" ? "Type a prompt below and press Enter to start an agent in " + (win.project ? win.project.name : "this project") + ". It works in its own git worktree, on a branch of its own, and keeps working when this window is closed." : ""
            color: Theme.text2
            font: Theme.body
        }

        // The reply box.
        Item {
            id: replyBar

            visible: !win.reviewing
            anchors.bottom: parent.bottom
            width: parent.width
            height: box.height + 2 * Theme.spaceM

            Rectangle {
                anchors.top: parent.top
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }

            Rectangle {
                id: box

                x: Theme.spaceL + Theme.spaceXs
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width - 2 * x - keys.width - Theme.spaceM
                height: Math.max(Theme.controlHeight, Math.min(reply.contentHeight, Theme.rowHeight * 5) + 2 * Theme.spaceS + Theme.spaceXs)
                radius: Theme.radiusRow
                color: "transparent"
                border.width: Theme.hairline
                border.color: reply.activeFocus ? (win.question ? Theme.attention : Theme.accent) : Theme.surfaceHigh

                Flickable {
                    id: replyScroll

                    anchors.fill: parent
                    anchors.leftMargin: Theme.spaceM
                    anchors.rightMargin: Theme.spaceM
                    anchors.topMargin: Theme.spaceS
                    anchors.bottomMargin: Theme.spaceS
                    contentHeight: reply.contentHeight
                    boundsBehavior: Flickable.StopAtBounds
                    clip: true

                    TextEdit {
                        id: reply

                        width: replyScroll.width
                        // Has the keyboard whenever the window does.
                        focus: true
                        readOnly: win.handedOff || win.sending
                        wrapMode: TextEdit.Wrap
                        textFormat: TextEdit.PlainText
                        color: Theme.foreground
                        selectionColor: Theme.accent
                        selectedTextColor: Theme.background
                        font: Theme.body

                        onCursorRectangleChanged: {
                            if (cursorRectangle.y < replyScroll.contentY)
                                replyScroll.contentY = cursorRectangle.y;
                            else if (cursorRectangle.y + cursorRectangle.height > replyScroll.contentY + replyScroll.height)
                                replyScroll.contentY = cursorRectangle.y + cursorRectangle.height - replyScroll.height;
                        }

                        Keys.onPressed: event => {
                            const ctrl = event.modifiers & Qt.ControlModifier;
                            const shift = event.modifiers & Qt.ShiftModifier;
                            if ((event.key === Qt.Key_Return || event.key === Qt.Key_Enter) && !shift) {
                                win.send();
                            } else if (event.key === Qt.Key_Escape) {
                                win.interrupt();
                            } else if (ctrl && event.key === Qt.Key_Tab) {
                                win.cycle(1);
                            } else if (ctrl && event.key === Qt.Key_Backtab) {
                                win.cycle(-1);
                            } else {
                                return;
                            }
                            event.accepted = true;
                        }

                        Text {
                            visible: !reply.text
                            width: parent.width
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: {
                                if (win.selectedId === "new")
                                    return "What should the new agent do?";
                                if (!win.agent)
                                    return "";
                                if (win.handedOff)
                                    return win.agent.name + " continues in a terminal.";
                                if (win.question)
                                    return "Answer " + win.agent.name + "'s question…";
                                return "Reply to " + win.agent.name + "…" + (win.busy ? " (queued until it is free)" : "");
                            }
                            color: Theme.text3
                            font: Theme.body
                        }
                    }
                }
            }

            Text {
                id: keys

                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, parent.width * 0.4)
                elide: Text.ElideRight
                horizontalAlignment: Text.AlignRight
                textFormat: Text.PlainText
                text: win.status !== "" ? win.status : win.sending ? "Sending…" : win.selectedId === "new" ? "Enter start" : win.handedOff ? "" : win.busy ? "Enter send · Esc interrupt" : "Enter send"
                color: win.status !== "" ? Theme.error : Theme.text3
                font: Theme.hint
            }
        }
    }
}
