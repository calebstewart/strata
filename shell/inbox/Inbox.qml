// The agent inbox (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/inbox.png): every hosted agent in
// every project, what needs you first, in one glass panel.
//
// A layer-shell panel like the palette: it exists all the time and is only
// mapped while open, and it takes the keyboard (exclusively) only then.
// Open it with
//
//     quickshell ipc -p <shell config> call inbox toggle
//
// which is what the `inbox` bind from the home-manager module runs (see
// nix/hm/inbox.nix).
//
// Groups, in order: needs you (each waiting permission request or question,
// and each message a project's intake wants to send, oldest first), GitHub
// changes intake proposes (they hold nothing up, so they are not counted as
// needing you), running, done (awaiting review), failed, idle (with the
// done agents whose review was closed). It lists the agents the agent window
// has tabs for: hosted ones, and those handed off to a terminal (which
// strata does not answer for).
//
//   ↑ ↓ (j k)   move
//   y a n       allow, always allow, deny the selected permission request
//   y n         open, dismiss the design the selected agent wants to show
//   n           keep planning, for a plan (approved only in the agent
//               window: Enter opens it there)
//   1-9         pick an option of the selected question (one question,
//               one choice); n dismisses it
//   Enter       open its session in its project's agent window
//   p           go to its project
//   Space       a failed agent: show or hide its last 50 lines
//   d           a done agent: review its changes in the agent window
//   m r z       a done agent: merge its branch, rebase it onto the
//               checkout's branch, dismiss the review (diff review)
//   o o         a done agent: push its branch and open a pull request;
//               the first o writes it and says what the second does
//               (only when gh is signed in)
//   x x         a done agent: discard its work (worktree and branch)
//   Esc         close
//
// What Allow would allow is always on screen in full first: a request whose
// input was cut short for display (`truncated`), or that is too long to
// show whole here, offers no `y` or `a`; Enter takes it to the agent
// window, which can show and allow it in full. Deny always works.
//
// Everything the agents wrote is plain text, never markup.
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import ".."
import "../agents"
import "intake.js" as Intake

