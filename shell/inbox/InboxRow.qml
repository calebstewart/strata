// One row of the inbox: a group's header, a waiting request, what a
// project's intake waits for (intake.js), or an agent.
//
// An entry is the project's colour dot, the agent's name and project, and
// on the right how long it has been in its state; under them one line of
// detail. Selected, it shows what its keys do; a selected permission
// request shows what it would allow in full, or says why `y` is not
// offered. Everything the agent wrote is plain text.
import QtQuick
import ".."
import "../agents"

Item {
    id: row

    required property var modelData
    required property int index
    required property var inbox

    readonly property string rowKey: modelData.key
    readonly property bool header: modelData.kind === "header"
    readonly property bool selected: index === inbox.current
    readonly property var request: modelData.kind === "request" ? modelData.request : null
    readonly property var agent: modelData.agent ?? null
    readonly property var intake: modelData.intake ?? null
    readonly property string group: modelData.group
    // What a permission request would allow is on screen whole: the
    // selected row shows it at full length, unless it is too long to.
    readonly property bool shownWhole: !!request && selected && !detail.truncated

    readonly property string agentName: intake ? intake.name : agent ? (agent.title || agent.name) : request ? request.agentName ?? "" : ""
    readonly property string projectName: (intake ? intake.projectName : agent ? agent.projectName : request ? request.projectName : null) ?? "no project"
    readonly property var projectId: intake ? intake.project : agent ? agent.projectId : request ? request.projectId : null
    readonly property var stat: agent && group === "done" ? inbox.stats[agent.id]?.stat ?? null : null
    readonly property bool expanded: !!agent && group === "failed" && inbox.expanded === agent.id
    readonly property var tail: expanded ? inbox.tails[agent.id] ?? null : null
    readonly property bool allowable: selected && inbox.canAllow(modelData)
    // A done agent awaiting review, its review keys, and whether `x` waits
    // for its second press or an action is on its way.
    readonly property bool reviewable: !!agent && group === "done" && !!agent.worktree
    readonly property bool confirming: reviewable && inbox.confirmDiscard === agent.id
    readonly property bool acting: !!agent && Reviews.busy(agent.id)

    width: parent ? parent.width : 0
    height: header ? title.implicitHeight + Theme.spaceM + Theme.spaceXs : body.implicitHeight + 2 * Theme.spaceM

    // A group's header.
    Text {
        id: title

        visible: row.header
        x: Theme.spaceL
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Theme.spaceXs
        textFormat: Text.PlainText
        text: row.modelData.label ?? ""
        color: row.group === "need" ? Theme.attention : Theme.text3
        font: Theme.eyebrow
    }

    Rectangle {
        visible: !row.header
        anchors.fill: parent
        anchors.leftMargin: Theme.spaceS
        anchors.rightMargin: Theme.spaceS
        radius: Theme.radiusRow
        color: row.inbox.confirmDiscard !== "" && row.selected ? Qt.alpha(Theme.error, 0.15) : row.selected ? Theme.surfaceHigh : "transparent"
    }

    MouseArea {
        visible: !row.header
        anchors.fill: parent
        onClicked: row.inbox.select(row.index)
        onDoubleClicked: row.inbox.openSession(row.modelData)
    }

    Rectangle {
        id: dot

        visible: !row.header
        x: Theme.spaceL + Theme.spaceXs
        y: Theme.spaceM + (name.implicitHeight - height) / 2
        width: Theme.dotSize
        height: Theme.dotSize
        radius: Theme.radiusPill
        color: row.inbox.projectColour(row.projectId)
    }

    Column {
        id: body

        visible: !row.header
        x: dot.x + dot.width + Theme.spaceM
        y: Theme.spaceM
        width: row.width - x - Theme.spaceL - Theme.spaceXs
        spacing: Theme.spaceXs

        // Name, project, and on the right the state's glyph and age.
        Item {
            width: parent.width
            height: name.implicitHeight

            Text {
                id: name

                width: Math.min(implicitWidth, parent.width - meta.width - Theme.spaceM)
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: row.agentName
                color: Theme.foreground
                font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
            }

            Text {
                anchors.left: name.right
                anchors.leftMargin: Theme.spaceS
                anchors.right: meta.left
                anchors.rightMargin: Theme.spaceM
                anchors.baseline: name.baseline
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: row.projectName + (row.request && row.request.subagent ? " · helper agent" : "") + (row.agent && !row.agent.hosted ? " · in a terminal" : "")
                color: Theme.text3
                font: Theme.hint
            }

            Row {
                id: meta

                anchors.right: parent.right
                anchors.verticalCenter: name.verticalCenter
                spacing: Theme.spaceXs

                Text {
                    visible: text !== ""
                    textFormat: Text.PlainText
                    text: ({
                            running: "●",
                            done: "✓",
                            failed: "✕"
                        })[row.group] ?? ""
                    color: row.group === "running" ? Theme.accent : row.group === "done" ? Theme.ok : Theme.error
                    font: Theme.hint
                }

                Text {
                    textFormat: Text.PlainText
                    text: row.inbox.age(row.intake ? row.intake.since : row.request ? row.request.askedAt : row.agent ? row.agent.since : null)
                    color: Theme.text3
                    font: Theme.hint
                }
            }
        }

        // The detail. A selected permission request shows its whole
        // command or input, in a box, as many lines as it takes up to
        // `maximumLineCount`; past that it is cut, and `y` is not offered.
        Rectangle {
            width: parent.width
            height: detail.implicitHeight + (boxed ? 2 * Theme.spaceS : 0)
            radius: Theme.radiusChip
            color: boxed ? Qt.alpha(Theme.background, 0.6) : "transparent"

            readonly property bool boxed: row.selected && !!row.request && row.request.kind === "permission"

            Text {
                id: detail

                x: parent.boxed ? Theme.spaceM : 0
                y: parent.boxed ? Theme.spaceS : 0
                width: parent.width - 2 * x
                textFormat: Text.PlainText
                wrapMode: !row.selected || !row.request && !row.intake ? Text.NoWrap : parent.boxed ? Text.WrapAnywhere : Text.Wrap
                maximumLineCount: row.selected && (row.request || row.intake) ? 12 : 1
                elide: Text.ElideRight
                color: row.group === "failed" ? (row.agent && row.agent.limit && typeof row.agent.resumeAt === "number" ? Theme.warn : Theme.error) : parent.boxed ? Theme.foreground : Theme.text2
                font: Theme.hint
                text: {
                    if (row.intake)
                        return row.intake.text;
                    if (row.request)
                        return parent.boxed ? row.inbox.requestText(row.request) : (row.request.kind === "question" ? "Question: " : "") + (row.request.summary ?? row.request.tool ?? "");
                    const a = row.agent;
                    if (!a)
                        return "";
                    if (row.stat)
                        return row.inbox.diffText(row.stat) + (a.pullRequest ? " · PR #" + a.pullRequest.number : "");
                    const held = a.live?.held ?? [];
                    if (held.length > 0)
                        return "Message from " + (held[0].from ?? "another session") + " is held" + (held.length > 1 ? " (+" + (held.length - 1) + " more)" : "");
                    const line = row.group === "failed" && a.limit ? row.inbox.limitLine(a) : a.detail || String(a.state ?? "").replace("_", " ");
                    if (row.group === "failed")
                        return line + (row.expanded ? "  (hide ‹)" : "  (last " + row.inbox.tailLines + " lines ›)");
                    return line;
                }
            }
        }

        // Where the request needs more than the inbox shows.
        Text {
            visible: row.selected && text !== ""
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            color: row.intake ? Theme.text3 : Theme.warn
            font: Theme.label
            text: {
                if (row.intake)
                    return row.intake.note;
                const r = row.request;
                if (!r)
                    return "";
                if (r.kind === "question")
                    return row.inbox.pickable(row.modelData) ? "" : "↵ answers it in the agent window.";
                const notes = [];
                if (r.blockedPath)
                    notes.push("Outside the allowed directories: " + r.blockedPath);
                if (r.hiddenChars === true)
                    notes.push("The input has characters that don't show, so it can't be allowed from anywhere. Deny, or hand the session off to a terminal.");
                else if (r.truncated === true)
                    notes.push("The input was cut short for display; the tool runs with all of it. ↵ shows it in full in the agent window, where it can be allowed.");
                else if (detail.truncated)
                    notes.push("Too long to show here. ↵ shows it in full in the agent window, where it can be allowed.");
                return notes.join("\n");
            }
        }

        // A question's options, by number.
        Flow {
            visible: row.selected && row.inbox.pickable(row.modelData)
            width: parent.width
            spacing: Theme.spaceM

            Repeater {
                model: parent.visible ? row.request.questions[0].options ?? [] : []

                KeyHint {
                    required property var modelData
                    required property int index

                    visible: index < 9
                    key: String(index + 1)
                    label: modelData.label ?? ""
                }
            }
        }

        // A failed agent's last lines, newest at the bottom.
        Rectangle {
            visible: row.expanded
            width: parent.width
            height: visible ? Math.min(lines.implicitHeight, Theme.rowHeight * 8) + 2 * Theme.spaceS : 0
            radius: Theme.radiusChip
            color: Qt.alpha(Theme.background, 0.6)

            Flickable {
                id: scroller

                x: Theme.spaceM
                y: Theme.spaceS
                width: parent.width - 2 * x
                height: parent.height - 2 * y
                contentHeight: lines.implicitHeight
                contentY: Math.max(0, contentHeight - height)
                clip: true
                boundsBehavior: Flickable.StopAtBounds

                Text {
                    id: lines

                    width: scroller.width
                    wrapMode: Text.WrapAnywhere
                    textFormat: Text.PlainText
                    color: row.tail && row.tail.error ? Theme.error : Theme.text2
                    font: Theme.hint
                    text: !row.tail || row.tail.loading ? "Loading…" : row.tail.error ? row.tail.error : row.tail.lines.length > 0 ? row.tail.lines.join("\n") : "No output."
                }
            }
        }

        // The keys that act on this row.
        Flow {
            visible: row.selected
            width: parent.width
            spacing: Theme.spaceM

            // A permission request.
            KeyHint {
                visible: !!row.request && row.request.kind === "permission"
                key: "y"
                label: "allow"
                available: row.allowable
            }
            KeyHint {
                visible: !!row.request && row.request.canAlwaysAllow === true
                key: "a"
                label: "always"
                available: row.allowable
            }
            // The agent wants to show a design.
            KeyHint {
                visible: !!row.request && row.request.kind === "design"
                key: "y"
                label: "open design"
            }
            KeyHint {
                visible: !!row.request
                key: "n"
                label: row.request && row.request.kind === "plan" ? "keep planning" : row.request && (row.request.kind === "question" || row.request.kind === "design") ? "dismiss" : "deny"
            }

            // An agent holding a message from another session.
            KeyHint {
                visible: !!row.inbox.heldOf(row.modelData)
                key: "y"
                label: "deliver message"
            }

            // A failed agent.
            KeyHint {
                visible: row.group === "failed" && !!row.agent
                key: "space"
                label: row.expanded ? "hide output" : "last " + row.inbox.tailLines + " lines"
            }

            // A failed agent a usage limit stopped (#241).
            KeyHint {
                visible: row.inbox.resumable(row.modelData)
                key: "r"
                label: row.agent && typeof row.agent.resumeAt === "number" ? "don't resume" : "resume at reset"
            }

            // A done agent: diff review.
            KeyHint {
                visible: row.reviewable && !row.confirming
                key: "d"
                label: "diff"
                available: typeof row.projectId === "number"
            }
            KeyHint {
                visible: row.reviewable && !row.confirming
                key: "m"
                label: "merge"
                available: !row.acting
            }
            KeyHint {
                visible: row.reviewable && !row.confirming
                key: "r"
                label: "rebase"
                available: !row.acting
            }
            KeyHint {
                visible: row.reviewable && !row.confirming && row.inbox.pullable(row.modelData)
                key: "o"
                label: row.inbox.confirmPr && row.inbox.confirmPr.id === row.agent.id ? "again to open the pull request" : "pull request"
                available: !row.acting || row.inbox.writingPr === row.agent.id
            }
            KeyHint {
                visible: row.reviewable
                key: "x"
                label: row.confirming ? "again to discard " + (row.agent.branch ?? "") + " and its worktree" : "discard"
                available: !row.acting
            }
            KeyHint {
                visible: row.reviewable && !row.confirming
                key: "z"
                label: "dismiss"
                available: !row.acting
            }

            KeyHint {
                key: "↵"
                label: "open"
                available: typeof row.projectId === "number"
            }
        }
    }
}
