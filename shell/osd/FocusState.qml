// When the focus pill shows, and what it says (#248): focus mode starting
// or ending for a project, however it happened (the bind, the CLI, the
// palette, a timer running out). Osd.qml feeds it strata-core's
// `notifications` part, the focused project and the notification centre
// chip's last change, and shows the pill on `changed`; it is plain QtQuick
// so the tests can drive it offscreen (nix/tests/osd.qml).
//
// Watched rather than asked for, as the charging pill is: the part says
// what changed, whoever changed it. The first part after the shell starts
// or strata-core comes back shows nothing, so a restart pops no pill. The
// change the centre's Focus chip made shows nothing either (the chip already
// says it): the chip marks its project and the time, and the first change
// to that project within `chipWindow` ms is skipped (`chipSeen`). Any other
// change shows, the centre open or not. Turning a timed focus on again
// counts as a start, since its end moves.
import QtQuick
import ".."

QtObject {
    id: state

    // strata-core's `notifications` part, or null while it is down.
    property var notes: null
    // The focused project's id, or null.
    property var current: null
    // Project id (as text) -> name.
    property var names: ({})
    // The centre's Focus chip changed this project (id as text) at
    // `chipAt` (ms); "" for none.
    property string chipProject: ""
    property real chipAt: 0
    property int chipWindow: 3000

    // The last change: its project (id as text), whether focus is on now
    // (`active`),
    // and when it ends (unix ms) or null.
    property string project: ""
    property bool active: false
    property var until: null

    // Something to show.
    signal changed
    // The chip's change was seen and skipped: the host clears the mark.
    signal chipSeen

    // Each project in focus mode -> its end (or null), as last seen; null
    // before the first part.
    property var seen: null

    readonly property bool here: current !== null && project === String(current)

    // "Focus on", "Focus off".
    readonly property string word: active ? "Focus on" : "Focus off"
    // "until 15:30", "until turned off", or for another project its name
    // first: "dotfiles · until 15:30", "dotfiles".
    readonly property string detail: {
        const when = active ? (until === null ? "until turned off" : "until " + Qt.formatTime(new Date(until), Theme.clockFormat)) : "";
        if (here)
            return when;
        const name = names[project] || ("project " + project);
        return when ? name + " · " + when : name;
    }

    function snapshot(n) {
        const out = {};
        const until = n.focusUntil ?? {};
        for (const p of n.focus ?? [])
            out[String(p)] = typeof until[p] === "number" ? until[p] : null;
        return out;
    }

    function update() {
        if (!notes) {
            seen = null;
            return;
        }
        const now = snapshot(notes);
        const was = seen;
        seen = now;
        if (was === null)
            return;
        const moved = [];
        for (const p in now)
            if (!(p in was) || was[p] !== now[p])
                moved.push(p);
        for (const p in was)
            if (!(p in now))
                moved.push(p);
        if (moved.length === 0)
            return;
        // The focused project's change if it has one, else the first.
        const focused = current === null ? "" : String(current);
        const p = moved.indexOf(focused) >= 0 ? focused : moved[0];
        if (chipProject !== "" && p === chipProject && Date.now() - chipAt < chipWindow) {
            chipSeen();
            return;
        }
        project = p;
        active = p in now;
        until = active ? now[p] : null;
        changed();
    }

    onNotesChanged: update()
}
