// A permission request or a question, inline in the conversation where it
// happened (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/agent-window.png).
//
// While the request waits (it is in the agentRequests part) it offers the
// answers: Allow, Always allow (only where strata-core says it can), Deny,
// and Deny with a reason; a question offers its options. Once answered,
// from here or anywhere else, it folds to one line with the outcome.
//
// A request whose input was cut short for display (`truncated`) says so,
// and offers Allow and Always allow only after the full input has been
// fetched (agent.messages.full) and shown: approving what you cannot see is
// how a long command hides its tail. If the full input cannot be had, or is
// itself too large to show, Allow stays withheld; Deny always works.
//
// An input with characters that draw as nothing or out of order
// (`hiddenChars`: zero-width spaces, bidi controls, a bare carriage return)
// cannot be seen whole anywhere, so it offers neither Allow nor Always
// allow, and says why.
//
// A design request (the agent wants to show a design while the user is
// busy elsewhere) offers Open and Dismiss: Open shows the design, which is
// only a file in the agent's worktree.
//
// A plan (an ExitPlanMode request, #378) is shown as a design: in design
// mode the agent's own design (`ownDesign`), else a page strata-core wrote
// of the plan (`target`). It offers Approve and Keep designing (or Keep
// planning), which the window answers: the reply box's text and the
// design's unsent notes go with either, so "Approve with 2 notes" approves
// and sends them in one. A chip for each follow-up the approval asks for
// (`followUps`: open a PR, code review; none with the config's own
// message) flips it for this approve (`followUpToggled`). Show design (or
// Show plan) when the page is not the shown design, and Plan as text.
// Only this card approves a plan.
//
// Everything the agent wrote is plain text, never markup.
import QtQuick
import ".."

