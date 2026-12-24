// The notification centre (#105, https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/notifications/drawer.png): a
// glass drawer down the right edge of the focused screen, under the status
// line, holding every notification still in the history, newest first,
// grouped by application. Each one is drawn by Toast (`inDrawer`), so it
// looks and works as its toast does: icon or image, summary, body (the
// same safe markup subset), age, action buttons, inline reply and ×.
//
// Open it with Mod+N (the `notifications` bind, nix/hm/notifications.nix),
// `quickshell ipc call notifications toggle`, or the overlay's
// Notifications box. NotificationCentre holds whether it is open; this
// draws it. Like the inbox it is a layer-shell panel that is only mapped
// while open, and takes the keyboard (exclusively) only then. A click
// outside the drawer closes it.
//
// Groups: one per app (a notification's `app`), and one per project for
// agents' notifications (named after the project, "Agents" for none; the
// daemon's `group` on each row), with its icon, name, count and a Clear. Those holding a critical notification come first, the rest
// by their newest notification. Each shows its newest 3; "+N older · show"
// shows the rest until the drawer closes, and the caret folds a group
// away. Transient toasts up while it is open (which the history never
// holds) are listed first, under "Now".
//
//   ↑ ↓ (j k)   move
//   Enter       open: the default action, else the project, else the app's
//               window; on "+N older", show them
//   r           reply inline, where the notification takes one
//   x, Delete   dismiss (it leaves the history, as × does)
//   m           cycle the selected notification's app's rule: normal,
//               silent (toasts, no sound), no toasts (history, unread),
//               muted (history, read)
//   c           clear the selected notification's group (press twice)
//   C           clear all (press twice)
//   Esc         close (or cancel a reply)
//
// An app's rule (#248) shows as a chip on its group's header ("silent",
// "no toasts", "muted"); `m` or a click on it moves to the next (notifications.rule).
// Rules set in programs.strata.notifications cannot be changed here:
// strata-core refuses, and the status line says where to. Agents' groups
// have no rule (focus mode governs them).
//
// The Focus chip shows the time left while the focused project's focus mode
// is timed ("Focus · 42 min").
//
// Clear and Clear all take two steps: the first arms them ("Clear 3?") for
// 3 seconds. An agent's permission request is answered with the pointer
// only, as on its toast: Allow shows only for input drawn whole, and never
// "always allow" (docs/agents.md, Toasts).
//
// Live: it lists `notifications.list` (the whole history, which the part
// only carries the newest 50 of), fetched again whenever the part changes,
// so what arrives shows and what is dismissed elsewhere goes. Unread ones
// carry a dot. As with the overlay, what it showed is marked read when it
// closes (`notifications.markRead` until the newest it showed while
// unlocked), so the dots and the unread count stay while you look. It
// closes when the session locks and never opens while locked.
import Quickshell
import Quickshell.Wayland
import QtQuick
import ".."
import "centre.js" as Centre

