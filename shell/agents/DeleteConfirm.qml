// "Delete…" on a session's tab: the confirm before agent.discard, which
// stops the agent, removes its worktree with whatever is in it and deletes
// its branch. It says what goes for good, from agent.diff: files with
// uncommitted changes, new files never added, and commits no other branch
// has.
//
// Cancel is the default: it has the keyboard, so Enter and Esc both keep
// everything. Delete takes a click, or Tab to it and then Enter.
import QtQuick
import ".."

Item {
    id: confirm

    // The session to delete; null while closed.
    property var agent: null
    // agent.diff's answer, or why there is none.
    property var diff: null
    property string error: ""
    property bool deleting: false
    // Which show() an agent.diff answer is for. Not `agent` itself: a
    // session handed over from the tabs' Repeater comes back from this
    // property as a new wrapper, so `agent !== a` held for every answer
    // and Delete never woke up (#178).
    property int request: 0
    // How long agent.diff may take (ms) before Delete stops waiting for it.
    property int diffWait: 10000

    readonly property bool open: agent !== null
    // What is lost is shown (or why it cannot be): Delete can be used.
    readonly property bool ready: diff !== null || error !== ""
    readonly property string title: agent ? (agent.title || agent.name) : ""
    readonly property var files: diff ? diff.files ?? [] : []
    readonly property int changed: files.filter(f => f.uncommitted && f.status !== "untracked").length
    readonly property int added: files.filter(f => f.status === "untracked").length
    readonly property int unmerged: diff ? diff.unmerged ?? 0 : 0
    // git could not count them, which is not none.
    readonly property bool uncounted: diff !== null && typeof diff.unmerged !== "number"
    // The worktree is not on the session's branch: what of it stays.
    readonly property string elsewhere: {
        const at = diff ? diff.checkedOut : null;
        return !at ? "" : at.branch ? "Its worktree is on the branch " + at.branch + ", which stays with its commits.\n\n" : "Its worktree is on no branch.\n\n";
    }
    // What is lost, one line each.
    readonly property var losses: {
        if (!diff)
            return [];
        const out = [];
        const n = (k, one, many) => k + " " + (k === 1 ? one : many);
        if (changed > 0)
            out.push(n(changed, "file with uncommitted changes", "files with uncommitted changes"));
        if (added > 0)
            out.push(n(added, "new file never committed", "new files never committed"));
        if ((diff.omittedFiles ?? 0) > 0)
            out.push(n(diff.omittedFiles, "more changed file", "more changed files"));
        if (unmerged > 0)
            out.push(n(unmerged, "commit", "commits") + " not merged into " + (diff.target ?? "the checkout's branch"));
        if (uncounted)
            out.push("commits, if there are any: strata could not count them");
        return out;
    }

    // It closed; the keyboard can go back.
    signal closed
    // agent.discard failed: why.
    signal failed(string message)

    function show(a) {
        agent = a;
        diff = null;
        error = "";
        deleting = false;
        cancelButton.forceActiveFocus();
        const r = ++request;
        diffTimeout.restart();
        StrataState.call("agent.diff", { id: a.id }, (err, result) => {
            // Late, after the timeout: still taken, unless Delete was pressed.
            if (r !== request || !open || deleting || diff !== null)
                return;
            diffTimeout.stop();
            if (err) {
                error = err.message;
            } else {
                error = "";
                diff = result;
            }
        });
    }

    function close() {
        if (!open)
            return;
        request++;
        diffTimeout.stop();
        agent = null;
        closed();
    }

    function remove() {
        // Not before what is lost (or why it cannot be said) is shown.
        if (!agent || deleting || !ready)
            return;
        const a = agent;
        const r = request;
        deleting = true;
        StrataState.call("agent.discard", { id: a.id }, err => {
            // Closed meanwhile, maybe opened again for another session: that
            // one is not this answer's to close. A failure is still told.
            if (r === request) {
                deleting = false;
                close();
            }
            if (err)
                failed(err.message);
        });
    }

    visible: open
    anchors.fill: parent
    z: 11

    // agent.diff runs git in the worktree and can take a while; after this
    // long Delete is given up waiting, as when the diff fails.
    Timer {
        id: diffTimeout

        interval: confirm.diffWait
        onTriggered: {
            if (confirm.open && !confirm.ready)
                confirm.error = "no answer after " + Math.round(interval / 1000) + " seconds";
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Qt.alpha(Theme.background, 0.6)

        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.RightButton
            onPressed: confirm.close()
        }
    }

    Rectangle {
        id: card

        anchors.centerIn: parent
        width: Math.min(Theme.paletteWidth * 0.6, parent.width - 2 * Theme.spaceL)
        height: body.implicitHeight + 2 * Theme.spaceL
        radius: Theme.radiusCard
        color: Theme.surface
        border.width: Theme.hairline
        border.color: Theme.error

        MouseArea {
            anchors.fill: parent
        }

        Column {
            id: body

            x: Theme.spaceL
            y: Theme.spaceL
            width: parent.width - 2 * Theme.spaceL
            spacing: Theme.spaceM

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "Delete " + confirm.title + "?"
                color: Theme.foreground
                font: Theme.title
            }

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: confirm.agent ? "This stops it, removes its worktree " + (confirm.agent.worktree ?? "") + " with everything in it, deletes its branch " + (confirm.agent.branch ?? "") + " and closes its tab." : ""
                color: Theme.text2
                font: Theme.body
            }

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: {
                    if (confirm.error)
                        return "strata could not look at the worktree (" + confirm.error + "): whatever is in it is lost.";
                    if (!confirm.diff)
                        return "Looking at what would be lost…";
                    if (confirm.losses.length === 0)
                        return confirm.elsewhere + "Nothing is uncommitted, and every commit is in " + (confirm.diff.target ?? "the checkout's branch") + " or on another branch.";
                    return confirm.elsewhere + "Lost for good:\n" + confirm.losses.map(l => "• " + l).join("\n");
                }
                color: confirm.error || confirm.losses.length > 0 ? Theme.error : Theme.text2
                font: Theme.body
            }

            Row {
                anchors.right: parent.right
                spacing: Theme.spaceS

                Button {
                    id: cancelButton

                    label: "Cancel"
                    other: deleteButton
                    onActivated: confirm.close()
                }

                Button {
                    id: deleteButton

                    label: confirm.deleting ? "Deleting…" : confirm.ready ? "Delete" : "Looking…"
                    danger: true
                    // Not before what is lost is shown: no focus, no click.
                    enabled: confirm.ready
                    other: cancelButton
                    onActivated: confirm.remove()
                }
            }
        }
    }

    component Button: Rectangle {
        id: button

        property string label
        property bool danger: false
        // The other button: Tab and the arrow keys move there.
        property Item other: null

        signal activated

        width: buttonLabel.implicitWidth + 2 * Theme.spaceM
        height: buttonLabel.implicitHeight + 2 * Theme.spaceS
        radius: Theme.radiusRow
        color: activeFocus ? (danger ? Theme.error : Theme.surfaceHigh) : "transparent"
        border.width: Theme.hairline
        border.color: danger && enabled ? Theme.error : Theme.subtle

        Keys.onPressed: event => {
            if (event.key === Qt.Key_Escape)
                confirm.close();
            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space)
                button.activated();
            else if ([Qt.Key_Tab, Qt.Key_Backtab, Qt.Key_Left, Qt.Key_Right].indexOf(event.key) >= 0) {
                // Not to a disabled Delete: it cannot take the keyboard, which
                // would be left with neither button (and Delete would take it
                // silently once it wakes up).
                if (button.other.enabled)
                    button.other.forceActiveFocus();
            }
            else
                return;
            event.accepted = true;
        }

        Text {
            id: buttonLabel

            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: button.label
            color: !button.enabled ? Theme.muted : button.activeFocus && button.danger ? Theme.background : button.danger ? Theme.error : Theme.foreground
            font: Theme.label
        }

        MouseArea {
            anchors.fill: parent
            onClicked: button.activated()
        }
    }
}
