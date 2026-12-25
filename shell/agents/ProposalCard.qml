// The proposal card on the project tab (#149,
// https://github.com/calebstewart/strata/blob/da4d7f5/docs/mockups/intake/proposal.png): the session the orchestrator proposed
// (`propose_session`), editable in place before anything is created.
//
//   PROPOSED SESSION                         nothing is created until Start
//   title   [Drawer: group by project            ]
//   branch  [drawer-group-by-project             ]
//   brief   [Goal: …                             ]
//           [Known: …                            ]
//   model   [Default]
//   mode    [Auto]  the project's default for new sessions · not this conversation  [design first]
//   mode    [Plan · proposed]  designs first; builds once you approve · click for the project's default
//   [Start Ctrl+Enter] [In background Ctrl+Shift+Enter] [Keep talking] [Park]
//   <the spawn's error, if it failed>
//
// The mode is the project's default (#175) unless the card says plan: the
// orchestrator proposes plan mode (`plan: true`) for a session that should
// design first, and "design first" picks it here. In plan mode the session
// drafts its design and builds only once the user approves it; a click on
// the chip goes back to the project's default for this session. With the
// default, a click opens the window's project-default menu, which changes
// it for every new session in the project, as the + new tab's link does.
//
// A card for a GitHub issue (`issue` set: the project tab's open issues,
// project.issue.card) reads "From issue #N" with a link to it, and has
// Talk it through (the intake conversation takes it from there) and Close
// in place of Keep talking and Park; Esc closes it.
//
// Start sends the card as edited (the window calls project.intake.start,
// or project.issue.start for an issue's) and the window shows the new
// session; Ctrl+Enter in any field does the same. In background
// (`startInBackground`, Ctrl+Shift+Enter) starts it the same way but
// leaves the project tab shown, so several issues can be started one after
// another; the status line says it started. On a narrow card its label
// drops the keys. A new proposal replaces the edits.
// A session's own card (`fromSession`, docs/agents.md "Session
// proposals"): a regular session proposed it (its `propose_session`), and it
// shows above that session's reply box. It reads "Proposed session · from
// this session" and has Close in place of Park (Esc closes it too); Start
// creates the session as the intake card's does, and the proposing session
// goes on.
// Everything on it was written by the orchestrator: plain text only, never
// markup.
import QtQuick
import ".."

