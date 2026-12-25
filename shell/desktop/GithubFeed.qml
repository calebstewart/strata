// The issues card's reads (#407): a project's open issues (project.issues,
// whose cache the project tab shares) and pull requests (project.pulls),
// asked for once when it is made, to learn whether the card has anything
// to show, then again when the card is placed and every 5 minutes while
// it stays placed (`placed`: not while it is dropped for room).
// strata-core answers from its cache while that is fresh, so switching
// between empty workspaces reads nothing from GitHub.
//
// DesktopWidgets holds it, rather than the card, so that the card can
// stay out of the columns until GitHub has answered and drop out when the
// project has no GitHub. It is kept while the desktop is hidden, but asks
// nothing then (`paused`): a read it would have made waits for the desktop
// to show, and showing reads again.
import QtQuick
import ".."
import "desktop.js" as Desktop

Item {
    id: root

    // The project's id; no reads without one.
    property var projectId: null
    // project.issues' and project.pulls' answers, or null.
    property var issues: null
    property var pulls: null
    // Why there is no issue list, and no pull request list: {reason,
    // until?}, or null.
    property var error: null
    property var pullsError: null
    // Whether the card is in the columns now (DesktopWidgets).
    property bool placed: false
    // The desktop is hidden.
    property bool paused: false
    // Issues turned off on the repository: the issue list is refused
    // (no_access) while pull requests read fine.
    readonly property bool issuesOff: !!error && error.reason === "no_access" && pulls !== null
    // Whether either read has answered for this project.
    property bool answered: false
    // When the lists were last asked for, for the stale note's age.
    property real now: Date.now()

    // The card shows once GitHub has answered, unless there is no GitHub
    // for this project.
    readonly property bool showable: projectId !== null && answered && !(error && Desktop.githubAbsent(error.reason))

    // A read for an earlier project answering late is dropped.
    property int request: 0

    function errorOf(err) {
        return {
            reason: err.code === -32601 ? "old_core" : err.data?.reason ?? "other",
            until: err.data?.until
        };
    }

    function read() {
        if (projectId === null || paused)
            return;
        const asked = ++request;
        const project = projectId;
        now = Date.now();
        StrataState.call("project.issues", {
            project: project
        }, (err, result) => {
            if (asked !== request)
                return;
            answered = true;
            if (err) {
                issues = null;
                error = errorOf(err);
            } else {
                issues = result;
                error = null;
            }
        });
        StrataState.call("project.pulls", {
            project: project
        }, (err, result) => {
            if (asked !== request)
                return;
            pulls = err ? null : result;
            pullsError = err ? errorOf(err) : null;
        });
    }

    onProjectIdChanged: {
        // Drops the last project's reads still on their way, also when
        // read() asks nothing now (paused).
        ++request;
        issues = null;
        pulls = null;
        error = null;
        pullsError = null;
        answered = false;
        read();
    }
    Component.onCompleted: read()
    // Shown again: the first read for a project changed while hidden, or a
    // fresh one (from strata-core's cache while that is fresh).
    onPausedChanged: if (!paused && (placed || !answered))
        read()
    // Placed again after being dropped for room: what it shows may be old.
    onPlacedChanged: {
        if (placed && answered)
            read();
    }

    Timer {
        running: root.projectId !== null && root.placed && !root.paused
        repeat: true
        interval: Desktop.refreshMs
        onTriggered: root.read()
    }
}
