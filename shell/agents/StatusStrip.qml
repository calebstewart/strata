// The status strip under an agent window's header (#86, the refined
// mockup's note 2): what the session is doing, and one line per sub-agent
// and background task under it.
//
//   ◜ Working  Bash: cargo test   [Opus 5.5] [Ask]  ▬▬── 62% · turn 1m 42s · 18.4k tokens · $0.21  [Stop turn · Esc]
//   ● Read the status strip
//   ◜ Running the tests
//   ○ Write the strip layout
//   ◜ sub-agent · Explore   Find where toasts handle Deny clicks          0:38 · 6 tools
//   ● sub-agent · Plan      Outline the test                              done 0:52
//
// The bar and figure are how full the context is (#245), against the point
// Claude Code compacts it at: from 80% in the warning colour, from 95% in
// the error colour. They show once Claude Code has said (after the
// session's first turn ends), between turns too.
//
// The todo lines are the session's todo list (#245), in the agent's order:
// done, in progress (as it is being done: "Running the tests") and to do.
// More than MAX_LINES collapse to a count, which names the item in
// progress and opens the list on a click.
//
// The model and permission mode are two small controls (ModelMode); a
// click on either asks the window for its menu. Bypass and Auto show in the
// warning colour.
//
// While the session has a design open, a "◧ design open" chip comes first;
// a click on it focuses the design window (#130).
//
// Once the remote access bridge is installed (the agentRemote part's
// `enabled`), a Remote chip sets how much of this session goes to the
// phone (agent.remote, #260): its permission requests and questions
// ("Remote: requests"), and also its prompts and final replies ("Remote:
// conversation", while relaying conversations is on). An intake's chip
// reads "Phone" and puts the project's intake on the phone.
// While remote access is not configured, the chip opens its setup instead
// (RemoteSetup.qml). It shows the bridge's trouble when there is any.
//
// A turn a usage limit stopped (#241) reads "Limited", with when the limit
// resets and a Resume at button; set, it reads "Resumes 14:31" with Cancel.
//
//   ● Limited       5-hour limit · resets 14:30                [Resume at 14:31]
//   ● Resumes 14:31 5-hour limit · in 47m                      [Cancel]
//
// It reads the agent's `live` field (docs/protocol.md): the tool it runs,
// the turn's start and end, tokens and estimated cost, the context, the
// todos and its tasks. A
// task that ended stays until the next turn begins. More than MAX_LINES
// tasks collapse to a count, which a click opens.
//
// Everything here the agent wrote comes cleaned from strata-core, and is
// shown as plain text on one line.
import QtQuick
import ".."