Rectangle {
    id: card

    // The intake part's `proposal`: {title, branch, brief, model, mode,
    // proposedAt}.
    property var proposal: null
    // The model it starts on ("": Claude Code's default), changed through
    // the window's model menu (`modelClicked`), and how to name one.
    property string model: ""
    property var modelLabel: m => m === "" ? "Default" : m
    // The project's default mode, as named ("": none, so Claude Code's
    // settings decide), changed through the window's menu (`modeClicked`).
    property string defaultMode: ""
    // The session's own mode: "plan", or "" for the project's default.
    property string mode: ""
    // Start is under way; the error the last Start ended with.
    property bool starting: false
    property string error: ""
    // The issue it was built from, and its page; 0 for the orchestrator's.
    property int issue: 0
    property string issueUrl: ""
    // Proposed by a regular session, shown in its own tab: Close, not Park.
    property bool fromSession: false
    // The orchestrator's turn runs, or a prompt is on its way to it: Esc
    // interrupts the turn (if any) and leaves the card.
    property bool busy: false

    readonly property string title: titleField.text.trim()
    readonly property string branch: branchField.text.trim()
    readonly property string brief: briefField.text.trim()
    // Changed from the proposal: Esc in a field then only leaves the field.
    readonly property bool edited: {
        const p = proposal ?? {};
        return titleField.text !== (p.title ?? "") || branchField.text !== (p.branch ?? "") || briefField.text !== (p.brief ?? "") || model !== (p.model ?? "") || mode !== (p.mode ?? "");
    }
    readonly property bool ready: title !== "" && branch !== "" && brief !== "" && !starting
    // Too narrow for the buttons with their keys: the labels drop them.
    readonly property bool narrow: wideButtons.advanceWidth + 8 * Theme.spaceM + 3 * Theme.spaceS > body.width

    signal start(string title, string branch, string brief, string model)
    signal startInBackground(string title, string branch, string brief, string model)
    signal keepTalking
    signal park
    signal talkItThrough
    signal dismiss
    // Esc on a session proposal: closed without starting or parking.
    signal discard
    // Esc while the orchestrator's turn runs: that turn, not the card.
    signal interrupt
    signal openIssue(string url)
    signal modelClicked(Item chip)
    signal modeClicked(Item chip)

    // The proposal the fields were filled from. The part sends a new
    // object whenever anything in it changes; only a new proposal (the
    // orchestrator proposed again) replaces the edits.
    property string loaded: ""

    function load() {
        const p = proposal ?? {};
        const key = JSON.stringify([p.proposedAt ?? null, p.title ?? "", p.branch ?? "", p.brief ?? "", p.model ?? null, p.mode ?? null]);
        if (key === loaded)
            return;
        loaded = key;
        titleField.text = p.title ?? "";
        branchField.text = p.branch ?? "";
        briefField.text = p.brief ?? "";
        model = p.model ?? "";
        mode = p.mode === "plan" ? "plan" : "";
        error = "";
    }

    onProposalChanged: load()
    Component.onCompleted: load()

    // Start, or (`background`) start without leaving the project tab.
    function submit(background) {
        if (!ready)
            return;
        if (background)
            startInBackground(title, branch, brief, model);
        else
            start(title, branch, brief, model);
    }

    // Esc, from a field or (AgentWindow) anywhere in the project tab, as
    // in the reply box: interrupts the orchestrator's turn while it runs
    // (`busy`), else closes the card, an issue's (dismiss) or the
    // orchestrator's (discard), unless its Start is under way. False if it
    // did neither.
    function esc() {
        if (!visible)
            return false;
        if (busy) {
            interrupt();
            return true;
        }
        if (starting)
            return false;
        if (issue > 0)
            dismiss();
        else
            discard();
        return true;
    }

    // Ctrl+Enter in a field starts, Ctrl+Shift+Enter in the background;
    // Esc closes the card, as it does from the reply box, except on a card
    // that was edited: then it only hands the keyboard back, and Esc from
    // the reply box closes it.
    function fieldKey(event) {
        const enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter;
        if (enter && (event.modifiers & Qt.ControlModifier)) {
            submit((event.modifiers & Qt.ShiftModifier) !== 0);
            event.accepted = true;
        } else if (event.key === Qt.Key_Escape) {
            if (edited && !busy)
                keepTalking();
            else
                esc();
            event.accepted = true;
        }
    }

    implicitHeight: body.implicitHeight + 2 * Theme.spaceM
    radius: Theme.radiusCard
    color: Theme.surface
    border.width: Theme.hairline
    border.color: Theme.accent

    Column {
        id: body

        x: Theme.spaceL
        y: Theme.spaceM
        width: parent.width - 2 * x
        spacing: Theme.spaceS

        Item {
            width: parent.width
            height: heading.implicitHeight

            Text {
                id: heading

                objectName: "heading"
                textFormat: Text.PlainText
                text: card.issue > 0 ? "From issue #" + card.issue : card.fromSession ? "Proposed session · from this session" : "Proposed session"
                color: Theme.accent
                font: Theme.eyebrow
            }

            Row {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter

                Text {
                    id: issueLink

                    objectName: "issueLink"
                    visible: card.issue > 0 && card.issueUrl !== ""
                    textFormat: Text.PlainText
                    text: "open on GitHub ↗"
                    color: issueLinkArea.containsMouse ? Theme.foreground : Theme.text3
                    font: Theme.hint

                    MouseArea {
                        id: issueLinkArea

                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: card.openIssue(card.issueUrl)
                    }
                }

                Text {
                    textFormat: Text.PlainText
                    text: (issueLink.visible ? " · " : "") + "nothing is created until Start"
                    color: Theme.text3
                    font: Theme.hint
                }
            }
        }

        // ---- The fields ----

        Row {
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labels.width
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "title"
                color: Theme.text3
                font: Theme.hint
            }

            Rectangle {
                width: parent.width - labels.width - parent.spacing
                height: titleField.implicitHeight + 2 * Theme.spaceS
                radius: Theme.radiusRow
                color: Theme.background
                border.width: Theme.hairline
                border.color: titleField.activeFocus ? Theme.accent : Theme.surfaceHigh

                TextInput {
                    id: titleField

                    objectName: "title"
                    anchors.fill: parent
                    anchors.leftMargin: Theme.spaceM
                    anchors.rightMargin: Theme.spaceM
                    verticalAlignment: TextInput.AlignVCenter
                    clip: true
                    // strata-core cuts titles to 60 characters.
                    maximumLength: 120
                    color: Theme.foreground
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.background
                    selectByMouse: true
                    font: Theme.body
                    KeyNavigation.tab: branchField
                    Keys.onPressed: event => card.fieldKey(event)
                }
            }
        }

        Row {
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labels.width
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "branch"
                color: Theme.text3
                font: Theme.hint
            }

            Rectangle {
                width: parent.width - labels.width - parent.spacing
                height: branchField.implicitHeight + 2 * Theme.spaceS
                radius: Theme.radiusRow
                color: Theme.background
                border.width: Theme.hairline
                border.color: branchField.activeFocus ? Theme.accent : Theme.surfaceHigh

                TextInput {
                    id: branchField

                    objectName: "branch"
                    anchors.fill: parent
                    anchors.leftMargin: Theme.spaceM
                    anchors.rightMargin: Theme.spaceM
                    verticalAlignment: TextInput.AlignVCenter
                    clip: true
                    // agent.spawn's names are at most 48 characters.
                    maximumLength: 48
                    color: Theme.foreground
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.background
                    selectByMouse: true
                    font: Theme.withFont(Theme.body, { family: Theme.mono })
                    KeyNavigation.tab: briefField
                    KeyNavigation.backtab: titleField
                    Keys.onPressed: event => card.fieldKey(event)
                }
            }
        }

        Row {
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labels.width
                topPadding: Theme.spaceS
                textFormat: Text.PlainText
                text: "brief"
                color: Theme.text3
                font: Theme.hint
            }

            // Grows with the brief up to about ten lines, then scrolls.
            Rectangle {
                width: parent.width - labels.width - parent.spacing
                height: Math.min(briefField.contentHeight, briefMetrics.lineSpacing * 10) + 2 * Theme.spaceS
                radius: Theme.radiusRow
                color: Theme.background
                border.width: Theme.hairline
                border.color: briefField.activeFocus ? Theme.accent : Theme.surfaceHigh

                FontMetrics {
                    id: briefMetrics

                    font: Theme.body
                }

                Flickable {
                    id: briefScroll

                    anchors.fill: parent
                    anchors.margins: Theme.spaceS
                    anchors.leftMargin: Theme.spaceM
                    anchors.rightMargin: Theme.spaceM
                    contentHeight: briefField.contentHeight
                    boundsBehavior: Flickable.StopAtBounds
                    clip: true

                    TextEdit {
                        id: briefField

                        objectName: "brief"
                        width: briefScroll.width
                        wrapMode: TextEdit.Wrap
                        textFormat: TextEdit.PlainText
                        color: Theme.foreground
                        selectionColor: Theme.accent
                        selectedTextColor: Theme.background
                        selectByMouse: true
                        font: Theme.body
                        KeyNavigation.backtab: branchField
                        Keys.onPressed: event => card.fieldKey(event)

                        onCursorRectangleChanged: {
                            if (cursorRectangle.y < briefScroll.contentY)
                                briefScroll.contentY = cursorRectangle.y;
                            else if (cursorRectangle.y + cursorRectangle.height > briefScroll.contentY + briefScroll.height)
                                briefScroll.contentY = cursorRectangle.y + cursorRectangle.height - briefScroll.height;
                        }
                    }
                }
            }
        }

        Row {
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labels.width
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "model"
                color: Theme.text3
                font: Theme.hint
            }

            ChatButton {
                id: modelChip

                objectName: "model"
                label: card.modelLabel(card.model)
                onClicked: card.modelClicked(modelChip)
            }
        }

        Row {
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labels.width
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "mode"
                color: Theme.text3
                font: Theme.hint
            }

            ChatButton {
                id: modeChip

                objectName: "mode"
                label: card.mode === "plan" ? ((card.proposal ?? {}).mode === "plan" ? "Plan · proposed" : "Plan") : card.defaultMode === "" ? "Claude Code's settings" : card.defaultMode
                onClicked: {
                    if (card.mode === "plan")
                        card.mode = "";
                    else
                        card.modeClicked(modeChip);
                }
            }

            Text {
                objectName: "modeAbout"
                anchors.verticalCenter: parent.verticalCenter
                width: Math.max(0, parent.width - labels.width - modeChip.width - (designFirst.visible ? designFirst.width + parent.spacing : 0) - 2 * parent.spacing)
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: card.mode === "plan" ? "designs first; builds once you approve · click for the project's default" : "the project's default for new sessions · not this conversation"
                color: Theme.text3
                font: Theme.hint
            }

            ChatButton {
                id: designFirst

                objectName: "designFirst"
                visible: card.mode !== "plan"
                label: "design first"
                onClicked: card.mode = "plan"
            }
        }

        // ---- The buttons ----

        Item {
            width: parent.width
            height: buttons.implicitHeight

            Row {
                id: buttons

                spacing: Theme.spaceS

                ChatButton {
                    objectName: "start"
                    label: card.starting ? "Starting…" : card.narrow ? "Start" : "Start  Ctrl+Enter"
                    primary: true
                    tone: Theme.accent
                    available: card.ready
                    onClicked: card.submit(false)
                }

                ChatButton {
                    objectName: "startInBackground"
                    label: card.narrow ? "In background" : "In background  Ctrl+Shift+Enter"
                    available: card.ready
                    onClicked: card.submit(true)
                }

                ChatButton {
                    objectName: "keepTalking"
                    label: card.issue > 0 ? "Talk it through" : "Keep talking"
                    available: !card.starting
                    onClicked: card.issue > 0 ? card.talkItThrough() : card.keepTalking()
                }

                ChatButton {
                    objectName: "park"
                    label: card.issue > 0 || card.fromSession ? "Close" : "Park"
                    available: !card.starting
                    onClicked: card.issue > 0 ? card.dismiss() : card.fromSession ? card.discard() : card.park()
                }
            }

            Text {
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                visible: width + buttons.width + Theme.spaceL <= parent.width
                textFormat: Text.PlainText
                text: card.issue > 0 ? "built from the issue · editable in place" : "brief editable in place"
                color: Theme.text3
                font: Theme.hint
            }
        }

        Text {
            objectName: "error"
            visible: card.error !== ""
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: card.error
            color: Theme.error
            font: Theme.label
        }
    }

    // The buttons' labels with their keys, measured in the bolder of the
    // two weights, to tell whether they fit.
    TextMetrics {
        id: wideButtons

        font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
        text: "Start  Ctrl+Enter" + "In background  Ctrl+Shift+Enter" + (card.issue > 0 ? "Talk it throughClose" : card.fromSession ? "Keep talkingClose" : "Keep talkingPark")
    }

    // The widest field label, so the fields line up.
    Text {
        id: labels

        visible: false
        textFormat: Text.PlainText
        text: "branch"
        font: Theme.hint
    }
}
