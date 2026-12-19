// Toasts: top-right on the focused monitor, over the focused window, up to
// three stacked (newest on top).
//
// strata-core decides what becomes a toast and for how long (the attention
// router, docs/protocol.md): this only draws what the `notifications.toast`
// and `notifications.closed` events say, and sends the user's clicks back
// with `notifications.dismiss`, `.invoke` and `.reply`. More than three
// toasts can be up at once; the older ones wait, still timing out in the
// daemon, and show as newer ones go.
//
// Toasts never take keyboard focus, with one exception: after the user
// clicks Reply on a notification that offers an inline reply, the window
// takes the keyboard until the reply is sent or Escape cancels it.
import Quickshell
import Quickshell.Hyprland
import Quickshell.Wayland
import QtQuick
import ".."

PanelWindow {
    id: root

    // Critical toasts first, then the rest; newest first within each. Each
    // entry is {tid, critical, json}: the payload as a string, so ListModel
    // does not turn its nested arrays into models of its own. Keeping the
    // critical ones on top pins them: newer normal toasts queue behind them
    // instead of pushing a sticky critical toast out of view.
    ListModel {
        id: toasts
    }

    readonly property int maxShown: 3

    // The toast whose reply field is open, or -1. Its `closed` event (the
    // timeout, say) is held back until the reply is sent or cancelled, so
    // the text being typed is not lost.
    property int replyingId: -1
    property bool closeDeferred: false

    function indexOf(id) {
        for (let i = 0; i < toasts.count; i++) {
            if (toasts.get(i).tid === id)
                return i;
        }
        return -1;
    }

    function criticalCount() {
        let n = 0;
        while (n < toasts.count && toasts.get(n).critical)
            n++;
        return n;
    }

    function show(params) {
        const critical = params.urgency === "critical";
        const entry = { tid: params.id, critical: critical, json: JSON.stringify(params) };
        const i = indexOf(params.id);
        // A replacement updates the toast in place, unless its urgency
        // moved it between the critical and the other toasts.
        if (i >= 0) {
            if (toasts.get(i).critical === critical) {
                toasts.set(i, entry);
                return;
            }
            toasts.remove(i);
        }
        toasts.insert(critical ? 0 : criticalCount(), entry);
    }

    function remove(id) {
        if (id === replyingId) {
            closeDeferred = true;
            return;
        }
        const i = indexOf(id);
        if (i >= 0)
            toasts.remove(i);
    }

    function endReply() {
        const id = replyingId;
        replyingId = -1;
        if (closeDeferred) {
            closeDeferred = false;
            remove(id);
        }
    }

    // Brings the toasts in line with the part after events may have been
    // lost (a reconnect, or the daemon finding this client too slow): the
    // part lists the ids of the toasts up, and their history entries hold
    // the rest. A rebuilt toast has no timeout of its own: the daemon
    // still expires it and sends `closed`. Transient notifications are not
    // in the history, so one that was lost stays lost.
    function resync() {
        const notes = StrataState.parts.notifications;
        if (!notes)
            return;
        const up = notes.toasts ?? [];
        for (let i = toasts.count - 1; i >= 0; i--) {
            const tid = toasts.get(i).tid;
            if (up.indexOf(tid) < 0)
                remove(tid);
        }
        const history = notes.history ?? [];
        // Oldest first, so the newest ends up on top.
        for (const id of up.slice().sort((a, b) => a - b)) {
            if (indexOf(id) >= 0)
                continue;
            const n = history.find(h => h.id === id && h.open);
            if (!n)
                continue;
            show({
                id: n.id,
                app: n.app,
                summary: n.summary,
                body: n.body,
                urgency: n.urgency,
                source: n.source,
                project: n.project,
                projectName: n.projectName,
                desktopEntry: n.desktopEntry,
                actions: n.actions ?? [],
                reply: n.reply ?? null,
                timeoutMs: null
            });
        }
    }

    Connections {
        target: StrataState

        function onResynced() {
            root.resync();
        }

        function onEvent(method, params) {
            if (method === "notifications.toast")
                root.show(params);
            else if (method === "notifications.closed")
                root.remove(params.id);
        }

        // Without the daemon nobody would ever close these.
        function onConnectedChanged() {
            if (!StrataState.connected) {
                root.replyingId = -1;
                root.closeDeferred = false;
                toasts.clear();
            }
        }
    }

    screen: {
        const name = Hyprland.focusedMonitor?.name;
        return Quickshell.screens.find(s => s.name === name) ?? Quickshell.screens[0] ?? null;
    }
    visible: toasts.count > 0

    anchors {
        top: true
        right: true
    }
    margins {
        top: Theme.statusLineHeight + 8 * Theme.scale
        right: 8 * Theme.scale
    }

    // Over windows, never moving them.
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-toasts"
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.keyboardFocus: replyingId >= 0 ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    color: "transparent"
    implicitWidth: 360 * Theme.scale
    implicitHeight: Math.max(1, stack.implicitHeight)

    Column {
        id: stack

        width: parent.width
        spacing: 8 * Theme.scale

        Repeater {
            model: toasts

            Toast {
                required property int index
                required property string json

                width: stack.width
                visible: index < root.maxShown
                toast: JSON.parse(json)
                replying: root.replyingId === toast.id
                onStartReply: root.replyingId = toast.id
                onEndReply: root.endReply()
                // Dismissed, or unknown to the daemon (a lost `closed` event).
                onStale: root.remove(toast.id)
            }
        }
    }
}
