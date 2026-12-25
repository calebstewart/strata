// Tells strata-core which monitors show the weather card on their desktop
// (#406, `desktop.shown`), so the weather is fetched only while one does.
// Each DesktopWindow sets its monitor here as the card comes and goes; the
// whole list is sent when it changes, and again on a new connection
// (strata-core forgets a connection's list when it closes).
import QtQuick
import ".."

Item {
    id: root

    // Monitor name -> true while it shows the weather card.
    property var showing: ({})
    // The list last sent on this connection, as JSON; "" for none yet.
    property string sent: ""

    readonly property var monitors: Object.keys(showing).filter(name => showing[name]).sort()

    function set(name, on) {
        if ((showing[name] === true) === on)
            return;
        const next = Object.assign({}, showing);
        if (on)
            next[name] = true;
        else
            delete next[name];
        showing = next;
    }

    function report() {
        if (!StrataState.connected)
            return;
        const key = JSON.stringify(monitors);
        if (key === sent)
            return;
        sent = key;
        StrataState.call("desktop.shown", {
            monitors: monitors
        }, err => {
            if (err) {
                console.warn("strata: desktop.shown failed:", JSON.stringify(err));
                // Sent again on the next change.
                root.sent = "";
            }
        });
    }

    onMonitorsChanged: Qt.callLater(report)

    Connections {
        target: StrataState

        function onConnectedChanged() {
            root.sent = "";
            Qt.callLater(root.report);
        }
    }
}