Column {
    id: strip

    // The selected session (an element of the agents part).
    property var agent: null
    // Stop turn · Esc was clicked.
    signal stop
    // The model or mode control was clicked: the window opens its menu
    // under `chip`.
    signal modelClicked(Item chip)
    signal modeClicked(Item chip)
    // The session has a design open (the `designs` part): a chip says so,
    // and a click on it asks the window to focus the design's window.
    property bool designOpen: false
    signal designClicked
    // Resume at reset was asked for (`on`), or cancelled.
    signal resumeAtReset(bool on)

    // Task lines shown before they collapse to a count.
    readonly property int maxLines: 4
    property bool expanded: false

    readonly property var live: agent && agent.live ? agent.live : null
    readonly property var tasks: live ? (live.tasks ?? []) : []
    readonly property int runningTasks: tasks.filter(t => t.status === "running").length
    // How full the context is, `{tokens, limit}`, once Claude Code has said.
    readonly property var context: live && live.context && live.context.limit > 0 ? live.context : null
    readonly property int contextPercent: context ? Math.round(100 * context.tokens / context.limit) : 0
    readonly property color contextColor: contextPercent >= 95 ? Theme.error : contextPercent >= 80 ? Theme.warn : Theme.text3
    readonly property var todos: live ? (live.todos ?? []) : []
    readonly property int todosDone: todos.filter(t => t.status === "completed").length
    property bool todosExpanded: false
    // The todo lines shown, by position: their turning marks stay while the
    // list changes.
    KeyedModel {
        id: todoLines

        keys: (strip.todos.length <= strip.maxLines || strip.todosExpanded ? strip.todos : []).map((t, i) => String(i))
    }
    // The task lines shown, by task id: they (and their turning dots) stay
    // while the agent's live status changes.
    KeyedModel {
        id: taskLines

        keys: (strip.tasks.length <= strip.maxLines || strip.expanded ? strip.tasks : []).map(t => t.id)
    }
    readonly property bool handedOff: !!agent && !agent.hosted
    readonly property bool working: !!agent && !handedOff && agent.state === "running"
    // Messages from other sessions it holds for you to deliver.
    readonly property var held: live ? (live.held ?? []) : []
    readonly property bool waiting: !!agent && !handedOff && (agent.state === "needs_permission" || agent.state === "waiting_input" || held.length > 0)
    readonly property bool busy: working || waiting
    // The usage limit its last turn ran into, while it is failed on it, and
    // when strata will prompt it to go on.
    readonly property var limit: !!agent && agent.state === "failed" ? (agent.limit ?? null) : null
    readonly property var resumeAt: limit && typeof agent.resumeAt === "number" ? agent.resumeAt : null
    // A hosted agent can be resumed when the reset time is known.
    readonly property bool canResume: !!limit && !handedOff && typeof limit.resetsAt === "number"

    // The clock the elapsed times count from, ticking while anything runs.
    property real now: Date.now()

    Timer {
        interval: 1000
        repeat: true
        running: strip.visible && (strip.busy || strip.runningTasks > 0 || strip.resumeAt !== null)
        triggeredOnStart: true
        onTriggered: strip.now = Date.now()
    }

    onAgentChanged: {
        now = Date.now();
    }

    // ---- Formatting ----

    function stateLabel() {
        if (!agent)
            return "";
        if (handedOff && !limit)
            return "Handed off";
        if (limit)
            return resumeAt !== null ? "Resumes " + timeOf(resumeAt) : "Limited";
        if (held.length > 0 && agent.state !== "needs_permission" && agent.state !== "waiting_input")
            return "Waiting on you";
        return ({
                running: "Working",
                needs_permission: "Waiting on you",
                waiting_input: "Waiting on you",
                done: agent.awaitingReview === true ? "Done · review" : "Done",
                failed: "Failed",
                idle: "Idle"
            })[agent.state] ?? agent.state;
    }

    function stateColor() {
        if (limit)
            return resumeAt !== null ? Theme.warn : Theme.error;
        if (!agent || handedOff)
            return Theme.text3;
        if (held.length > 0)
            return Theme.attention;
        if (working)
            return Theme.accent;
        if (waiting)
            return Theme.attention;
        return ({
                done: Theme.ok,
                failed: Theme.error
            })[agent.state] ?? Theme.text3;
    }

    // What follows the state: the tool while working, else what the agent
    // last said (a question, a result, an error).
    function detail() {
        if (!agent)
            return "";
        if (limit)
            return limitText();
        if (handedOff)
            return "continues in a terminal";
        if (held.length > 0 && agent.state !== "needs_permission" && agent.state !== "waiting_input")
            return "message from " + (held[0].from ?? "another session") + " held";
        if (working)
            return live && live.tool ? live.tool : "";
        return agent.detail ?? "";
    }

    // 14:30 today, Mon 09:00 on another day.
    function timeOf(ms) {
        const at = new Date(ms);
        const sameDay = at.toDateString() === new Date(now).toDateString();
        return (sameDay ? "" : Qt.formatDate(at, Theme.weekdayFormat) + " ") + Qt.formatTime(at, Theme.clockFormat);
    }

    // "5-hour limit · resets 14:30", or "· in 47m" while a resume waits.
    function limitText() {
        const name = ({
                five_hour: "5-hour limit",
                seven_day: "Weekly limit",
                seven_day_opus: "Weekly Opus limit",
                seven_day_sonnet: "Weekly Sonnet limit"
            })[limit.type] ?? "Usage limit";
        if (resumeAt !== null) {
            const m = Math.max(1, Math.ceil((resumeAt - now) / 60000));
            return name + " · in " + (m < 60 ? m + "m" : Math.floor(m / 60) + "h " + (m % 60) + "m");
        }
        if (typeof limit.resetsAt === "number")
            return name + " · resets " + timeOf(limit.resetsAt);
        return name + " · reset time unknown";
    }

    // 1m 42s, 12s, 1h 3m.
    function longDuration(ms) {
        const s = Math.max(0, Math.floor(ms / 1000));
        if (s < 60)
            return s + "s";
        if (s < 3600)
            return Math.floor(s / 60) + "m " + (s % 60) + "s";
        return Math.floor(s / 3600) + "h " + Math.floor((s % 3600) / 60) + "m";
    }

    // 0:38, 12:05, 1:02:09.
    function clock(ms) {
        const s = Math.max(0, Math.floor(ms / 1000));
        const pad = n => (n < 10 ? "0" : "") + n;
        if (s < 3600)
            return Math.floor(s / 60) + ":" + pad(s % 60);
        return Math.floor(s / 3600) + ":" + pad(Math.floor((s % 3600) / 60)) + ":" + pad(s % 60);
    }

    function tokens(n) {
        if (n < 1000)
            return n + " tokens";
        if (n < 1000000)
            return (n / 1000).toFixed(n < 100000 ? 1 : 0) + "k tokens";
        return (n / 1000000).toFixed(1) + "M tokens";
    }

    function cost(usd) {
        if (!(usd > 0))
            return "";
        return usd < 0.01 ? "<$0.01" : "$" + usd.toFixed(2);
    }

    // turn 1m 42s · 18.4k tokens · $0.21
    function stats() {
        if (!live || typeof live.turnStartedAt !== "number")
            return "";
        const end = typeof live.turnEndedAt === "number" ? live.turnEndedAt : now;
        const parts = ["turn " + longDuration(end - live.turnStartedAt)];
        if (live.tokens > 0)
            parts.push(tokens(live.tokens));
        const c = cost(live.costUsd);
        if (c !== "")
            parts.push(c);
        return parts.join(" · ");
    }

    // A todo item as it reads: as it is being done while in progress.
    function todoText(t) {
        return t.status === "in_progress" && t.activeForm ? t.activeForm : (t.text ?? "");
    }

    // ▸ Todos · 3 of 7 done · Running the tests
    function todoCount() {
        const parts = [(todosExpanded ? "▾ " : "▸ ") + "Todos", todosDone + " of " + todos.length + " done"];
        const now = todos.find(t => t.status === "in_progress");
        if (now)
            parts.push(todoText(now));
        return parts.join(" · ");
    }

    function taskKind(t) {
        const kind = t.kind === "agent" ? "sub-agent" : "background";
        return t.type ? kind + " · " + t.type : kind;
    }

    function taskStats(t) {
        const end = typeof t.endedAt === "number" ? t.endedAt : now;
        let text = clock(end - t.startedAt);
        if (typeof t.tools === "number" && t.tools > 0)
            text += " · " + t.tools + (t.tools === 1 ? " tool" : " tools");
        if (t.status === "done")
            return "done " + text;
        if (t.status === "failed")
            return "failed " + text;
        if (t.status === "stopped")
            return "stopped " + text;
        return text;
    }

    function taskColor(t) {
        return ({
                done: Theme.ok,
                failed: Theme.error,
                stopped: Theme.text3
            })[t.status] ?? (t.kind === "agent" ? Theme.accent : Theme.notify);
    }

    // ---- The strip ----

    Rectangle {
        width: strip.width
        height: Theme.controlHeight
        color: strip.busy ? Qt.alpha(strip.stateColor(), 0.08) : "transparent"

        Row {
            id: lead

            anchors.left: parent.left
            anchors.leftMargin: Theme.spaceL + Theme.spaceXs
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.spaceS

            Item {
                anchors.verticalCenter: parent.verticalCenter
                width: spin.implicitWidth
                height: spin.implicitHeight

                Spinner {
                    id: spin

                    anchors.centerIn: parent
                    visible: strip.working
                    color: strip.stateColor()
                }

                Rectangle {
                    visible: !strip.working
                    anchors.centerIn: parent
                    width: Theme.dotSize
                    height: Theme.dotSize
                    radius: Theme.radiusPill
                    color: strip.stateColor()
                }
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: strip.stateLabel()
                color: strip.stateColor()
                font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
            }
        }

        Text {
            anchors.left: lead.right
            anchors.leftMargin: Theme.spaceM
            anchors.right: right.left
            anchors.rightMargin: Theme.spaceM
            anchors.verticalCenter: parent.verticalCenter
            elide: Text.ElideRight
            maximumLineCount: 1
            textFormat: Text.PlainText
            text: strip.detail()
            color: Theme.text2
            font: Theme.hint
        }

        Row {
            id: right

            anchors.right: parent.right
            anchors.rightMargin: Theme.spaceL + Theme.spaceXs
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.spaceM

            // ◧ design open: a click focuses the design window.
            Rectangle {
                visible: strip.designOpen && !!strip.agent && !strip.handedOff
                anchors.verticalCenter: parent.verticalCenter
                width: designLabel.implicitWidth + 2 * Theme.spaceS
                height: designLabel.implicitHeight + Theme.spaceXs
                radius: Theme.radiusChip
                color: designArea.containsMouse ? Qt.alpha(Theme.attention, 0.12) : "transparent"
                border.width: Theme.hairline
                border.color: Qt.alpha(Theme.attention, 0.5)

                Text {
                    id: designLabel

                    anchors.centerIn: parent
                    textFormat: Text.PlainText
                    text: "◧ design open"
                    color: Theme.attention
                    font: Theme.hint
                }

                MouseArea {
                    id: designArea

                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: strip.designClicked()
                }
            }

            // Remote: how much of this session goes to the phone, and how
            // the bridge is. A click steps Off → Requests → Conversation
            // (only while relaying conversations is on) → Off. An intake's
            // chip puts its project's intake on the phone instead
            // (project.intake.remote), whichever conversation is current.
            Rectangle {
                id: remoteChip

                readonly property var bridge: StrataState.parts.agentRemote ?? null
                readonly property bool relayAllowed: !!bridge && !!bridge.settings && bridge.settings.relay === true
                readonly property var intake: {
                    if (!strip.agent || strip.agent.intake !== true)
                        return null;
                    const list = StrataState.parts.intake ?? [];
                    return list.find(i => i.agent === strip.agent.id) ?? null;
                }
                readonly property bool on: intake ? intake.remote === true : !!strip.agent && strip.agent.remote === true
                readonly property bool conversation: !intake && on && strip.agent.relay === true
                readonly property bool trouble: on && !!bridge && bridge.status !== "connected"
                property bool switching: false

                visible: !!bridge && bridge.enabled === true && !!strip.agent && strip.agent.hosted === true && !strip.handedOff && (strip.agent.intake !== true || (!!intake && (relayAllowed || on)))
                anchors.verticalCenter: parent.verticalCenter
                width: remoteLabel.implicitWidth + 2 * Theme.spaceS
                height: remoteLabel.implicitHeight + Theme.spaceXs
                radius: Theme.radiusChip
                color: remoteArea.containsMouse ? Qt.alpha(remoteLabel.color, 0.12) : "transparent"
                border.width: Theme.hairline
                border.color: Qt.alpha(remoteLabel.color, on ? 0.6 : 0.35)

                Text {
                    id: remoteLabel

                    readonly property string name: remoteChip.intake ? "Phone" : "Remote"

                    anchors.centerIn: parent
                    textFormat: Text.PlainText
                    text: !remoteChip.on ? name + " off" : remoteChip.trouble ? name + " · " + (remoteChip.bridge.status === "error" ? "error" : remoteChip.bridge.status === "connecting" ? "connecting" : "bridge off") : remoteChip.intake ? "Phone: on" : remoteChip.conversation ? "Remote: conversation" : "Remote: requests"
                    color: !remoteChip.on ? Theme.text3 : remoteChip.trouble ? Theme.warn : Theme.accent
                    font: Theme.hint
                }

                MouseArea {
                    id: remoteArea

                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    enabled: !remoteChip.switching
                    onClicked: {
                        if (remoteChip.bridge.configured !== true) {
                            RemoteAccess.setup(strip.agent.id);
                            return;
                        }
                        remoteChip.switching = true;
                        const done = (err, what) => {
                            remoteChip.switching = false;
                            if (err)
                                console.warn(what + ":", err.message ?? err);
                        };
                        if (remoteChip.intake) {
                            StrataState.call("project.intake.remote", {
                                project: remoteChip.intake.project,
                                on: !remoteChip.on
                            }, err => done(err, "project.intake.remote"));
                            return;
                        }
                        const next = !remoteChip.on ? "requests" : !remoteChip.conversation && remoteChip.relayAllowed ? "conversation" : "off";
                        StrataState.call("agent.remote", {
                            id: strip.agent.id,
                            level: next
                        }, err => done(err, "agent.remote"));
                    }
                }
            }

            ModelMode {
                visible: !!strip.agent && !strip.handedOff
                anchors.verticalCenter: parent.verticalCenter
                model: strip.agent ? strip.agent.model : null
                mode: strip.agent ? strip.agent.permissionMode : null
                onModelClicked: chip => strip.modelClicked(chip)
                onModeClicked: chip => strip.modeClicked(chip)
            }

            // How full the context is: a bar and the figure.
            Row {
                visible: !!strip.context && !strip.handedOff
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceS

                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.spaceXxl
                    height: Theme.trackHeight
                    radius: height / 2
                    color: Theme.surfaceHigh

                    Rectangle {
                        width: parent.width * Math.min(1, strip.contextPercent / 100)
                        height: parent.height
                        radius: parent.radius
                        color: strip.contextColor
                    }
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: strip.contextPercent + "%"
                    color: strip.contextColor
                    font: Theme.hint
                }
            }

            Text {
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: strip.stats() !== "" && !!strip.context && !strip.handedOff ? "· " + strip.stats() : strip.stats()
                color: Theme.text3
                font: Theme.hint
            }

            ChatButton {
                visible: strip.busy
                anchors.verticalCenter: parent.verticalCenter
                label: "Stop turn · Esc"
                onClicked: strip.stop()
            }

            // Resume at reset, or cancel it. strata-core prompts the agent
            // a minute after the limit resets.
            ChatButton {
                visible: strip.canResume
                anchors.verticalCenter: parent.verticalCenter
                label: strip.resumeAt !== null ? "Cancel" : "Resume at " + strip.timeOf((strip.limit?.resetsAt ?? 0) + 60000)
                onClicked: strip.resumeAtReset(strip.resumeAt === null)
            }
        }

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: Theme.hairline
            color: Theme.surfaceHigh
        }
    }

    // ---- One line per todo item, or a count ----

    Column {
        visible: strip.todos.length > 0
        width: strip.width
        topPadding: Theme.spaceXs
        bottomPadding: Theme.spaceXs

        // More than maxLines: a count, which opens the list.
        Item {
            visible: strip.todos.length > strip.maxLines
            width: parent.width
            height: Theme.rowHeight * 0.7

            Text {
                anchors.left: parent.left
                anchors.leftMargin: Theme.spaceL + Theme.spaceXs
                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                anchors.verticalCenter: parent.verticalCenter
                elide: Text.ElideRight
                maximumLineCount: 1
                textFormat: Text.PlainText
                text: strip.todoCount()
                color: todoCountArea.containsMouse ? Theme.foreground : Theme.text3
                font: Theme.hint
            }

            MouseArea {
                id: todoCountArea

                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: strip.todosExpanded = !strip.todosExpanded
            }
        }

        Repeater {
            model: todoLines

            Item {
                id: todoLine

                // The item's position, and the item: an empty one once the
                // list is shorter (its line goes right after).
                required property string key
                readonly property var todo: strip.todos[Number(key)] ?? ({})
                readonly property bool doing: todo.status === "in_progress"

                width: strip.width
                height: Theme.rowHeight * 0.7

                Item {
                    id: todoMark

                    anchors.left: parent.left
                    anchors.leftMargin: Theme.spaceL + Theme.spaceXs
                    anchors.verticalCenter: parent.verticalCenter
                    width: todoSpin.implicitWidth
                    height: todoSpin.implicitHeight

                    Spinner {
                        id: todoSpin

                        anchors.centerIn: parent
                        visible: todoLine.doing
                        color: Theme.accent
                    }

                    // Done: a filled dot; to do: a ring.
                    Rectangle {
                        visible: !todoLine.doing
                        anchors.centerIn: parent
                        width: Theme.dotSize
                        height: Theme.dotSize
                        radius: Theme.radiusPill
                        color: todoLine.todo.status === "completed" ? Theme.ok : "transparent"
                        border.width: todoLine.todo.status === "completed" ? 0 : Theme.hairline
                        border.color: Theme.text3
                    }
                }

                Text {
                    anchors.left: todoMark.right
                    anchors.leftMargin: Theme.spaceM
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    textFormat: Text.PlainText
                    text: strip.todoText(todoLine.todo)
                    color: todoLine.doing ? Theme.text2 : Theme.text3
                    font: todoLine.todo.status === "completed" ? Theme.withFont(Theme.hint, { strikeout: true }) : Theme.hint
                }
            }
        }
    }

    Rectangle {
        visible: strip.todos.length > 0
        width: strip.width
        height: Theme.hairline
        color: Theme.surfaceHigh
    }

    // ---- One line per task, or a count ----

    Column {
        visible: strip.tasks.length > 0
        width: strip.width
        topPadding: Theme.spaceXs
        bottomPadding: Theme.spaceXs

        // More than maxLines: a count, which opens the list.
        Item {
            visible: strip.tasks.length > strip.maxLines
            width: parent.width
            height: Theme.rowHeight * 0.7

            Text {
                anchors.left: parent.left
                anchors.leftMargin: Theme.spaceL + Theme.spaceXs
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: (strip.expanded ? "▾ " : "▸ ") + strip.tasks.length + " sub-agents and tasks · " + strip.runningTasks + " running"
                color: countArea.containsMouse ? Theme.foreground : Theme.text3
                font: Theme.hint
            }

            MouseArea {
                id: countArea

                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: strip.expanded = !strip.expanded
            }
        }

        Repeater {
            model: taskLines

            Item {
                id: line

                // The task's id, and the task: an empty one once it has
                // left (its line goes right after).
                required property string key
                readonly property var task: strip.tasks.find(t => t.id === key) ?? ({})

                width: strip.width
                height: Theme.rowHeight * 0.7

                Item {
                    id: mark

                    anchors.left: parent.left
                    anchors.leftMargin: Theme.spaceL + Theme.spaceXs
                    anchors.verticalCenter: parent.verticalCenter
                    width: taskSpin.implicitWidth
                    height: taskSpin.implicitHeight

                    Spinner {
                        id: taskSpin

                        anchors.centerIn: parent
                        visible: line.task.status === "running"
                        color: strip.taskColor(line.task)
                    }

                    Rectangle {
                        visible: line.task.status !== "running"
                        anchors.centerIn: parent
                        width: Theme.dotSize
                        height: Theme.dotSize
                        radius: Theme.radiusPill
                        color: strip.taskColor(line.task)
                    }
                }

                Text {
                    id: kind

                    anchors.left: mark.right
                    anchors.leftMargin: Theme.spaceM
                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, strip.width * 0.25)
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: strip.taskKind(line.task)
                    color: Theme.text3
                    font: Theme.hint
                }

                Text {
                    anchors.left: parent.left
                    anchors.leftMargin: Math.max(kind.x + kind.width + Theme.spaceL, strip.width * 0.2)
                    anchors.right: taskStats.left
                    anchors.rightMargin: Theme.spaceM
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    textFormat: Text.PlainText
                    text: line.task.description || line.task.lastTool || ""
                    color: line.task.status === "running" ? Theme.text2 : Theme.text3
                    font: Theme.hint
                }

                Text {
                    id: taskStats

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: strip.taskStats(line.task)
                    color: Theme.text3
                    font: Theme.hint
                }
            }
        }
    }

    Rectangle {
        visible: strip.tasks.length > 0
        width: strip.width
        height: Theme.hairline
        color: Theme.surfaceHigh
    }
}
