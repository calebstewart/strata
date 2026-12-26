// The system monitor (#397): CPU, memory, network and the top processes,
// with a careful kill, in a glass popup on the focused monitor.
//
// A layer-shell panel like the palette and the inbox: it exists all the
// time and is only mapped while open, and takes the keyboard (exclusively)
// only then. Open it with
//
//     quickshell ipc -p <shell config> call sysmon toggle
//
// which is what the `system-monitor` bind (Mod+M) runs (nix/hm/sysmon.nix).
//
// It samples nothing itself: while open it watches strata-core's
// `sysmon.watch`, which sends a `sysmon.sample` once a second (the first a
// quarter second after opening) to this connection only, and stops when
// it is closed. The history the charts draw is kept here, from opening.
//
//   ↑ ↓ / j k      move (PgUp PgDn Home End too)
//   /              filter; Enter or Esc leaves it, keeping the filter
//   Tab            sort by CPU ↔ memory
//   Del            terminate (SIGTERM) the selected process, after confirming
//   Shift+Del      force kill (SIGKILL), after confirming
//   Enter          confirm; Shift+Enter for a guarded process (strata's own,
//                  the compositor, the user's service manager)
//   Esc            cancel the confirmation, clear the filter, close
//   1 2            the Live and About views; Ctrl+Tab cycles them
//
// The About view (AboutView) shows what the machine is, from strata-core's
// `sysmon.about`, asked the first time it is shown in an opening. The
// watch keeps sampling meanwhile, so going back to Live has no gap.
//
// Only the user's own processes can be killed: strata-core checks that
// itself. Everything a process says about itself is plain text.
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import ".."
import "../inbox"
import "../agents"
import "sysmon.js" as Sysmon

