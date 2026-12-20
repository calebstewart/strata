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
// Replies are markdown, drawn from the safe blocks strata-core makes of
// them (Markdown.qml). Everything else is plain text (never markup): your
// own prompts, and tool output, which is whatever the tool printed. Code
// in an expanded tool call (a command, an edit, a file written or read) is
// coloured by syntax from strata-core's spans (ToolDetail.qml).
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
// cards under its text, not as the <design-notes> block (PromptNotes.qml).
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

    // What the conversation has cost so far (the last turn result's
    // running total, an estimate; -1 before any) and how many prompts it
    // has had, for the project tab's header.
    property real spentUsd: -1
    property int prompts: 0
    // The first prompt's key, when the history starts at the beginning.
    property string firstPrompt: ""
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
    property var expanded: ({})
    property var full: ({})
    property int rev: 0
    property string subscribed: ""

    // Long sessions keep only the newest rows.
    readonly property int maxRows: 1000

    signal requestReleased

    ListModel {
        id: rows
    }

    function reset() {
        rows.clear();
        items = {};
        results = {};
        outcomes = {};
        expanded = {};
        full = {};
        omitted = 0;
        spentUsd = -1;
        prompts = 0;
        firstPrompt = "";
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
            rev++;
            return false;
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
                        result: noteRow
                    })[row.kind] ?? null
            }

            // What you asked, on the right; a brief from intake marked
            // as one.
            Component {
                id: promptRow

                Item {
                    readonly property bool brief: root.fromIntake && row.key === root.firstPrompt

                    width: row.inner
                    height: brief ? briefBubble.height : bubble.height

                    BriefBubble {
                        id: briefBubble

                        visible: parent.brief
                        anchors.right: parent.right
                        maxWidth: row.inner * 0.8
                        text: row.item.text ?? ""
                        truncated: row.item.truncated === true
                        open: root.rev >= 0 && !!root.expanded[row.key]
                        onToggle: root.toggle(row.key)
                        onEscaped: root.requestReleased()
                    }

                    Rectangle {
                        id: bubble

                        // The design notes it carried, as cards under
                        // the text (PromptNotes.qml); a prompt of notes
                        // alone has no text.
                        readonly property var notes: row.item.designNotes ?? null
                        readonly property bool hasText: !notes || (row.item.text ?? "") !== ""
                        readonly property real widest: row.inner * 0.8 - 2 * Theme.spaceM

                        visible: !parent.brief
                        anchors.right: parent.right
                        width: (notes ? widest : Math.min(promptText.implicitWidth, widest)) + 2 * Theme.spaceM
                        height: content.implicitHeight + 2 * Theme.spaceS
                        radius: Theme.radiusCard
                        color: Theme.surfaceHigh

                        Column {
                            id: content

                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: bubble.widest
                            spacing: Theme.spaceS

                            SelectableText {
                                id: promptText

                                visible: bubble.hasText
                                width: Math.min(implicitWidth, bubble.widest)
                                content: (row.item.text ?? "") + (row.item.truncated ? " …" : "")
                                onEscaped: root.requestReleased()
                            }

                            PromptNotes {
                                visible: bubble.notes !== null
                                width: bubble.widest
                                sent: bubble.notes
                                onEscaped: root.requestReleased()
                            }
                        }
                    }

                    CopyButton {
                        anchors.right: parent.brief ? briefBubble.left : bubble.left
                        anchors.rightMargin: Theme.spaceS
                        anchors.verticalCenter: parent.verticalCenter
                        opacity: row.hovered || done ? 1 : 0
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
                                text: tool.result && tool.result.isError ? "✗" : tool.design !== "" ? "◧" : !tool.result ? "…" : "✓"
                                color: tool.result && tool.result.isError ? Theme.error : tool.design !== "" ? Theme.attention : !tool.result ? Theme.accent : Theme.ok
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
                    onReleased: root.requestReleased()
                }
            }

            // A finished background task, or a message from elsewhere: one
            // quiet line, clicked open to its details.
            Component {
                id: noticeRow

                Column {
                    id: notice

                    readonly property bool open: root.rev >= 0 && !!root.expanded[row.key]
                    readonly property string detail: row.item.detail ?? ""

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
                            text: (row.item.text ?? "") + (row.item.truncated ? " …" : "")
                            color: row.item.status === "failed" ? Theme.error : Theme.text3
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
                        height: visible ? noticeDetail.implicitHeight + 2 * Theme.spaceS : 0
                        radius: Theme.radiusRow
                        color: Theme.surface

                        SelectableText {
                            id: noticeDetail

                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: parent.width - 2 * Theme.spaceM
                            wrapMode: TextEdit.WrapAnywhere
                            content: notice.detail
                            color: Theme.text2
                            font: Theme.hint
                            onEscaped: root.requestReleased()
                        }
                    }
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
