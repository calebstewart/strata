// The palette: one search over projects, windows, desktop apps and actions.
//
// A layer-shell panel that exists all the time but is only mapped while
// open. Open it with
//
//     quickshell ipc -p <shell config> call palette toggle
//
// which is what the `palette` bind from the home-manager module runs (IPC
// rather than a GlobalShortcut: the bind is then an ordinary Hyprland bind
// like every other strata bind, rebindable through programs.strata.binds,
// and works the same in the hyprlang and Lua config formats).
//
// While open the panel takes exclusive keyboard focus. It closes on Escape,
// on a click outside the box, when it loses keyboard focus anyway, and after
// a successful selection.
//
// The data comes from StrataState (the projects part, window.list) and
// Quickshell's own desktop entry index; ranking, frecency and launching
// apps go through strata-core (palette.rank / palette.record / app.launch)
// so this file holds no scoring rules and starts no apps itself.
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import QtQuick
import ".."

PanelWindow {
    id: root

    property bool open: false
    property string query: ""
    // What the list shows: [{ entry, positions }], best first.
    property var results: []
    property int current: 0
    // Index in `results` of an entry waiting for its second Enter.
    property int confirming: -1
    property string status: ""
    property var windows: []

    // Bumped on every ranking request; an answer for an older one is stale.
    property int rankSeq: 0
    // A ranking request is in flight, so `results` is for an older query. Enter
    // waits for it rather than acting on stale rows.
    property bool rankPending: false
    property bool activateWhenRanked: false
    property bool resetOnRank: false
    // True once the surface has had keyboard focus, so a focus-lost close is
    // not triggered by the focus not having arrived yet.
    property bool focusSeen: false

    readonly property int maxRows: 9
    readonly property string kindOrder: "project window action app"

    visible: open
    color: "transparent"
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-palette"
    WlrLayershell.keyboardFocus: open ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    IpcHandler {
        target: "palette"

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
        query = "";
        input.text = "";
        current = 0;
        confirming = -1;
        status = "";
        focusSeen = false;
        activateWhenRanked = false;
        windows = [];
        open = true;
        refresh(true);
        // Windows are fetched fresh: they change far more often than
        // anything else the palette lists.
        StrataState.call("window.list", {}, (err, list) => {
            if (!err && open) {
                windows = list;
                refresh(false);
            }
        });
        input.forceActiveFocus();
    }

    function close() {
        open = false;
        rankSeq++;
        rankPending = false;
        activateWhenRanked = false;
        resetOnRank = false;
    }

    // --- entries ---------------------------------------------------------

    function projectName(id) {
        for (const p of StrataState.projects)
            if (p.id === id)
                return p.name;
        return "";
    }

    // Every entry the palette can offer, in the order that decides ties
    // between never-used entries (the daemon keeps the caller's order).
    function entries() {
        const out = [];
        for (const p of StrataState.projects) {
            out.push({
                kind: "project",
                key: p.path,
                label: p.name,
                extra: p.path,
                hint: p.active ? "active" : p.open ? "open" : "closed",
                project: p
            });
        }
        for (const w of windows) {
            out.push({
                kind: "window",
                key: w.class,
                label: w.title || w.class,
                extra: w.class,
                hint: projectName(w.project) || w.class,
                window: w
            });
        }
        for (const a of Actions.power) {
            out.push({
                kind: "action",
                key: a.key,
                label: a.label,
                extra: a.extra,
                hint: a.hint,
                confirm: a.confirm,
                power: a
            });
        }
        for (const app of DesktopEntries.applications.values) {
            if (app.noDisplay)
                continue;
            out.push({
                kind: "app",
                key: app.id,
                label: app.name,
                extra: [app.genericName, app.comment, app.keywords.join(" ")].join(" "),
                hint: app.genericName,
                app: app
            });
        }
        return out;
    }

    // A typed path (absolute or ~/...) is offered as "open project".
    function pathQuery() {
        let q = query.trim();
        if (q.startsWith("~/") || q === "~")
            q = (Quickshell.env("HOME") || "") + q.slice(1);
        return q.startsWith("/") ? q : "";
    }

    // Re-ranks. `resetSelection` (a changed query) selects the first row; a
    // refresh for new data (windows arriving) keeps the selected entry, found
    // again by kind and key.
    function refresh(resetSelection) {
        const all = entries();
        const seq = ++rankSeq;
        // A reset requested by an earlier, still pending request still stands.
        resetOnRank = resetOnRank || resetSelection;
        rankPending = true;
        const wasConfirming = confirming === current;
        const selected = results[current] ? results[current].entry : null;
        const head = [];
        const path = pathQuery();
        if (path)
            head.push({ entry: { kind: "action", key: "open-project", label: "Open project " + path, hint: "project.open", path: path }, positions: [] });

        const items = all.map(e => ({ kind: e.kind, key: e.key, label: e.label, extra: e.extra || "" }));
        StrataState.call("palette.rank", { query: query, items: items, limit: 50 }, (err, ranked) => {
            if (seq !== rankSeq)
                return;
            rankPending = false;
            const reset = resetOnRank;
            resetOnRank = false;
            let list;
            if (err) {
                // Daemon down: plain substring filtering keeps the power
                // actions reachable.
                const q = query.toLowerCase();
                list = all.filter(e => e.label.toLowerCase().includes(q)).slice(0, 50).map(e => ({ entry: e, positions: [] }));
            } else {
                list = ranked.map(r => ({ entry: all[r.index], positions: r.positions }));
            }
            results = head.concat(list);
            let at = -1;
            if (!reset && selected)
                at = results.findIndex(r => r.entry.kind === selected.kind && r.entry.key === selected.key);
            confirming = at >= 0 && wasConfirming ? at : -1;
            current = Math.max(at, 0);
            if (activateWhenRanked) {
                activateWhenRanked = false;
                activate(current);
            }
        });
    }

    // --- activation ------------------------------------------------------

    function fail(message) {
        status = message;
        confirming = -1;
    }

    function done(entry) {
        if (entry.key && entry.kind)
            StrataState.call("palette.record", { kind: entry.kind, key: entry.key });
        close();
    }

    function activate(index) {
        if (rankPending) {
            activateWhenRanked = true;
            return;
        }
        const item = results[index];
        if (!item)
            return;
        const entry = item.entry;

        // Reboot, power off and log out take a second Enter on the same row.
        if (entry.confirm && confirming !== index) {
            confirming = index;
            return;
        }

        if (entry.power) {
            // Record first: after this the machine may be going away.
            done(entry);
            Quickshell.execDetached(entry.power.command);
        } else if (entry.app) {
            const app = entry.app;
            StrataState.call("app.launch", {
                exec: app.execString,
                name: app.id,
                cwd: app.workingDirectory || undefined,
                terminal: app.runInTerminal
            }, err => err ? fail("Cannot launch " + app.name + ": " + err.message) : done(entry));
        } else if (entry.window) {
            StrataState.call("window.focus", { address: entry.window.address }, err => err ? fail(err.message) : done(entry));
        } else if (entry.project) {
            StrataState.call("project.open", { path: entry.project.path }, err => err ? fail(err.message) : done(entry));
        } else if (entry.path) {
            StrataState.call("project.open", { path: entry.path }, err => err ? fail(err.message) : close());
        }
    }

    function move(delta) {
        if (results.length === 0)
            return;
        current = (current + delta + results.length) % results.length;
        confirming = -1;
    }

    // --- view ------------------------------------------------------------

    function highlighted(text, positions) {
        const esc = s => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
        if (!positions || positions.length === 0)
            return esc(text);
        const chars = Array.from(text);
        const hit = new Set(positions);
        let out = "";
        chars.forEach((c, i) => {
            out += hit.has(i) ? "<font color=\"" + Theme.accent + "\"><b>" + esc(c) + "</b></font>" : esc(c);
        });
        return out;
    }

    // Closing is a click outside the box.
    MouseArea {
        anchors.fill: parent
        onClicked: root.close()
    }

    Rectangle {
        anchors.fill: parent
        color: Qt.alpha(Theme.background, 0.45)
        z: -1
    }

    Rectangle {
        id: box

        readonly property real s: Theme.scale

        width: Math.min(parent.width * 0.62, 760 * s)
        height: column.implicitHeight + 2 * border.width
        x: (parent.width - width) / 2
        y: parent.height * 0.09
        radius: 14 * s
        color: Theme.surface
        border.color: Theme.surfaceHigh
        border.width: 1

        // Swallow clicks so the click-outside area behind does not see them.
        MouseArea {
            anchors.fill: parent
        }

        Column {
            id: column

            x: box.border.width
            y: box.border.width
            width: box.width - 2 * box.border.width

            Item {
                width: parent.width
                height: 52 * box.s

                Text {
                    id: prompt
                    anchors.left: parent.left
                    anchors.leftMargin: 18 * box.s
                    anchors.verticalCenter: parent.verticalCenter
                    text: "›"
                    color: Theme.accent
                    font.pixelSize: 20 * box.s
                }

                TextInput {
                    id: input

                    anchors.left: prompt.right
                    anchors.leftMargin: 10 * box.s
                    anchors.right: parent.right
                    anchors.rightMargin: 18 * box.s
                    anchors.verticalCenter: parent.verticalCenter
                    color: Theme.foreground
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.background
                    font.pixelSize: 18 * box.s
                    clip: true
                    focus: true

                    onTextChanged: {
                        root.query = text;
                        root.status = "";
                        // An Enter waiting for the old query's ranking must
                        // not act on the rows of the new one.
                        root.activateWhenRanked = false;
                        root.refresh(true);
                    }

                    onActiveFocusChanged: {
                        if (activeFocus)
                            root.focusSeen = true;
                        else if (root.open && root.focusSeen)
                            root.close();
                    }

                    Keys.onPressed: event => {
                        const ctrl = event.modifiers & Qt.ControlModifier;
                        if (event.key === Qt.Key_Escape) {
                            root.close();
                        } else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                            root.activate(root.current);
                        } else if (event.key === Qt.Key_Down || event.key === Qt.Key_Tab || (ctrl && (event.key === Qt.Key_N || event.key === Qt.Key_J))) {
                            root.move(1);
                        } else if (event.key === Qt.Key_Up || event.key === Qt.Key_Backtab || (ctrl && (event.key === Qt.Key_P || event.key === Qt.Key_K))) {
                            root.move(-1);
                        } else if (event.key === Qt.Key_PageDown) {
                            root.move(root.maxRows);
                        } else if (event.key === Qt.Key_PageUp) {
                            root.move(-root.maxRows);
                        } else {
                            return;
                        }
                        event.accepted = true;
                    }
                }
            }

            Rectangle {
                width: parent.width
                height: 1
                color: Theme.surfaceHigh
            }

            ListView {
                id: list

                width: parent.width
                height: Math.min(count, root.maxRows) * 40 * box.s + (count > 0 ? 8 * box.s : 0)
                topMargin: 4 * box.s
                bottomMargin: 4 * box.s
                clip: true
                interactive: false
                model: root.results
                currentIndex: root.current
                highlightFollowsCurrentItem: true
                highlightMoveDuration: 0

                delegate: Item {
                    id: row

                    required property var modelData
                    required property int index

                    readonly property bool selected: index === root.current
                    readonly property bool confirming: index === root.confirming

                    width: list.width
                    height: 40 * box.s

                    Rectangle {
                        anchors.fill: parent
                        anchors.leftMargin: 6 * box.s
                        anchors.rightMargin: 6 * box.s
                        radius: 8 * box.s
                        color: row.confirming ? Theme.error : row.selected ? Theme.surfaceHigh : "transparent"
                    }

                    Text {
                        id: kind

                        x: 20 * box.s
                        width: 70 * box.s
                        anchors.verticalCenter: parent.verticalCenter
                        text: row.modelData.entry.kind
                        color: row.confirming ? Theme.background : Theme.subtle
                        font.family: "monospace"
                        font.pixelSize: 11 * box.s
                        font.letterSpacing: 1
                        font.capitalization: Font.AllUppercase
                    }

                    Text {
                        id: hint

                        anchors.right: parent.right
                        anchors.rightMargin: 20 * box.s
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.min(implicitWidth, row.width * 0.3)
                        elide: Text.ElideRight
                        horizontalAlignment: Text.AlignRight
                        textFormat: Text.PlainText
                        text: row.confirming ? "Enter again to confirm" : (row.modelData.entry.hint || "")
                        color: row.confirming ? Theme.background : Theme.subtle
                        font.family: "monospace"
                        font.pixelSize: 12 * box.s
                    }

                    Text {
                        anchors.left: kind.right
                        anchors.leftMargin: 12 * box.s
                        anchors.right: hint.left
                        anchors.rightMargin: 12 * box.s
                        anchors.verticalCenter: parent.verticalCenter
                        elide: Text.ElideRight
                        textFormat: Text.StyledText
                        text: root.highlighted(row.modelData.entry.label, row.confirming ? [] : row.modelData.positions)
                        color: row.confirming ? Theme.background : Theme.foreground
                        font.pixelSize: 15 * box.s
                    }

                    MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        onEntered: {
                            root.current = row.index;
                            root.confirming = -1;
                        }
                        onClicked: root.activate(row.index)
                    }
                }
            }

            Text {
                visible: root.status !== "" || (root.results.length === 0 && root.query !== "")
                width: parent.width
                height: visible ? 36 * box.s : 0
                leftPadding: 20 * box.s
                verticalAlignment: Text.AlignVCenter
                textFormat: Text.PlainText
                text: root.status !== "" ? root.status : "No matches"
                color: root.status !== "" ? Theme.error : Theme.subtle
                font.pixelSize: 13 * box.s
            }
        }
    }
}
