pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// What the status line shows, read once for every surface that draws its
// segments (the line itself and the overlay's tab strip), so the two always
// agree on which segments exist and in what order. Where they sit is
// StatusLayout's job.
import Quickshell
import QtQuick
import "capture.js" as Capture
import "badges.js" as Badges

Singleton {
    // Open projects (and those shown on a monitor), in colour order: an open
    // project keeps its colour index until it is closed, so its slot stays
    // put. A shown project that is not open has no colour (`color` is
    // null): it goes last, in a neutral colour, so it never repeats an open
    // one's.
    readonly property var projects: (StrataState.projects ?? []).filter(p => p.open || p.active || p.monitor).sort((a, b) => colourIndex(a) - colourIndex(b))

    // Each monitor and the project it shows (#240): every status line
    // lights its own monitor's project.
    readonly property var monitors: StrataState.hyprland?.monitors ?? []

    // Whether `p` is the project shown on the screen named `screenName`.
    // Without the monitor list (an older daemon), the focused project.
    function shownOn(p, screenName) {
        const m = monitors.find(m => m.name === screenName);
        return m ? m.project === p.id : !!p.active;
    }

    readonly property int unreadCount: StrataState.parts.notifications?.unread ?? 0
    readonly property bool unread: unreadCount > 0

    // Agents blocked on the user (needing permission or input), or holding
    // a message from another session for them to deliver.
    readonly property var waitingAgents: (StrataState.parts.agents ?? []).filter(a => a.state === "needs_permission" || a.state === "waiting_input" || (a.live?.held?.length ?? 0) > 0)
    // Apps whose badge is urgent, with the pulse approved (#561): the same
    // segment as a waiting agent.
    readonly property var urgentBadges: Badges.pulsing(StrataState.parts.badges)
    readonly property bool needsYou: waitingAgents.length > 0 || urgentBadges.length > 0
    // Who, in words, for the tab strip: {lead, tail}, the lead cut short
    // first.
    readonly property var needsParts: Badges.needsParts(urgentBadges, waitingAgents)

    // Capture in use (#288): apps reading a camera or a mic, or sharing the
    // screen (the `capture` part's uses). `captureQuiet`: only a muted mic,
    // so the mark is dimmed.
    readonly property var captureUses: Capture.uses(StrataState.parts.capture)
    readonly property bool capturing: captureUses.length > 0
    readonly property bool captureQuiet: Capture.quiet(captureUses)

    function colourIndex(p) {
        return typeof p.color === "number" ? p.color : Number.MAX_SAFE_INTEGER;
    }

    // A project's colour; neutral for one without a colour (strata-core
    // frees a project's colour when it closes).
    function projectColor(p) {
        return typeof p.color === "number" ? Theme.projectColor(p.color) : Theme.subtle;
    }
}
