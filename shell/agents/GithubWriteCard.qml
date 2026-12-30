// A GitHub write the intake orchestrator proposed (github_create_issue,
// github_update_issue, github_close_duplicate), docked where the proposal
// card goes: exactly what would be posted, in the repository origin names,
// until the user approves or declines it. Nothing is posted before Approve
// (project.intake.github.approve, the window's call); the orchestrator
// cannot press it.
//
//   FILE ISSUE · owner/repo             nothing is posted until you approve
//   title   [Drawer: group rows by project       ]
//   labels  [ui ×] [size: S ×]
//   body    [Goal: …                             ]
//   [File issue] [Decline]
//
// An edit shows only what would change: the old title struck through
// above the new (editable), labels added and removed, the new body
// (editable). A duplicate's close shows both items and the comment, and has
// nothing to edit. Title and body edits, and labels removed from a new
// issue, go with Approve; strata-core checks them again.
//
// Ctrl+Enter in its own title or body approves; in the reply box it never
// does (it sends what is typed there). After Approve the card folds to the
// receipt (`receipt`: {ok, text, url, number, created, repo}) until the next
// prompt is sent. A filed issue's receipt offers a session for it (#383):
//
//   Filed #352 "Drawer"     [Start session]  edit first…  open on GitHub ↗
//
// Start session starts the issue's card as it comes (startSession), edit
// first… shows that card to change it first (editSession); while one is
// open for the issue (`sessionAgent`), go to session instead. Only for an
// issue filed here: an edit's or a close's receipt has none. A failure that wrote nothing stays on the
// card as `error`, to try again or decline.
//
// Everything on it was written by the orchestrator or taken from GitHub:
// plain text only, never markup.
import QtQuick
import ".."
import "cardtext.js" as CardText