PanelWindow {
    id: root

    readonly property bool open: NotificationCentre.open
    // True once the panel has had keyboard focus, so a focus-lost close is
    // not triggered by the focus not having arrived yet.
    property bool focusSeen: false

    readonly property var notes: StrataState.parts.notifications ?? null

    // The whole history (notifications.list), newest first; the part's
    // newest 50 until the first answer arrives.
    property var entries: []
    property bool fetched: false
    property int fetchSeq: 0
    readonly property var history: fetched ? entries : (notes?.history ?? [])

    // Apps whose older notifications show, and apps folded away.
    property var expanded: ({})
    property var collapsed: ({})

    // The selected row, by key, so updates keep it; and its index in `rows`.
    property string selectedKey: ""
    property int current: -1
    readonly property var selected: current >= 0 ? rows[current] ?? null : null

    // The notification whose reply field is open, or -1.
    property int replyingId: -1
    // The armed Clear: "all", or "group:<group>".
    property string armed: ""
    property string status: ""
    // A passing word, not an error: what a rule change did. Cleared after
    // a few seconds.
    property string notice: ""
    property real now: Date.now()
    // The newest `time` shown while open and unlocked: closing marks read
    // what is at most this old (as the overlay does).
    property real seenUntil: 0

    readonly property int perGroup: 3
    readonly property real drawerWidth: Theme.toastWidth + 2 * Theme.spaceXl + Theme.spaceL

    // 0 closed .. 1 open.
    property real reveal: open ? 1 : 0

    Behavior on reveal {
        NumberAnimation {
            duration: Theme.motionNormal
            easing.type: Theme.motionEasing
        }
    }

    screen: NotificationCentre.screen ?? FocusedScreen.screen
    visible: open || reveal > 0
    mask: open ? null : closedMask
    color: "transparent"

    Region {
        id: closedMask
    }
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-notifications"
    WlrLayershell.keyboardFocus: open ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    onOpenChanged: open ? opened() : closed()

    function opened() {
        selectedKey = "";
        current = -1;
        replyingId = -1;
        armed = "";
        status = "";
        expanded = {};
        collapsed = {};
        focusSeen = false;
        now = Date.now();
        seenUntil = 0;
        noteSeen();
        fetch();
        sync();
        scrollTo(NotificationCentre.focusGroup);
        keys.forceActiveFocus();
    }

    function closed() {
        if (seenUntil > 0 && (notes?.unread ?? 0) > 0)
            StrataState.call("notifications.markRead", { until: seenUntil }, () => {});
        seenUntil = 0;
        replyingId = -1;
        armed = "";
        fetched = false;
        entries = [];
        fetchSeq++;
    }

    function close() {
        NotificationCentre.close();
    }

    function noteSeen() {
        if (!open || !notes || notes.locked)
            return;
        for (const n of history)
            seenUntil = Math.max(seenUntil, n.time ?? 0);
    }

    function fetch() {
        const seq = ++fetchSeq;
        StrataState.call("notifications.list", {}, (err, list) => {
            if (seq !== fetchSeq || !root.open)
                return;
            if (err) {
                status = err.message;
                return;
            }
            entries = list ?? [];
            fetched = true;
        });
    }

    onNotesChanged: if (open)
        fetch()
    onHistoryChanged: noteSeen()

    Connections {
        target: NotificationCentre

        // Asked again while open (the overlay's app icons): scroll there.
        function onFocusRequestChanged() {
            if (root.open)
                root.scrollTo(NotificationCentre.focusGroup);
        }
    }

    // --- rows --------------------------------------------------------------

    // The history by group (an app, or an agent's project), and what the
    // list shows (centre.js).
    readonly property var groups: Centre.groups(history)
    readonly property var rows: Centre.rows(groups, NotificationCentre.live, expanded, collapsed, perGroup)

    onRowsChanged: {
        if (!open)
            return;
        sync();
        if (replyingId >= 0 && !rows.some(r => r.kind === "note" && r.n.id === replyingId))
            endReply();
        reselect();
    }

    // The ListView's model follows `rows` entry by entry rather than being
    // replaced, so the notifications on screen keep their state (a reply
    // being typed, the pointer on one) while others come and go.
    ListModel {
        id: rowModel
    }

    function sync() {
        for (let i = 0; i < rows.length; i++) {
            const r = rows[i];
            const json = JSON.stringify(r);
            let j = -1;
            for (let k = i; k < rowModel.count; k++) {
                if (rowModel.get(k).key === r.key) {
                    j = k;
                    break;
                }
            }
            if (j < 0) {
                rowModel.insert(i, { key: r.key, json: json });
                continue;
            }
            if (j !== i)
                rowModel.move(j, i, 1);
            if (rowModel.get(i).json !== json)
                rowModel.setProperty(i, "json", json);
        }
        if (rowModel.count > rows.length)
            rowModel.remove(rows.length, rowModel.count - rows.length);
    }

    // Keeps the selected row selected; when it left the list (dismissed),
    // selects the row now in its place, so `x` can be pressed down a list.
    function reselect() {
        let i = rows.findIndex(r => r.key === selectedKey);
        if (i < 0) {
            const from = Math.max(0, Math.min(current, rows.length - 1));
            for (let j = from; j < rows.length && i < 0; j++)
                if (Centre.selectable(rows[j]))
                    i = j;
            for (let j = from - 1; j >= 0 && i < 0; j--)
                if (Centre.selectable(rows[j]))
                    i = j;
        }
        select(i);
    }

    function select(i) {
        const key = i >= 0 ? rows[i].key : "";
        if (key !== selectedKey)
            status = "";
        current = i;
        selectedKey = key;
        if (i >= 0) {
            // Keep its group's header in view above the first row.
            if (i > 0 && rows[i - 1].kind === "header")
                list.positionViewAtIndex(i - 1, ListView.Contain);
            list.positionViewAtIndex(i, ListView.Contain);
        }
    }

    function selectKey(key) {
        const i = rows.findIndex(r => r.key === key);
        if (i >= 0)
            select(i);
    }

    function move(delta) {
        for (let i = current + delta; i >= 0 && i < rows.length; i += delta) {
            if (Centre.selectable(rows[i])) {
                select(i);
                return;
            }
        }
    }

    // Selects the first notification of a group (`group` on a history row),
    // its header at the top; for "", the first row.
    function scrollTo(group) {
        if (group) {
            const h = rows.findIndex(r => r.kind === "header" && !r.live && r.group === group);
            if (h >= 0) {
                select(rows.findIndex((r, i) => i > h && Centre.selectable(r)));
                list.positionViewAtIndex(h, ListView.Beginning);
                return;
            }
        }
        select(rows.findIndex(r => Centre.selectable(r)));
        list.positionViewAtBeginning();
    }

    // --- actions -----------------------------------------------------------

    function count(group) {
        return groups.find(g => g.group === group)?.items.length ?? 0;
    }

    // The first step arms a Clear for 3 seconds; the second clears. `group`
    // is a group's key, or null for all.
    function clear(group) {
        const which = group === null ? "all" : "group:" + group;
        if (armed !== which) {
            armed = which;
            disarm.restart();
            return;
        }
        armed = "";
        disarm.stop();
        StrataState.call("notifications.clear", group === null ? {} : { group: group }, err => {
            if (err)
                status = err.message;
        });
    }

    // Moves an app's rule on (none, silent, no toasts, muted, none).
    function cycleRule(app) {
        const rule = Centre.nextRule(Centre.ruleOf(notes?.rules, app)?.rule ?? null);
        StrataState.call("notifications.rule", { app: app, rule: rule }, err => {
            if (err) {
                status = err.message;
                return;
            }
            status = "";
            notice = Centre.ruleNotice(app, rule);
            noticeTimer.restart();
        });
    }

    function activate(row) {
        selectKey(row.key);
        NotificationCentre.activate(row.n, err => {
            if (err)
                status = err;
            else
                close();
        });
    }

    function dismiss(row) {
        StrataState.call("notifications.dismiss", { id: row.n.id }, err => {
            if (err)
                status = err.message;
        });
    }

    function startReply(row) {
        if (!row.n.open || !row.n.reply)
            return;
        replyingId = row.n.id;
    }

    function endReply() {
        replyingId = -1;
        if (open)
            keys.forceActiveFocus();
    }

    function toggleFold(group) {
        collapsed = Object.assign({}, collapsed, { [group]: collapsed[group] !== true });
    }

    function showOlder(group) {
        expanded = Object.assign({}, expanded, { [group]: true });
    }

    function handleKey(event) {
        const row = selected;
        const mods = event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier);
        const ctrl = event.modifiers & Qt.ControlModifier;
        const key = event.key;
        const text = event.text;
        if (text !== "c" && text !== "C")
            armed = "";
        if (text !== "m")
            notice = "";
        if (key === Qt.Key_Escape) {
            close();
        } else if (key === Qt.Key_Down || (!mods && key === Qt.Key_J) || (ctrl && key === Qt.Key_N)) {
            move(1);
        } else if (key === Qt.Key_Up || (!mods && key === Qt.Key_K) || (ctrl && key === Qt.Key_P)) {
            move(-1);
        } else if (mods) {
            return false;
        } else if (text === "C") {
            // Not on auto-repeat: a held `C` would arm and then clear all.
            if (!event.isAutoRepeat && history.length > 0)
                clear(null);
        } else if (!row) {
            return false;
        } else if (event.isAutoRepeat) {
            // A held `x` must not dismiss, one after another, the
            // notifications that take the dismissed one's place unseen.
            return true;
        } else if (key === Qt.Key_Return || key === Qt.Key_Enter) {
            if (row.kind === "fold")
                showOlder(row.group);
            else
                activate(row);
        } else if (row.kind !== "note") {
            return false;
        } else if (text === "r") {
            startReply(row);
        } else if (text === "x" || key === Qt.Key_Delete) {
            dismiss(row);
        } else if (text === "c") {
            if (!row.key.startsWith("t:"))
                clear(row.group);
        } else if (text === "m") {
            if (row.n?.source === "app")
                cycleRule(row.n.app);
            else
                status = "Agents and strata's own notices have no rule: focus mode governs agents.";
        } else {
            return false;
        }
        return true;
    }

    Timer {
        id: noticeTimer

        interval: 4000
        onTriggered: root.notice = ""
    }

    Timer {
        id: disarm

        interval: 3000
        onTriggered: root.armed = ""
    }

    // Ages.
    Timer {
        interval: 30000
        repeat: true
        running: root.open
        onTriggered: root.now = Date.now()
    }

    // --- view --------------------------------------------------------------

    // Closing is a click outside the drawer.
    MouseArea {
        anchors.fill: parent
        onClicked: root.close()
    }

    Rectangle {
        anchors.fill: parent
        color: Qt.alpha(Theme.background, 0.35)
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
            else if (root.open && root.focusSeen && root.replyingId < 0)
                root.close();
        }
    }

    GlassPanel {
        id: drawer

        readonly property real inner: width - 2 * border.width

        width: root.drawerWidth
        x: parent.width - width - Theme.spaceS + (1 - Theme.moved(root.reveal)) * (width + Theme.spaceL)
        y: Theme.statusLineHeight + Theme.spaceS
        height: parent.height - y - Theme.spaceS
        opacity: root.reveal
        radius: Theme.radiusPalette

        // Swallow clicks so the click-outside area behind does not see them.
        MouseArea {
            anchors.fill: parent
        }

        // (1) "Notifications  9 · 4 apps", focus mode, Clear all.
        Item {
            id: head

            x: drawer.border.width
            y: drawer.border.width
            width: drawer.inner
            height: Theme.controlHeight + Theme.spaceS

            Text {
                id: heading

                anchors.left: parent.left
                anchors.leftMargin: Theme.spaceL
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "Notifications"
                color: Theme.foreground
                font: Theme.title
            }

            Text {
                anchors.left: heading.right
                anchors.leftMargin: Theme.spaceS
                anchors.right: chips.left
                anchors.rightMargin: Theme.spaceS
                anchors.baseline: heading.baseline
                textFormat: Text.PlainText
                elide: Text.ElideRight
                text: {
                    const apps = root.groups.length;
                    return root.history.length + " · " + apps + (apps === 1 ? " app" : " apps");
                }
                color: Theme.text3
                font: Theme.hint
            }

            Row {
                id: chips

                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceS

                // Focus mode for the focused project, as the focus-mode
                // bind toggles it.
                Chip {
                    readonly property var project: StrataState.hyprland?.activeProject ?? null
                    readonly property bool on: project !== null && (root.notes?.focus ?? []).indexOf(String(project)) >= 0
                    // When a timed focus mode ends, or null.
                    readonly property var until: on ? Centre.focusUntil(root.notes, project) : null

                    active: project !== null
                    label: until === null ? "Focus mode" : "Focus · " + Centre.focusLeft(until, root.now)
                    checked: on
                    description: project === null ? "Focus mode: no project is focused" : "Focus mode for " + project + ": " + (on ? (until === null ? "on" : "on until " + Qt.formatTime(new Date(until), Theme.clockFormat)) + ". Click to turn off." : "off. Click to turn on.")
                    onClicked: {
                        // The OSD's pill skips this change: the chip shows it.
                        NotificationCentre.markChipFocus(String(project));
                        StrataState.call("notifications.focus", {}, err => {
                            if (err) {
                                NotificationCentre.chipFocusProject = "";
                                root.status = err.message;
                            }
                        });
                    }
                }

                // (2) Two steps.
                Chip {
                    visible: root.history.length > 0
                    danger: true
                    armed: root.armed === "all"
                    label: armed ? "Clear " + root.history.length + "?" : "Clear all"
                    onClicked: root.clear(null)
                }
            }
        }

        Rectangle {
            id: headRule

            anchors.top: head.bottom
            x: drawer.border.width
            width: drawer.inner
            height: Theme.hairline
            color: Theme.surfaceHigh
        }

        ListView {
            id: list

            anchors {
                top: headRule.bottom
                bottom: statusText.top
                left: parent.left
                right: parent.right
                leftMargin: Theme.spaceM
                rightMargin: Theme.spaceM
            }
            topMargin: Theme.spaceXs
            bottomMargin: Theme.spaceS
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            // Notifications scrolled out of view keep their state.
            cacheBuffer: Math.max(0, root.height * 2)
            spacing: Theme.spaceXs
            model: rowModel

            delegate: Item {
                id: entry

                required property string json
                required property int index
                readonly property var row: JSON.parse(json)

                width: list.width
                height: loader.height

                Loader {
                    id: loader

                    width: parent.width
                    sourceComponent: entry.row.kind === "header" ? header : (entry.row.kind === "fold" ? fold : note)
                }

                // An app: caret, icon, name, count, and (3) its Clear.
                Component {
                    id: header

                    Item {
                        readonly property var row: entry.row
                        readonly property bool agent: row.sample?.source === "agent"

                        height: Theme.spaceXxl

                        MouseArea {
                            anchors.fill: parent
                            enabled: !parent.row.live
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.toggleFold(parent.row.group)
                        }

                        Text {
                            id: caret

                            anchors.left: parent.left
                            anchors.leftMargin: Theme.spaceXs
                            anchors.verticalCenter: parent.verticalCenter
                            visible: !parent.row.live
                            text: parent.row.folded ? "▸" : "▾"
                            textFormat: Text.PlainText
                            color: Theme.text3
                            font: Theme.hint
                        }

                        ToastIcon {
                            id: appIcon

                            anchors.left: caret.right
                            anchors.leftMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            width: Theme.spaceXl - Theme.spaceXs
                            height: width
                            radius: Theme.radiusChip
                            visible: !parent.row.live
                            // The app's icon, not one notification's image.
                            toast: ({
                                    app: parent.row.app,
                                    source: parent.row.sample?.source ?? null,
                                    appIcon: parent.row.sample?.appIcon ?? null,
                                    desktopEntry: parent.row.sample?.desktopEntry ?? null
                                })
                            tint: parent.row.critical ? Theme.error : (parent.agent ? Theme.attention : Theme.text2)
                            tinted: parent.agent
                        }

                        Text {
                            id: appName

                            anchors.left: parent.row.live ? parent.left : appIcon.right
                            anchors.leftMargin: parent.row.live ? Theme.spaceXs : Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(implicitWidth, (ruleChip.visible ? ruleChip.x : clearChip.x) - x - countText.implicitWidth - Theme.spaceL)
                            elide: Text.ElideRight
                            text: parent.row.live ? "Now" : (parent.row.name || "Unknown app")
                            textFormat: Text.PlainText
                            color: Theme.foreground
                            font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
                        }

                        Text {
                            id: countText

                            anchors.left: appName.right
                            anchors.leftMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            text: parent.row.count
                            textFormat: Text.PlainText
                            color: parent.row.critical ? Theme.error : Theme.text3
                            font: Theme.hint
                        }

                        // The app's rule, if it has one: a click moves
                        // it on, as `m` does.
                        Chip {
                            id: ruleChip

                            readonly property var rule: Centre.ruleOf(root.notes?.rules, parent.row.app)

                            anchors.right: clearChip.left
                            anchors.rightMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            visible: !parent.row.live && !parent.agent && rule !== null
                            label: Centre.ruleLabel(rule?.rule)
                            description: parent.row.app + ": " + label + (rule?.config ? ", set in programs.strata.notifications" : ". Click for the next rule.")
                            onClicked: root.cycleRule(parent.row.app)
                        }

                        Chip {
                            id: clearChip

                            readonly property string which: "group:" + parent.row.group

                            anchors.right: parent.right
                            anchors.rightMargin: Theme.spaceXs
                            anchors.verticalCenter: parent.verticalCenter
                            visible: !parent.row.live
                            armed: root.armed === which
                            label: armed ? "Clear " + parent.row.count + "?" : "Clear"
                            onClicked: root.clear(parent.row.group)
                        }
                    }
                }

                // One notification, as its toast, with its unread dot.
                Component {
                    id: note

                    Item {
                        readonly property var n: entry.row.n

                        height: card.height

                        Rectangle {
                            visible: !parent.n.read && !entry.row.key.startsWith("t:")
                            x: 0
                            y: Theme.spaceL
                            width: Theme.spaceXs
                            height: width
                            radius: Theme.radiusPill
                            color: Theme.accent
                        }

                        Toast {
                            id: card

                            x: Theme.spaceS
                            width: parent.width - x
                            toast: parent.n
                            inDrawer: true
                            shadowed: false
                            color: Qt.alpha(Theme.background, 0.75)
                            radius: Theme.radiusCard
                            now: root.now
                            selected: root.selectedKey === entry.row.key
                            replying: root.replyingId === parent.n.id
                            onActivated: root.activate(entry.row)
                            onStartReply: {
                                root.selectKey(entry.row.key);
                                root.replyingId = parent.n.id;
                            }
                            onEndReply: root.endReply()
                        }
                    }
                }

                // "+N older · show"
                Component {
                    id: fold

                    Text {
                        height: Theme.spaceXl
                        leftPadding: Theme.spaceS + Theme.spaceM + Theme.spaceXxl
                        verticalAlignment: Text.AlignVCenter
                        text: "+" + entry.row.hidden + " older · show"
                        textFormat: Text.PlainText
                        color: root.selectedKey === entry.row.key || foldArea.containsMouse ? Theme.accent : Theme.text3
                        font: Theme.hint

                        MouseArea {
                            id: foldArea

                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: root.showOlder(entry.row.group)
                        }
                    }
                }
            }
        }

        Text {
            visible: root.rows.length === 0
            anchors.centerIn: list
            textFormat: Text.PlainText
            text: "No notifications"
            color: Theme.text3
            font: Theme.body
        }

        Text {
            id: statusText

            anchors.bottom: footRule.top
            x: drawer.border.width
            width: drawer.inner
            height: text === "" ? 0 : implicitHeight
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
            id: footRule

            anchors.bottom: foot.top
            x: drawer.border.width
            width: drawer.inner
            height: Theme.hairline
            color: Theme.surfaceHigh
        }

        // (4) The keys.
        Flow {
            id: foot

            anchors.bottom: parent.bottom
            anchors.bottomMargin: drawer.border.width
            x: drawer.border.width
            width: drawer.inner
            leftPadding: Theme.spaceL
            rightPadding: Theme.spaceL
            topPadding: Theme.spaceS
            bottomPadding: Theme.spaceS
            spacing: Theme.spaceM

            Repeater {
                model: [["↑↓", "move"], ["Enter", "open"], ["r", "reply"], ["x", "dismiss"], ["m", "mute app"], ["c", "clear app"], ["C", "clear all"], ["Esc", "close"]]

                Row {
                    required property var modelData

                    spacing: Theme.spaceXs

                    Text {
                        textFormat: Text.PlainText
                        text: parent.modelData[0]
                        color: Theme.text2
                        font: Theme.hint
                    }

                    Text {
                        textFormat: Text.PlainText
                        text: parent.modelData[1]
                        color: Theme.text3
                        font: Theme.hint
                    }
                }
            }
        }
    }
}