Rectangle {
    id: card

    // The request as the message stream carries it (the agentRequests
    // part's shape).
    required property var request
    required property string agentId
    // It is still waiting for an answer.
    required property bool pending
    // How it ended, from its requestClosed item, or "".
    property string outcome: ""
    // Where it was answered, when not at the desk: "phone", or "".
    property string via: ""

    // The full input, once fetched: {input, truncated}; and why not, if not.
    property var full: null
    property string fullError: ""
    property bool fetching: false
    property string error: ""
    property bool answering: false
    property bool reasonOpen: false
    // A question's chosen options: one array of labels per question.
    property var choices: []
    // A plan: its page is the shown design, the unsent notes on it, and
    // its text is open.
    property bool planShown: false
    property int planNotes: 0
    property bool planText: false
    // The follow-ups Approve asks for, as the window keeps them:
    // {pullRequest, codeReview, custom}, or null until known.
    property var followUps: null

    readonly property bool isQuestion: request.kind === "question"
    readonly property bool isDesign: request.kind === "design"
    readonly property bool isPlan: request.kind === "plan"
    // Design mode: the plan's page is the agent's own design.
    readonly property bool ownDesign: isPlan && request.ownDesign === true
    // A plan's input but the plan itself, or null without any.
    readonly property var planExtra: {
        if (!isPlan || !request.input || typeof request.input !== "object")
            return null;
        const out = {};
        let any = false;
        for (const k in request.input) {
            if (k !== "plan") {
                out[k] = request.input[k];
                any = true;
            }
        }
        return any ? out : null;
    }
    readonly property var questions: request.questions ?? []
    // What Allow would allow is on screen in full.
    readonly property bool hidesText: request.hiddenChars === true || (full !== null && full.hiddenChars === true)
    readonly property bool seenInFull: !hidesText && (!request.truncated || (full !== null && !full.truncated))

    // The reason field gave the keyboard back (sent or cancelled).
    signal released
    // A plan's answers, given by the window, and a follow-up's chip
    // clicked ("pullRequest" or "codeReview").
    signal approvePlan
    signal keepPlanning
    signal followUpToggled(string which)

    function fileName(p) {
        const parts = (p ?? "").split("/").filter(s => s);
        return parts.length > 0 ? parts[parts.length - 1] : "";
    }

    width: parent ? parent.width : 0
    implicitHeight: pending ? body.implicitHeight + 2 * Theme.spaceM : line.implicitHeight
    radius: pending ? Theme.radiusCard : 0
    color: pending ? Qt.alpha(Theme.attention, 0.07) : "transparent"
    border.width: pending ? Theme.hairline : 0
    border.color: Theme.attention

    function answer(params) {
        if (answering)
            return;
        answering = true;
        error = "";
        StrataState.call("agent.request.answer", Object.assign({ id: request.id }, params), (err, result) => {
            answering = false;
            if (err)
                error = err.message;
            else if (result && !result.answered)
                error = "Already answered elsewhere.";
        });
    }

    // Shows the plan's page as the session's design.
    function showPlan() {
        error = "";
        StrataState.call("agent.design.open", {
            agent: agentId,
            path: request.target
        }, err => {
            if (err)
                error = err.message;
        });
    }

    function fetchFull() {
        fetching = true;
        fullError = "";
        StrataState.call("agent.messages.full", { id: agentId, toolUseId: request.toolUseId }, (err, result) => {
            fetching = false;
            if (err)
                fullError = err.code === -32001 ? "The full input is not in the transcript yet; try again in a moment." : err.message;
            else
                full = result;
        });
    }

    function sendReason() {
        const reason = reasonInput.text.trim();
        answer(reason ? { decision: "deny", reason: reason } : { decision: "deny" });
        reasonOpen = false;
        reasonInput.text = "";
        released();
    }

    function choose(q, label) {
        const next = choices.slice();
        const now = next[q] ?? [];
        if (questions[q].multiSelect)
            next[q] = now.indexOf(label) >= 0 ? now.filter(l => l !== label) : now.concat([label]);
        else
            next[q] = [label];
        choices = next;
        // One question, one answer: no need for a separate send.
        if (questions.length === 1 && !questions[0].multiSelect)
            sendChoices();
    }

    readonly property bool allChosen: questions.length > 0 && questions.every((_, i) => (choices[i] ?? []).length > 0)

    function sendChoices() {
        answer({ answers: questions.map((_, i) => (choices[i] ?? []).join(", ")) });
    }

    function pretty(input) {
        if (input === undefined || input === null)
            return "";
        try {
            return JSON.stringify(input, null, 2);
        } catch (e) {
            return String(input);
        }
    }

    // What the request acts on, in one block: the command, path or URL,
    // else the input as JSON.
    function shown() {
        if (isPlan)
            return request.input?.plan ?? pretty(request.input);
        if (full)
            return request.tool === "Bash" && typeof full.input?.command === "string" ? full.input.command : pretty(full.input);
        return request.target ?? pretty(request.input);
    }

    readonly property string outcomeText: ({
            allowed: "allowed",
            denied: "denied",
            answered: "answered",
            withdrawn: "withdrawn",
            dropped: "dropped",
            stopped: "stopped with the turn",
            opened: "opened",
            dismissed: "dismissed",
            replaced: "replaced",
            approved: "approved",
            keptPlanning: "kept planning"
        })[outcome] ?? "answered"

    // Answered: one line.
    Text {
        id: line

        visible: !card.pending
        width: parent.width
        elide: Text.ElideRight
        textFormat: Text.PlainText
        text: (card.isDesign || card.isPlan ? "" : card.isQuestion ? "Question: " : "Permission: ") + (card.request.summary ?? card.request.tool) + " · " + card.outcomeText + (card.via === "phone" ? " from the phone" : "")
        color: Theme.text3
        font: Theme.hint
    }

    Column {
        id: body

        visible: card.pending
        x: Theme.spaceM + Theme.spaceXs
        y: Theme.spaceM
        width: parent.width - 2 * x
        spacing: Theme.spaceS

        Text {
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: card.isDesign ? "Wants to show a design" : card.ownDesign ? "Design ready for approval" : card.isPlan ? "Plan ready for approval" : (card.isQuestion ? "Question" : "Permission: " + card.request.tool) + (card.request.subagent ? " (from a helper agent)" : "")
            color: Theme.attention
            font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
        }

        // What the SDK says about it: "Claude wants to ...", a blocked
        // path, why a hook asked.
        Repeater {
            model: card.isQuestion ? [] : card.isPlan ? [(card.ownDesign ? "◧ " + card.fileName(card.request.target) : card.request.summary) + (card.planShown ? " · shown in the design window" : "")] : [card.request.title, card.request.description, card.request.blockedPath ? "Outside the allowed directories: " + card.request.blockedPath : null, card.request.decisionReason].filter(s => s)

            Text {
                required property var modelData

                width: body.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: modelData
                color: Theme.text2
                font: Theme.label
            }
        }

        // The command or input. Long input scrolls inside the card rather
        // than pushing the buttons out of reach.
        Flickable {
            visible: !card.isQuestion && (!card.isPlan || card.planText || !card.request.target)
            width: parent.width
            height: Math.min(what.implicitHeight, Theme.rowHeight * 8)
            contentHeight: what.implicitHeight
            clip: true
            boundsBehavior: Flickable.StopAtBounds

            Text {
                id: what

                width: parent.width
                wrapMode: Text.WrapAnywhere
                textFormat: Text.PlainText
                text: card.shown()
                color: Theme.foreground
                font: Theme.hint
            }
        }

        // Cut short for display: say so, and offer the whole of it.
        Row {
            visible: !card.isQuestion && !card.isPlan && card.request.truncated === true
            width: parent.width
            spacing: Theme.spaceS

            Text {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width - (fetchButton.visible ? fetchButton.width + parent.spacing : 0)
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: card.full === null ? "The input above was cut short; the tool runs with all of it. See it in full before allowing." + (card.fullError ? " " + card.fullError : "") : card.full.truncated ? "Too large to show in full here, so Allow is not offered. Deny, or hand the session off to a terminal." : "Showing the full input."
                color: card.full !== null && !card.full.truncated ? Theme.text3 : Theme.warn
                font: Theme.label
            }

            ChatButton {
                id: fetchButton

                visible: card.full === null
                anchors.verticalCenter: parent.verticalCenter
                label: card.fetching ? "Fetching…" : "Show full input"
                available: !card.fetching
                onClicked: card.fetchFull()
            }
        }

        // A plan's input besides the plan (Claude Code's allowedPrompts,
        // say): approving gives it too, so it is always on screen.
        Text {
            visible: card.isPlan && card.planExtra !== null
            width: parent.width
            wrapMode: Text.WrapAnywhere
            textFormat: Text.PlainText
            text: card.planExtra === null ? "" : "Approving also allows:\n" + card.pretty(card.planExtra)
            color: Theme.warn
            font: Theme.hint
        }

        // A plan with characters that draw as nothing: its page and text
        // are not all of what the agent reads.
        Text {
            visible: card.isPlan && card.hidesText
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: "The plan has characters that don't show (zero-width, direction or control characters), so what is shown is not all of what the agent reads."
            color: Theme.warn
            font: Theme.label
        }

        // Characters that draw as nothing: say why Allow is not offered.
        Text {
            visible: !card.isQuestion && !card.isPlan && card.hidesText
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: "The input has characters that don't show (zero-width, direction or control characters), so what is shown is not all of what runs. Allow is not offered. Deny, or hand the session off to a terminal."
            color: Theme.warn
            font: Theme.label
        }

        // A question: each one with its options.
        Repeater {
            model: card.questions

            Column {
                id: question

                required property var modelData
                required property int index

                width: body.width
                spacing: Theme.spaceXs

                Text {
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: (question.modelData.header ? question.modelData.header + ": " : "") + (question.modelData.question ?? "") + (question.modelData.multiSelect ? " (pick any)" : "")
                    color: Theme.foreground
                    font: Theme.body
                }

                Flow {
                    width: parent.width
                    spacing: Theme.spaceS

                    Repeater {
                        model: question.modelData.options ?? []

                        ChatButton {
                            required property var modelData

                            label: modelData.label ?? ""
                            primary: (card.choices[question.index] ?? []).indexOf(modelData.label) >= 0
                            available: !card.answering
                            onClicked: card.choose(question.index, modelData.label)
                        }
                    }
                }
            }
        }

        Text {
            visible: card.isQuestion && card.questions.length === 1
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: "Or type an answer in the reply box."
            color: Theme.text3
            font: Theme.hint
        }

        // A plan's notes: where they go.
        Text {
            visible: card.isPlan && card.planNotes > 0
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: card.planNotes + (card.planNotes === 1 ? " note" : " notes") + " on the " + (card.ownDesign ? "design" : "plan") + ". " + (card.ownDesign ? "Keep designing" : "Keep planning") + " sends them with your reply; Approve sends them with the approval."
            color: Theme.text3
            font: Theme.hint
        }

        // What Approve asks for after implementing.
        Row {
            visible: card.isPlan && card.followUps !== null && card.followUps.custom !== true
            spacing: Theme.spaceS

            Text {
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "then:"
                color: Theme.text3
                font: Theme.hint
            }

            FollowUpChip {
                objectName: "pullRequestChip"
                anchors.verticalCenter: parent.verticalCenter
                label: "open a PR"
                on: !!card.followUps && card.followUps.pullRequest === true
                onClicked: card.followUpToggled("pullRequest")
            }

            FollowUpChip {
                objectName: "codeReviewChip"
                anchors.verticalCenter: parent.verticalCenter
                label: "code review"
                on: !!card.followUps && card.followUps.codeReview === true
                onClicked: card.followUpToggled("codeReview")
            }
        }

        Flow {
            visible: card.isPlan
            width: parent.width
            spacing: Theme.spaceS

            ChatButton {
                visible: !card.planShown && !!card.request.target
                label: card.ownDesign ? "Show design" : "Show plan"
                onClicked: card.showPlan()
            }
            ChatButton {
                objectName: "approvePlanButton"
                label: card.planNotes > 0 ? "Approve with " + card.planNotes + (card.planNotes === 1 ? " note" : " notes") : card.ownDesign ? "Approve design" : "Approve plan"
                primary: true
                onClicked: card.approvePlan()
            }
            ChatButton {
                label: card.ownDesign ? "Keep designing" : "Keep planning"
                onClicked: card.keepPlanning()
            }
            ChatButton {
                visible: !!card.request.target && !!card.request.input?.plan
                label: card.planText ? "Hide text" : "Plan as text"
                onClicked: card.planText = !card.planText
            }
        }

        Flow {
            visible: !card.isPlan
            width: parent.width
            spacing: Theme.spaceS

            ChatButton {
                visible: !card.isQuestion
                label: card.isDesign ? "Open" : "Allow"
                primary: true
                available: card.seenInFull && !card.answering
                onClicked: card.answer({ decision: "allow" })
            }
            ChatButton {
                visible: !card.isQuestion && card.request.canAlwaysAllow === true
                label: "Always allow"
                available: card.seenInFull && !card.answering
                onClicked: card.answer({ decision: "allowAlways" })
            }
            ChatButton {
                visible: card.isQuestion && (card.questions.length > 1 || card.questions.some(q => q.multiSelect))
                label: "Send answers"
                primary: true
                available: card.allChosen && !card.answering
                onClicked: card.sendChoices()
            }
            ChatButton {
                label: card.isQuestion || card.isDesign ? "Dismiss" : "Deny"
                available: !card.answering
                onClicked: card.answer({ decision: "deny" })
            }
            ChatButton {
                visible: !card.isQuestion && !card.isDesign
                label: "Deny and say why…"
                available: !card.answering
                onClicked: {
                    card.reasonOpen = true;
                    // The user asked for this field: it takes the keyboard.
                    reasonInput.forceActiveFocus();
                }
            }
        }

        // Deny with a reason: the agent reads it.
        Rectangle {
            visible: card.reasonOpen
            width: parent.width
            height: Theme.controlHeight
            radius: Theme.radiusRow
            color: "transparent"
            border.width: Theme.hairline
            border.color: reasonInput.activeFocus ? Theme.attention : Theme.surfaceHigh

            TextInput {
                id: reasonInput

                anchors.fill: parent
                anchors.leftMargin: Theme.spaceM
                anchors.rightMargin: Theme.spaceM
                verticalAlignment: TextInput.AlignVCenter
                color: Theme.foreground
                selectionColor: Theme.accent
                selectedTextColor: Theme.background
                font: Theme.body
                clip: true

                Keys.onPressed: event => {
                    if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                        card.sendReason();
                    } else if (event.key === Qt.Key_Escape) {
                        card.reasonOpen = false;
                        reasonInput.text = "";
                        card.released();
                    } else {
                        return;
                    }
                    event.accepted = true;
                }

                Text {
                    visible: !reasonInput.text
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "Why not? The agent reads this. Enter denies, Esc cancels."
                    color: Theme.text3
                    font: Theme.body
                }
            }
        }

        Text {
            visible: card.error !== ""
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: card.error
            color: Theme.error
            font: Theme.label
        }
    }
}
