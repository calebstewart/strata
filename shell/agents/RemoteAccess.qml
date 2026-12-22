pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// Remote access (#260): opens the setup dialog (RemoteSetup.qml) from
// wherever asks for it: a session's Remote chip while remote access is not
// set up, or "Remote access: reconfigure" in the palette.

import Quickshell
import QtQuick

Singleton {
    // The dialog should open. `agentId` is the session to switch on once it
    // is saved, or "".
    signal setupRequested(string agentId)

    function setup(agentId) {
        setupRequested(agentId ?? "");
    }
}
