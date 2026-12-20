pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// What the status line shows, read once for every surface that draws its
// segments (the line itself and the overlay's tab strip), so the two always
// agree on which segments exist and in what order. Where they sit is
// StatusLayout's job.
import Quickshell
import QtQuick

Singleton {
    // Open projects (and the focused one), in colour order: an open project
    // keeps its colour index until it is closed, so its slot stays put. A
    // focused project that is not open has no colour (`color` is null): it
    // goes last, in a neutral colour, so it never repeats an open one's.
    readonly property var projects: (StrataState.projects ?? []).filter(p => p.open || p.active).sort((a, b) => colourIndex(a) - colourIndex(b))

    readonly property int unreadCount: StrataState.parts.notifications?.unread ?? 0
    readonly property bool unread: unreadCount > 0

    // Agents blocked on the user (needing permission or input), or holding
    // a message from another session for them to deliver.
    readonly property var waitingAgents: (StrataState.parts.agents ?? []).filter(a => a.state === "needs_permission" || a.state === "waiting_input" || (a.live?.held?.length ?? 0) > 0)
    readonly property bool needsYou: waitingAgents.length > 0

    function colourIndex(p) {
        return typeof p.color === "number" ? p.color : Number.MAX_SAFE_INTEGER;
    }

    // A project's colour; neutral for one without a colour (strata-core
    // frees a project's colour when it closes).
    function projectColor(p) {
        return typeof p.color === "number" ? Theme.projectColor(p.color) : Theme.subtle;
    }
}
