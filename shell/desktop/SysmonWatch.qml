// The system card's samples (#403): one `sysmon.watch` while `users` is
// above 0. It lives with DesktopWindow, which outlives the cards, so a watch
// answered after its card is gone (a quick flick through workspaces) is
// still unwatched: a card cannot do that from its own destroyed context.
// Cards count themselves in and out with `users`.
import QtQuick
import ".."
import "../sysmon/sysmon.js" as Sysmon

QtObject {
    id: root

    property int users: 0
    readonly property bool active: users > 0

    // This watch, -1 while none is held.
    property int watch: -1
    // A sysmon.watch is on its way.
    property bool asking: false
    property var hist: ({
            total: [],
            net: {}
        })
    property var cpu: null
    property var memory: null

    function start() {
        if (!active || asking || watch >= 0 || !StrataState.connected)
            return;
        asking = true;
        StrataState.call("sysmon.watch", {}, (err, result) => {
            root.asking = false;
            if (err || !result)
                return;
            if (root.active) {
                root.watch = result.watch;
            } else {
                StrataState.call("sysmon.unwatch", {
                    watch: result.watch
                });
            }
        });
    }

    function stop() {
        if (watch >= 0)
            StrataState.call("sysmon.unwatch", {
                watch: watch
            });
        watch = -1;
        hist = {
            total: [],
            net: {}
        };
        cpu = null;
        memory = null;
    }

    onActiveChanged: active ? start() : stop()

    readonly property Connections connection: Connections {
        target: StrataState

        // A new connection has no watches: start again.
        function onConnectedChanged() {
            root.watch = -1;
            root.asking = false;
            root.start();
        }

        // Samples for the system monitor's own watch come on the same
        // connection; only this one's count. One sent before the answer to
        // sysmon.watch is dropped: the next comes a moment later.
        function onEvent(method, params) {
            if (method !== "sysmon.sample" || root.watch < 0 || params?.watch !== root.watch)
                return;
            root.hist = Sysmon.history(root.hist, params);
            root.cpu = params.cpu ?? null;
            root.memory = params.memory ?? null;
        }
    }
}
