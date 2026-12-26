// Replies sent while the agent was mid-turn, waiting for it to take them
// (#190, revamped in #388): under the conversation, above the reply box,
// shaped like your prompts in it but drawn with a dashed line, oldest at
// the top, the one the agent takes first marked "next":
//
//                                   +2 earlier   QUEUED · 4
//     ✎ edit  × withdraw   next  ╭╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╮
//                                ╎ Also update the changelog…  ╎
//                                ╰╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╯
//
// Each is one of the agent's queued prompts (`live.queued`) that it has not
// taken yet. Once it takes one (into its turn, or as a turn of its own) the
// row leaves, and the conversation shows it as any prompt a moment later.
// The newest three show; "+N earlier" opens the whole list, which scrolls.
//
// Hover or keyboard focus shows a row's actions. Withdraw (×) takes it
// back (agent.prompt.cancel). Edit holds it (agent.prompt.hold): it, and
// every one after it, leave Claude Code's queue and wait (`held`), so the
// agent cannot take them while you type. The row opens as an editor in its
// place. Enter saves (agent.prompt.release with the new text), Esc keeps it
// as it was (release without text); either way they all go back in order.
// A held row no editor is open on (after a restart of the shell) offers
// Edit and Send. The window makes the calls and keeps the draft, so it
// survives a change of tab.
//
// Keys, with the list focused (Ctrl+Up from the reply box): Up and Down
// move (Down from the newest goes back to the box), E or Enter edits,
// Delete withdraws, Space opens a long one, Esc goes back to the box.
//
// Alt+Up and Alt+Down move the focused reply up or down the queue (#389),
// and so does dragging it to its place. Claude Code cannot reorder its
// queue, so the host sends the replies it passes again in the new order
// (agent.prompt.move). The row shows at its new place at once, dimmed
// until the move is done; quick presses go as one move, a moment after
// the last. Not while an editor is open, or a call is on its way.
//
// The text is the user's own, through strata-core: plain text only, never
// markup, and the editor is a plain TextEdit. Cut at two lines until it is
// opened, when its attachments (#235) show as chips too; closed, they are
// counted after it ("· 2 attachments").
import QtQuick
import QtQuick.Shapes
import ".."

