// The issues card's reads (#407): a project's open issues (project.issues,
// whose cache the project tab shares) and pull requests (project.pulls),
// asked for when it is made and every 5 minutes while it lasts.
// strata-core answers from its cache while that is fresh, so switching
// between empty workspaces reads nothing from GitHub.
//
// DesktopWidgets holds it, rather than the card, so that the card can
// stay out of the columns until GitHub has answered and drop out when the
// project has no GitHub; it exists only while the desktop shows.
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
    // Why there is no issue list: {reason, until?}, or null.
    property var error: null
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
        if (projectId === null)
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
            // The issue list says why GitHub could not be read.
            pulls = err ? null : result;
        });
    }

    onProjectIdChanged: {
        issues = null;
        pulls = null;
        error = null;
        answered = false;
        read();
    }
    Component.onCompleted: read()

    Timer {
        running: root.projectId !== null
        repeat: true
        // strata-core's FRESH_MS: a sooner ask would be the cache's.
        interval: 5 * 60 * 1000
        onTriggered: root.read()
    }
}
