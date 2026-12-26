// One agent's conversation, newest at the bottom: prompts, replies, tool
// calls folded to one line (click to see the input and output; the design
// tools as a mauve "◧ design_open settings.html"), requests
// inline where they happened, interruptions and turn results.
//
// It follows the agent through strata-core's message stream
// (docs/protocol.md, "Agent messages"): agent.messages.subscribe sends the
// history, then each new item. The history comes again when this client
// fell behind or the transcript was replaced, and is shown afresh then.
// Switching agents unsubscribes from the old one; so does closing the window.
//
// New items never move keyboard focus. The view follows them only while it
// is scrolled to the bottom, so reading further up is not interrupted.
//
// Replies and your own prompts are markdown, drawn from the safe blocks
// strata-core makes of them (Markdown.qml); a prompt keeps its line breaks,
// and a slash command or a `!` shell command is shown as typed, in plain
// text. Everything else is plain text (never markup): tool output is
// whatever the tool printed. Code
// in an expanded tool call (a command, an edit, a file written or read) is
// coloured by syntax from strata-core's spans (ToolDetail.qml).
//
// A long code block in a prompt or a reply folds to its first lines
// (Markdown.qml), and a prompt long in itself (code blocks counted
// folded) folds as a whole, to `keepLines` lines under a fade, with "Show
// N more lines". Both are open rows like a tool call (`expanded`, by the
// row's key and "code:<index>" or "all"), so they stay as they were when
// the row is made again, and opening one keeps the view where it is.
//
// Text can be selected with the mouse, within one piece of text (a
// paragraph, a code block, a prompt, a tool's input or output:
// SelectableText.qml); Ctrl+C copies the selection. Hovering a message
// shows a copy button for the whole message (a reply as its markdown
// source, a tool call as its line, input and output), and a reply's code
// blocks have their own. Only those and Ctrl+C write the clipboard. A click
// into the text gives it the keyboard (for Ctrl+C); Esc gives it back to the
// reply box through requestReleased, as does a click in the box.
//
// A session started from project intake (#149: `fromIntake`, its brief
// records the conversation) shows its first prompt as its brief, marked
// and folded (BriefBubble.qml). Design notes a prompt carried show as
// cards under its text, not as the <design-notes> block (PromptNotes.qml);
// an approval from the approve bar (#386) with a green "◧ approved
// settings.html · rev 3" line over its text, not its <design-approved>
// marker;
// review notes likewise, not as the <review-notes> block
// (PromptReviewNotes.qml). strata's notes on intake's cards (a GitHub
// write approved or declined, a proposal closed) show as lines under the
// prompt (ReceiptLine.qml), not as their blocks; a filed issue's line
// offers a session for it, through the window (`issueSession`,
// `issueStarting`, the receipt* signals).
import QtQuick
import ".."