PanelWindow {
    id: root

    // The screen the inbox is on: the focused one, chosen when it opens.
    property var targetScreen: FocusedScreen.screen

    property bool open: false
    // True once the panel has had keyboard focus, so a focus-lost close is
    // not triggered by the focus not having arrived yet.
    property bool focusSeen: false

    // The selected row, by key, so updates to the list keep it; and its
    // index in `rows` (-1: nothing to select).
    property string selectedKey: ""
    property int current: -1
    readonly property var selected: current >= 0 ? rows[current] ?? null : null

    // A failed agent whose last lines show, and those lines by agent:
    // { lines: [string], error: string, loading: bool }.
    property string expanded: ""
    property var tails: ({})
    // Diff stats of done agents, by agent:
    // { at: updatedAt, stat: {files, insertions, deletions} | null }.
    property var stats: ({})
    // Requests whose answer is on its way, by id.
    property var answering: ({})
    // A done agent waiting for its second `x`.
    property string confirmDiscard: ""
    // A done agent's pull request, written and waiting for its second `o`:
    // { id, draft }; and the agent whose one is being written.
    property var confirmPr: null
    property string writingPr: ""
    property string status: ""
    // What the last review action did (status says why one was refused).
    property string notice: ""
    property real now: Date.now()

    // The longest output a failed row unfolds to.
    readonly property int tailLines: 50

    // 0 closed .. 1 open, as the palette.
    property real reveal: open ? 1 : 0

    Behavior on reveal {
        NumberAnimation {
            duration: Theme.motionNormal
            easing.type: Theme.motionEasing
        }
    }

    screen: targetScreen
    visible: open || reveal > 0
    mask: open ? null : closedMask
    color: "transparent"

    Region {
        id: closedMask
    }
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-inbox"
    WlrLayershell.keyboardFocus: open ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    IpcHandler {
        target: "inbox"

        function toggle(): void {
            root.open ? root.close() : root.show();
        }

        function open(): void {
            root.show();
        }

        function close(): void {
            root.close();
        }
    }

    function show() {
        if (open)
            return;
        targetScreen = FocusedScreen.screen;
        selectedKey = "";
        current = -1;
        expanded = "";
        confirmDiscard = "";
        status = "";
        notice = "";
        focusSeen = false;
        now = Date.now();
        // The scratch terminal holds the keyboard while it is up
        // (`stay_focused`): hide it first.
        if (StrataState.parts.scratch?.shown)
            StrataState.call("scratch.hide", {});
        open = true;
        reselect();
        fetchStats();
        keys.forceActiveFocus();
    }

    function close() {
        hostPop.close();
        open = false;
    }

    // --- rows --------------------------------------------------------------

    // The agents the inbox lists: those the agent window has tabs for, but
    // not projects' intake conversations (docs/agents.md, "Project intake"):
    // of those, only what waits for you is listed.
    readonly property var agents: (StrataState.parts.agents ?? []).filter(a => (a.hosted || typeof a.handedOffAt === "number") && a.intake !== true)
    readonly property var requests: StrataState.parts.agentRequests ?? []

    function waiting(a) {
        return a.state === "needs_permission" || a.state === "waiting_input" || (a.live?.held?.length ?? 0) > 0;
    }

    // The first message from another session that agent row `row`'s
    // agent holds and can deliver (docs/agents.md, "Held messages").
    function heldOf(row) {
        if (!row || row.kind !== "agent" || !row.agent)
            return null;
        return (row.agent.live?.held ?? []).find(h => h.canDeliver !== false) ?? null;
    }

    function deliver(row) {
        const held = heldOf(row);
        if (!held)
            return;
        status = "";
        StrataState.call("agent.held.deliver", { id: row.agent.id, key: held.key }, (err, result) => {
            if (err)
                status = err.message;
            else if (result?.outcome === "not-decidable")
                status = "A setting holds it now: it stays held.";
        });
    }

    // Headers and entries, in display order. Each has a `key` that stays
    // the same across updates: "r:<request id>", "a:<agent id>",
    // "i:<intake's card>", "h:<group>".
    readonly property var rows: {
        const byId = {};
        for (const a of agents)
            byId[a.id] = a;
        const asking = new Set(requests.map(r => r.agent));
        const newest = (x, y) => (y.since ?? 0) - (x.since ?? 0);
        const entry = (group, a) => ({
                    kind: "agent",
                    key: "a:" + a.id,
                    group: group,
                    agent: a
                });
        const out = [];
        const add = (group, label, items) => {
            if (items.length === 0)
                return;
            out.push({
                kind: "header",
                key: "h:" + group,
                group: group,
                label: label
            });
            for (const item of items)
                out.push(item);
        };
        const intake = Intake.rows(StrataState.parts.intake, StrataState.parts.agents);
        const need = Intake.queue(requests.map(r => ({
                    kind: "request",
                    key: "r:" + r.id,
                    group: "need",
                    request: r,
                    agent: byId[r.agent] ?? null
                })), intake.messages);
        // Waiting with nothing strata can answer: a handed-off agent asks in
        // its terminal.
        const rest = agents.filter(a => !asking.has(a.id));
        add("need", "Needs you", need.concat(rest.filter(a => waiting(a)).sort(newest).map(a => entry("need", a))));
        add("github", "GitHub · approve", intake.writes);
        add("running", "Running", rest.filter(a => a.state === "running").sort(newest).map(a => entry("running", a)));
        // Done and reviewed (merged or dismissed): nothing more to do.
        const reviewed = a => a.state === "done" && a.awaitingReview !== true;
        add("done", "Done · review", rest.filter(a => a.state === "done" && a.awaitingReview === true).sort(newest).map(a => entry("done", a)));
        add("failed", "Failed", rest.filter(a => a.state === "failed").sort(newest).map(a => entry("failed", a)));
        add("idle", "Idle", rest.filter(a => a.state === "idle" || reviewed(a)).sort(newest).map(a => entry("idle", a)));
        return out;
    }

    readonly property int needCount: rows.filter(r => r.group === "need" && r.kind !== "header").length

    onRowsChanged: {
        reselect();
        if (open)
            fetchStats();
    }

    // Keeps the selected row selected; when it left the list (a request was
    // answered), selects the row now in its place, so `y` can be pressed
    // down a queue.
    function reselect() {
        let i = rows.findIndex(r => r.key === selectedKey);
        if (i < 0) {
            const from = Math.max(0, Math.min(current, rows.length - 1));
            i = -1;
            for (let j = from; j < rows.length && i < 0; j++)
                if (rows[j].kind !== "header")
                    i = j;
            for (let j = from - 1; j >= 0 && i < 0; j--)
                if (rows[j].kind !== "header")
                    i = j;
        }
        select(i);
    }

    function select(i) {
        const key = i >= 0 ? rows[i].key : "";
        if (key !== selectedKey) {
            confirmDiscard = "";
            status = "";
            notice = "";
        }
        current = i;
        selectedKey = key;
        if (i >= 0) {
            // Keep its group's header in view above the first row.
            if (i > 0 && rows[i - 1].kind === "header")
                list.positionViewAtIndex(i - 1, ListView.Contain);
            list.positionViewAtIndex(i, ListView.Contain);
        }
    }

    function move(delta) {
        for (let i = current + delta; i >= 0 && i < rows.length; i += delta) {
            if (rows[i].kind !== "header") {
                select(i);
                return;
            }
        }
    }

    // --- what a row shows --------------------------------------------------

    function project(id) {
        return typeof id === "number" ? StrataState.projects.find(p => p.id === id) ?? null : null;
    }

    function projectColour(id) {
        const p = project(id);
        return p && typeof p.color === "number" ? Theme.projectColor(p.color) : Theme.subtle;
    }

    function age(ms) {
        const s = Math.max(0, Math.floor((now - (ms ?? now)) / 1000));
        if (s < 60)
            return s + "s";
        if (s < 3600)
            return Math.floor(s / 60) + "m";
        if (s < 86400)
            return Math.floor(s / 3600) + "h";
        return Math.floor(s / 86400) + "d";
    }

    function pretty(input) {
        if (input === undefined || input === null)
            return "";
        try {
            return JSON.stringify(input, null, 2);
        } catch (e) {
            return String(input);
        }
    }

    // A permission request in full: the tool and what it acts on, else its
    // whole input. What `y` allows is exactly this.
    function requestText(r) {
        if (r.kind === "question")
            return "Question: " + (r.summary ?? "");
        if (r.kind === "design")
            return "Design: " + (r.target ?? "");
        if (r.kind === "plan")
            return (r.summary ?? "Plan") + " (approve it in the agent window)";
        return (r.tool ?? "") + ": " + (r.target ?? pretty(r.input));
    }

    function diffText(stat) {
        const files = stat.files === 1 ? " file" : " files";
        return "+" + stat.insertions + " −" + stat.deletions + " in " + stat.files + files;
    }

    // The agent's output as lines, from its conversation: prompts, replies,
    // tool calls and their output, the last `tailLines` of them.
    function outputLines(items) {
        const out = [];
        for (const item of items ?? []) {
            let text = null;
            switch (item.kind) {
            case "prompt":
                // A prompt strata sent alone (`strata`, no text) has no
                // line: the tool call it asked for follows.
                text = item.text ? "› " + item.text : null;
                break;
            case "reply":
                text = item.text;
                break;
            case "toolCall":
                text = "· " + (item.summary ?? item.tool ?? "");
                break;
            case "toolResult":
                text = item.output;
                break;
            case "interrupted":
                text = "(interrupted)";
                break;
            case "result":
                text = item.text;
                break;
            }
            if (typeof text === "string" && text !== "")
                for (const line of text.split("\n"))
                    out.push(line);
        }
        return out.slice(-tailLines);
    }

    // --- actions -----------------------------------------------------------

    function agentId(row) {
        return row.intake ? row.intake.agent : row.kind === "request" ? row.request.agent : row.agent.id;
    }

    function projectId(row) {
        return row.intake ? row.intake.project : row.kind === "request" ? row.request.projectId : row.agent.projectId;
    }

    // `y` and `a` act only on what is on screen in full: not on input cut
    // short for display, nor on input too long for the row (the selected
    // row says, through `shownWhole`, whether it had to cut it).
    function canAllow(row) {
        if (!row || row.kind !== "request" || row.request.kind !== "permission" || row.request.truncated === true || row.request.hiddenChars === true)
            return false;
        const item = list.itemAtIndex(current);
        return !!item && item.rowKey === row.key && item.shownWhole;
    }

    // A question the inbox can answer: one that asks one thing, with one
    // choice.
    function pickable(row) {
        if (!row || row.kind !== "request" || row.request.kind !== "question")
            return false;
        const qs = row.request.questions ?? [];
        return qs.length === 1 && !qs[0].multiSelect && (qs[0].options ?? []).length > 0;
    }

    function answer(row, params) {
        const id = row.request.id;
        if (answering[id])
            return;
        answering = Object.assign({}, answering, { [id]: true });
        status = "";
        StrataState.call("agent.request.answer", Object.assign({ id: id }, params), (err, result) => {
            const left = Object.assign({}, answering);
            delete left[id];
            answering = left;
            if (err)
                status = err.message;
            else if (result && !result.answered)
                status = "Already answered elsewhere.";
        });
    }

    function pick(row, n) {
        const options = row.request.questions[0].options ?? [];
        if (n >= 1 && n <= options.length)
            answer(row, { answers: [options[n - 1].label ?? ""] });
    }

    // Enter: the session in its project's agent window.
    function openSession(row) {
        const pid = projectId(row);
        if (typeof pid !== "number") {
            status = "This agent is in no project, so it has no agent window.";
            return;
        }
        AgentWindows.open(pid, agentId(row));
        close();
    }

    function goToProject(row) {
        const pid = projectId(row);
        const open = () => {
            if (typeof pid !== "number")
                status = "This agent is in no project.";
            else
                StrataState.call("project.open", { project: pid }, err => err ? status = err.message : close());
        };
        // A terminal agent in a scratch terminal (its project's, or the
        // shared one outside every project): show the scratch, which opens
        // the project too. A request row has no agent of its own: its pid
        // comes from the agents part.
        const id = agentId(row);
        const agent = row.agent ?? (StrataState.parts.agents ?? []).find(a => a.id === id);
        const agentPid = agent?.pid;
        if (typeof agentPid !== "number") {
            open();
            return;
        }
        StrataState.call("scratch.reveal", { pid: agentPid }, (err, result) => {
            if (!err && result?.shown)
                close();
            else
                open();
        });
    }

    function toggleTail(row) {
        const id = row.agent.id;
        if (expanded === id) {
            expanded = "";
            return;
        }
        expanded = id;
        tails = Object.assign({}, tails, { [id]: { lines: tails[id]?.lines ?? [], error: "", loading: true } });
        StrataState.call("agent.messages.get", { id: id, limit: tailLines }, (err, history) => {
            const tail = err ? { lines: [], error: err.message, loading: false } : { lines: outputLines(history.items), error: "", loading: false };
            tails = Object.assign({}, tails, { [id]: tail });
        });
    }

    // A hosted agent a usage limit stopped, whose reset time is known: `r`
    // resumes it when the limit resets, or no longer (#241).
    function resumable(row) {
        if (!row || row.kind !== "agent" || row.group !== "failed")
            return false;
        const a = row.agent;
        return !!a.limit && a.hosted === true && typeof a.limit.resetsAt === "number";
    }

    function resumeAtReset(row) {
        StrataState.call("agent.resumeAtReset", { id: row.agent.id, on: typeof row.agent.resumeAt !== "number" }, err => {
            if (err)
                status = err.message;
        });
    }

    // 14:30 today, Mon 09:00 on another day.
    function timeOf(ms) {
        const at = new Date(ms);
        const sameDay = at.toDateString() === new Date(now).toDateString();
        return (sameDay ? "" : Qt.formatDate(at, Theme.weekdayFormat) + " ") + Qt.formatTime(at, Theme.clockFormat);
    }

    // A limited agent's line: "5-hour limit · resets 14:30", or "Resumes
    // 14:31 · 5-hour limit" once set to.
    function limitLine(a) {
        const name = ({
                five_hour: "5-hour limit",
                seven_day: "Weekly limit",
                seven_day_opus: "Weekly Opus limit",
                seven_day_sonnet: "Weekly Sonnet limit"
            })[a.limit.type] ?? "Usage limit";
        if (typeof a.resumeAt === "number")
            return "Resumes " + timeOf(a.resumeAt) + " · " + name;
        if (typeof a.limit.resetsAt === "number")
            return name + " · resets " + timeOf(a.limit.resetsAt);
        return name + " · reset time unknown";
    }

    // A done agent awaiting review, with its worktree.
    function reviewable(row) {
        return !!row && row.kind === "agent" && row.group === "done" && !!row.agent.worktree;
    }

    // Whether `row` can have a pull request opened (gh signed in, origin
    // on github.com), as its diff stats say.
    function pullable(row) {
        return reviewable(row) && stats[row.agent.id]?.stat?.canPullRequest === true;
    }

    // `o`: the first writes the pull request and says what the second
    // does; the second pushes and opens it.
    function pullRequest(row) {
        const a = row.agent;
        if (confirmPr && confirmPr.id === a.id) {
            const shown = confirmPr.draft.draft;
            confirmPr = null;
            review(row, "pullRequest", { draft: shown });
            return;
        }
        if (writingPr !== "")
            return;
        const started = Reviews.draft(a, (err, d) => {
            if (writingPr !== a.id)
                return;
            writingPr = "";
            notice = "";
            if (err) {
                status = err.message;
                return;
            }
            confirmPr = { id: a.id, draft: d };
            const commits = d.commits === 1 ? "1 commit" : d.commits + " commits";
            const unseen = Reviews.unseenText(d);
            notice = (d.existing ? "Press o again to push " + commits + " to " + d.branch + "'s pull request #" + d.existing.number + "." : "Press o again to push " + d.branch + " and open “" + d.title + "” (" + commits + ") into " + d.base + ".") + (unseen ? "\n" + unseen : "");
        });
        if (started) {
            writingPr = a.id;
            status = "";
            notice = "Writing the pull request…";
        }
    }

    // `x` twice: the agent's worktree and branch go, and the agent with them.
    function discard(row) {
        const id = row.agent.id;
        if (confirmDiscard !== id) {
            confirmDiscard = id;
            return;
        }
        confirmDiscard = "";
        StrataState.call("agent.discard", { id: id }, err => {
            if (err)
                status = err.message;
        });
    }

    // `d`: the agent's changes, in its project's agent window.
    function openReview(row) {
        const pid = projectId(row);
        if (typeof pid !== "number") {
            status = "This agent is in no project, so it has no agent window; m, r, x and z work here.";
            return;
        }
        AgentWindows.review(pid, row.agent.id);
        close();
    }

    // `m`, `r`, `z`: merge, rebase or dismiss. Merge and rebase refuse a
    // dirty checkout or a conflict, and say why.
    function review(row, action, params) {
        const started = Reviews.act(action, row.agent, (err, message) => {
            status = err ? err.message : "";
            notice = err ? "" : message;
            stats = Object.assign({}, stats, { [row.agent.id]: { at: -1, stat: stats[row.agent.id]?.stat ?? null } });
            fetchStats();
        }, params);
        if (started) {
            status = "";
            notice = "Working…";
        }
    }

    // Diff stats for done agents, again whenever an agent changes.
    function fetchStats() {
        for (const row of rows) {
            if (row.group !== "done" || row.kind !== "agent" || !row.agent.worktree)
                continue;
            const a = row.agent;
            if (stats[a.id]?.at === a.updatedAt)
                continue;
            stats = Object.assign({}, stats, { [a.id]: { at: a.updatedAt, stat: stats[a.id]?.stat ?? null } });
            StrataState.call("agent.diffStat", { id: a.id }, (err, stat) => {
                if (stats[a.id]?.at === a.updatedAt)
                    stats = Object.assign({}, stats, { [a.id]: { at: a.updatedAt, stat: err ? null : stat } });
            });
        }
    }

    function handleKey(event) {
        const row = selected;
        const mods = event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier);
        const ctrl = event.modifiers & Qt.ControlModifier;
        const key = event.key;
        if (key !== Qt.Key_X)
            confirmDiscard = "";
        // Any other key drops a pull request waiting for its second `o`.
        if (key !== Qt.Key_O && key !== Qt.Key_Shift && (confirmPr || writingPr !== "")) {
            confirmPr = null;
            writingPr = "";
            notice = "";
        }
        if (key === Qt.Key_Escape && hostPop.open) {
            hostPop.close();
        } else if (key === Qt.Key_Escape) {
            close();
        } else if (key === Qt.Key_Down || (!mods && key === Qt.Key_J) || (ctrl && key === Qt.Key_N)) {
            move(1);
        } else if (key === Qt.Key_Up || (!mods && key === Qt.Key_K) || (ctrl && key === Qt.Key_P)) {
            move(-1);
        } else if (mods || !row) {
            return false;
        } else if (event.isAutoRepeat) {
            // A held `y` must not allow, one after another, the requests
            // that take the answered one's place before they are read.
            return true;
        } else if (key === Qt.Key_Return || key === Qt.Key_Enter) {
            openSession(row);
        } else if (key === Qt.Key_P) {
            goToProject(row);
        } else if (key === Qt.Key_Y && heldOf(row)) {
            deliver(row);
        } else if (key === Qt.Key_Y && row.kind === "request" && row.request.kind === "design") {
            // Shows a file in the agent's worktree: nothing to read first.
            answer(row, { decision: "allow" });
        } else if (key === Qt.Key_Y && canAllow(row)) {
            answer(row, { decision: "allow" });
        } else if (key === Qt.Key_A && canAllow(row) && row.request.canAlwaysAllow === true) {
            answer(row, { decision: "allowAlways" });
        } else if (key === Qt.Key_N && row.kind === "request") {
            answer(row, { decision: "deny" });
        } else if (key >= Qt.Key_1 && key <= Qt.Key_9 && pickable(row)) {
            pick(row, key - Qt.Key_0);
        } else if ((key === Qt.Key_Space || key === Qt.Key_Right || key === Qt.Key_Left) && row.kind === "agent" && row.group === "failed") {
            toggleTail(row);
        } else if (key === Qt.Key_X && row.kind === "agent" && row.group === "done" && row.agent.worktree) {
            discard(row);
        } else if (key === Qt.Key_D && reviewable(row)) {
            openReview(row);
        } else if (key === Qt.Key_M && reviewable(row)) {
            review(row, "merge");
        } else if (key === Qt.Key_R && resumable(row)) {
            resumeAtReset(row);
        } else if (key === Qt.Key_R && reviewable(row)) {
            review(row, "rebase");
        } else if (key === Qt.Key_Z && reviewable(row)) {
            review(row, "dismiss");
        } else if (key === Qt.Key_O && pullable(row)) {
            pullRequest(row);
        } else {
            return false;
        }
        return true;
    }

    Timer {
        interval: 1000
        repeat: true
        running: root.open
        onTriggered: root.now = Date.now()
    }

    // --- view --------------------------------------------------------------

    // Closing is a click outside the box.
    MouseArea {
        anchors.fill: parent
        onClicked: root.close()
    }

    Rectangle {
        anchors.fill: parent
        color: Qt.alpha(Theme.background, 0.45)
        opacity: root.reveal
        z: -1
    }

    // Holds the keyboard while open.
    Item {
        id: keys

        focus: true
        Keys.onPressed: event => {
            event.accepted = root.handleKey(event);
        }
        onActiveFocusChanged: {
            if (activeFocus)
                root.focusSeen = true;
            else if (root.open && root.focusSeen)
                root.close();
        }
    }

    GlassPanel {
        id: box

        readonly property real inner: box.width - 2 * border.width

        width: Math.min(parent.width * 0.62, Theme.paletteWidth)
        height: column.implicitHeight + 2 * border.width
        x: (parent.width - width) / 2
        y: parent.height * 0.09
        opacity: root.reveal
        radius: Theme.radiusPalette
        scale: 0.97 + 0.03 * Theme.moved(root.reveal)

        // Swallow clicks so the click-outside area behind does not see them.
        MouseArea {
            anchors.fill: parent
        }

        Column {
            id: column

            x: box.border.width
            y: box.border.width
            width: box.inner

            // "Agents  5 · 2 need you"
            Item {
                width: parent.width
                height: Theme.controlHeight + Theme.spaceS

                Text {
                    id: heading

                    anchors.left: parent.left
                    anchors.leftMargin: Theme.spaceL
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "Agents"
                    color: Theme.foreground
                    font: Theme.title
                }

                Text {
                    anchors.left: heading.right
                    anchors.leftMargin: Theme.spaceM
                    anchors.baseline: heading.baseline
                    textFormat: Text.PlainText
                    text: root.agents.length + (root.needCount > 0 ? " · " + root.needCount + " need you" : "")
                    color: Theme.text3
                    font: Theme.hint
                }

                // The agent host runs another build than strata-core
                // (agents/upgrade.rs). A click shows what to do about it.
                HostChip {
                    id: hostChip

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceL
                    anchors.verticalCenter: parent.verticalCenter
                    active: hostPop.open
                    onClicked: hostPop.toggle(hostChip)
                }
            }

            Rectangle {
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }

            ListView {
                id: list

                width: parent.width
                height: Math.min(contentHeight + topMargin + bottomMargin, root.height * 0.7)
                topMargin: Theme.spaceXs
                bottomMargin: Theme.spaceXs
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                model: root.rows

                delegate: InboxRow {
                    inbox: root
                    width: list.width
                }
            }

            Text {
                visible: root.rows.length === 0
                width: parent.width
                height: visible ? Theme.rowHeight : 0
                leftPadding: Theme.spaceL
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: "No hosted agents. Start one from the agent window."
                color: Theme.text3
                font: Theme.body
            }

            Text {
                visible: text !== ""
                width: parent.width
                leftPadding: Theme.spaceL
                rightPadding: Theme.spaceL
                bottomPadding: Theme.spaceS
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.status || root.notice
                color: root.status ? Theme.error : Theme.text2
                font: Theme.label
            }

            Rectangle {
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }

            Text {
                width: parent.width
                height: Theme.rowHeight
                leftPadding: Theme.spaceL
                rightPadding: Theme.spaceL
                verticalAlignment: Text.AlignVCenter
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: "↑↓ move · ↵ open conversation · p go to project · Esc close"
                color: Theme.text3
                font: Theme.hint
            }
        }

        HostPopover {
            id: hostPop

            keyboard: false
        }
    }
}
