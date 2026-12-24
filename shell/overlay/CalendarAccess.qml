pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// Calendars (#261): opens the setup dialog (CalendarSetup.qml) from the
// palette's "Calendar: set up" and "Calendars".

import Quickshell
import QtQuick

Singleton {
    signal setupRequested

    function setup() {
        setupRequested();
    }
}