Rectangle {
    id: card

    // The intake part's `githubWrite`: {id, repo, kind, hidden, proposedAt, ...}.
    property var write: null
    // The intake part's `githubReceipt`, shown when there is no write.
    property var receipt: null
    property bool approving: false
    property string error: ""
    // The open session for the receipt's filed issue ("": none), and
    // whether its Start is under way.
    property string sessionAgent: ""
    property bool startingSession: false
    readonly property bool offersSession: folded && receipt.created === true && (receipt.number ?? 0) > 0

    readonly property string kind: write ? write.kind ?? "" : ""
    readonly property bool folded: !write && !!receipt
    // The fields shown for editing.
    readonly property bool editsTitle: kind === "create" || (kind === "update" && write.title !== null && write.title !== undefined)
    readonly property bool editsBody: kind === "create" || (kind === "update" && write.body !== null && write.body !== undefined)
    readonly property bool ready: !approving && (!editsTitle || titleField.text.trim() !== "") && (!editsBody || bodyField.text.trim() !== "")
    // A new issue's labels, as the user left them.
    property var labels: []

    signal approve(var fields)
    signal decline
    signal openUrl(string url)
    signal startSession(int issue, string repo)
    signal editSession(int issue, string repo)
    signal openSession(string agent)

    // The write the fields were filled from: only a new one replaces the
    // edits.
    property string loaded: ""

    function load() {
        const key = write ? String(write.id) : "";
        if (key === loaded)
            return;
        loaded = key;
        error = "";
        if (!write)
            return;
        titleField.text = write.title ?? "";
        bodyField.text = write.body ?? "";
        labels = (write.labels ?? []).slice();
    }

    onWriteChanged: load()
    Component.onCompleted: load()

    // Approve with the card as edited.
    function submit() {
        if (!write || !ready)
            return;
        const fields = {};
        if (editsTitle)
            fields.title = titleField.text.trim();
        if (editsBody)
            fields.body = bodyField.text.trim();
        if (kind === "create")
            fields.labels = labels;
        approve(fields);
    }

    // Approve of write `id` with `fields` failed with `err`. Text that hid
    // something is shown without it, to look at before another Approve.
    function refuse(id, fields, err) {
        if (!write || write.id !== id)
            return;
        const said = CardText.refused(err, fields, { title: titleField.text, body: bodyField.text });
        if (said.fields.title !== undefined)
            titleField.text = said.fields.title;
        if (said.fields.body !== undefined)
            bodyField.text = said.fields.body;
        error = said.error;
    }

    function removeLabel(name) {
        labels = labels.filter(l => l !== name);
    }

    // An edit's labels: kept, added and removed, against the issue's.
    function labelDiff() {
        if (kind !== "update" || !write.labels)
            return [];
        const now = write.issue.labels ?? [];
        const lower = list => list.map(l => l.toLowerCase());
        const after = lower(write.labels);
        const before = lower(now);
        const out = [];
        for (const l of write.labels)
            out.push({
                name: l,
                change: before.includes(l.toLowerCase()) ? "" : "add"
            });
        for (const l of now)
            if (!after.includes(l.toLowerCase()))
                out.push({
                    name: l,
                    change: "remove"
                });
        return out;
    }

    function fieldKey(event) {
        const enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter;
        if (enter && (event.modifiers & Qt.ControlModifier)) {
            // A held key does not approve again after a refusal.
            if (!event.isAutoRepeat)
                submit();
            event.accepted = true;
        }
    }

    function heading() {
        switch (kind) {
        case "create":
            return "File issue";
        case "update":
            return "Edit issue #" + write.issue.number;
        case "close_duplicate":
            return "Close as duplicate";
        }
        return "";
    }

    function approveLabel() {
        if (approving)
            return "Posting…";
        switch (kind) {
        case "create":
            return "File issue";
        case "update":
            return "Save to GitHub";
        case "close_duplicate":
            return "Close #" + write.target.number;
        }
        return "";
    }

    implicitHeight: (folded ? receiptRow.implicitHeight : body.implicitHeight) + 2 * Theme.spaceM
    radius: Theme.radiusCard
    color: Theme.surface
    border.width: Theme.hairline
    border.color: folded ? Theme.surfaceHigh : Theme.accent

    // An issue or pull request as GitHub has it: number, state, title.
    component ItemLine: Row {
        id: line

        property var item: null
        property string label: ""
        property real labelWidth: 0

        spacing: Theme.spaceM

        Text {
            width: line.labelWidth
            textFormat: Text.PlainText
            text: line.label
            color: Theme.text3
            font: Theme.hint
        }

        Text {
            width: line.width - line.labelWidth - line.spacing
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: line.item ? "#" + line.item.number + "  " + line.item.state + "  " + line.item.title + (line.item.pull ? "  (pull request)" : "") : ""
            color: Theme.foreground
            font: Theme.body
        }
    }

    // ---- The receipt ----

    // A link in the hint's grey, the foreground when hovered.
    component Link: Text {
        id: link

        signal clicked

        anchors.verticalCenter: parent.verticalCenter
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

    Row {
        id: receiptRow

        objectName: "receipt"
        visible: card.folded
        x: Theme.spaceL
        y: Theme.spaceM
        width: parent.width - 2 * x
        spacing: Theme.spaceM

        Text {
            id: receiptText

            objectName: "receiptText"
            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - receiptActions.width - parent.spacing
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: card.receipt ? card.receipt.text ?? "" : ""
            color: card.receipt && card.receipt.ok ? Theme.ok : Theme.error
            font: Theme.label
        }

        Row {
            id: receiptActions

            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.spaceM

            ChatButton {
                objectName: "startSession"
                visible: card.offersSession && card.sessionAgent === ""
                label: card.startingSession ? "Starting…" : "Start session"
                primary: true
                tone: Theme.accent
                available: !card.startingSession
                onClicked: {
                    if (!card.startingSession)
                        card.startSession(card.receipt.number, card.receipt.repo ?? "");
                }
            }

            Link {
                objectName: "editSession"
                visible: card.offersSession && card.sessionAgent === "" && !card.startingSession
                text: "edit first…"
                onClicked: card.editSession(card.receipt.number, card.receipt.repo ?? "")
            }

            Link {
                objectName: "openSession"
                visible: card.offersSession && card.sessionAgent !== ""
                text: "go to session"
                onClicked: card.openSession(card.sessionAgent)
            }

            Link {
                id: receiptLink

                objectName: "receiptLink"
                visible: !!card.receipt && (card.receipt.url ?? "") !== ""
                text: "open on GitHub ↗"
                onClicked: card.openUrl(card.receipt.url)
            }
        }
    }

    // ---- The write ----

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
                text: card.heading() + (card.write ? " · " + card.write.repo : "")
                color: Theme.accent
                font: Theme.eyebrow
            }

            Text {
                id: hint

                anchors.right: parent.right
                textFormat: Text.PlainText
                text: "nothing is posted until you approve"
                color: Theme.text3
                font: Theme.hint
            }
        }

        ItemLine {
            objectName: "now"
            width: parent.width
            labelWidth: labelsMetric.width
            visible: card.kind === "update"
            label: "now"
            item: card.kind === "update" ? card.write.issue : null
        }

        ItemLine {
            objectName: "target"
            width: parent.width
            labelWidth: labelsMetric.width
            visible: card.kind === "close_duplicate"
            label: "close"
            item: card.kind === "close_duplicate" ? card.write.target : null
        }

        ItemLine {
            objectName: "original"
            width: parent.width
            labelWidth: labelsMetric.width
            visible: card.kind === "close_duplicate"
            label: "dup of"
            item: card.kind === "close_duplicate" ? card.write.original : null
        }

        // The title: an edit's old one, struck through, above the field.
        Text {
            objectName: "oldTitle"
            visible: card.kind === "update" && card.editsTitle
            x: labelsMetric.width + Theme.spaceM + Theme.spaceM
            width: parent.width - x
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: card.kind === "update" ? card.write.issue.title : ""
            color: Theme.error
            font: Theme.withFont(Theme.body, { strikeout: true })
        }

        Row {
            visible: card.editsTitle
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labelsMetric.width
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "title"
                color: Theme.text3
                font: Theme.hint
            }

            Rectangle {
                width: parent.width - labelsMetric.width - parent.spacing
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
                    readOnly: card.approving
                    // GitHub takes 256 characters, which strata-core
                    // counts; an emoji is two or more here.
                    maximumLength: 1024
                    color: Theme.foreground
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.background
                    selectByMouse: true
                    font: Theme.body
                    KeyNavigation.tab: bodyField
                    Keys.onPressed: event => card.fieldKey(event)
                }
            }
        }

        // All of a title that the field cuts.
        Text {
            objectName: "wholeTitle"
            visible: card.editsTitle && titleField.contentWidth > titleField.width
            x: labelsMetric.width + 2 * Theme.spaceM
            width: parent.width - x
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: titleField.text
            color: Theme.text2
            font: Theme.hint
        }

        // Labels: a new issue's, removable; an edit's, added and removed.
        Row {
            objectName: "labels"
            visible: (card.kind === "create" && card.labels.length > 0) || (card.kind === "update" && !!card.write.labels)
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labelsMetric.width
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: "labels"
                color: Theme.text3
                font: Theme.hint
            }

            Flow {
                width: parent.width - labelsMetric.width - parent.spacing
                spacing: Theme.spaceXs

                Repeater {
                    model: card.kind === "create" ? card.labels.map(l => ({
                                name: l,
                                change: ""
                            })) : card.labelDiff()

                    Rectangle {
                        required property var modelData

                        width: chipText.implicitWidth + 2 * Theme.spaceS
                        height: chipText.implicitHeight + Theme.spaceXs
                        radius: Theme.radiusChip
                        color: Theme.surfaceHigh

                        Text {
                            id: chipText

                            anchors.centerIn: parent
                            textFormat: Text.PlainText
                            text: (parent.modelData.change === "add" ? "+ " : parent.modelData.change === "remove" ? "− " : "") + parent.modelData.name + (card.kind === "create" ? "  ×" : "")
                            color: parent.modelData.change === "add" ? Theme.ok : parent.modelData.change === "remove" ? Theme.error : Theme.foreground
                            font: Theme.withFont(Theme.hint, { strikeout: parent.modelData.change === "remove" })
                        }

                        MouseArea {
                            anchors.fill: parent
                            enabled: card.kind === "create" && !card.approving
                            cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
                            onClicked: card.removeLabel(parent.modelData.name)
                        }
                    }
                }
            }
        }

        Row {
            visible: card.editsBody
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labelsMetric.width
                topPadding: Theme.spaceS
                textFormat: Text.PlainText
                text: card.kind === "update" ? "new body" : "body"
                color: Theme.text3
                font: Theme.hint
            }

            // Grows with the body up to about ten lines, then scrolls.
            Rectangle {
                width: parent.width - labelsMetric.width - parent.spacing
                height: Math.min(bodyField.contentHeight, bodyMetrics.lineSpacing * 10) + 2 * Theme.spaceS
                radius: Theme.radiusRow
                color: Theme.background
                border.width: Theme.hairline
                border.color: bodyField.activeFocus ? Theme.accent : Theme.surfaceHigh

                FontMetrics {
                    id: bodyMetrics

                    font: Theme.body
                }

                Flickable {
                    id: bodyScroll

                    anchors.fill: parent
                    anchors.margins: Theme.spaceS
                    anchors.leftMargin: Theme.spaceM
                    anchors.rightMargin: Theme.spaceM
                    contentHeight: bodyField.contentHeight
                    boundsBehavior: Flickable.StopAtBounds
                    clip: true

                    TextEdit {
                        id: bodyField

                        objectName: "body"
                        width: bodyScroll.width
                        wrapMode: TextEdit.Wrap
                        textFormat: TextEdit.PlainText
                        readOnly: card.approving
                        color: Theme.foreground
                        selectionColor: Theme.accent
                        selectedTextColor: Theme.background
                        selectByMouse: true
                        font: Theme.body
                        KeyNavigation.backtab: titleField
                        Keys.onPressed: event => card.fieldKey(event)

                        onCursorRectangleChanged: {
                            if (cursorRectangle.y < bodyScroll.contentY)
                                bodyScroll.contentY = cursorRectangle.y;
                            else if (cursorRectangle.y + cursorRectangle.height > bodyScroll.contentY + bodyScroll.height)
                                bodyScroll.contentY = cursorRectangle.y + cursorRectangle.height - bodyScroll.height;
                        }
                    }
                }
            }
        }

        Text {
            objectName: "more"
            visible: card.editsBody && text !== ""
            x: labelsMetric.width + Theme.spaceM
            textFormat: Text.PlainText
            text: CardText.more(bodyField.lineCount, bodyField.contentHeight, bodyMetrics.lineSpacing * 10)
            color: Theme.warn
            font: Theme.hint
        }

        // What a duplicate's close posts, as it is posted.
        Row {
            visible: card.kind === "close_duplicate"
            width: parent.width
            spacing: Theme.spaceM

            Text {
                width: labelsMetric.width
                textFormat: Text.PlainText
                text: "posts"
                color: Theme.text3
                font: Theme.hint
            }

            Text {
                objectName: "comment"
                width: parent.width - labelsMetric.width - parent.spacing
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: card.kind === "close_duplicate" ? card.write.comment + (card.write.target.pull ? "  · then closes the pull request (its branch stays)" : "  · then closes the issue as a duplicate") : ""
                color: Theme.text2
                font: Theme.withFont(Theme.body, { family: Theme.mono })
            }
        }

        // What strata-core took out of the text, which would have gone unseen.
        Text {
            objectName: "hidden"
            visible: text !== ""
            width: parent.width
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: CardText.tookOut(card.write ? card.write.hidden ?? 0 : 0)
            color: Theme.warn
            font: Theme.hint
        }

        Row {
            spacing: Theme.spaceS

            ChatButton {
                objectName: "approve"
                label: card.approveLabel()
                primary: true
                tone: card.kind === "close_duplicate" ? Theme.error : Theme.accent
                available: card.ready
                onClicked: card.submit()
            }

            ChatButton {
                objectName: "decline"
                label: "Decline"
                available: !card.approving
                onClicked: {
                    if (!card.approving)
                        card.decline();
                }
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
        text: "new body"
        font: Theme.hint
    }
}