FocusScope {
    id: root

    // What to show: `live.queued` entries not taken yet, oldest first.
    property var prompts: []
    // The open editor's reply and draft, {uuid, text} (the window's; its
    // text is kept up to date as it is typed), or null.
    property var draftOf: null
    readonly property string editing: draftOf ? draftOf.uuid : ""
    // A save or keep is on its way: the editor is read-only.
    property bool saving: false

    // × on a prompt: its uuid.
    signal cancel(string uuid)
    // Edit on a prompt.
    signal edit(string uuid)
    // Enter in its editor: the new text.
    signal save(string uuid, string text)
    // Esc in its editor, or Send on a held one: as it was.
    signal keep(string uuid)
    // The editor's text changed.
    signal draft(string text)
    // Alt+Up/Down or a drag: the reply's new place in the queue, oldest 0.
    signal moveTo(string uuid, int to)
    // Focus goes back to the reply box.
    signal leave

    // The newest this many show, until the whole list is opened; open, it
    // scrolls past `maxOpen`.
    readonly property int maxShown: 3
    readonly property int maxOpen: 6
    property bool open: false
    readonly property var shown: open ? ordered : ordered.slice(-maxShown)
    readonly property int hidden: ordered.length - shown.length
    readonly property bool anyHeld: prompts.some(p => p.held === true)

    // The rows opened to their whole text, by uuid.
    property var expanded: ({})
    // The row keyboard focus is on (an index into `ordered`); -1 for none.
    property int current: -1
    readonly property bool focused: activeFocus && editing === ""

    // A move not done yet, {uuid, to, sent}: shown at once, sent
    // (`moveTo`) a moment after the last Alt+Up/Down, at once for a drop,
    // and forgotten once the call is done (`saving` again false) or the
    // reply has gone.
    property var pending: null
    readonly property bool canMove: editing === "" && !saving
    // `prompts` with the pending move made: what the list shows.
    readonly property var ordered: {
        const p = pending;
        const from = p ? prompts.findIndex(q => q.uuid === p.uuid) : -1;
        if (from < 0)
            return prompts;
        const rest = prompts.filter(q => q.uuid !== p.uuid);
        rest.splice(Math.min(p.to, rest.length), 0, prompts[from]);
        return rest;
    }
    onSavingChanged: {
        if (!saving && pending && pending.sent)
            pending = null;
    }

    Timer {
        id: moveTimer

        interval: 250
        onTriggered: root.sendMove()
    }

    function sendMove() {
        const p = pending;
        if (!p || p.sent)
            return;
        const from = prompts.findIndex(q => q.uuid === p.uuid);
        if (from < 0 || from === p.to || !canMove) {
            pending = null;
            return;
        }
        pending = {
            uuid: p.uuid,
            to: p.to,
            sent: true
        };
        moveTo(p.uuid, p.to);
        // The window did not start it (another call was on its way):
        // nothing comes back to wait for.
        if (!saving)
            pending = null;
    }

    // The reply `uuid` to place `to` (clamped); `now` for a drop.
    function place(uuid, to, now) {
        if (pending && !pending.sent && pending.uuid !== uuid) {
            // Another reply's move waits: it goes first, alone.
            moveTimer.stop();
            sendMove();
        }
        if (!canMove || (pending && pending.sent))
            return;
        const from = prompts.findIndex(q => q.uuid === uuid);
        if (from < 0)
            return;
        to = Math.max(0, Math.min(to, prompts.length - 1));
        pending = from === to ? null : {
            uuid: uuid,
            to: to,
            sent: false
        };
        if (current >= 0)
            current = to;
        if (to < prompts.length - shown.length)
            open = true;
        if (now) {
            moveTimer.stop();
            sendMove();
        } else {
            moveTimer.restart();
        }
    }

    // Alt+Up (-1) or Alt+Down (1) on the focused reply.
    function nudge(delta) {
        const q = current >= 0 && current < ordered.length ? ordered[current] : null;
        if (q)
            place(q.uuid, current + delta, false);
    }

    implicitHeight: header.height + Theme.spaceXs + list.height

    // Room left of a bubble for its widest actions and its place, so they
    // never run off the edge.
    TextMetrics {
        id: actionsWidth

        font: Theme.hint
        text: "✎ edit  ↑ send  × withdraw  next"
    }
    FontMetrics {
        id: bodyMetrics

        font: Theme.body
    }
    readonly property real reserve: actionsWidth.advanceWidth + 8 * Theme.spaceXs + Theme.spaceS

    onPromptsChanged: {
        if (pending && !prompts.some(q => q.uuid === pending.uuid))
            pending = null;
        // Its row is gone with it, and its release with that.
        if (dragging !== "" && !prompts.some(q => q.uuid === dragging)) {
            dragging = "";
            dropAt = -1;
        }
        if (prompts.length <= maxShown)
            open = false;
        if (current >= prompts.length)
            current = prompts.length - 1;
    }
    // The rows, by uuid: kept across each publish of the queue (which
    // happens on every tool call mid-turn), so an open editor, its caret
    // and the hover stay as they are.
    ListModel {
        id: rowModel
    }
    property var byUuid: ({})
    onShownChanged: sync()
    Component.onCompleted: sync()

    function sync() {
        const map = {};
        for (const p of prompts)
            map[p.uuid] = p;
        byUuid = map;
        const want = shown.map(p => p.uuid);
        for (let i = rowModel.count - 1; i >= 0; i--)
            if (!want.includes(rowModel.get(i).uuid))
                rowModel.remove(i);
        for (let i = 0; i < want.length; i++) {
            if (i < rowModel.count && rowModel.get(i).uuid === want[i])
                continue;
            let at = -1;
            for (let k = i + 1; k < rowModel.count; k++)
                if (rowModel.get(k).uuid === want[i]) {
                    at = k;
                    break;
                }
            if (at >= 0)
                rowModel.move(at, i, 1);
            else
                rowModel.insert(i, {
                    uuid: want[i]
                });
        }
    }

    // The editor had focus: when it closes (saved, kept, the reply gone),
    // focus goes back to the box. So too when the queue empties under it.
    property bool editorFocused: false
    onEditingChanged: {
        if (editing === "" && (activeFocus || editorFocused)) {
            editorFocused = false;
            leave();
        }
    }
    // Hidden, it keeps the focus (Qt does not move it): hand it on.
    onVisibleChanged: {
        if (!visible && (activeFocus || editorFocused)) {
            editorFocused = false;
            leave();
        }
    }

    // Ctrl+Up from the reply box.
    function focusNewest() {
        if (prompts.length === 0)
            return;
        current = prompts.length - 1;
        forceActiveFocus();
    }

    function toggle(uuid) {
        const next = Object.assign({}, expanded);
        next[uuid] = !next[uuid];
        expanded = next;
    }

    function move(delta) {
        // Focus leaves the reply being moved: its move goes now.
        if (pending && !pending.sent) {
            moveTimer.stop();
            sendMove();
        }
        const next = current + delta;
        if (next >= ordered.length) {
            leave();
            return;
        }
        current = Math.max(0, next);
        if (current < ordered.length - shown.length)
            open = true;
    }

    Keys.onPressed: event => {
        const q = current >= 0 && current < ordered.length ? ordered[current] : null;
        const alt = (event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier)) === Qt.AltModifier;
        const plain = !(event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier));
        // What the editor does not take (Up on its first line, anything
        // while it saves) is not the list's.
        if (editing !== "") {
            event.accepted = plain;
            return;
        }
        if (q && alt && event.key === Qt.Key_Up)
            nudge(-1);
        else if (q && alt && event.key === Qt.Key_Down)
            nudge(1);
        else if (event.key === Qt.Key_Up)
            move(-1);
        else if (event.key === Qt.Key_Down)
            move(1);
        else if (event.key === Qt.Key_Escape)
            leave();
        else if (q && plain && (event.key === Qt.Key_E || event.key === Qt.Key_Return || event.key === Qt.Key_Enter))
            edit(q.uuid);
        else if (q && plain && event.key === Qt.Key_Delete)
            cancel(q.uuid);
        else if (q && plain && event.key === Qt.Key_Space)
            toggle(q.uuid);
        else
            return;
        event.accepted = true;
    }

    // "+N earlier" or "show fewer", then QUEUED · N and, while some are
    // held, why the agent does not take them.
    Row {
        id: header

        anchors.right: parent.right
        spacing: Theme.spaceM
        height: Math.max(countLabel.implicitHeight, moreLabel.implicitHeight)

        Text {
            id: moreLabel

            visible: root.prompts.length > root.maxShown
            anchors.baseline: countLabel.baseline
            textFormat: Text.PlainText
            text: root.open ? "show fewer" : "+" + root.hidden + " earlier"
            color: moreArea.containsMouse ? Theme.foreground : Theme.accent
            font: Theme.hint

            MouseArea {
                id: moreArea

                anchors.fill: parent
                anchors.margins: -Theme.spaceXs
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.open = !root.open
            }
        }

        Text {
            visible: root.anyHeld
            anchors.baseline: countLabel.baseline
            textFormat: Text.PlainText
            text: root.editing !== "" ? "held while you edit" : "held"
            color: Theme.warn
            font: Theme.hint
        }

        Text {
            id: countLabel

            textFormat: Text.PlainText
            text: "queued · " + root.prompts.length
            color: Theme.text3
            font: Theme.eyebrow
        }
    }

    // A row being dragged: its uuid, and where it would go among the rows
    // shown without it (0 the top); "" when none is.
    property string dragging: ""
    property int dropAt: -1

    // The row under `y` (in `rows`), for a drag of `uuid`: its place among
    // the rows shown without it.
    function dropIndex(uuid, y) {
        let k = 0;
        for (let i = 0; i < rowRepeater.count; i++) {
            const item = rowRepeater.itemAt(i);
            if (!item || item.uuid === uuid)
                continue;
            if (y > item.y + item.height / 2)
                k++;
        }
        return k;
    }

    Flickable {
        id: list

        y: header.height + Theme.spaceXs
        width: root.width
        // Open, it scrolls past `maxOpen` rows (of one line each, about).
        readonly property real cap: root.open && root.prompts.length > root.maxOpen ? root.maxOpen * (bodyMetrics.height + 2 * Theme.spaceS + Theme.spaceXs) : Infinity
        height: Math.min(rows.implicitHeight, cap)
        contentHeight: rows.implicitHeight
        clip: height < contentHeight
        boundsBehavior: Flickable.StopAtBounds
        interactive: height < contentHeight

        Column {
            id: rows

            width: list.width
            spacing: Theme.spaceXs

            Repeater {
                id: rowRepeater

                model: rowModel

                delegate: Item {
                    id: row

                    required property string uuid
                    required property int index
                    readonly property var modelData: root.byUuid[uuid] ?? ({})

                    // Its place in the whole queue, oldest 0.
                    readonly property int place: root.hidden + index
                    readonly property bool editing: root.editing === uuid
                    readonly property bool held: modelData.held === true
                    readonly property bool isCurrent: root.focused && root.current === place
                    readonly property bool hovered: rowArea.containsMouse
                    readonly property bool opened: !!root.expanded[uuid]
                    readonly property var attached: modelData.attachments ?? []
                    readonly property real widest: Math.min(row.width * 0.8, row.width - root.reserve) - 2 * Theme.spaceM
                    // Actions: while hovered or focused, and always on a
                    // held one no editor is open on.
                    readonly property bool acting: !editing && root.dragging === "" && (hovered || isCurrent || (held && root.editing === ""))
                    // Shown at a place it has not been moved to yet, or
                    // being dragged.
                    readonly property bool moving: (root.pending !== null && root.pending.uuid === uuid) || root.dragging === uuid

                    width: rows.width
                    height: bubble.height + (editBar.visible ? Theme.spaceXs + editBar.height : 0)

                    onIsCurrentChanged: {
                        if (!isCurrent)
                            return;
                        const top = row.y, bottom = row.y + row.height;
                        if (top < list.contentY)
                            list.contentY = top;
                        else if (bottom > list.contentY + list.height)
                            list.contentY = bottom - list.height;
                    }

                    opacity: moving ? 0.55 : 1

                    // Hover, and a drag to another place (#389).
                    MouseArea {
                        id: rowArea

                        property real pressY: 0

                        anchors.fill: parent
                        hoverEnabled: true
                        acceptedButtons: root.canMove && root.prompts.length > 1 ? Qt.LeftButton : Qt.NoButton
                        preventStealing: true
                        cursorShape: root.dragging === row.uuid ? Qt.ClosedHandCursor : Qt.ArrowCursor
                        onPressed: mouse => pressY = mouse.y
                        onPositionChanged: mouse => {
                            if (!pressed)
                                return;
                            if (root.dragging === "" && Math.abs(mouse.y - pressY) < Theme.spaceS)
                                return;
                            root.dragging = row.uuid;
                            root.dropAt = root.dropIndex(row.uuid, mapToItem(rows, mouse.x, mouse.y).y);
                        }
                        onReleased: {
                            if (root.dragging === row.uuid && root.dropAt >= 0)
                                root.place(row.uuid, root.hidden + root.dropAt, true);
                            root.dragging = "";
                            root.dropAt = -1;
                        }
                        onCanceled: {
                            root.dragging = "";
                            root.dropAt = -1;
                        }
                    }

                    Row {
                        anchors.right: bubble.left
                        anchors.rightMargin: Theme.spaceS
                        anchors.top: bubble.top
                        anchors.topMargin: Theme.spaceS
                        spacing: Theme.spaceXs

                        Repeater {
                            model: row.acting ? (row.held && root.editing === "" ? [
                                        {
                                            key: "edit",
                                            label: "✎ edit"
                                        },
                                        {
                                            key: "send",
                                            label: "↑ send"
                                        },
                                        {
                                            key: "cancel",
                                            label: "× withdraw"
                                        }
                                    ] : [
                                        {
                                            key: "edit",
                                            label: "✎ edit"
                                        },
                                        {
                                            key: "cancel",
                                            label: "× withdraw"
                                        }
                                    ]) : []

                            delegate: Rectangle {
                                id: action

                                required property var modelData

                                width: actionText.implicitWidth + 2 * Theme.spaceXs
                                height: actionText.implicitHeight + Theme.spaceXs
                                radius: Theme.radiusChip
                                color: actionArea.containsMouse ? Theme.surfaceHigh : "transparent"

                                Text {
                                    id: actionText

                                    anchors.centerIn: parent
                                    textFormat: Text.PlainText
                                    text: action.modelData.label
                                    color: actionArea.containsMouse ? Theme.foreground : Theme.text3
                                    font: Theme.hint
                                }

                                MouseArea {
                                    id: actionArea

                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: {
                                        if (action.modelData.key === "edit")
                                            root.edit(row.uuid);
                                        else if (action.modelData.key === "send")
                                            root.keep(row.uuid);
                                        else
                                            root.cancel(row.uuid);
                                    }
                                }
                            }
                        }

                        Text {
                            textFormat: Text.PlainText
                            text: row.place === 0 ? "next" : String(row.place + 1)
                            color: row.place === 0 ? Theme.accent : Theme.text3
                            font: Theme.hint
                            leftPadding: Theme.spaceXs
                        }
                    }

                    Item {
                        id: bubble

                        anchors.right: parent.right
                        // Its chips need the room an editor has.
                        width: row.editing || chips.visible ? row.widest + 2 * Theme.spaceM : Math.min(Math.max(label.implicitWidth, toggleText.visible ? toggleText.implicitWidth : 0), row.widest) + 2 * Theme.spaceM
                        height: content.implicitHeight + 2 * Theme.spaceS

                        Rectangle {
                            anchors.fill: parent
                            radius: Theme.radiusCard
                            color: row.editing ? Theme.surface : row.hovered || row.isCurrent ? Qt.alpha(Theme.surfaceHigh, 0.35) : "transparent"
                            border.width: row.editing ? Theme.hairline : row.isCurrent ? Theme.hairline * 2 : 0
                            border.color: row.editing ? Theme.accent : Qt.alpha(Theme.accent, 0.55)
                        }

                        // The dashed line: waiting, not yet the agent's.
                        Shape {
                            visible: !row.editing && !row.isCurrent
                            anchors.fill: parent
                            preferredRendererType: Shape.CurveRenderer

                            ShapePath {
                                strokeWidth: Theme.hairline
                                strokeColor: row.hovered ? Theme.muted : Theme.surfaceHigh
                                strokeStyle: ShapePath.DashLine
                                dashPattern: [4, 3]
                                fillColor: "transparent"

                                PathRectangle {
                                    x: Theme.hairline / 2
                                    y: Theme.hairline / 2
                                    width: bubble.width - Theme.hairline
                                    height: bubble.height - Theme.hairline
                                    radius: Theme.radiusCard
                                }
                            }
                        }

                        Column {
                            id: content

                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: bubble.width - 2 * Theme.spaceM
                            spacing: Theme.spaceXs
                            opacity: row.held && !row.editing ? 0.65 : 1

                            Text {
                                id: label

                                visible: !row.editing
                                width: Math.min(implicitWidth, row.widest)
                                wrapMode: Text.Wrap
                                maximumLineCount: row.opened ? undefined : 2
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                text: {
                                    const n = row.attached.length;
                                    const said = (row.modelData.text ?? "") + (row.modelData.truncated ? " …" : "");
                                    const counted = row.opened || n === 0 ? "" : n === 1 ? "1 attachment" : n + " attachments";
                                    return said === "" ? counted : counted === "" ? said : said + " · " + counted;
                                }
                                color: Theme.text2
                                font: Theme.body
                            }

                            Loader {
                                id: editorLoader

                                active: row.editing
                                visible: active
                                width: parent.width

                                sourceComponent: TextEdit {
                                    id: editor

                                    width: editorLoader.width
                                    wrapMode: TextEdit.Wrap
                                    textFormat: TextEdit.PlainText
                                    readOnly: root.saving
                                    selectByMouse: true
                                    color: Theme.foreground
                                    selectionColor: Theme.accent
                                    selectedTextColor: Theme.background
                                    font: Theme.body

                                    Component.onCompleted: {
                                        text = root.draftOf ? root.draftOf.text : "";
                                        cursorPosition = length;
                                        forceActiveFocus();
                                    }
                                    onActiveFocusChanged: {
                                        if (activeFocus)
                                            root.editorFocused = true;
                                    }
                                    onTextChanged: root.draft(text)

                                    Keys.onPressed: event => {
                                        const enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter;
                                        if (enter && !(event.modifiers & Qt.ShiftModifier)) {
                                            if (!root.saving)
                                                root.save(row.uuid, text);
                                        } else if (event.key === Qt.Key_Escape) {
                                            if (!root.saving)
                                                root.keep(row.uuid);
                                        } else {
                                            return;
                                        }
                                        event.accepted = true;
                                    }
                                }
                            }

                            AttachmentChips {
                                id: chips

                                visible: (row.opened || row.editing) && row.attached.length > 0
                                width: content.width
                                attachments: row.attached
                                alignRight: true
                            }

                            Text {
                                id: toggleText

                                visible: !row.editing && (label.truncated || row.opened || (row.attached.length > 0 && !row.opened))
                                anchors.right: parent.right
                                textFormat: Text.PlainText
                                text: row.opened ? "▴ less" : "▾ more"
                                color: toggleArea.containsMouse ? Theme.foreground : Theme.accent
                                font: Theme.hint

                                MouseArea {
                                    id: toggleArea

                                    anchors.fill: parent
                                    anchors.margins: -Theme.spaceXs
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.toggle(row.uuid)
                                }
                            }
                        }
                    }

                    // Under the editor: its keys.
                    Row {
                        id: editBar

                        visible: row.editing
                        anchors.right: parent.right
                        anchors.top: bubble.bottom
                        anchors.topMargin: Theme.spaceXs
                        spacing: Theme.spaceL

                        Repeater {
                            model: [
                                {
                                    key: "Enter",
                                    label: root.saving ? "saving…" : "save"
                                },
                                {
                                    key: "Esc",
                                    label: "keep"
                                }
                            ]

                            Row {
                                required property var modelData

                                spacing: Theme.spaceXs

                                Text {
                                    textFormat: Text.PlainText
                                    text: parent.modelData.key
                                    color: Theme.text2
                                    font: Theme.hint
                                }

                                Text {
                                    textFormat: Text.PlainText
                                    text: parent.modelData.label
                                    color: Theme.text3
                                    font: Theme.hint
                                }
                            }
                        }
                    }
                }
            }
        }

        // Where a dragged row would go: a line in the gap.
        Rectangle {
            visible: root.dragging !== "" && root.dropAt >= 0
            width: rows.width * 0.6
            x: rows.width - width
            height: Theme.hairline * 2
            radius: height / 2
            color: Theme.accent
            y: {
                const others = [];
                for (let i = 0; i < rowRepeater.count; i++) {
                    const item = rowRepeater.itemAt(i);
                    if (item && item.uuid !== root.dragging)
                        others.push(item);
                }
                if (others.length === 0)
                    return 0;
                if (root.dropAt <= 0)
                    return Math.max(0, others[0].y - rows.spacing / 2 - height / 2);
                const above = others[Math.min(root.dropAt, others.length) - 1];
                return above.y + above.height + rows.spacing / 2 - height / 2;
            }
        }
    }
}
