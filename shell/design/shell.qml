//@ pragma AppId strata-design
// The design viewer's entry point (docs/agents.md, "Design mode"): its own
// Quickshell instance, with QtWebEngine, so Chromium stays out of
// strata-shell. A crash here cannot take the bar, the notifications or the
// lock with it, and the WebEngine memory comes back when this exits.
//
// One process for every project. strata-core starts it (its config's
// `design.viewer`) while a design is open and none is attached; it attaches
// with `design.viewer.attach` on every connection and shows one window per
// entry in the `designs` part. It quits when `designs` is empty: unloading
// the views alone leaves ~200 MB behind.
//
// Packaged by nix/design.nix, which puts StrataState.qml, Theme.qml and
// DesignConfig.qml next to this file.
import Quickshell
import QtQuick

ShellRoot {
    id: root

    // Agent ids with an open design, in a stable order: Variants keeps the
    // window of an id that stays, so a revision or a note never remaps it.
    readonly property var agents: Object.keys(StrataState.parts.designs ?? {}).sort()

    // Attached on the current connection. Until then nothing quits: the
    // state may still be the empty one from before the subscription.
    property bool attached: false

    function quit(why) {
        console.info("strata-design: quitting:", why);
        Qt.quit();
    }

    function attach() {
        StrataState.call("design.viewer.attach", {}, (err, _result) => {
            if (err) {
                // Another viewer is attached (or strata-core is too old to
                // know the method): two would open every window twice.
                quit("design.viewer.attach failed: " + JSON.stringify(err));
                return;
            }
            attached = true;
            if (agents.length === 0)
                quit("no design is open");
        });
    }

    onAgentsChanged: {
        if (attached && agents.length === 0)
            quit("the last design closed");
    }

    Connections {
        target: StrataState

        function onConnectedChanged() {
            root.attached = false;
            if (StrataState.connected)
                root.attach();
        }
    }

    // strata-core away for good: give the memory back. It starts a new
    // viewer when it comes back with a design open.
    Timer {
        interval: 30000
        running: !StrataState.connected
        onTriggered: root.quit("strata-core has been unreachable for 30 s")
    }

    Component.onCompleted: {
        if (StrataState.connected)
            attach();
    }

    Variants {
        model: root.agents

        DesignWindow {}
    }
}
