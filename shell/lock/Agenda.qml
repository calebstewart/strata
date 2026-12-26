// The lock screen's agenda (#377), off unless
// `programs.strata.lock.agenda.enable`: the next few events, from
// strata-core's `calendar.lock`.
//
// Like Counts.qml, it keeps its own minimal connection to the daemon and
// never subscribes to the state stream, so the daemon only ever sends it
// replies to `calendar.lock`. That method is cut down in strata-core to
// LockConfig.agenda's level: at "busy" a title never leaves the daemon.
// It is polled while a LockAgenda is on screen, and closed otherwise.
//
// Contract:
//
// - `events` holds only what lockagenda.js's clean() keeps: a day, times,
//   a colour index and one string (the title at "titles", the calendar's
//   name at "busy"). Never a location or anything else from the feed.
// - Read-only: nothing here is actionable.
// - If strata-core is unreachable or answers with an error (the option off
//   there), `events` is empty and nothing shows. Nothing here may block or
//   fail the lock.
pragma Singleton

import Quickshell
import Quickshell.Io
import QtQuick
import "lockagenda.js" as AgendaRows

Singleton {
    id: root

    // LockAgenda items on screen (each counts itself in and out).
    property int surfaces: 0
    readonly property bool active: surfaces > 0 && LockConfig.agenda !== "off"

    readonly property var events: source.events

    // The machine resumed (shell.qml's `wakes`, through each LockAgenda).
    // Qt's timers stand still through a suspend, so what was shown came
    // before it: a "tomorrow" that is now today. Drop it and ask again at
    // once. Each screen's surface reports the same wake; only the first
    // counts.
    function resumed(wakes: int): void {
        if (wakes === source.wakes)
            return;
        source.wakes = wakes;
        source.events = [];
        // The poller triggers on start: it polls, or connects first.
        if (active)
            poller.restart();
    }

    QtObject {
        id: source

        property var events: []
        // The id of the request in flight, or -1. A poll that finds the last
        // one unanswered drops the events.
        property int pending: -1
        property int nextId: 1
        // The last wake resumed() acted on.
        property int wakes: 0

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
            events = AgendaRows.clean(msg.result, LockConfig.agenda) ?? [];
        }

        function poll() {
            if (!socket.connected)
                return;
            if (pending >= 0)
                events = [];
            pending = nextId;
            nextId = nextId % 1000000 + 1;
            socket.write(JSON.stringify({ jsonrpc: "2.0", id: pending, method: "calendar.lock" }) + "\n");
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
                source.events = [];
        }

        parser: SplitParser {
            onRead: line => source.handle(line)
        }
    }

    onActiveChanged: {
        if (!active) {
            socket.connected = false;
            source.events = [];
        }
    }

    // Connects (and reconnects) while active, and polls once connected.
    // The rows follow the clock in between (LockAgenda.qml).
    Timer {
        id: poller

        interval: 30000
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