Item {
    id: root

    required property string agentId
    // The agentRequests part's entries for this agent, by id (as a string).
    required property var pending
    // The session was started from project intake: its first prompt is
    // its brief.
    property bool fromIntake: false
    // A waiting plan's state, from the window (RequestCard's): whether it
    // is the shown design, its unsent notes, and the follow-ups Approve
    // asks for.
    property bool planShown: false
    property int planNotes: 0
    property var planFollowUps: null
    // For a receipt's filed issue n: the session open for it ("": none),
    // and whether one is being started. The window's, read in bindings.
    property var issueSession: n => ""
    property var issueStarting: n => false
    // Agent `id`, if it is open in this window, else "": a started
    // proposal's receipt goes to it.
    property var liveSession: id => ""
    // Agent `id`'s live {title, state, review} if it is open in this
    // window, else null: a session reference's tip says how it is now.
    property var sessionInfo: id => null

    // The session references (`@session:<branch>`) in a prompt's `text`
    // that strata told the agent about (`refs`, the item's sessionRefs):
    // [{start, end, agent, title, state, branch}]. The same rule the reply
    // box and strata-core find them by (agents/session_refs.rs).
    function refRanges(text, refs) {
        if (!refs || refs.length === 0)
            return [];
        const out = [];
        const re = /@session:([A-Za-z0-9._\/+-]+)/g;
        let m;
        while ((m = re.exec(text)) !== null) {
            if (m.index > 0 && !/[\s(]/.test(text[m.index - 1]))
                continue;
            const branch = m[1].replace(/\.+$/, "");
            const ref = refs.find(r => r.branch === branch);
            if (!ref)
                continue;
            out.push({
                start: m.index,
                end: m.index + "@session:".length + branch.length,
                agent: ref.agent,
                title: ref.title,
                state: ref.state,
                branch: branch
            });
        }
        return out;
    }

    // `ranges` as syntax spans over `total` characters (SelectableText's
    // `runs`), or null for none.
    function refRuns(total, ranges) {
        if (ranges.length === 0)
            return null;
        const out = [];
        let at = 0;
        for (const r of ranges) {
            if (r.start > at)
                out.push([r.start - at, ""]);
            out.push([r.end - r.start, "session"]);
            at = r.end;
        }
        if (total > at)
            out.push([total - at, ""]);
        return out;
    }

    // A reference's tip: its title, how it is now (or ended), and the key.
    function refTip(ref) {
        const live = sessionInfo(ref.agent);
        const state = live ? live.state : "ended";
        const word = ({
                running: "working",
                needs_permission: "needs you",
                waiting_input: "needs you",
                done: live && live.review ? "done · review" : "done",
                failed: "failed",
                idle: "idle",
                ended: "ended"
            })[state] ?? state;
        return (live ? live.title : ref.title) + " · " + word + " · Ctrl+click " + (live ? "go to session" : "closed sessions");
    }

    // What the conversation has cost so far (the last turn result's
    // running total, an estimate; -1 before any) and how many prompts it
    // has had, for the project tab's header.
    property real spentUsd: -1
    property int prompts: 0
    // The first prompt's key, when the history starts at the beginning.
    property string firstPrompt: ""
    // The newest prompt's key: only its receipts start a session in one
    // click (ReceiptLine.qml's `fresh`).
    property string lastPrompt: ""
    // The uuids its prompts were sent with: a queued reply (`live.queued`)
    // listed here has reached the conversation. Read with `rev`.
    property var delivered: ({})

    // The agent was forgotten (agent.messages.ended).
    property bool ended: false
    property string error: ""
    property int omitted: 0

    // The items shown, by key, and what folds into them: tool results by
    // toolUseId, request outcomes by request id. Rows hold only keys (a
    // ListModel would turn nested objects into models of their own); `rev`
    // is bumped when a map changes, for the bindings that read them.
    property var items: ({})
    property var results: ({})
    property var outcomes: ({})
    // Where a request was answered, when not at the desk ("phone").
    property var vias: ({})
    // Held messages from other sessions (`peerHeld`), by key: how each
    // ended (its `peerHeldClosed`), the ones put away ("Leave held"), the
    // ones being delivered, and why a delivery failed.
    property var heldOutcomes: ({})
    property var heldAway: ({})
    property var delivering: ({})
    property var heldErrors: ({})
    property var expanded: ({})
    // key => whether that part of a row (`<row>:<part>`) is open, read in
    // bindings; Markdown's `isOpen` for row `row`.
    function partOpen(row) {
        return part => root.rev >= 0 && !!root.expanded[row + ":" + part];
    }
    // A prompt longer than `foldLines` lines of body text folds to `keepLines`.
    readonly property int foldLines: 20
    readonly property int keepLines: 12

    FontMetrics {
        id: bodyMetrics

        font: Theme.body
    }
    property var full: ({})
    property int rev: 0
    property string subscribed: ""

    // Long sessions keep only the newest rows.
    readonly property int maxRows: 1000

    signal requestReleased
    // A plan card's Approve and Keep planning: the window answers them,
    // with the reply box's text; and a follow-up's chip clicked.
    signal approvePlan(var id)
    signal keepPlanning(var id)
    signal planFollowUpToggled(string which)
    signal receiptStartSession(int issue, string repo)
    // `fresh`: the line is on the newest prompt.
    signal receiptEditSession(int issue, string repo, bool fresh)
    signal receiptOpenSession(string agent)
    // Ctrl+click on a session reference in a prompt: `live` when the
    // session is open in this window.
    signal openSessionRef(string agent, bool live)
    signal receiptOpenUrl(string url)

    ListModel {
        id: rows
    }

    function reset() {
        rows.clear();
        items = {};
        results = {};
        outcomes = {};
        vias = {};
        heldOutcomes = {};
        heldAway = {};
        delivering = {};
        heldErrors = {};
        expanded = {};
        full = {};
        omitted = 0;
        spentUsd = -1;
        prompts = 0;
        firstPrompt = "";
        lastPrompt = "";
        delivered = {};
        rev++;
    }

    // Subscribes to agentId's conversation (again, when `force`: a fresh
    // history), and leaves the one shown before. Subscribing again to the
    // same agent replaces the subscription; it is never unsubscribed first,
    // since calls on one connection may run in either order.
    function subscribe(force) {
        if (subscribed === agentId && !force)
            return;
        if (subscribed && subscribed !== agentId)
            StrataState.call("agent.messages.unsubscribe", { id: subscribed });
        reset();
        ended = false;
        error = "";
        stale = false;
        subscribed = agentId;
        if (!agentId)
            return;
        StrataState.call("agent.messages.subscribe", { id: agentId }, err => {
            if (err && subscribed === agentId)
                error = err.message;
        });
    }

    onAgentIdChanged: subscribe()
    Component.onCompleted: subscribe()
    Component.onDestruction: {
        if (subscribed)
            StrataState.call("agent.messages.unsubscribe", { id: subscribed });
    }

    // Adds an item; true when it made a row.
    function add(item) {
        if (!item || typeof item.kind !== "string")
            return false;
        switch (item.kind) {
        case "toolResult":
            results[item.toolUseId] = item;
            rev++;
            return false;
        case "requestClosed":
            outcomes[String(item.requestId)] = item.outcome;
            if (typeof item.via === "string")
                vias[String(item.requestId)] = item.via;
            rev++;
            return false;
        case "peerHeldClosed":
            // Folds into its card; a line of its own when there is none
            // (held before this history began).
            if (items["held:" + item.key] !== undefined) {
                heldOutcomes[item.key] = item.outcome;
                delete delivering[item.key];
                rev++;
                return false;
            }
            break;
        case "peerMessage":
        case "peerHeld":
        case "prompt":
        case "reply":
        case "toolCall":
        case "interrupted":
        case "notice":
        case "commandOutput":
        case "request":
        case "result":
            break;
        default:
            // A kind added later: skip it, as the protocol says.
            return false;
        }
        const key = String(item.id);
        if (items[key] !== undefined)
            return false;
        items[key] = item;
        if (item.kind === "prompt") {
            if (prompts === 0 && omitted === 0)
                firstPrompt = key;
            lastPrompt = key;
            prompts++;
            if (typeof item.uuid === "string") {
                delivered[item.uuid] = true;
                rev++;
            }
        } else if (item.kind === "result" && typeof item.costUsd === "number") {
            spentUsd = item.costUsd;
        }
        rows.append({ key: key, kind: item.kind });
        while (rows.count > maxRows) {
            delete items[rows.get(0).key];
            rows.remove(0);
            omitted++;
        }
        return true;
    }

    // The view follows the end until the user scrolls away from it, and
    // again once they scroll back to it. While it follows, a new row, or
    // any change of the content's height (new rows settling, text wrapping
    // to a new width, a card changing, the view resized), moves it to the
    // end again. A row the user opens or closes (a tool call, "Show all")
    // is the exception: that change is `held`, so the row's line stays
    // where it was clicked, and then the view follows if it is at the end:
    // opened, the row leaves it short of the end, so it stops following
    // and what was opened can be read; folded again, it follows on.
    property bool pinned: true

    Timer {
        id: held

        interval: 300
        onTriggered: {
            if (!list.moving)
                root.pinned = list.atYEnd;
        }
    }

    function hold() {
        held.restart();
    }

    function toEnd() {
        // Scrolled away since this was queued.
        if (!pinned)
            return;
        list.positionViewAtEnd();
        // positionViewAtEnd stops short of the bottom margin, where a
        // scroll to the end stops (and atYEnd is true).
        list.contentY = Math.max(list.contentY, list.originY + list.contentHeight + list.bottomMargin - list.height);
    }

    // The content's or the view's height changed with the view still.
    function refollow() {
        if (pinned && !held.running)
            Qt.callLater(root.toEnd);
    }

    // Adds an item with `fn`, which says whether it made a row: only a new
    // row moves the view, not a result or outcome folded into one.
    function follow(fn) {
        if (rows.count === 0)
            pinned = true;
        if (fn() && pinned)
            Qt.callLater(root.toEnd);
    }

    Connections {
        target: StrataState

        function onEvent(method, params) {
            if (!params || params.agent !== root.agentId || !root.agentId)
                return;
            if (method === "agent.messages.history") {
                root.reset();
                root.omitted = params.omitted ?? 0;
                for (const item of params.items ?? [])
                    root.add(item);
                root.pinned = true;
                held.stop();
                Qt.callLater(root.toEnd);
            } else if (method === "agent.message") {
                root.follow(() => root.add(params.item));
            } else if (method === "agent.messages.ended") {
                root.ended = true;
                root.subscribed = "";
            }
        }

        // Reconnected (subscriptions went with the old connection), or
        // resynced after lagging: subscribe again for a fresh history.
        // One not `active` (a tab not shown) waits until it is, so a
        // window of kept tabs does not ask for every history at once.
        function onResynced() {
            if (!root.agentId || root.ended)
                return;
            if (root.active)
                root.subscribe(true);
            else
                root.stale = true;
        }
    }

    // Shown, or about to be: false holds a resync's fresh history back
    // until it is (`stale` until then).
    property bool active: true
    property bool stale: false

    onActiveChanged: {
        if (active && stale && agentId && !ended)
            subscribe(true);
    }

    // Opening or closing a row is the user's: the view stays where it is.
    function toggle(key) {
        hold();
        expanded[key] = !expanded[key];
        rev++;
    }

    function fetchFull(toolUseId) {
        StrataState.call("agent.messages.full", { id: agentId, toolUseId: toolUseId }, (err, result) => {
            hold();
            full[toolUseId] = err ? { error: err.message } : result;
            rev++;
        });
    }

    // The line for what strata added to a prompt (its `strata`); "" when
    // it added nothing.
    function strataLine(kind) {
        switch (kind) {
        case undefined:
        case null:
        case "":
            return "";
        case "resumed":
            return "↻ Resumed: project state refreshed";
        case "parked":
            return "Parked: asked for a title and brief";
        case "idle":
            return "Parked after 4 hours idle";
        default:
            return "strata added context";
        }
    }

    // The last part of a path.
    function fileName(path) {
        const parts = (path ?? "").split("/").filter(s => s);
        return parts.length > 0 ? parts[parts.length - 1] : "";
    }

    // The design tools the sidecar gives a hosted agent (#131) show as one
    // mauve line, "◧ design_open settings.html", rather than the generic
    // one; "" for any other tool.
    function designLine(item) {
        const name = item.tool ?? "";
        if (name === "mcp__strata__design_close")
            return "design_close";
        if (name !== "mcp__strata__design_open")
            return "";
        const path = item.input && typeof item.input.path === "string" ? item.input.path : "";
        const parts = path.split("/").filter(s => s);
        return "design_open" + (parts.length > 0 ? " " + parts[parts.length - 1] : "");
    }

    // A tool call's input as its copy button gives it: as ToolDetail's
    // `inputText`, without building one.
    function pretty(value) {
        if (value === undefined || value === null)
            return "";
        if (typeof value === "string")
            return value;
        try {
            return JSON.stringify(value, null, 2);
        } catch (e) {
            return String(value);
        }
    }

    // A message from another session, held: why, in words, from Claude
    // Code's `cause`.
    function heldWhy(held) {
        const causes = {
            "mode-mismatch": "It comes from a session in a different permission mode.",
            "no-mode-asserted": "Its sender didn't say which permission mode it runs in.",
            "bypass-default": "This session bypasses permission prompts.",
            "mode-unknown": "This session's permission mode isn't known yet.",
            "explicit-setting": "crossSessionInbound is set to hold.",
            "managed-setting": "Managed settings set crossSessionInbound to hold.",
            "repo-setting": "This project's settings set crossSessionInbound to hold.",
            "invalid-setting": "crossSessionInbound has an invalid value."
        };
        let why = causes[held.cause ?? ""] ?? "This session's settings hold messages from other sessions.";
        if (held.expires)
            why += " Unless it is delivered, Claude Code drops it in a few minutes.";
        if (held.canDeliver === false)
            why += " It can't be delivered from here: change the setting to let it in.";
        return why;
    }

    // How a held message ended, as one line.
    function heldEnd(from, outcome) {
        const who = "Message from " + from;
        switch (outcome) {
        case "delivered":
            return "✉ " + who + " delivered.";
        case "expired":
            return "✗ " + who + " expired before it was delivered.";
        case "refused":
            return "✗ " + who + " was refused.";
        case "discarded":
            return "✗ " + who + " was discarded.";
        case "ended":
            return "✗ " + who + " went with its session, undelivered.";
        default:
            return "✗ " + who + " was dropped.";
        }
    }

    // Delivers the held message `key` (agent.held.deliver); its card folds
    // when Claude Code says it was released.
    function deliver(key) {
        delivering[key] = true;
        delete heldErrors[key];
        rev++;
        StrataState.call("agent.held.deliver", { id: agentId, key: key }, (err, result) => {
            const outcome = result?.outcome ?? "";
            if (err)
                heldErrors[key] = err.message;
            else if (outcome === "not-decidable")
                heldErrors[key] = "A setting holds it now: it stays held.";
            else if (outcome === "waiting")
                heldErrors[key] = "It will be delivered when the session has room for it.";
            if (err || outcome === "not-decidable")
                delete delivering[key];
            rev++;
        });
    }

    function clock(ms) {
        return typeof ms === "number" ? Qt.formatTime(new Date(ms), Theme.clockFormat) : "";
    }

    function money(usd) {
        return typeof usd === "number" ? "$" + usd.toFixed(2) : "";
    }

    ListView {
        id: list

        anchors.fill: parent
        topMargin: Theme.spaceL
        bottomMargin: Theme.spaceL
        spacing: Theme.spaceM
        clip: true
        model: rows
        boundsBehavior: Flickable.StopAtBounds
        // Scrolling (a drag, a flick or the wheel) unpins the view; ending
        // at the end pins it again.
        onMovementStarted: root.pinned = false
        onMovementEnded: root.pinned = atYEnd
        onContentHeightChanged: {
            if (!moving)
                root.refollow();
        }
        // The view itself got shorter or taller (a card above the reply box).
        onHeightChanged: {
            if (!moving)
                root.refollow();
        }
        // Delegates are not recycled while near the view, so expanded tool
        // calls and half-typed reasons survive scrolling a little.
        cacheBuffer: Math.max(0, height * 2)

        header: Text {
            visible: root.omitted > 0 || root.error !== "" || root.ended
            width: list.width
            height: visible ? implicitHeight + Theme.spaceM : 0
            leftPadding: Theme.spaceL + Theme.spaceXs
            rightPadding: leftPadding
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: root.error !== "" ? root.error : root.ended ? "This agent was forgotten." : root.omitted + " earlier messages are not shown."
            color: root.error !== "" ? Theme.error : Theme.text3
            font: Theme.hint
        }

        delegate: Item {
            id: row

            required property string key
            required property string kind

            readonly property var item: root.items[key] ?? ({})
            readonly property real inner: list.width - 2 * (Theme.spaceL + Theme.spaceXs)

            width: list.width
            height: loader.height
            // The pointer is over the message: its copy button shows.
            readonly property bool hovered: hover.hovered

            HoverHandler {
                id: hover
            }

            Loader {
                id: loader

                x: Theme.spaceL + Theme.spaceXs
                width: row.inner
                sourceComponent: ({
                        prompt: promptRow,
                        reply: replyRow,
                        toolCall: toolRow,
                        interrupted: noteRow,
                        notice: noticeRow,
                        commandOutput: commandOutputRow,
                        request: requestRow,
                        result: noteRow,
                        peerMessage: peerRow,
                        peerHeld: heldRow,
                        peerHeldClosed: heldClosedRow
                    })[row.kind] ?? null
            }

            // What you asked, on the right; a brief from intake marked
            // as one. What it carried (#235) shows as chips above it:
            // names and sizes, never an image. What strata added to it
            // (`strata`: a resumed idea's snapshot, a request to park;
            // `receipts`: its notes on intake's cards) is quiet lines
            // under it, or all there is when strata sent it alone. One
            // typed on the phone says so under it.
            Component {
                id: promptRow

                Item {
                    readonly property bool brief: root.fromIntake && row.key === root.firstPrompt
                    readonly property var attached: row.item.attachments ?? []
                    readonly property string strata: root.strataLine(row.item.strata)
                    readonly property var receipts: row.item.receipts ?? []
                    // Typed on the phone (strata-remote, via: "phone").
                    readonly property bool fromPhone: row.item.via === "phone"
                    readonly property bool hasBelow: strata !== "" || receipts.length > 0 || fromPhone
                    readonly property real chipsHeight: attached.length > 0 ? sentChips.implicitHeight + (bubble.visible ? Theme.spaceXs : 0) : 0
                    // The chips and bubble, above strata's lines.
                    readonly property real above: brief ? briefBubble.height : chipsHeight + (bubble.visible ? bubble.height : 0)

                    width: row.inner
                    height: above + (hasBelow ? (above > 0 ? Theme.spaceXs : 0) + below.implicitHeight : 0)

                    AttachmentChips {
                        id: sentChips

                        visible: !parent.brief && parent.attached.length > 0
                        anchors.right: parent.right
                        width: row.inner * 0.8
                        attachments: parent.attached
                        alignRight: true
                    }

                    BriefBubble {
                        id: briefBubble

                        visible: parent.brief
                        anchors.right: parent.right
                        maxWidth: row.inner * 0.8
                        text: row.item.text ?? ""
                        blocks: row.item.blocks ?? []
                        truncated: row.item.truncated === true
                        open: root.rev >= 0 && !!root.expanded[row.key]
                        onToggle: root.toggle(row.key)
                        onEscaped: root.requestReleased()
                    }

                    Rectangle {
                        id: bubble

                        // The design and review notes it carried, as cards
                        // under the text (PromptNotes.qml,
                        // PromptReviewNotes.qml); a prompt of notes alone
                        // has no text.
                        readonly property var notes: row.item.designNotes ?? null
                        readonly property var reviewNotes: row.item.reviewNotes ?? null
                        // The design it approved (the approve bar, #386):
                        // a green line over the text.
                        readonly property var approved: row.item.designApproved ?? null
                        readonly property bool anyNotes: notes !== null || reviewNotes !== null
                        readonly property bool hasText: !anyNotes || (row.item.text ?? "") !== ""
                        // Its text as markdown (strata-core's blocks); a
                        // command, or a prompt from an older strata-core,
                        // has none and is plain text.
                        readonly property var blocks: row.item.blocks ?? []
                        readonly property bool rendered: hasText && blocks.length > 0
                        readonly property real textWidth: rendered ? promptMarkdown.naturalWidth : promptText.implicitWidth
                        readonly property var hoveredRef: rendered ? promptMarkdown.hoveredRef : promptText.hoveredRef
                        readonly property real widest: row.inner * 0.8 - 2 * Theme.spaceM
                        // The text's height, its code blocks folded, and
                        // whether that is long enough to fold it all.
                        readonly property real textHeight: rendered ? promptMarkdown.implicitHeight - promptMarkdown.openExtra : promptText.implicitHeight
                        readonly property real keptHeight: root.keepLines * bodyMetrics.height
                        readonly property bool folds: hasText && textHeight > root.foldLines * bodyMetrics.height
                        readonly property bool open: root.rev >= 0 && !!root.expanded[row.key + ":all"]
                        readonly property int hiddenLines: Math.max(1, Math.round((textHeight - keptHeight) / bodyMetrics.height))

                        // Attachments or strata's lines alone: no bubble.
                        visible: !parent.brief && (anyNotes || (row.item.text ?? "") !== "" || (parent.attached.length === 0 && !parent.hasBelow))
                        anchors.right: parent.right
                        y: parent.chipsHeight
                        width: (anyNotes ? widest : Math.min(Math.max(textWidth, approvedLine.visible ? approvedLine.implicitWidth : 0), widest)) + 2 * Theme.spaceM
                        height: content.implicitHeight + 2 * Theme.spaceS
                        radius: Theme.radiusCard
                        color: Theme.surfaceHigh

                        Column {
                            id: content

                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: bubble.widest
                            spacing: Theme.spaceS

                            Text {
                                id: approvedLine

                                objectName: "approvedLine"
                                visible: bubble.approved !== null
                                width: Math.min(implicitWidth, bubble.widest)
                                elide: Text.ElideMiddle
                                textFormat: Text.PlainText
                                text: bubble.approved ? "◧ approved " + root.fileName(bubble.approved.file) + " · rev " + bubble.approved.rev : ""
                                color: Theme.ok
                                font: Theme.hint
                            }

                            // Folded, its first lines; the rest is there,
                            // clipped, so selecting and copying give it all.
                            Item {
                                id: promptBody

                                objectName: "promptBody"
                                visible: bubble.hasText
                                width: bubble.rendered ? bubble.widest : promptText.width
                                height: bubble.folds && !bubble.open ? bubble.keptHeight : bubble.rendered ? promptMarkdown.implicitHeight : promptText.implicitHeight
                                clip: bubble.folds && !bubble.open

                                SelectableText {
                                    id: promptText

                                    visible: bubble.hasText && !bubble.rendered
                                    width: Math.min(implicitWidth, bubble.widest)
                                    content: (row.item.text ?? "") + (row.item.truncated ? " …" : "")
                                    // Its session references, in the accent.
                                    refs: root.refRanges(row.item.text ?? "", row.item.sessionRefs)
                                    runs: root.refRuns(promptText.content.length, promptText.refs)
                                    onRefActivated: ref => root.openSessionRef(ref.agent, root.sessionInfo(ref.agent) !== null)
                                    onEscaped: root.requestReleased()
                                }

                                Markdown {
                                    id: promptMarkdown

                                    objectName: "promptMarkdown"
                                    visible: bubble.rendered
                                    width: bubble.widest
                                    blocks: bubble.rendered ? bubble.blocks : []
                                    text: (row.item.text ?? "") + (row.item.truncated ? " …" : "")
                                    findRefs: text => root.refRanges(text, row.item.sessionRefs)
                                    isOpen: root.partOpen(row.key)
                                    onFoldToggled: key => root.toggle(row.key + ":" + key)
                                    onRefActivated: ref => root.openSessionRef(ref.agent, root.sessionInfo(ref.agent) !== null)
                                    onEscaped: root.requestReleased()
                                }

                                Rectangle {
                                    visible: bubble.folds && !bubble.open
                                    anchors.bottom: parent.bottom
                                    width: parent.width
                                    height: 2 * bodyMetrics.height
                                    gradient: Gradient {
                                        GradientStop {
                                            position: 0
                                            color: Qt.rgba(Theme.surfaceHigh.r, Theme.surfaceHigh.g, Theme.surfaceHigh.b, 0)
                                        }
                                        GradientStop {
                                            position: 1
                                            color: Theme.surfaceHigh
                                        }
                                    }
                                }
                            }

                            Text {
                                id: promptFold

                                objectName: "promptFold"
                                visible: bubble.folds
                                textFormat: Text.PlainText
                                text: bubble.open ? "Show less" : "Show " + bubble.hiddenLines + (bubble.hiddenLines === 1 ? " more line" : " more lines")
                                color: promptFoldArea.containsMouse ? Theme.text2 : Theme.text3
                                font: Theme.label

                                MouseArea {
                                    id: promptFoldArea

                                    anchors.fill: parent
                                    anchors.margins: -Theme.spaceXs
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.toggle(row.key + ":all")
                                }
                            }

                            // The blocks have no " …" of their own.
                            Text {
                                objectName: "promptCut"
                                visible: bubble.rendered && row.item.truncated === true
                                textFormat: Text.PlainText
                                text: "Cut short."
                                color: Theme.text3
                                font: Theme.hint
                            }

                            PromptNotes {
                                visible: bubble.notes !== null
                                width: bubble.widest
                                sent: bubble.notes
                                onEscaped: root.requestReleased()
                            }

                            PromptReviewNotes {
                                visible: bubble.reviewNotes !== null
                                width: bubble.widest
                                sent: bubble.reviewNotes
                                onEscaped: root.requestReleased()
                            }
                        }
                    }

                    // The tip of the session reference under the pointer,
                    // over the row above (it takes no room of its own).
                    Rectangle {
                        objectName: "refTip"
                        visible: bubble.hoveredRef !== null
                        z: 3
                        anchors.right: bubble.right
                        anchors.bottom: bubble.top
                        anchors.bottomMargin: Theme.spaceXs
                        width: Math.min(refTipText.implicitWidth + 2 * Theme.spaceS, row.inner * 0.8)
                        height: refTipText.implicitHeight + Theme.spaceXs * 2
                        radius: Theme.radiusRow
                        color: Theme.surface
                        border.width: Theme.hairline
                        border.color: Theme.surfaceHigh

                        Text {
                            id: refTipText

                            x: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            width: parent.width - 2 * x
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: bubble.hoveredRef ? root.refTip(bubble.hoveredRef) : ""
                            color: Theme.text2
                            font: Theme.hint
                        }
                    }

                    Column {
                        id: below

                        readonly property var receipts: parent.receipts

                        visible: parent.hasBelow
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        width: row.inner * 0.8
                        spacing: Theme.spaceXs

                        Text {
                            objectName: "fromPhoneLine"
                            visible: below.parent.fromPhone
                            anchors.right: parent.right
                            textFormat: Text.PlainText
                            text: "from phone"
                            color: Theme.warn
                            font: Theme.hint
                        }

                        Text {
                            id: strataLine

                            visible: text !== ""
                            anchors.right: parent.right
                            width: Math.min(implicitWidth, parent.width)
                            wrapMode: Text.Wrap
                            textFormat: Text.PlainText
                            text: below.parent.strata
                            color: Theme.text3
                            font: Theme.hint
                        }

                        Repeater {
                            model: below.receipts

                            ReceiptLine {
                                required property var modelData
                                readonly property int issue: modelData.created === true ? modelData.number ?? 0 : 0

                                anchors.right: parent.right
                                width: Math.min(implicitWidth, below.width)
                                receipt: modelData
                                fresh: row.key === root.lastPrompt
                                sessionAgent: issue > 0 ? root.issueSession(issue) : modelData.status === "proposal_started" ? root.liveSession(modelData.agent ?? "") : ""
                                startingSession: issue > 0 && root.issueStarting(issue)
                                onStartSession: (n, repo) => root.receiptStartSession(n, repo)
                                onEditSession: (n, repo) => root.receiptEditSession(n, repo, fresh)
                                onOpenSession: agent => root.receiptOpenSession(agent)
                                onOpenUrl: url => root.receiptOpenUrl(url)
                            }
                        }
                    }

                    CopyButton {
                        anchors.right: parent.brief ? briefBubble.left : bubble.left
                        anchors.rightMargin: Theme.spaceS
                        anchors.verticalCenter: parent.brief ? parent.verticalCenter : bubble.verticalCenter
                        opacity: (row.hovered || done) && (row.item.text ?? "") !== "" ? 1 : 0
                        enabled: opacity > 0
                        payload: row.item.text ?? ""
                    }
                }
            }

            // The agent's text, as markdown (Markdown.qml).
            Component {
                id: replyRow

                Column {
                    width: row.inner * 0.92
                    spacing: Theme.spaceXs

                    Markdown {
                        width: parent.width
                        blocks: row.item.blocks ?? []
                        text: (row.item.text ?? "") + (row.item.truncated ? " …" : "")
                        isOpen: root.partOpen(row.key)
                        onFoldToggled: key => root.toggle(row.key + ":" + key)
                        onEscaped: root.requestReleased()
                    }

                    // Under the reply, always taking its room so that nothing
                    // moves when the button shows. The reply's own text is
                    // its markdown source.
                    CopyButton {
                        label: "copy message"
                        opacity: row.hovered || done ? 1 : 0
                        enabled: opacity > 0
                        payload: row.item.text ?? ""
                    }
                }
            }

            // A tool call: one line, ✓ / ✗ / … for done, failed, running.
            // Click to see its input and output.
            Component {
                id: toolRow

                Column {
                    id: tool

                    readonly property var result: root.rev >= 0 ? root.results[row.item.toolUseId] ?? null : null
                    readonly property bool open: root.rev >= 0 && !!root.expanded[row.key]
                    readonly property var whole: root.rev >= 0 ? root.full[row.item.toolUseId] ?? null : null
                    readonly property string design: root.designLine(row.item)
                    // A message to another session or a sub-agent.
                    readonly property bool send: row.item.tool === "SendMessage"
                    // What the expanded call shows: the whole call once
                    // fetched, else the stream's.
                    readonly property var source: whole && !whole.error ? whole : row.item
                    readonly property bool wholeOutput: !!whole && !whole.error && typeof whole.output === "string"
                    readonly property bool hasOutput: !!result || wholeOutput
                    readonly property string output: wholeOutput ? whole.output : result ? result.output ?? "" : ""

                    width: row.inner
                    spacing: Theme.spaceXs

                    // The line itself; a click folds or unfolds it. A
                    // MouseArea never takes keyboard focus.
                    Item {
                        width: parent.width
                        height: line.implicitHeight

                        Row {
                            id: line

                            width: parent.width
                            spacing: Theme.spaceS

                            Text {
                                id: mark

                                textFormat: Text.PlainText
                                text: tool.result && tool.result.isError ? "✗" : tool.design !== "" ? "◧" : tool.send ? "✉" : !tool.result ? "…" : "✓"
                                color: tool.result && tool.result.isError ? Theme.error : tool.design !== "" ? Theme.attention : tool.send || !tool.result ? Theme.accent : Theme.ok
                                font: Theme.hint
                            }

                            Text {
                                width: parent.width - mark.width - parent.spacing
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                text: tool.design !== "" ? tool.design : row.item.summary ?? row.item.tool ?? ""
                                color: tool.design !== "" ? Theme.attention : tool.open ? Theme.text2 : Theme.text3
                                font: Theme.hint
                            }
                        }

                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.toggle(row.key)
                        }

                        // Over the end of the line: the line, then the whole
                        // input and the output as shown, folded or not. Made
                        // only while the button shows, so a folded call
                        // costs nothing for it.
                        CopyButton {
                            anchors.right: parent.right
                            anchors.verticalCenter: parent.verticalCenter
                            opacity: row.hovered || done ? 1 : 0
                            enabled: opacity > 0
                            payload: enabled ? [row.item.summary ?? row.item.tool ?? "", root.pretty(tool.source.input), tool.hasOutput ? tool.output : ""].filter(s => s !== "").join("\n\n") : ""
                        }
                    }

                    // Expanded: the input, then the output.
                    Rectangle {
                        visible: tool.open
                        width: parent.width
                        height: visible ? detail.implicitHeight + 2 * Theme.spaceS : 0
                        radius: Theme.radiusRow
                        color: Theme.surface

                        Column {
                            id: detail

                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: parent.width - 2 * Theme.spaceM
                            spacing: Theme.spaceS

                            // Its code fields highlighted, the rest of the
                            // input as JSON, then the output. Built only
                            // while the call is open: a folded call is one
                            // line, and building every call's detail made
                            // a long conversation slow to show.
                            Loader {
                                width: parent.width
                                active: tool.open
                                sourceComponent: ToolDetail {
                                    input: tool.source.input
                                    code: tool.source.code ?? []
                                    messageBlocks: row.item.messageBlocks ?? null
                                    hasOutput: tool.hasOutput
                                    output: tool.output
                                    outputSpans: tool.wholeOutput ? tool.whole.spans ?? null : tool.result ? tool.result.spans ?? null : null
                                    isError: tool.wholeOutput ? tool.whole.isError === true : !!tool.result && tool.result.isError === true
                                    onEscaped: root.requestReleased()
                                }
                            }

                            // Cut short for the stream: fetch it whole.
                            Row {
                                visible: !tool.whole && (row.item.truncated || (tool.result && tool.result.truncated))
                                spacing: Theme.spaceS

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    textFormat: Text.PlainText
                                    text: "Cut short."
                                    color: Theme.text3
                                    font: Theme.hint
                                }

                                ChatButton {
                                    label: "Show all"
                                    onClicked: root.fetchFull(row.item.toolUseId)
                                }
                            }

                            Text {
                                visible: !!tool.whole && (!!tool.whole.error || tool.whole.truncated === true)
                                width: parent.width
                                wrapMode: Text.Wrap
                                textFormat: Text.PlainText
                                text: tool.whole ? tool.whole.error ?? "Still cut short: too large to show whole." : ""
                                color: Theme.text3
                                font: Theme.hint
                            }
                        }
                    }
                }
            }

            // A permission request or question, answered here or elsewhere.
            Component {
                id: requestRow

                RequestCard {
                    width: row.inner
                    request: row.item.request ?? ({})
                    agentId: root.agentId
                    pending: root.pending[String(row.item.request?.id)] !== undefined
                    outcome: root.rev >= 0 ? root.outcomes[String(row.item.request?.id)] ?? "" : ""
                    via: root.rev >= 0 ? root.vias[String(row.item.request?.id)] ?? "" : ""
                    planShown: root.planShown
                    planNotes: root.planNotes
                    followUps: root.planFollowUps
                    onReleased: root.requestReleased()
                    onApprovePlan: root.approvePlan(request.id)
                    onKeepPlanning: root.keepPlanning(request.id)
                    onFollowUpToggled: which => root.planFollowUpToggled(which)
                }
            }

            // A finished background task, a compaction's summary, or a
            // message from elsewhere: one quiet line, clicked open to its
            // details.
            Component {
                id: noticeRow

                Column {
                    id: notice

                    readonly property bool open: root.rev >= 0 && !!root.expanded[row.key]
                    readonly property string detail: row.item.detail ?? ""
                    readonly property bool markdown: Array.isArray(row.item.blocks) && row.item.blocks.length > 0

                    width: row.inner
                    spacing: Theme.spaceXs

                    Item {
                        width: parent.width
                        height: noticeLine.implicitHeight

                        Text {
                            id: noticeLine

                            width: parent.width
                            wrapMode: Text.Wrap
                            textFormat: Text.PlainText
                            text: (row.item.text ?? "") + (row.item.truncated && !notice.markdown ? " …" : "")
                            color: row.item.status === "failed" ? Theme.error : row.item.status === "warn" ? Theme.warn : Theme.text3
                            font: Theme.hint
                        }

                        MouseArea {
                            anchors.fill: parent
                            enabled: notice.detail !== ""
                            cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                            onClicked: root.toggle(row.key)
                        }
                    }

                    Rectangle {
                        visible: notice.open && notice.detail !== ""
                        width: parent.width
                        height: visible ? (notice.markdown ? (noticeMarkdown.item?.implicitHeight ?? 0) : noticeDetail.implicitHeight) + 2 * Theme.spaceS + (cutNote.visible ? cutNote.implicitHeight : 0) : 0
                        radius: Theme.radiusRow
                        color: Theme.surface

                        SelectableText {
                            id: noticeDetail

                            visible: !notice.markdown
                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: parent.width - 2 * Theme.spaceM
                            wrapMode: TextEdit.WrapAnywhere
                            content: notice.detail
                            color: Theme.text2
                            font: Theme.hint
                            onEscaped: root.requestReleased()
                        }

                        // A sub-agent's report: markdown, as replies are.
                        Loader {
                            id: noticeMarkdown

                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: parent.width - 2 * Theme.spaceM
                            active: notice.markdown && notice.open
                            sourceComponent: Markdown {
                                blocks: row.item.blocks
                                text: notice.detail
                                onEscaped: root.requestReleased()
                            }
                        }

                        Text {
                            id: cutNote

                            visible: row.item.truncated === true && notice.markdown
                            anchors.bottom: parent.bottom
                            anchors.bottomMargin: Theme.spaceS
                            x: Theme.spaceM
                            textFormat: Text.PlainText
                            text: "Cut short."
                            color: Theme.text3
                            font: Theme.hint
                        }
                    }
                }
            }

            // A message from another session: a card on the left, its
            // sender and first line, clicked open to the whole message (as
            // markdown) and the address a reply goes to.
            Component {
                id: peerRow

                Item {
                    id: peer

                    readonly property bool open: root.rev >= 0 && !!root.expanded[row.key]
                    readonly property string body: row.item.text ?? ""
                    readonly property string first: {
                        const line = body.split("\n").find(l => l.trim() !== "") ?? "";
                        return line.trim() + (body.trim().indexOf("\n") >= 0 ? " …" : "");
                    }

                    width: row.inner
                    height: card.height

                    Rectangle {
                        id: card

                        width: Math.min(parent.width, Math.max(parent.width * 0.86, 0))
                        height: cardBody.implicitHeight + 2 * Theme.spaceS
                        radius: Theme.radiusRow
                        color: Theme.surface
                        border.width: Theme.hairline
                        border.color: Theme.surfaceHigh

                        // The accent rule down its left side.
                        Rectangle {
                            width: Theme.hairline * 3
                            height: parent.height
                            radius: width / 2
                            color: Theme.accent
                        }

                        Column {
                            id: cardBody

                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: card.width - 2 * Theme.spaceM
                            spacing: Theme.spaceXs

                            Item {
                                width: parent.width
                                height: Math.max(sender.implicitHeight, tag.implicitHeight)

                                Row {
                                    width: parent.width - tag.implicitWidth - Theme.spaceS
                                    spacing: Theme.spaceS

                                    Text {
                                        id: envelope

                                        textFormat: Text.PlainText
                                        text: "✉"
                                        color: Theme.accent
                                        font: Theme.label
                                    }

                                    Text {
                                        id: sender

                                        width: Math.min(implicitWidth, parent.width - envelope.implicitWidth - viaIntake.width - 2 * parent.spacing)
                                        elide: Text.ElideRight
                                        textFormat: Text.PlainText
                                        text: row.item.from ?? "another session"
                                        color: Theme.foreground
                                        font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
                                    }

                                    // Sent by the project's intake on the
                                    // user's Send (#375): strata's own
                                    // attribution, taken out of the text.
                                    Text {
                                        id: viaIntake

                                        objectName: "viaIntake"
                                        visible: row.item.viaIntake === true
                                        width: visible ? implicitWidth : 0
                                        anchors.verticalCenter: parent.verticalCenter
                                        textFormat: Text.PlainText
                                        text: "via intake · sent on your approval"
                                        color: Theme.text3
                                        font: Theme.hint
                                    }
                                }

                                Text {
                                    id: tag

                                    anchors.right: parent.right
                                    anchors.verticalCenter: parent.verticalCenter
                                    textFormat: Text.PlainText
                                    text: (row.item.midTurn ? "mid-turn" : "started a turn") + " · " + root.clock(row.item.at)
                                    color: Theme.text3
                                    font: Theme.hint
                                }

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.toggle(row.key)
                                }
                            }

                            Text {
                                visible: !peer.open
                                width: parent.width
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                text: peer.first
                                color: Theme.text2
                                font: Theme.body

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.toggle(row.key)
                                }
                            }

                            // Built only while open, as a tool call's detail.
                            Loader {
                                width: parent.width
                                active: peer.open
                                visible: active
                                sourceComponent: Column {
                                    spacing: Theme.spaceS

                                    Markdown {
                                        width: parent.width
                                        blocks: row.item.blocks ?? []
                                        text: peer.body + (row.item.truncated ? " …" : "")
                                        onEscaped: root.requestReleased()
                                    }

                                    Item {
                                        width: parent.width
                                        height: Math.max(address.implicitHeight, copy.implicitHeight)

                                        Text {
                                            id: address

                                            width: parent.width - copy.width - Theme.spaceS
                                            anchors.verticalCenter: parent.verticalCenter
                                            elide: Text.ElideMiddle
                                            textFormat: Text.PlainText
                                            text: row.item.address ?? ""
                                            color: Theme.text3
                                            font: Theme.hint
                                        }

                                        CopyButton {
                                            id: copy

                                            anchors.right: parent.right
                                            label: "copy message"
                                            payload: peer.body
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // A message from another session that the session holds back
            // from Claude: mauve, as a request, until it is delivered or
            // dropped, then one quiet line. "Leave held" puts it away (it
            // still holds the message, and the agent still needs you).
            Component {
                id: heldRow

                Item {
                    id: hold

                    readonly property var held: row.item.held ?? ({})
                    readonly property string key: held.key ?? ""
                    readonly property string outcome: root.rev >= 0 ? root.heldOutcomes[key] ?? "" : ""
                    readonly property bool away: root.rev >= 0 && !!root.heldAway[key]
                    readonly property bool sending: root.rev >= 0 && !!root.delivering[key]
                    readonly property string failure: root.rev >= 0 ? root.heldErrors[key] ?? "" : ""
                    readonly property bool waiting: outcome === "" && !away

                    width: row.inner
                    height: waiting ? box.height : heldLine.implicitHeight

                    Text {
                        id: heldLine

                        visible: !hold.waiting
                        width: parent.width
                        wrapMode: Text.Wrap
                        textFormat: Text.PlainText
                        text: hold.outcome !== "" ? root.heldEnd(hold.held.from ?? "another session", hold.outcome) : "✉ Message from " + (hold.held.from ?? "another session") + " is held · show"
                        color: hold.outcome === "" ? Theme.attention : hold.outcome === "delivered" ? Theme.text3 : Theme.error
                        font: Theme.hint

                        MouseArea {
                            anchors.fill: parent
                            enabled: hold.outcome === ""
                            cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                            onClicked: {
                                delete root.heldAway[hold.key];
                                root.rev++;
                            }
                        }
                    }

                    Rectangle {
                        id: box

                        visible: hold.waiting
                        width: parent.width
                        height: boxBody.implicitHeight + 2 * Theme.spaceM
                        radius: Theme.radiusCard
                        color: Qt.alpha(Theme.attention, 0.07)
                        border.width: Theme.hairline
                        border.color: Theme.attention

                        Column {
                            id: boxBody

                            x: Theme.spaceL
                            y: Theme.spaceM
                            width: box.width - 2 * Theme.spaceL
                            spacing: Theme.spaceS

                            Text {
                                width: parent.width
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                text: "✉ Message from " + (hold.held.from ?? "another session") + " is held"
                                color: Theme.attention
                                font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
                            }

                            Text {
                                width: parent.width
                                wrapMode: Text.Wrap
                                textFormat: Text.PlainText
                                text: root.heldWhy(hold.held)
                                color: Theme.text2
                                font: Theme.label
                            }

                            Row {
                                spacing: Theme.spaceS

                                ChatButton {
                                    label: hold.sending ? "Delivering…" : "Deliver"
                                    primary: true
                                    available: !hold.sending && hold.held.canDeliver !== false
                                    onClicked: root.deliver(hold.key)
                                }

                                ChatButton {
                                    label: "Leave held"
                                    onClicked: {
                                        root.heldAway[hold.key] = true;
                                        root.rev++;
                                    }
                                }
                            }

                            Text {
                                visible: hold.failure !== ""
                                width: parent.width
                                wrapMode: Text.Wrap
                                textFormat: Text.PlainText
                                text: hold.failure
                                color: Theme.warn
                                font: Theme.label
                            }
                        }
                    }
                }
            }

            // A held message's end with no card to fold into (it was held
            // before this history began): one quiet line.
            Component {
                id: heldClosedRow

                Text {
                    width: row.inner
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: root.heldEnd(row.item.from ?? "another session", row.item.outcome ?? "")
                    color: row.item.outcome === "delivered" ? Theme.text3 : Theme.error
                    font: Theme.hint
                }
            }

            // What a local slash command printed: plain text in the block a
            // tool's output is drawn in, red when it went to stderr.
            Component {
                id: commandOutputRow

                Item {
                    width: row.inner
                    height: outputBox.height

                    Rectangle {
                        id: outputBox

                        width: parent.width
                        height: commandText.implicitHeight + 2 * Theme.spaceS
                        radius: Theme.radiusRow
                        color: Theme.surface

                        SelectableText {
                            id: commandText

                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: parent.width - 2 * Theme.spaceM
                            wrapMode: TextEdit.WrapAnywhere
                            content: (row.item.output ?? "") + (row.item.truncated ? " …" : "")
                            color: row.item.isError ? Theme.error : Theme.foreground
                            font: Theme.hint
                            onEscaped: root.requestReleased()
                        }
                    }

                    CopyButton {
                        anchors.right: outputBox.right
                        anchors.top: outputBox.top
                        anchors.margins: Theme.spaceXs
                        opacity: row.hovered || done ? 1 : 0
                        enabled: opacity > 0
                        payload: row.item.output ?? ""
                    }
                }
            }

            // Interruptions and turn results: one quiet line.
            Component {
                id: noteRow

                Text {
                    width: row.inner
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: {
                        const it = row.item;
                        if (row.kind === "interrupted")
                            return "Interrupted.";
                        if (it.isError)
                            return "The turn failed" + (it.text ? ": " + it.text : ".");
                        const bits = ["Turn done"];
                        if (typeof it.numTurns === "number")
                            bits.push(it.numTurns + (it.numTurns === 1 ? " step" : " steps"));
                        if (typeof it.costUsd === "number")
                            bits.push(root.money(it.costUsd) + " so far (estimate)");
                        return bits.join(" · ");
                    }
                    color: row.item.isError ? Theme.error : Theme.text3
                    font: Theme.hint
                }
            }
        }
    }
}
