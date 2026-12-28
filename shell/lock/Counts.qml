// The lock screen footer's data: counts, and only counts.
//
// Source: strata-core's `attention.counts` method, which returns integers
// (`unread`, `agentsRunning`, `agentsWaiting`, and the app badges' (#561)
// `badgedApps` and `urgentApps`) and nothing else. This
// file keeps its own minimal connection to the daemon instead of the main
// shell's StrataState: that one subscribes to the state stream, which
// carries notification and agent content, and the lock must never receive
// any. This connection never subscribes, so the daemon only ever sends it
// replies to `attention.counts`. It polls while a lock surface is up and is
// closed otherwise.
//
// Contract:
//
// - Keep the interface to these properties, all integers or bools. The lock
//   screen must never receive notification text, agent names, project names
//   or anything else with content, so do not widen it to objects or strings;
//   a type that cannot carry content cannot leak it. Replies are reduced to
//   integers here, whatever else they might hold.
// - Read-only from the lock screen's side. Nothing shown here is actionable:
//   agents cannot be approved from the lock screen.
// - If the source is unreachable, `available` is false rather than showing
//   stale or zero counts. The lock screen must keep working with strata-core
//   down, so nothing here may block or fail the lock.
pragma Singleton

import Quickshell
import Quickshell.Io
import QtQuick

Singleton {
    id: root

    // Lock surfaces on screen (LockSurface counts itself in and out). The
    // counts are polled only while there is one: while locked.
    property int surfaces: 0
    readonly property bool active: surfaces > 0

    readonly property bool available: source.fresh
    readonly property int agentsRunning: source.agentsRunning
    readonly property int agentsWaiting: source.agentsWaiting
    readonly property int unreadNotifications: source.unread
    // Apps whose badge is urgent and approved (#561): a count, never which.
    readonly property int urgentApps: source.urgentApps

    QtObject {
        id: source

        property bool fresh: false
        property int unread: 0
        property int agentsRunning: 0
        property int agentsWaiting: 0
        property int urgentApps: 0
        // The id of the request in flight, or -1. A poll that finds the last
        // one unanswered marks the counts stale.
        property int pending: -1
        property int nextId: 1

        function count(value) {
            return Number.isInteger(value) && value >= 0 && value <= 2147483647 ? value : null;
        }

        function handle(line) {
            let msg;
            try {
                msg = JSON.parse(line);
            } catch (e) {
                return;
            }
            if (typeof msg !== "object" || msg === null || msg.id !== pending)
                return;
            pending = -1;
            const result = msg.result;
            const unread = count(result?.unread);
            const running = count(result?.agentsRunning);
            const waiting = count(result?.agentsWaiting);
            // A daemon from before badges has none: zero, not an error.
            const urgent = result?.urgentApps === undefined ? 0 : count(result?.urgentApps);
            if (unread === null || running === null || waiting === null || urgent === null) {
                // An error (a daemon without the method, say), or a reply of
                // the wrong shape: show nothing rather than something wrong.
                fresh = false;
                return;
            }
            source.unread = unread;
            source.agentsRunning = running;
            source.agentsWaiting = waiting;
            source.urgentApps = urgent;
            fresh = true;
        }

        function poll() {
            if (!socket.connected)
                return;
            if (pending >= 0)
                fresh = false;
            pending = nextId;
            nextId = nextId % 1000000 + 1;
            socket.write(JSON.stringify({ jsonrpc: "2.0", id: pending, method: "attention.counts" }) + "\n");
            socket.flush();
        }
    }

    Socket {
        id: socket

        path: {
            const override = Quickshell.env("STRATA_SOCKET");
            return override ? override : Quickshell.env("XDG_RUNTIME_DIR") + "/strata/core.sock";
        }

        onConnectionStateChanged: {
            source.pending = -1;
            if (connected)
                source.poll();
            else
                source.fresh = false;
        }

        parser: SplitParser {
            onRead: line => source.handle(line)
        }
    }

    onActiveChanged: {
        if (!active) {
            socket.connected = false;
            source.fresh = false;
        }
    }

    // Connects (and reconnects) while active, and polls once connected.
    Timer {
        interval: 2000
        repeat: true
        running: root.active
        triggeredOnStart: true
        onTriggered: {
            if (socket.connected)
                source.poll();
            else
                socket.connected = true;
        }
    }
}
