// A finished agent's changes, in its agent window
// (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/diff-review.png): what its branch and worktree hold
// against the commit the worktree was made from (agent.diff), files on the
// left and the selected file's hunks on the right, and what to do with the
// branch below: merge, rebase, discard or dismiss (Reviews).
//
//   ↑ ↓ (j k)        previous and next file
//   PgUp PgDn Space  scroll the file
//   m r z            merge, rebase, dismiss
//   x x              discard the work (worktree and branch)
//   Esc              back to the conversation
//   Ctrl+Tab         next tab (Ctrl+Shift+Tab the previous one)
//
// Merge and rebase refuse a dirty checkout or a conflict, and never force;
// the reason shows above the buttons. Everything in the diff is the agent's
// text, shown as plain text (strata-core has removed control and bidi
// characters). A line's `spans`, when strata-core sends them, colour it by
// syntax (syntax.js) under the added and removed tints; without them it is
// one colour, as from an older strata-core.
import QtQuick
import ".."
import "syntax.js" as Syntax

FocusScope {
    id: root

    // The agent, as in the agents part.
    required property var agent

    property var diff: null
    property bool loading: false
    property string error: ""
    // The last action's outcome, or why it was refused.
    property string status: ""
    property bool statusError: false
    property bool confirmDiscard: false
    // The selected file, by path, so a reload keeps it.
    property string selectedPath: ""

    signal leave
    signal cycle(int delta)

    readonly property string agentId: agent ? agent.id : ""
    readonly property var files: diff ? diff.files ?? [] : []
    readonly property int current: Math.max(0, files.findIndex(f => f.path === selectedPath))
    readonly property var file: files.length > 0 ? files[current] : null
    readonly property string target: diff && diff.target ? diff.target : "its checkout's branch"
    readonly property bool working: !!agent && ["running", "needs_permission", "waiting_input"].indexOf(agent.state) >= 0
    readonly property bool acting: Reviews.busy(agentId)

    // Loaded again when shown, for another agent, or when the agent changes.
    readonly property string loadKey: visible && agent && agent.worktree ? agent.id + "@" + agent.updatedAt : ""
    onLoadKeyChanged: {
        if (loadKey)
            load();
    }
    onAgentIdChanged: {
        diff = null;
        selectedPath = "";
        status = "";
        confirmDiscard = false;
    }

    function load() {
        const id = agentId;
        if (!id)
            return;
        loading = true;
        StrataState.call("agent.diff", { id: id }, (err, result) => {
            if (id !== agentId)
                return;
            loading = false;
            error = err ? err.message : "";
            if (!err) {
                diff = result;
                if (!(result.files ?? []).some(f => f.path === selectedPath))
                    selectedPath = (result.files ?? []).length > 0 ? result.files[0].path : "";
            }
        });
    }

    function selectFile(i) {
        if (i < 0 || i >= files.length)
            return;
        selectedPath = files[i].path;
        fileList.positionViewAtIndex(i, ListView.Contain);
        hunks.positionViewAtBeginning();
    }

    // Scrolls the file a screen down (1) or up (-1).
    function page(direction) {
        const top = hunks.originY - hunks.topMargin;
        const bottom = hunks.originY + hunks.contentHeight + hunks.bottomMargin - hunks.height;
        hunks.contentY = Math.max(top, Math.min(hunks.contentY + direction * hunks.height * 0.9, Math.max(top, bottom)));
    }

    function act(action) {
        if (!agent || !agent.worktree)
            return;
        if (action === "discard" && !confirmDiscard) {
            confirmDiscard = true;
            return;
        }
        confirmDiscard = false;
        const started = Reviews.act(action, agent, (err, message) => {
            statusError = !!err;
            status = err ? err.message : message;
            if (!err && action !== "discard")
                load();
        });
        if (started) {
            status = "";
            statusError = false;
        }
    }

    function handleKey(event) {
        const ctrl = event.modifiers & Qt.ControlModifier;
        const mods = event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier);
        const key = event.key;
        if (key !== Qt.Key_X)
            confirmDiscard = false;
        if (ctrl && key === Qt.Key_Tab)
            cycle(1);
        else if (ctrl && key === Qt.Key_Backtab)
            cycle(-1);
        else if (key === Qt.Key_Escape)
            leave();
        else if (key === Qt.Key_Down || (!mods && key === Qt.Key_J))
            selectFile(current + 1);
        else if (key === Qt.Key_Up || (!mods && key === Qt.Key_K))
            selectFile(current - 1);
        else if (key === Qt.Key_PageDown || (!mods && key === Qt.Key_Space))
            page(1);
        else if (key === Qt.Key_PageUp)
            page(-1);
        else if (mods || event.isAutoRepeat)
            return false;
        else if (key === Qt.Key_M)
            act("merge");
        else if (key === Qt.Key_R)
            act("rebase");
        else if (key === Qt.Key_Z)
            act("dismiss");
        else if (key === Qt.Key_X)
            act("discard");
        else
            return false;
        return true;
    }

    // The selected file as rows: its hunks' headers and lines, and what is
    // not shown.
    readonly property var rows: {
        const f = file;
        if (!f)
            return [];
        const out = [];
        for (const h of f.hunks ?? []) {
            out.push({
                kind: "hunk",
                text: h.header
            });
            for (const l of h.lines ?? [])
                out.push(l);
        }
        if (f.binary)
            out.push({
                kind: "info",
                text: "A binary file: its contents are not shown."
            });
        else if (f.truncated)
            out.push({
                kind: "info",
                text: "Cut short: the rest is in " + (agent ? agent.worktree : "the worktree") + "/" + f.path + "."
            });
        else if (out.length === 0)
            out.push({
                kind: "info",
                text: f.status === "renamed" ? "Renamed from " + f.oldPath + ", unchanged." : "No lines changed."
            });
        return out;
    }

    function statusLetter(f) {
        return ({
                added: "A",
                deleted: "D",
                modified: "M",
                renamed: "R",
                copied: "C",
                typeChanged: "T",
                untracked: "?"
            })[f.status] ?? "M";
    }

    function plural(n, word) {
        return n + " " + word + (n === 1 ? "" : "s");
    }

    TextMetrics {
        id: digits

        font: Theme.hint
        text: "00000"
    }

    // Holds the keyboard while the view is shown.
    Item {
        id: keys

        focus: true
        Keys.onPressed: event => {
            event.accepted = root.handleKey(event);
        }
    }

    // lock-footer → main · 2 commits · +48 −11 in 3 files · main is 1 ahead
    Item {
        id: summary

        width: parent.width
        height: Theme.rowHeight

        Text {
            x: Theme.spaceL + Theme.spaceXs
            width: parent.width - 2 * x
            anchors.verticalCenter: parent.verticalCenter
            elide: Text.ElideRight
            textFormat: Text.PlainText
            color: root.error ? Theme.error : Theme.text3
            font: Theme.hint
            text: {
                if (root.error)
                    return root.error;
                const d = root.diff;
                if (!d)
                    return root.loading ? "Loading the changes…" : "";
                const parts = [d.branch + " → " + root.target, root.plural(d.commits, "commit"), "+" + d.stat.insertions + " −" + d.stat.deletions + " in " + root.plural(d.stat.files, "file")];
                if (d.behind > 0)
                    parts.push(root.target + " is " + root.plural(d.behind, "commit") + " ahead");
                if (d.uncommitted)
                    parts.push("not all committed");
                return parts.join(" · ");
            }
        }

        Rectangle {
            anchors.bottom: parent.bottom
            width: parent.width
            height: Theme.hairline
            color: Theme.surfaceHigh
        }
    }

    // Files on the left, the selected one's hunks on the right.
    Item {
        anchors.top: summary.bottom
        anchors.bottom: footer.top
        width: parent.width

        ListView {
            id: fileList

            width: Math.min(parent.width * 0.3, Theme.paletteWidth * 0.36)
            height: parent.height
            topMargin: Theme.spaceS
            bottomMargin: Theme.spaceS
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: root.files

            delegate: Rectangle {
                id: entry

                required property var modelData
                required property int index

                x: Theme.spaceS
                width: fileList.width - 2 * Theme.spaceS
                height: entryColumn.implicitHeight + 2 * Theme.spaceS
                radius: Theme.radiusRow
                color: index === root.current ? Theme.surfaceHigh : "transparent"

                Text {
                    id: letter

                    x: Theme.spaceS
                    y: Theme.spaceS
                    textFormat: Text.PlainText
                    text: root.statusLetter(entry.modelData)
                    color: entry.modelData.status === "added" || entry.modelData.status === "untracked" ? Theme.ok : entry.modelData.status === "deleted" ? Theme.error : Theme.text3
                    font: Theme.hint
                }

                Column {
                    id: entryColumn

                    anchors.left: letter.right
                    anchors.leftMargin: Theme.spaceS
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceS
                    y: Theme.spaceS

                    Text {
                        width: parent.width
                        elide: Text.ElideLeft
                        textFormat: Text.PlainText
                        text: entry.modelData.path
                        color: entry.index === root.current ? Theme.foreground : Theme.text2
                        font: Theme.hint
                    }

                    Row {
                        spacing: Theme.spaceS

                        Text {
                            textFormat: Text.PlainText
                            text: entry.modelData.binary ? "binary" : "+" + entry.modelData.insertions
                            color: entry.modelData.binary ? Theme.text3 : Theme.ok
                            font: Theme.hint
                        }

                        Text {
                            visible: entry.modelData.deletions > 0
                            textFormat: Text.PlainText
                            text: "−" + entry.modelData.deletions
                            color: Theme.error
                            font: Theme.hint
                        }

                        Text {
                            visible: entry.modelData.uncommitted === true
                            textFormat: Text.PlainText
                            text: entry.modelData.status === "untracked" ? "new, not added" : "not committed"
                            color: Theme.warn
                            font: Theme.hint
                        }
                    }
                }

                MouseArea {
                    anchors.fill: parent
                    onClicked: root.selectFile(entry.index)
                }
            }
        }

        Text {
            visible: !!root.diff && root.files.length === 0
            x: fileList.width + Theme.spaceL
            y: Theme.spaceL
            width: parent.width - x - Theme.spaceL
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: "No changes: the branch is where it started, and nothing is uncommitted."
            color: Theme.text2
            font: Theme.body
        }

        Rectangle {
            x: fileList.width
            width: Theme.hairline
            height: parent.height
            color: Theme.surfaceHigh
        }

        ListView {
            id: hunks

            x: fileList.width + Theme.spaceM
            width: parent.width - x - Theme.spaceM
            height: parent.height
            topMargin: Theme.spaceS
            bottomMargin: Theme.spaceS
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: root.rows

            header: Item {
                width: hunks.width
                height: root.file ? fileTitle.implicitHeight + Theme.spaceS : 0

                Text {
                    id: fileTitle

                    visible: !!root.file
                    width: parent.width
                    elide: Text.ElideMiddle
                    textFormat: Text.PlainText
                    text: !root.file ? "" : root.file.oldPath ? root.file.oldPath + " → " + root.file.path : root.file.path
                    color: Theme.foreground
                    font: Theme.withFont(Theme.hint, { weight: Font.DemiBold })
                }
            }

            footer: Text {
                visible: !!root.diff && root.diff.omittedFiles > 0
                width: hunks.width
                topPadding: Theme.spaceS
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.diff ? root.plural(root.diff.omittedFiles, "more file") + " not listed: too many to show." : ""
                color: Theme.warn
                font: Theme.hint
            }

            delegate: Rectangle {
                id: line

                required property var modelData

                readonly property string kind: modelData.kind
                readonly property bool numbered: kind === "context" || kind === "added" || kind === "removed"
                // The line coloured by syntax; "" to draw it plain.
                readonly property string coloured: numbered && modelData.spans ? Syntax.markup(modelData.text, modelData.spans, Theme) : ""

                width: hunks.width
                height: content.implicitHeight + (kind === "hunk" ? Theme.spaceXs : 0)
                radius: kind === "hunk" ? Theme.radiusChip : 0
                color: kind === "added" ? Qt.alpha(Theme.ok, 0.09) : kind === "removed" ? Qt.alpha(Theme.error, 0.09) : kind === "hunk" ? Qt.alpha(Theme.accent, 0.07) : "transparent"

                Text {
                    id: oldNo

                    visible: line.numbered
                    width: digits.advanceWidth
                    horizontalAlignment: Text.AlignRight
                    textFormat: Text.PlainText
                    text: line.modelData.old ?? ""
                    color: Theme.muted
                    font: Theme.hint
                }

                Text {
                    id: newNo

                    visible: line.numbered
                    anchors.left: oldNo.right
                    anchors.leftMargin: Theme.spaceXs
                    width: digits.advanceWidth
                    horizontalAlignment: Text.AlignRight
                    textFormat: Text.PlainText
                    text: line.modelData.new ?? ""
                    color: Theme.muted
                    font: Theme.hint
                }

                Text {
                    id: sign

                    visible: line.numbered
                    anchors.left: newNo.right
                    anchors.leftMargin: Theme.spaceS
                    textFormat: Text.PlainText
                    text: line.kind === "added" ? "+" : line.kind === "removed" ? "−" : " "
                    color: line.kind === "added" ? Theme.ok : Theme.error
                    font: Theme.hint
                }

                Text {
                    id: content

                    x: line.numbered ? sign.x + sign.implicitWidth + Theme.spaceS : Theme.spaceXs
                    y: line.kind === "hunk" ? Theme.spaceXs / 2 : 0
                    width: line.width - x - Theme.spaceXs
                    wrapMode: Text.WrapAnywhere
                    textFormat: line.coloured !== "" ? Text.RichText : Text.PlainText
                    text: line.coloured !== "" ? line.coloured : line.kind === "note" ? "\\ " + line.modelData.text : line.modelData.text
                    color: line.kind === "hunk" ? Theme.accent : line.kind === "info" ? Theme.warn : line.kind === "note" ? Theme.text3 : line.numbered && line.kind !== "context" ? Theme.foreground : Theme.text2
                    font: Theme.hint
                }
            }
        }
    }

    // Why an action was refused, or what it did; then the actions.
    Column {
        id: footer

        anchors.bottom: parent.bottom
        width: parent.width

        Rectangle {
            width: parent.width
            height: Theme.hairline
            color: Theme.surfaceHigh
        }

        Text {
            visible: text !== ""
            width: parent.width
            leftPadding: Theme.spaceL + Theme.spaceXs
            rightPadding: Theme.spaceL + Theme.spaceXs
            topPadding: Theme.spaceS
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: {
                if (root.confirmDiscard)
                    return "Press x again to discard " + (root.agent ? root.agent.branch : "the branch") + " and its worktree, with everything in them.";
                if (root.acting)
                    return "Working…";
                if (root.status)
                    return root.status;
                if (root.working)
                    return (root.agent.title || root.agent.name) + " is still working: merge and rebase wait until it is done.";
                return "";
            }
            color: root.confirmDiscard || (root.status && root.statusError && !root.acting) ? Theme.error : Theme.text2
            font: Theme.label
        }

        Item {
            width: parent.width
            height: actions.implicitHeight + 2 * Theme.spaceM

            Flow {
                id: actions

                x: Theme.spaceL + Theme.spaceXs
                width: parent.width - 2 * x - hint.implicitWidth - Theme.spaceM
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceS

                ChatButton {
                    label: "m  Merge into " + root.target
                    primary: true
                    tone: Theme.ok
                    available: !root.acting && !root.working
                    onClicked: root.act("merge")
                }

                ChatButton {
                    label: "r  Rebase onto " + root.target
                    available: !root.acting && !root.working
                    onClicked: root.act("rebase")
                }

                ChatButton {
                    label: root.confirmDiscard ? "x  Discard: sure?" : "x  Discard…"
                    available: !root.acting
                    onClicked: root.act("discard")
                }

                ChatButton {
                    label: "z  Dismiss"
                    available: !root.acting
                    onClicked: root.act("dismiss")
                }
            }

            Text {
                id: hint

                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL + Theme.spaceXs
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "j k file · Esc conversation"
                color: Theme.text3
                font: Theme.hint
            }
        }
    }
}
