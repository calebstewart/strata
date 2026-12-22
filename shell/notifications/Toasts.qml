// Toasts: top-right on the focused monitor, over the focused window, up to
// three stacked (newest on top).
//
// strata-core decides what becomes a toast and for how long (the attention
// router, docs/protocol.md): this only draws what the `notifications.toast`
// and `notifications.closed` events say, and sends the user's clicks back
// with `notifications.dismiss`, `.invoke` and `.reply`, and `.hold` while
// the pointer is on one. More than three toasts can be up at once; the
// older ones wait out of sight ("+N more"), still timing out in the daemon,
// and slide in as newer ones go.
//
// Toasts never take keyboard focus, with one exception: after the user
// clicks Reply on a notification that offers an inline reply, the window
// takes the keyboard until the reply is sent or Escape cancels it.
//
// While the notification centre's drawer is open (NotificationCentre),
// this window hides: the drawer, where toasts appear, lists the same
// notifications from the history instead. The toasts are kept, and timed
// by the daemon as always, so one still up when the drawer closes shows
// again. Transient toasts, which the history never holds, are handed to
// the drawer (`NotificationCentre.live`) to show at its top.
import Quickshell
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
        const entry = { tid: params.id, critical: critical, leaving: false, json: JSON.stringify(params) };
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
        if (i < 0)
            return;
        // Hidden behind the drawer: nothing to fade.
        if (NotificationCentre.open)
            toasts.remove(i);
        else
            // The toast fades out first, then its delegate calls `drop`.
            toasts.setProperty(i, "leaving", true);
    }

    // Takes a faded-out toast out of the model.
    function drop(id) {
        const i = indexOf(id);
        if (i >= 0 && toasts.get(i).leaving)
            toasts.remove(i);
    }

    // The transient toasts up, for the drawer (see the header).
    function syncLive() {
        const live = [];
        for (let i = 0; i < toasts.count; i++) {
            const entry = toasts.get(i);
            if (entry.leaving)
                continue;
            const toast = JSON.parse(entry.json);
            if (toast.transient === true)
                live.push(toast);
        }
        if (JSON.stringify(live) !== JSON.stringify(NotificationCentre.live))
            NotificationCentre.live = live;
    }

    // A toast fading out as the window hides would never finish fading.
    Connections {
        target: NotificationCentre

        function onOpenChanged() {
            if (!NotificationCentre.open)
                return;
            for (let i = toasts.count - 1; i >= 0; i--) {
                if (toasts.get(i).leaving)
                    toasts.remove(i);
            }
        }
    }

    Connections {
        target: toasts

        function onCountChanged() {
            root.syncLive();
        }

        function onDataChanged() {
            root.syncLive();
        }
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
    // the rest, and `toastTimeouts` which of them time out (the daemon
    // runs the timers and sends `closed`). Transient notifications are not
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
        const timeouts = notes.toastTimeouts ?? {};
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
                bodyMarkup: n.bodyMarkup,
                // A data: image (from image-data) is not in the history:
                // the rebuilt toast falls back to the app icon.
                image: n.image,
                appIcon: n.appIcon,
                time: n.time,
                urgency: n.urgency,
                source: n.source,
                project: n.project,
                projectName: n.projectName,
                desktopEntry: n.desktopEntry,
                actions: n.actions ?? [],
                reply: n.reply ?? null,
                request: n.request ?? false,
                timeoutMs: timeouts[id] ?? null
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

    screen: FocusedScreen.screen
    visible: toasts.count > 0 && !NotificationCentre.open

    anchors {
        top: true
        right: true
    }

    // The surface is larger than the stack by `shadowRoom` on every side, so
    // the toasts' shadows are not clipped; the margins take it back so the
    // stack itself sits where it always did.
    readonly property real shadowRoom: Theme.shadowRadius + Theme.shadowOffsetY
    margins {
        top: Theme.statusLineHeight + Theme.spaceS - shadowRoom
        right: Theme.spaceS - shadowRoom
    }

    // Over windows, never moving them.
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-toasts"
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.keyboardFocus: replyingId >= 0 && !NotificationCentre.open ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    color: "transparent"
    implicitWidth: Theme.toastWidth + 2 * shadowRoom
    implicitHeight: Math.max(1, stack.implicitHeight) + 2 * shadowRoom

    // Only the toasts take the pointer; the shadow room around them is
    // click-through to the windows underneath.
    mask: Region {
        item: stack
    }

    Column {
        id: stack

        x: root.shadowRoom
        y: root.shadowRoom
        width: Theme.toastWidth
        spacing: Theme.spaceS

        Repeater {
            model: toasts

            Toast {
                required property int index
                required property string json
                required property bool leaving

                width: stack.width
                exiting: leaving
                onGone: root.drop(toast.id)
                shown: index < root.maxShown
                visible: shown
                toast: JSON.parse(json)
                replying: root.replyingId === toast.id
                onStartReply: {
                    root.replyingId = toast.id;
                    // Replying takes the keyboard, which the scratch
                    // terminal holds while it is up (`stay_focused`).
                    if (StrataState.parts.scratch?.shown)
                        StrataState.call("scratch.hide", {});
                }
                onEndReply: root.endReply()
                // Dismissed, or unknown to the daemon (a lost `closed` event).
                onStale: root.remove(toast.id)
            }
        }

        // The toasts waiting behind the first three.
        Text {
            width: parent.width
            visible: toasts.count > root.maxShown
            rightPadding: Theme.spaceXs
            horizontalAlignment: Text.AlignRight
            text: "+" + (toasts.count - root.maxShown) + " more"
            textFormat: Text.PlainText
            color: Theme.text3
            font: Theme.hint
        }
    }
}