PanelWindow {
    id: root

    property var targetScreen: FocusedScreen.screen

    property bool open: false
    property bool focusSeen: false

    // The watch strata-core samples for; -1 while it is being asked for.
    property int watchId: -1
    // Counts openings, so an answer for an earlier one is told apart.
    property int opening: 0
    // Watches given up, whose samples may still be on their way.
    property var dropped: ({})
    // Samples that came before the answer to this opening's sysmon.watch,
    // by watch: taken only once the answer says which watch is ours.
    property var early: ({})

    property var sample: null
    property var hist: Sysmon.history(null, null)

    // "live" or "about" (sysmon.js, VIEWS).
    property string view: "live"
    // sysmon.about's answer for this opening, null until it comes; why it
    // failed, if it did.
    property var about: null
    property string aboutError: ""
    property bool aboutAsked: false
    // Counts openings for sysmon.about's answer, apart from `opening`,
    // which a resync bumps without the answer going stale.
    property int aboutOpening: 0

    property string sortBy: "cpu"
    property string query: ""
    property bool filtering: false

    property string selectedKey: ""
    // What the sort goes by besides the sample: smoothed CPU shares and
    // each process's place before, so rows do not jump about
    // (sysmon.js, rows).
    property var order: ({ cpu: {}, rank: {} })
    // Every process, sorted; the filter picks from these, so a process
    // filtered out keeps its place for when it comes back.
    readonly property var allRows: Sysmon.rows(sample?.processes, sortBy, "", order)
    readonly property var rows: query === "" ? allRows : allRows.filter(p => Sysmon.matches(p, query))
    // The rows by key, for the list's delegates.
    readonly property var byKey: {
        const out = {};
        for (const p of rows)
            out[Sysmon.key(p)] = p;
        return out;
    }

    // The list's model: the rows' keys, moved in place as the order
    // changes rather than replaced, so the list keeps its scroll (and a
    // flick in progress) through every sample.
    KeyedModel {
        id: listed

        keys: root.rows.map(p => Sysmon.key(p))
    }
    readonly property int current: rows.findIndex(p => Sysmon.key(p) === selectedKey)
    readonly property var selected: current >= 0 ? rows[current] : null

    // A kill waiting for Enter: { key, process, force, title, warning,
    // detail, action, guarded }.
    property var confirm: null
    property bool killing: false
    // What the last action came to, shown until the next key.
    property string notice: ""
    property bool noticeError: false
    // A process sent SIGTERM, checked again 3 s later.
    property var terminated: null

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
    WlrLayershell.namespace: "strata-sysmon"
    WlrLayershell.keyboardFocus: open ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    IpcHandler {
        target: "sysmon"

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
        sample = null;
        hist = Sysmon.history(null, null);
        sortBy = "cpu";
        order = { cpu: {}, rank: {} };
        query = "";
        filter.text = "";
        filtering = false;
        selectedKey = "";
        confirm = null;
        killing = false;
        notice = "";
        terminated = null;
        view = "live";
        about = null;
        aboutError = "";
        aboutAsked = false;
        aboutOpening++;
        focusSeen = false;
        if (StrataState.parts.scratch?.shown)
            StrataState.call("scratch.hide", {});
        open = true;
        watch();
        keys.forceActiveFocus();
    }

    function close() {
        unwatch();
        aboutOpening++;
        open = false;
    }

    // Switches view; not while a kill waits for an answer.
    function setView(v) {
        if (confirm || v === view)
            return;
        // A click on a tab while the filter is typed in: the keys go back
        // to the handler, as Enter would, before Live is disabled (which
        // would leave the focus nowhere).
        keys.forceActiveFocus();
        view = v;
        notice = "";
        if (v === "about" && !aboutAsked)
            askAbout();
    }

    function askAbout() {
        aboutAsked = true;
        const mine = aboutOpening;
        StrataState.call("sysmon.about", {}, (err, result) => {
            if (!open || mine !== aboutOpening)
                return;
            if (err)
                aboutError = err.message;
            else
                about = result ?? {};
        });
    }

    function watch() {
        const mine = ++opening;
        watchId = -1;
        early = {};
        StrataState.call("sysmon.watch", {}, (err, result) => {
            if (err) {
                if (mine === opening)
                    say(err.message, true);
                return;
            }
            // Closed (or reopened) meanwhile: that watch is not wanted.
            if (!open || mine !== opening) {
                drop(result.watch);
                return;
            }
            watchId = result.watch;
            const first = early[result.watch];
            early = {};
            if (first)
                take(first);
        });
    }

    function unwatch() {
        opening++;
        if (watchId >= 0)
            drop(watchId);
        watchId = -1;
    }

    function drop(id) {
        dropped[id] = true;
        StrataState.call("sysmon.unwatch", { watch: id });
    }

    Connections {
        target: StrataState

        function onEvent(method, params) {
            if (method !== "sysmon.sample" || !root.open || root.dropped[params.watch])
                return;
            // The first sample can come before the answer to sysmon.watch:
            // kept until the answer says whether it is this opening's.
            if (root.watchId < 0) {
                root.early[params.watch] = params;
                return;
            }
            if (params.watch !== root.watchId)
                return;
            root.take(params);
        }

        // Resubscribed: on a new connection (whose old watch ended with
        // it), or on the same one after a snapshot, where the old watch
        // still runs. Either way it is given up and a new one asked for.
        function onResynced() {
            if (root.open) {
                root.unwatch();
                root.watch();
            }
        }
    }

    function take(s) {
        hist = Sysmon.history(hist, s);
        order = {
            cpu: Sysmon.smoothed(order.cpu, s.processes),
            rank: Sysmon.ranks(allRows)
        };
        sample = s;
        // Keep a selection: the first row until one is chosen, and the row
        // in its place when the selected process goes.
        if (current < 0 && rows.length > 0)
            selectedKey = Sysmon.key(rows[Math.min(lastIndex, rows.length - 1)]);
        if (current >= 0)
            lastIndex = current;
    }

    property int lastIndex: 0

    // A new sort or filter: the selected row in view. A sample leaves the
    // scroll alone, so the list can be scrolled away from the selection.
    function keepInView() {
        if (current >= 0)
            list.positionViewAtIndex(current, ListView.Contain);
    }

    onSortByChanged: Qt.callLater(keepInView)
    onQueryChanged: Qt.callLater(keepInView)

    function select(i) {
        if (rows.length === 0)
            return;
        i = Math.max(0, Math.min(rows.length - 1, i));
        selectedKey = Sysmon.key(rows[i]);
        lastIndex = i;
        list.positionViewAtIndex(i, ListView.Contain);
    }

    function say(text, error) {
        notice = text;
        noticeError = error;
    }

    // Del / Shift+Del on the selected process.
    function askKill(force) {
        const p = selected;
        if (!p)
            return;
        if (!p.own) {
            say(Sysmon.notYours(), true);
            return;
        }
        confirm = Object.assign({ key: Sysmon.key(p), process: p, force: force }, Sysmon.confirmation(p, force));
    }

    function sendKill() {
        const c = confirm;
        confirm = null;
        killing = true;
        StrataState.call("sysmon.kill", {
            pid: c.process.pid,
            start: c.process.start,
            force: c.force,
            guarded: c.guarded
        }, (err, result) => {
            killing = false;
            if (err) {
                say("Not sent: " + err.message, true);
                return;
            }
            const o = Sysmon.outcome(result.outcome, c.process, c.force);
            say(o.text, o.error);
            if (result.outcome === "sent" && !c.force) {
                terminated = c.process;
                lingering.restart();
            }
        });
    }

    Timer {
        id: lingering

        interval: 3000
        onTriggered: {
            const p = root.terminated;
            root.terminated = null;
            if (!root.open || !p)
                return;
            const still = (root.sample?.processes ?? []).find(q => Sysmon.key(q) === Sysmon.key(p));
            if (still) {
                root.selectedKey = Sysmon.key(p);
                root.say(p.name + " " + p.pid + " is still running 3 s after SIGTERM. Shift+Del to force kill.", false);
            }
        }
    }

    function handleKey(event) {
        const key = event.key;
        if (key === Qt.Key_Shift || key === Qt.Key_Control || key === Qt.Key_Alt || key === Qt.Key_Meta)
            return false;
        const shift = event.modifiers & Qt.ShiftModifier;
        const mods = event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier);
        const enter = key === Qt.Key_Return || key === Qt.Key_Enter;
        notice = "";

        if (confirm) {
            if (key === Qt.Key_Escape)
                confirm = null;
            else if (enter && !event.isAutoRepeat && (confirm.guarded ? shift : !shift))
                sendKill();
            // Anything else leaves the question up.
            return true;
        }
        const v = Sysmon.viewForKey(event, view);
        if (v !== "") {
            setView(v);
            return true;
        }
        // About has no list: only Esc does anything there.
        if (view === "about") {
            if (key !== Qt.Key_Escape)
                return false;
            close();
            return true;
        }
        if (key === Qt.Key_Escape) {
            if (query !== "") {
                query = "";
                filter.text = "";
            } else {
                close();
            }
        } else if (key === Qt.Key_Down || (!mods && !shift && key === Qt.Key_J)) {
            select(current + 1);
        } else if (key === Qt.Key_Up || (!mods && !shift && key === Qt.Key_K)) {
            select(current - 1);
        } else if (key === Qt.Key_PageDown) {
            select(current + list.pageRows);
        } else if (key === Qt.Key_PageUp) {
            select(current - list.pageRows);
        } else if (key === Qt.Key_Home) {
            select(0);
        } else if (key === Qt.Key_End) {
            select(rows.length - 1);
        } else if (key === Qt.Key_Slash && !mods) {
            filtering = true;
            filter.forceActiveFocus();
        } else if (key === Qt.Key_Tab || key === Qt.Key_Backtab) {
            sortBy = sortBy === "cpu" ? "memory" : "cpu";
        } else if (key === Qt.Key_Delete && !mods && !event.isAutoRepeat) {
            askKill(!!shift);
        } else {
            return false;
        }
        return true;
    }

    // --- view --------------------------------------------------------------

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

    // Holds the keyboard while open: the key handler, or the filter while
    // it is being typed in. Losing it altogether closes the popup.
    FocusScope {
        id: scope

        anchors.fill: parent
        focus: true
        onActiveFocusChanged: {
            if (activeFocus)
                root.focusSeen = true;
            else if (root.open && root.focusSeen)
                root.close();
        }

        Item {
            id: keys

            focus: true
            Keys.onPressed: event => {
                event.accepted = root.handleKey(event);
            }
        }

        GlassPanel {
            id: box

            readonly property real inner: box.width - 2 * border.width
            readonly property real pad: Theme.spaceL

            width: Math.min(parent.width * 0.9, Theme.paletteWidth * 1.55)
            height: column.implicitHeight + 2 * border.width
            x: (parent.width - width) / 2
            y: parent.height * 0.07
            opacity: root.reveal
            radius: Theme.radiusPalette
            scale: 0.97 + 0.03 * Theme.moved(root.reveal)

            MouseArea {
                anchors.fill: parent
            }

            Column {
                id: column

                x: box.border.width
                y: box.border.width
                width: box.inner

                // "SYSTEM  stewos  up 3 d 4 h"
                Item {
                    width: parent.width
                    height: Theme.controlHeight

                    Row {
                        anchors.left: parent.left
                        anchors.leftMargin: box.pad
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.spaceM

                        Text {
                            anchors.baseline: host.baseline
                            textFormat: Text.PlainText
                            text: "System"
                            color: Theme.text3
                            font: Theme.eyebrow
                        }

                        Text {
                            id: host

                            textFormat: Text.PlainText
                            text: root.sample?.host || "This machine"
                            color: Theme.foreground
                            font: Theme.title
                        }

                        Text {
                            anchors.baseline: host.baseline
                            textFormat: Text.PlainText
                            text: Sysmon.uptime(root.sample?.uptime)
                            color: Theme.text3
                            font: Theme.hint
                        }
                    }

                    Text {
                        anchors.right: tabs.left
                        anchors.rightMargin: Theme.spaceM
                        anchors.verticalCenter: parent.verticalCenter
                        visible: !root.sample && root.view === "live"
                        textFormat: Text.PlainText
                        text: "Reading…"
                        color: Theme.text3
                        font: Theme.hint
                    }

                    ViewTabs {
                        id: tabs

                        monitor: root
                        anchors.right: parent.right
                        anchors.rightMargin: box.pad
                        anchors.verticalCenter: parent.verticalCenter
                    }
                }

                Rectangle {
                    width: parent.width
                    height: Theme.hairline
                    color: Theme.surfaceHigh
                }

                // The views, at the live view's height in both, so a switch
                // never resizes the popup. Live is hidden, not unloaded: its
                // list keeps its place.
                Item {
                    width: parent.width
                    height: live.implicitHeight

                    Column {
                        id: live

                        width: parent.width
                        opacity: root.view === "live" ? 1 : 0
                        enabled: root.view === "live"

                        Item {
                            width: parent.width
                            height: cards.height + 2 * Theme.spaceM

                            Row {
                                id: cards

                                x: box.pad
                                y: Theme.spaceM
                                spacing: Theme.spaceM

                                readonly property real full: box.inner - 2 * box.pad

                                CpuCard {
                                    monitor: root
                                    width: cards.full * 0.575
                                    height: Math.max(implicitHeight, side.implicitHeight)
                                }

                                Column {
                                    id: side

                                    width: cards.full * 0.425 - cards.spacing
                                    spacing: Theme.spaceM

                                    MemoryCard {
                                        monitor: root
                                        width: parent.width
                                    }

                                    NetCard {
                                        monitor: root
                                        width: parent.width
                                    }
                                }
                            }
                        }

                        // Processes: the filter and the sort.
                        Item {
                            width: parent.width
                            height: Theme.controlHeight

                            Text {
                                id: procLabel

                                anchors.left: parent.left
                                anchors.leftMargin: box.pad
                                anchors.verticalCenter: parent.verticalCenter
                                textFormat: Text.PlainText
                                text: "Processes"
                                color: Theme.text3
                                font: Theme.eyebrow
                            }

                            Rectangle {
                                id: field

                                anchors.left: procLabel.right
                                anchors.leftMargin: Theme.spaceM
                                anchors.right: sorts.left
                                anchors.rightMargin: Theme.spaceM
                                anchors.verticalCenter: parent.verticalCenter
                                height: Theme.rowHeight - Theme.spaceS
                                radius: Theme.radiusRow
                                color: Qt.alpha(Theme.background, 0.6)
                                border.width: root.filtering ? Theme.hairline : 0
                                border.color: Theme.accent

                                Text {
                                    anchors.fill: filter
                                    verticalAlignment: Text.AlignVCenter
                                    visible: filter.text === "" && !root.filtering
                                    textFormat: Text.PlainText
                                    text: "/ to filter"
                                    color: Theme.text3
                                    font: Theme.label
                                }

                                TextInput {
                                    id: filter

                                    anchors.fill: parent
                                    anchors.leftMargin: Theme.spaceM
                                    anchors.rightMargin: Theme.spaceM
                                    verticalAlignment: TextInput.AlignVCenter
                                    color: Theme.foreground
                                    selectionColor: Theme.accent
                                    selectedTextColor: Theme.background
                                    font: Theme.label
                                    clip: true
                                    onTextChanged: root.query = text
                                    onActiveFocusChanged: root.filtering = activeFocus
                                    Keys.onPressed: event => {
                                        const k = event.key;
                                        if (k === Qt.Key_Escape || k === Qt.Key_Return || k === Qt.Key_Enter) {
                                            keys.forceActiveFocus();
                                            event.accepted = true;
                                        } else if (k === Qt.Key_Down || k === Qt.Key_Up || k === Qt.Key_PageDown || k === Qt.Key_PageUp) {
                                            event.accepted = root.handleKey(event);
                                        }
                                    }
                                }
                            }

                            Row {
                                id: sorts

                                anchors.right: parent.right
                                anchors.rightMargin: box.pad
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: Theme.spaceXs

                                Repeater {
                                    model: [
                                        {
                                            id: "cpu",
                                            label: "CPU"
                                        },
                                        {
                                            id: "memory",
                                            label: "Memory"
                                        }
                                    ]

                                    delegate: Rectangle {
                                        required property var modelData
                                        readonly property bool on: root.sortBy === modelData.id

                                        anchors.verticalCenter: parent.verticalCenter
                                        width: chipText.implicitWidth + 2 * Theme.spaceS
                                        height: chipText.implicitHeight + Theme.spaceXs
                                        radius: Theme.radiusChip
                                        color: on ? Qt.alpha(Theme.accent, 0.18) : Theme.surfaceHigh

                                        Text {
                                            id: chipText

                                            anchors.centerIn: parent
                                            textFormat: Text.PlainText
                                            text: parent.modelData.label
                                            color: parent.on ? Theme.accent : Theme.text2
                                            font: Theme.label
                                        }

                                        MouseArea {
                                            anchors.fill: parent
                                            onClicked: root.sortBy = parent.modelData.id
                                        }
                                    }
                                }

                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    leftPadding: Theme.spaceXs
                                    textFormat: Text.PlainText
                                    text: "Tab"
                                    color: Theme.text3
                                    font: Theme.hint
                                }
                            }
                        }

                        ProcessHeader {
                            x: box.pad
                            width: box.inner - 2 * box.pad
                        }

                        ListView {
                            id: list

                            readonly property int pageRows: Math.max(1, Math.floor(height / Theme.rowHeight) - 1)

                            x: box.pad
                            width: box.inner - 2 * box.pad
                            height: Math.min(12 * (Theme.rowHeight - Theme.spaceS), root.height * 0.36)
                            clip: true
                            boundsBehavior: Flickable.StopAtBounds
                            model: listed

                            delegate: ProcessRow {
                                required property string key

                                monitor: root
                                process: root.byKey[key] ?? null
                                width: list.width
                            }

                            Text {
                                anchors.centerIn: parent
                                visible: root.rows.length === 0
                                textFormat: Text.PlainText
                                text: root.sample ? "No process matches “" + root.query + "”." : ""
                                color: Theme.text3
                                font: Theme.body
                            }
                        }

                        Item {
                            width: parent.width
                            height: Theme.spaceS
                        }

                        Rectangle {
                            width: parent.width
                            height: Theme.hairline
                            color: root.confirm?.guarded ? Qt.alpha(Theme.error, 0.5) : Theme.surfaceHigh
                        }

                        KillBar {
                            monitor: root
                            x: Theme.spaceS
                            width: parent.width - 2 * Theme.spaceS
                            visible: root.confirm !== null
                        }

                        Item {
                            visible: root.confirm !== null
                            width: parent.width
                            height: Theme.spaceS
                        }

                        Text {
                            visible: root.confirm === null && root.notice !== ""
                            width: parent.width
                            topPadding: Theme.spaceS
                            leftPadding: box.pad
                            rightPadding: box.pad
                            wrapMode: Text.Wrap
                            textFormat: Text.PlainText
                            text: root.notice
                            color: root.noticeError ? Theme.error : Theme.ok
                            font: Theme.label
                        }

                        Item {
                            visible: root.confirm === null
                            width: parent.width
                            height: Theme.rowHeight

                            Row {
                                anchors.left: parent.left
                                anchors.leftMargin: box.pad
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: Theme.spaceL

                                KeyHint {
                                    key: "j k"
                                    label: "move"
                                }
                                KeyHint {
                                    key: "/"
                                    label: "filter"
                                }
                                KeyHint {
                                    key: "Tab"
                                    label: root.sortBy === "cpu" ? "sort by memory" : "sort by CPU"
                                }
                                KeyHint {
                                    key: "Del"
                                    label: "terminate"
                                    available: root.selected?.own === true && !root.killing
                                }
                                KeyHint {
                                    key: "Shift+Del"
                                    label: "force kill"
                                    available: root.selected?.own === true && !root.killing
                                }
                                KeyHint {
                                    key: "Esc"
                                    label: root.query !== "" ? "clear filter" : "close"
                                }
                            }
                        }
                    }

                    AboutView {
                        anchors.fill: parent
                        visible: root.view === "about"
                        monitor: root
                        pad: box.pad
                    }
                }
            }
        }
    }
}
