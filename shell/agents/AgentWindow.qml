// A project's agent window (docs/mockups/phase3/agent-window.png): tabs for
// the project's hosted sessions (their dots turn while they work), the
// selected one's status strip (StatusStrip: state, tool, turn, sub-agents and
// background tasks), its conversation, and a reply box.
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
//   /              at the start: the session's slash commands (Up/Down
//                  choose, Tab or Enter complete, Esc dismisses)
//   Esc            interrupt the turn (the button in the box too)
//   Ctrl+Tab       next tab (Ctrl+Shift+Tab the previous one)
//   Ctrl+.         stop the session (its tab stays; the next prompt resumes it)
//   Ctrl+W         close the session: stop it and remove its tab
//   F2             rename the session (in strata and in Claude Code)
//   Shift+Tab      the next permission mode: Default → Accept edits → Plan
//                  (never into Auto, Don't ask or Bypass)
//   Ctrl+Backspace in an empty box: clear the design's unsent notes
//
// The status strip shows the session's model and permission mode as two
// controls; a click opens a menu of models (Claude Code's aliases, or
// "Other…" for a full id) or of modes. Bypass asks first (BypassConfirm).
// The + new tab has the same controls for the agent it starts.
//
// Each tab has a menu (SessionMenu: ⋯ on the selected tab, or a right-click)
// with those and Delete…, which confirms first (DeleteConfirm). × on the other
// tabs closes them.
//
// Conversation | Changes in the header switches a session with a worktree to
// its diff review (DiffReview, docs/mockups/phase3/diff-review.png), which
// takes the keyboard until Esc brings the conversation back. The inbox's
// `d` opens the window there (AgentWindows.review).
//
// Design mode (#130): while the session has a design open, the strip says
// so ("◧ design open"; a click focuses the design window), and its unsent
// notes show above the reply box, which joins them. Enter sends them with
// the reply, or alone from an empty box (strata-core adds them to the
// prompt: docs/protocol.md, "Design mode"); × removes one, Ctrl+Backspace in
// an empty box clears them. The tab menu's "Open design…" opens a file from
// the worktree as its design.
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
    // What the session is called: its title, else its worktree's name.
    readonly property string agentTitle: agent ? (agent.title || agent.name) : ""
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
    // The session's open design (the `designs` part), and its unsent notes.
    readonly property var design: agent && agent.hosted ? (StrataState.parts.designs ?? {})[agent.id] ?? null : null
    readonly property var notes: design ? design.notes ?? [] : []
    // Enter sends the notes from an empty box: a prompt, not an answer.
    readonly property bool notesAlone: notes.length > 0 && !question && selectedId !== "new"

    // Half-typed replies, per tab, so switching tabs never sends one to
    // the wrong agent.
    property var drafts: ({})
    property string draftFor: ""
    property string status: ""
    property bool sending: false
    // The selected tab's slash commands (agent.commands), and the session
    // they come from when it is another one ("" for its own).
    property var commands: []
    property string commandsFrom: ""
    // The session whose title is being edited in the header, or "".
    property string renaming: ""
    // The model and mode the + new tab's agent starts with ("": Claude
    // Code's settings decide).
    property string newModel: ""
    property string newMode: ""
    // The tab the model or mode menu (or the Bypass confirm) is for.
    property string pickFor: ""
    // The session the design path is asked for.
    property string designFor: ""
    // A menu, confirm or rename has the keyboard: the session keys wait.
    readonly property bool modal: menu.open || deleteConfirm.open || renaming !== "" || modelMenu.open || modeMenu.open || bypassConfirm.open || designMenu.open

    onSelectedIdChanged: {
        if (draftFor !== "")
            drafts[draftFor] = reply.text;
        reply.text = drafts[selectedId] ?? "";
        draftFor = selectedId;
        status = "";
        commands = [];
        commandsFrom = "";
        renaming = "";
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
        // An empty box sends only the design's notes (strata-core takes a
        // prompt with notes and no text).
        if ((!text && !notesAlone) || sending)
            return;
        if (tab === "new") {
            if (!project)
                return;
            sending = true;
            const params = {
                cwd: project.path,
                prompt: text
            };
            if (newModel !== "")
                params.model = newModel;
            if (newMode !== "") {
                params.permissionMode = newMode;
                // Bypass here was confirmed when it was picked.
                params.confirm = newMode === "bypassPermissions";
            }
            StrataState.call("agent.spawn", params, (err, result) => {
                if (!done(tab, err))
                    return;
                AgentWindows.select(projectId, result.agent);
                // Bypass was confirmed for that agent, not the next one.
                if (newMode === "bypassPermissions")
                    newMode = "";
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

    // Fetches the selected tab's slash commands: its own, or for + new (or
    // a session that has not listed them yet) another session's in the
    // project, or none.
    function loadCommands() {
        const tab = selectedId;
        if (handedOff)
            return;
        const params = tab === "new" ? {
            project: projectId
        } : {
            id: tab
        };
        StrataState.call("agent.commands", params, (err, result) => {
            if (err || selectedId !== tab)
                return;
            commands = result.commands ?? [];
            const borrowed = !!result.agent && result.agent !== tab;
            const from = borrowed ? sessions.find(a => a.id === result.agent) : null;
            commandsFrom = !borrowed ? "" : from ? (from.title || from.name) : "another session";
        });
    }

    function interrupt() {
        if (!agent || handedOff || !busy)
            return;
        StrataState.call("agent.interrupt", { id: agent.id }, err => {
            if (err)
                status = err.message;
        });
    }

    // ---- Session actions: the tab menu and its keys (the CLI has them as
    // `strata agent stop`, `rename`, `forget` and `discard`) ----

    function report(err) {
        if (err)
            status = err.message;
    }

    function sessionAction(action, a) {
        if (!a)
            return;
        if (action === "stop" && a.hosted)
            StrataState.call("agent.stop", { id: a.id }, err => report(err));
        else if (action === "close")
            // Stops it first; the worktree and branch stay.
            StrataState.call("agent.forget", { id: a.id }, err => report(err));
        else if (action === "rename" && a.hosted)
            startRename(a);
        else if (action === "delete" && a.hosted && a.worktree)
            deleteConfirm.show(a);
        else if (action === "design" && a.hosted && a.worktree)
            openDesignMenu(a);
    }

    // ---- Design mode ----

    // Asks for the path of a design to open for `a`, under the header.
    function openDesignMenu(a) {
        if (a.id !== selectedId)
            AgentWindows.select(projectId, a.id);
        designFor = a.id;
        const open = (StrataState.parts.designs ?? {})[a.id];
        designMenu.otherText = open ? open.path : ".strata/design/";
        designMenu.heading = "Open a design for " + (a.title || a.name) + ": an .html file in its worktree.";
        designMenu.show(header.mapToItem(designMenu, Theme.spaceL, header.height));
    }

    function openDesign(id, path) {
        StrataState.call("agent.design.open", {
            agent: id,
            path: path
        }, err => report(err));
    }

    function startRename(a) {
        if (a.id !== selectedId)
            AgentWindows.select(projectId, a.id);
        renaming = a.id;
        renameField.text = a.title || a.name;
        renameField.selectAll();
        renameField.forceActiveFocus();
    }

    function endRename(save) {
        const id = renaming;
        const title = renameField.text.trim();
        renaming = "";
        (reviewing ? review : reply).forceActiveFocus();
        if (save && id && title)
            StrataState.call("agent.rename", { id: id, title: title }, err => report(err));
    }

    // ---- Model and permission mode (the strip's controls, the + new tab's,
    // Shift+Tab; the CLI has them as `strata agent model` and `mode`) ----

    function modelOf(tab) {
        if (tab === "new")
            return newModel;
        const a = sessions.find(s => s.id === tab);
        return a ? (a.model ?? "") : "";
    }

    function modeOf(tab) {
        if (tab === "new")
            return newMode;
        const a = sessions.find(s => s.id === tab);
        return a ? (a.permissionMode ?? "") : "";
    }

    function openModelMenu(chip) {
        pickFor = selectedId;
        modelMenu.items = chips.models.map(m => ({
                    value: m,
                    label: chips.modelLabel(m),
                    about: m === "default" ? "Claude Code's default, from your settings" : m
                }));
        modelMenu.current = modelOf(pickFor) || "default";
        modelMenu.show(chip.mapToItem(modelMenu, 0, chip.height + Theme.spaceXs));
    }

    function openModeMenu(chip) {
        pickFor = selectedId;
        modeMenu.items = chips.modes;
        modeMenu.current = modeOf(pickFor) || "default";
        modeMenu.show(chip.mapToItem(modeMenu, 0, chip.height + Theme.spaceXs));
    }

    // Where a change that a session takes at its next start is said.
    function applied(tab, what, result) {
        if (selectedId === tab && result && result.applied === "nextStart")
            status = what + " from its next prompt";
    }

    function setModel(tab, value) {
        if (tab === "new") {
            newModel = value === "default" ? "" : value;
            return;
        }
        StrataState.call("agent.model", { id: tab, model: value }, (err, result) => {
            if (err)
                report(err);
            else
                applied(tab, chips.modelLabel(result.model), result);
        });
    }

    // `confirmed`: Bypass was confirmed (BypassConfirm).
    function setMode(tab, value, confirmed) {
        const bypass = value === "bypassPermissions";
        if (bypass && !confirmed) {
            pickFor = tab;
            const a = sessions.find(s => s.id === tab);
            bypassConfirm.show(a ? (a.title || a.name) : "");
            return;
        }
        if (tab === "new") {
            newMode = value === "default" ? "" : value;
            return;
        }
        StrataState.call("agent.mode", {
            id: tab,
            mode: value,
            confirm: bypass
        }, (err, result) => {
            if (err)
                report(err);
            else
                applied(tab, chips.modeLabel(result.mode), result);
        });
    }

    // Shift+Tab in the reply box.
    function cycleMode() {
        if (handedOff || (selectedId !== "new" && !agent))
            return;
        setMode(selectedId, chips.nextMode(modeOf(selectedId)), false);
    }

    // The menu under a tab: `item` is the tab.
    function openMenu(a, item) {
        menu.show(a, item.mapToItem(menu, 0, item.height + Theme.spaceXs));
    }

    Rectangle {
        anchors.fill: parent
        color: Theme.background

        // Shortcuts live on an item, so they belong to the window's keyboard.
        Shortcut {
            sequence: "Ctrl+."
            enabled: !!win.agent && win.agent.hosted && !win.modal
            onActivated: win.sessionAction("stop", win.agent)
        }
        Shortcut {
            sequence: "Ctrl+W"
            enabled: !!win.agent && !win.modal
            onActivated: win.sessionAction("close", win.agent)
        }
        Shortcut {
            sequence: "F2"
            enabled: !!win.agent && win.agent.hosted && !win.modal
            onActivated: win.sessionAction("rename", win.agent)
        }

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
                            width: tabRow.implicitWidth + Theme.spaceM + Theme.spaceXs
                            height: tabRow.implicitHeight + 2 * Theme.spaceXs
                            radius: Theme.radiusRow
                            color: on ? Theme.surfaceHigh : tabArea.containsMouse ? Qt.alpha(Theme.surfaceHigh, 0.5) : "transparent"

                            Row {
                                id: tabRow

                                anchors.verticalCenter: parent.verticalCenter
                                x: Theme.spaceM
                                spacing: Theme.spaceS

                                // The state dot, turning while the agent works.
                                Item {
                                    readonly property bool working: tab.modelData.hosted && tab.modelData.state === "running"

                                    anchors.verticalCenter: parent.verticalCenter
                                    width: tabSpin.implicitWidth
                                    height: tabSpin.implicitHeight

                                    Spinner {
                                        id: tabSpin

                                        anchors.centerIn: parent
                                        visible: parent.working
                                        color: win.stateColor(tab.modelData)
                                    }

                                    Rectangle {
                                        visible: !parent.working
                                        anchors.centerIn: parent
                                        width: Theme.dotSize
                                        height: Theme.dotSize
                                        radius: Theme.radiusPill
                                        color: win.stateColor(tab.modelData)
                                    }
                                }

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: Math.min(implicitWidth, Theme.paletteWidth * 0.3)
                                    elide: Text.ElideRight
                                    textFormat: Text.PlainText
                                    text: tab.modelData.title || tab.modelData.name
                                    color: tab.on ? Theme.foreground : Theme.text2
                                    font: Theme.label
                                }

                                // The selected tab's menu; × closes the others.
                                Rectangle {
                                    id: tabButton

                                    anchors.verticalCenter: parent.verticalCenter
                                    width: tabGlyph.implicitWidth + Theme.spaceS
                                    height: tabGlyph.implicitHeight
                                    radius: Theme.radiusChip
                                    color: tabButtonArea.containsMouse || (tab.on && menu.agent && menu.agent.id === tab.modelData.id) ? Theme.muted : tab.on ? Theme.surface : "transparent"

                                    Text {
                                        id: tabGlyph

                                        anchors.centerIn: parent
                                        textFormat: Text.PlainText
                                        text: tab.on ? "⋯" : "×"
                                        color: tabButtonArea.containsMouse ? Theme.foreground : Theme.text3
                                        font: Theme.label
                                    }
                                }
                            }

                            MouseArea {
                                id: tabArea

                                anchors.fill: parent
                                hoverEnabled: true
                                acceptedButtons: Qt.LeftButton | Qt.RightButton
                                onClicked: mouse => {
                                    if (mouse.button === Qt.RightButton)
                                        win.openMenu(tab.modelData, tab);
                                    else
                                        win.selectTab(tab.modelData.id);
                                }
                            }

                            MouseArea {
                                id: tabButtonArea

                                x: tabRow.x + tabButton.x
                                width: tabButton.width
                                height: parent.height
                                hoverEnabled: true
                                onClicked: tab.on ? win.openMenu(tab.modelData, tab) : win.sessionAction("close", tab.modelData)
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

        // The agent host runs an older build than strata-core and restarts
        // when its agents are idle (agents/upgrade.rs).
        Text {
            id: hostNotice

            visible: text !== ""
            anchors.top: tabBar.bottom
            width: parent.width
            height: visible ? implicitHeight : 0
            leftPadding: Theme.spaceL + Theme.spaceXs
            rightPadding: Theme.spaceL + Theme.spaceXs
            topPadding: Theme.spaceXs
            bottomPadding: Theme.spaceXs
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: StrataState.parts.agentHost?.notice ?? ""
            color: Theme.warn
            font: Theme.label
        }

        // The session: its name and worktree, and Conversation | Changes.
        Item {
            id: header

            anchors.top: hostNotice.bottom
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

                    visible: !win.agent || win.renaming !== win.agent.id
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: win.agent ? win.agentTitle : "New agent in " + (win.project ? win.project.name : "")
                    color: Theme.foreground
                    font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
                }

                // Rename (F2, or the tab menu): Enter keeps it, Esc does not.
                Rectangle {
                    visible: !!win.agent && win.renaming === win.agent.id
                    anchors.verticalCenter: parent.verticalCenter
                    width: visible ? Theme.paletteWidth * 0.4 : 0
                    height: renameField.implicitHeight + Theme.spaceXs
                    radius: Theme.radiusChip
                    color: "transparent"
                    border.width: Theme.hairline
                    border.color: Theme.accent

                    TextInput {
                        id: renameField

                        anchors.fill: parent
                        anchors.leftMargin: Theme.spaceXs
                        anchors.rightMargin: Theme.spaceXs
                        verticalAlignment: TextInput.AlignVCenter
                        clip: true
                        // Titles are cut to 60 characters anyway.
                        maximumLength: 120
                        color: Theme.foreground
                        selectionColor: Theme.accent
                        selectedTextColor: Theme.background
                        font: Theme.withFont(Theme.body, { weight: Font.DemiBold })

                        Keys.onPressed: event => {
                            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                win.endRename(true);
                            else if (event.key === Qt.Key_Escape)
                                win.endRename(false);
                            else
                                return;
                            event.accepted = true;
                        }
                        onActiveFocusChanged: {
                            if (!activeFocus && win.renaming !== "")
                                win.endRename(false);
                        }
                    }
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
                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL + Theme.spaceXs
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

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }
        }

        // What the session is doing: its state, tool and turn, and its
        // sub-agents and background tasks.
        StatusStrip {
            id: strip

            visible: !!win.agent
            anchors.top: header.bottom
            width: parent.width
            height: visible ? implicitHeight : 0
            agent: win.agent
            onStop: win.interrupt()
            designOpen: !!win.design
            onDesignClicked: AgentWindows.focusDesign(win.agent.id, message => win.status = message)
            onModelClicked: chip => win.openModelMenu(chip)
            onModeClicked: chip => win.openModeMenu(chip)
        }

        Conversation {
            id: conversation

            visible: !!win.agent && !win.reviewing
            anchors.top: strip.bottom
            anchors.bottom: reply.top
            width: parent.width
            agentId: win.agent ? win.agent.id : ""
            pending: win.pending
            onRequestReleased: reply.forceActiveFocus()
        }

        DiffReview {
            id: review

            visible: win.reviewing
            anchors.top: strip.bottom
            anchors.bottom: parent.bottom
            width: parent.width
            agent: win.reviewing ? win.agent : null
            onLeave: win.showChanges(false)
            onCycle: delta => win.cycle(delta)
        }

        // The + new tab: what happens when you press Enter, and the model
        // and mode it starts with.
        Column {
            visible: !win.agent
            anchors.top: header.bottom
            anchors.topMargin: Theme.spaceXl
            x: Theme.spaceL + Theme.spaceXs
            width: parent.width - 2 * x
            spacing: Theme.spaceM

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: win.selectedId === "new" ? "Type a prompt below and press Enter to start an agent in " + (win.project ? win.project.name : "this project") + ". It works in its own git worktree, on a branch of its own, and keeps working when this window is closed." : ""
                color: Theme.text2
                font: Theme.body
            }

            Row {
                visible: win.selectedId === "new"
                spacing: Theme.spaceS

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "Starts with"
                    color: Theme.text3
                    font: Theme.hint
                }

                // Also where the labels and lists come from (`chips`).
                ModelMode {
                    id: chips

                    anchors.verticalCenter: parent.verticalCenter
                    model: win.newModel
                    mode: win.newMode
                    onModelClicked: chip => win.openModelMenu(chip)
                    onModeClicked: chip => win.openModeMenu(chip)
                }
            }
        }

        // The reply box (Composer), its key hints and the slash-command
        // popup.
        Composer {
            id: reply

            visible: !win.reviewing
            // Has the keyboard whenever the window does.
            focus: true
            anchors.bottom: parent.bottom
            width: parent.width
            height: implicitHeight
            readOnly: win.handedOff || win.sending
            busy: win.busy && !win.handedOff
            asking: !!win.question
            sendLabel: win.selectedId === "new" ? "start" : win.question ? "answer" : win.notes.length > 0 ? "send with " + win.notes.length + (win.notes.length === 1 ? " note" : " notes") : "send"
            notes: win.handedOff ? [] : win.notes
            notesPath: win.design ? win.design.path : ""
            sendsEmpty: win.notesAlone && !win.handedOff
            status: win.status !== "" ? win.status : win.sending ? "Sending…" : ""
            statusIsError: win.status !== ""
            commands: win.commands
            commandsFrom: win.commandsFrom
            suggestion: win.agent && win.selectedId !== "new" && !win.handedOff ? (win.agent.suggestion ?? "") : ""
            placeholder: {
                if (win.selectedId === "new")
                    return "What should the new agent do?";
                if (!win.agent)
                    return "";
                if (win.handedOff)
                    return win.agentTitle + " continues in a terminal.";
                if (win.question)
                    return "Answer " + win.agentTitle + "'s question…";
                return "Reply to " + win.agentTitle + "…" + (win.busy ? " (queued until it is free)" : "");
            }
            onSubmit: win.send()
            onStop: win.interrupt()
            onCycle: delta => win.cycle(delta)
            onCycleMode: win.cycleMode()
            onCommandsWanted: win.loadCommands()
            onRemoveNote: id => StrataState.call("design.note.remove", {
                    agent: win.agent.id,
                    id: id
                }, err => win.report(err))
            onClearNotes: StrataState.call("design.note.clear", {
                    agent: win.agent.id
                }, err => win.report(err))
        }

        SessionMenu {
            id: menu

            onPicked: (action, a) => win.sessionAction(action, a)
            onClosed: {
                if (win.renaming === "" && !deleteConfirm.open)
                    (win.reviewing ? review : reply).forceActiveFocus();
            }
        }

        DeleteConfirm {
            id: deleteConfirm

            onClosed: (win.reviewing ? review : reply).forceActiveFocus()
            onFailed: message => win.status = message
        }

        PickMenu {
            id: modelMenu

            other: "A full model id, e.g. claude-opus-5-5"
            onPicked: value => win.setModel(win.pickFor, value)
            onClosed: (win.reviewing ? review : reply).forceActiveFocus()
        }

        PickMenu {
            id: modeMenu

            onPicked: value => win.setMode(win.pickFor, value, false)
            onClosed: {
                if (!bypassConfirm.open)
                    (win.reviewing ? review : reply).forceActiveFocus();
            }
        }

        PickMenu {
            id: designMenu

            other: ".strata/design/<name>.html"
            onPicked: value => win.openDesign(win.designFor, value)
            onClosed: (win.reviewing ? review : reply).forceActiveFocus()
        }

        BypassConfirm {
            id: bypassConfirm

            onConfirmed: win.setMode(win.pickFor, "bypassPermissions", true)
            onClosed: (win.reviewing ? review : reply).forceActiveFocus()
        }
    }
}
