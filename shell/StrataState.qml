pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// The one connection between the UI and strata-core (docs/protocol.md).
//
// It is created lazily, like every QML singleton; shell.qml touches it at
// startup so the connection does not wait for the first reader.
//
// Every QML feature reads daemon state and calls RPC methods through this
// singleton rather than opening its own socket, so there is one subscription,
// one reconnect loop, and one place that knows the wire format.
//
//   StrataState.parts.projects       // any state part, replaced wholesale
//   StrataState.projects             // shorthands for the parts phase 1 uses
//   StrataState.call("project.open", { project: "strata" }, (err, result) => ...)
//   Connections { target: StrataState; function onEvent(method, params) { ... } }
//
// `event` fires for every notification that is not part of the state stream
// (anything other than state.update / state.snapshot), so a feature that
// needs one-off messages (a toast, say) defines a method name in
// docs/protocol.md and listens here.

import Quickshell
import Quickshell.Io
import QtQuick

Singleton {
    id: root

    // Every part the daemon streams, keyed by part name. Assigning a new
    // object on each change (instead of mutating) is what makes bindings on
    // `parts.<name>` re-evaluate.
    property var parts: ({})

    readonly property bool connected: socket.connected && subscribed
    property bool subscribed: false

    readonly property var core: parts.core ?? null
    readonly property var hyprland: parts.hyprland ?? null
    readonly property var projects: parts.projects ?? []

    signal event(string method, var params)
    // `parts` was replaced wholesale: on (re)subscribing, and after the daemon
    // found this client too slow (`state.snapshot`), when events may have
    // been lost too. A feature that mirrors events (toasts) rebuilds here.
    signal resynced

    // Calls `method` with `params`; `callback(error, result)` is optional and
    // receives the JSON-RPC error object or the result. Calls made while
    // disconnected fail immediately rather than queueing, so a feature never
    // acts on a stale request after a reconnect.
    function call(method, params, callback) {
        if (!socket.connected) {
            if (callback)
                callback({ code: -32000, message: "strata-core is not connected" }, null);
            return;
        }
        const id = nextId++;
        if (callback)
            pending[id] = callback;
        send({ jsonrpc: "2.0", id: id, method: method, params: params ?? {} });
    }

    // Ids 1.. are used for calls; the subscription uses its own fixed id.
    readonly property int subscribeId: 0
    property int nextId: 1
    property var pending: ({})

    function send(message) {
        socket.write(JSON.stringify(message) + "\n");
        socket.flush();
    }

    function failPending() {
        const callbacks = pending;
        pending = {};
        for (const id in callbacks)
            callbacks[id]({ code: -32000, message: "strata-core disconnected" }, null);
    }

    function handle(line) {
        let msg;
        try {
            msg = JSON.parse(line);
        } catch (e) {
            console.warn("strata: unparseable message from strata-core:", e);
            return;
        }

        if (msg.id === subscribeId && msg.method === undefined) {
            if (msg.result) {
                parts = msg.result.state;
                subscribed = true;
                resynced();
            } else {
                console.warn("strata: state.subscribe failed:", JSON.stringify(msg.error));
            }
        } else if (msg.id !== undefined && msg.method === undefined) {
            const callback = pending[msg.id];
            delete pending[msg.id];
            if (callback)
                callback(msg.error ?? null, msg.result ?? null);
        } else if (msg.method === "state.update") {
            parts = Object.assign({}, parts, { [msg.params.part]: msg.params.value });
        } else if (msg.method === "state.snapshot") {
            parts = msg.params.state;
            resynced();
        } else if (msg.method !== undefined) {
            event(msg.method, msg.params ?? null);
        }
    }

    Socket {
        id: socket

        path: {
            const override = Quickshell.env("STRATA_SOCKET");
            return override ? override : Quickshell.env("XDG_RUNTIME_DIR") + "/strata/core.sock";
        }

        // Connect after construction: a socket that connects while its
        // properties are still being set emits connectionStateChanged before
        // the handler below is attached, and the subscription is never sent.
        Component.onCompleted: connected = true

        onConnectionStateChanged: {
            if (connected) {
                root.send({ jsonrpc: "2.0", id: root.subscribeId, method: "state.subscribe" });
            } else {
                root.subscribed = false;
                root.failPending();
            }
        }

        parser: SplitParser {
            onRead: line => root.handle(line)
        }
    }

    // Quickshell does not reconnect by itself. strata-core starts alongside
    // the shell and restarts on failure, so a short fixed retry is enough.
    Timer {
        interval: 1000
        repeat: true
        running: !socket.connected
        onTriggered: socket.connected = true
    }
}
