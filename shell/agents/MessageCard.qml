// A message the intake orchestrator wants to send to one of the project's
// running sessions (Claude Code's SendMessage, #375), docked where the
// proposal card goes: who it goes to and the text exactly as it would
// arrive, until the user sends or declines it. Nothing is sent before Send
// (project.intake.message.send, the window's call); the orchestrator
// cannot press it, and its SendMessage waits for it.
//
//   MESSAGE SESSION                       nothing is sent until you press Send
//   to       ● Drawer: group rows   drawer-group-rows        change…
//   message  [Heads-up: agent.list now returns ids…         ]
//            strata adds: Sent by this project's intake orchestrator, …
//   [Send] [Decline]
//
// change… lists the project's other open sessions (`message.targets`) to
// pick from; a terminal one is tagged. Ctrl+Enter in the text sends. After
// Send the card folds to the receipt (`receipt`: {status, text, agent})
// until the next prompt, with go to session for a sent one.
//
// Everything on it was written by the orchestrator or is a session's
// title: plain text only, never markup.
import QtQuick
import ".."
import "cardtext.js" as CardText

Rectangle {
    id: card

    // The intake part's `message`: {id, to, text, hidden, targets, mark,
    // proposedAt}.
    property var message: null
    // The intake part's `messageReceipt`, shown when there is no message.
    property var receipt: null
    // The agents part, for each session's state.
    property var agents: []
    property bool sending: false
    property string error: ""
    // The recipient picked (its agent id), and the list open.
    property string recipient: ""
    property bool picking: false

    readonly property bool folded: !message && !!receipt
    readonly property var targets: message ? message.targets ?? [] : []
    readonly property var target: targets.find(t => t.agent === recipient) ?? (message ? message.to : null)
    readonly property bool ready: !sending && !!target && textField.text.trim() !== ""

    signal send(string agent, string text)
    signal decline
    signal openSession(string agent)

    // The message the fields were filled from: only a new one replaces the
    // edits.
    property string loaded: ""

    function load() {
        const key = message ? String(message.id) : "";
        if (key === loaded)
            return;
        loaded = key;
        error = "";
        picking = false;
        if (!message)
            return;
        recipient = message.to ? message.to.agent : "";
        textField.text = message.text ?? "";
    }

    onMessageChanged: load()
    Component.onCompleted: load()

    function submit() {
        if (!ready)
            return;
        send(target.agent, textField.text.trim());
    }

    // Send of message `id` with `text` failed with `err`. Text that hid
    // something is shown without it, to look at before another Send.
    function refuse(id, text, err) {
        if (!message || message.id !== id)
            return;
        const said = CardText.refused(err, { text: text }, { text: textField.text });
        if (said.fields.text !== undefined)
            textField.text = said.fields.text;
        error = said.error;
    }

    function pick(agent) {
        recipient = agent;
        picking = false;
        textField.forceActiveFocus();
    }

    // A session's state, from the agents part.
    function stateOf(agent) {
        const a = (agents ?? []).find(x => x.id === agent);
        return a ? a.state ?? "" : "";
    }

    function stateColor(state) {
        switch (state) {
        case "running":
            return Theme.ok;
        case "needs_permission":
        case "waiting_input":
            return Theme.attention;
        }
        return Theme.text3;
    }

    function stateWords(state) {
        switch (state) {
        case "running":
            return "running · takes it mid-turn";
        case "needs_permission":
        case "waiting_input":
            return "waiting for you";
        case "":
            return "";
        }
        return "idle";
    }

    function receiptColor() {
        switch (receipt ? receipt.status : "") {
        case "sent":
            return Theme.ok;
        case "failed":
        case "dropped":
            return Theme.error;
        }
        return Theme.text2;
    }

    implicitHeight: (folded ? receiptRow.implicitHeight : body.implicitHeight) + 2 * Theme.spaceM
    radius: Theme.radiusCard
    color: Theme.surface
    border.width: Theme.hairline
    border.color: folded ? Theme.surfaceHigh : Theme.accent

    // A link in the hint's grey, the foreground when hovered.
    component Link: Text {
        id: link

        signal clicked

        textFormat: Text.PlainText
        color: linkArea.containsMouse ? Theme.foreground : Theme.text3
        font: Theme.hint

        MouseArea {
            id: linkArea

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: link.clicked()
        }
    }

    // A session: its state's dot, title, branch, and a terminal's tag.
    component SessionLine: Row {
        id: sessionLine

        property var session: null
        property real maxWidth: 0

        spacing: Theme.spaceS

        Rectangle {
            anchors.verticalCenter: parent.verticalCenter
            width: Theme.spaceS
            height: width
            radius: width / 2
            color: card.stateColor(card.stateOf(sessionLine.session ? sessionLine.session.agent : ""))
        }

        Text {
            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(implicitWidth, sessionLine.maxWidth - branchText.implicitWidth - tagBox.width - 4 * Theme.spaceS)
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: sessionLine.session ? sessionLine.session.title ?? "" : ""
            color: Theme.foreground
            font: Theme.body
        }

        Text {
            id: branchText

            anchors.verticalCenter: parent.verticalCenter
            textFormat: Text.PlainText
            text: sessionLine.session ? sessionLine.session.branch ?? "" : ""
            color: Theme.text3
            font: Theme.withFont(Theme.hint, {
                family: Theme.mono
            })
        }

        Rectangle {
            id: tagBox

            visible: !!sessionLine.session && sessionLine.session.terminal === true
            anchors.verticalCenter: parent.verticalCenter
            width: visible ? tagText.implicitWidth + 2 * Theme.spaceXs : 0
            height: tagText.implicitHeight
            radius: Theme.radiusChip
            color: "transparent"
            border.width: Theme.hairline
            border.color: Theme.surfaceHigh

            Text {
                id: tagText

                anchors.centerIn: parent
                textFormat: Text.PlainText
                text: "terminal"
                color: Theme.text3
                font: Theme.hint
            }
        }
    }

    // ---- The receipt ----

    Row {
        id: receiptRow

        objectName: "receipt"
        visible: card.folded
        x: Theme.spaceL
        y: Theme.spaceM
        width: parent.width - 2 * x
        spacing: Theme.spaceM

        Text {
            objectName: "receiptText"
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - (goTo.visible ? goTo.implicitWidth + parent.spacing : 0)
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: card.receipt ? card.receipt.text ?? "" : ""
            color: card.receiptColor()
            font: Theme.label
        }

        Link {
            id: goTo

            objectName: "openSession"
            anchors.verticalCenter: parent.verticalCenter
            visible: !!card.receipt && (card.receipt.agent ?? "") !== "" && card.receipt.status !== "failed"
            text: "go to session"
            onClicked: card.openSession(card.receipt.agent)
        }
    }

    // ---- The message ----

    Column {
        id: body

        visible: !card.folded
        x: Theme.spaceL
        y: Theme.spaceM
        width: parent.width - 2 * x
        spacing: Theme.spaceS

        Item {
            width: parent.width
            height: headingText.implicitHeight

            Text {
                id: headingText

                objectName: "heading"
                width: parent.width - hint.implicitWidth - Theme.spaceM
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: "Message session"
                color: Theme.accent
                font: Theme.eyebrow
            }

            Text {
                id: hint

                anchors.right: parent.right
                textFormat: Text.PlainText
                text: "nothing is sent until you press Send"
                color: Theme.text3
                font: Theme.hint
            }
        }

        Row {
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labelsMetric.width
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "to"
                color: Theme.text3
                font: Theme.hint
            }

            SessionLine {
                objectName: "recipient"
                anchors.verticalCenter: parent.verticalCenter
                session: card.target
                maxWidth: parent.width - labelsMetric.width - (change.visible ? change.implicitWidth : 0) - 2 * parent.spacing
            }

            Link {
                id: change

                objectName: "change"
                anchors.verticalCenter: parent.verticalCenter
                visible: card.targets.length > 1 && !card.sending
                text: card.picking ? "keep" : "change…"
                onClicked: card.picking = !card.picking
            }
        }

        // The project's other open sessions, to pick another.
        Column {
            objectName: "targets"
            visible: card.picking
            x: labelsMetric.width + Theme.spaceM
            width: parent.width - x
            spacing: Theme.spaceXs

            Repeater {
                model: card.picking ? card.targets : []

                Rectangle {
                    required property var modelData

                    width: parent.width
                    height: targetLine.implicitHeight + Theme.spaceS
                    radius: Theme.radiusRow
                    color: targetArea.containsMouse || modelData.agent === card.recipient ? Theme.surfaceHigh : "transparent"

                    SessionLine {
                        id: targetLine

                        x: Theme.spaceS
                        anchors.verticalCenter: parent.verticalCenter
                        session: parent.modelData
                        maxWidth: parent.width - stateText.implicitWidth - 3 * Theme.spaceS
                    }

                    Text {
                        id: stateText

                        anchors.right: parent.right
                        anchors.rightMargin: Theme.spaceS
                        anchors.verticalCenter: parent.verticalCenter
                        textFormat: Text.PlainText
                        text: card.stateWords(card.stateOf(parent.modelData.agent))
                        color: Theme.text3
                        font: Theme.hint
                    }

                    MouseArea {
                        id: targetArea

                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: card.pick(parent.modelData.agent)
                    }
                }
            }
        }

        Row {
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labelsMetric.width
                topPadding: Theme.spaceS
                textFormat: Text.PlainText
                text: "message"
                color: Theme.text3
                font: Theme.hint
            }

            Column {
                width: parent.width - labelsMetric.width - parent.spacing
                spacing: Theme.spaceXs

                // Grows with the text up to about ten lines, then scrolls.
                Rectangle {
                    width: parent.width
                    height: Math.min(textField.contentHeight, textMetrics.lineSpacing * 10) + 2 * Theme.spaceS
                    radius: Theme.radiusRow
                    color: Theme.background
                    border.width: Theme.hairline
                    border.color: textField.activeFocus ? Theme.accent : Theme.surfaceHigh

                    FontMetrics {
                        id: textMetrics

                        font: Theme.body
                    }

                    Flickable {
                        id: textScroll

                        anchors.fill: parent
                        anchors.margins: Theme.spaceS
                        anchors.leftMargin: Theme.spaceM
                        anchors.rightMargin: Theme.spaceM
                        contentHeight: textField.contentHeight
                        boundsBehavior: Flickable.StopAtBounds
                        clip: true

                        TextEdit {
                            id: textField

                            objectName: "text"
                            width: textScroll.width
                            wrapMode: TextEdit.Wrap
                            textFormat: TextEdit.PlainText
                            readOnly: card.sending
                            color: Theme.foreground
                            selectionColor: Theme.accent
                            selectedTextColor: Theme.background
                            selectByMouse: true
                            font: Theme.body
                            Keys.onPressed: event => {
                                const enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter;
                                if (enter && (event.modifiers & Qt.ControlModifier)) {
                                    // A held key does not press Send again
                                    // after a refusal.
                                    if (!event.isAutoRepeat)
                                        card.submit();
                                    event.accepted = true;
                                }
                            }

                            onCursorRectangleChanged: {
                                if (cursorRectangle.y < textScroll.contentY)
                                    textScroll.contentY = cursorRectangle.y;
                                else if (cursorRectangle.y + cursorRectangle.height > textScroll.contentY + textScroll.height)
                                    textScroll.contentY = cursorRectangle.y + cursorRectangle.height - textScroll.height;
                            }
                        }
                    }
                }

                Text {
                    objectName: "more"
                    visible: text !== ""
                    textFormat: Text.PlainText
                    text: CardText.more(textField.lineCount, textField.contentHeight, textMetrics.lineSpacing * 10)
                    color: Theme.warn
                    font: Theme.hint
                }

                // What strata puts after the text, as the recipient reads it.
                Text {
                    objectName: "mark"
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: "strata adds: " + (card.message ? card.message.mark ?? "" : "")
                    color: Theme.text3
                    font: Theme.hint
                }
            }
        }

        // What strata-core took out of the text, which would have gone unseen.
        Text {
            objectName: "hidden"
            visible: text !== ""
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: CardText.tookOut(card.message ? card.message.hidden ?? 0 : 0)
            color: Theme.warn
            font: Theme.hint
        }

        Item {
            width: parent.width
            height: buttons.implicitHeight

            Row {
                id: buttons

                spacing: Theme.spaceS

                ChatButton {
                    objectName: "send"
                    label: card.sending ? "Sending…" : "Send"
                    primary: true
                    tone: Theme.accent
                    available: card.ready
                    onClicked: card.submit()
                }

                ChatButton {
                    objectName: "decline"
                    label: "Decline"
                    available: !card.sending
                    onClicked: {
                        if (!card.sending)
                            card.decline();
                    }
                }
            }

            Text {
                objectName: "state"
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: card.target ? card.stateWords(card.stateOf(card.target.agent)) : ""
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

    // The widest field label, so the fields line up.
    Text {
        id: labelsMetric

        visible: false
        textFormat: Text.PlainText
        text: "message"
        font: Theme.hint
    }
}
