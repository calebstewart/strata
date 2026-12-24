// The approve bar (#386): above the reply box, which joins it, where the
// notes bar (NotesBar) would be, while the session's design is ready to be
// judged (the window decides when: agents/approve.js).
//
//   ◧ settings.html · rev 3   then: [open a PR] [code review]   [Approve]
//
// A chip for each follow-up Approve asks for after implementing; a click
// turns one off (crossed out) or on for this approve only (`toggled`). The
// window keeps them, and starts them from the project's settings. With a
// message of the user's own in the config (`custom`), there are no chips:
// the message is all that is sent. Hovering the bar shows that message.
//
// The design's file and revision come from strata-core; the page's title
// is not shown, as it is the agent's text. Plain text only.
import QtQuick
import ".."

Rectangle {
    id: bar

    // The design's file (relative to the worktree) and revision.
    property string path: ""
    property int rev: 0
    // The chips: on or off, and whether there are any.
    property bool pullRequest: false
    property bool codeReview: false
    property bool custom: false
    // What Approve sends as the chips stand ("" until known).
    property string message: ""
    // Nothing can be sent now (a send on its way).
    property bool locked: false

    signal approve
    // A chip clicked: "pullRequest" or "codeReview".
    signal toggled(string which)

    function fileName(p) {
        const parts = (p ?? "").split("/").filter(s => s);
        return parts.length > 0 ? parts[parts.length - 1] : "";
    }

    implicitHeight: Math.max(head.implicitHeight, button.height) + 2 * Theme.spaceS
    radius: Theme.radiusRow
    // Square below, where the reply box joins it.
    bottomLeftRadius: 0
    bottomRightRadius: 0
    color: Qt.alpha(Theme.ok, 0.06)
    border.width: Theme.hairline
    border.color: Qt.alpha(Theme.ok, 0.45)

    // Hover anywhere shows the message as a tooltip line over the bar.
    HoverHandler {
        id: hover
    }

    Rectangle {
        id: tip

        visible: hover.hovered && bar.message !== ""
        anchors.bottom: parent.top
        anchors.bottomMargin: Theme.spaceXs
        x: 0
        width: Math.min(tipText.implicitWidth + 2 * Theme.spaceM, bar.width)
        height: tipText.implicitHeight + 2 * Theme.spaceS
        radius: Theme.radiusRow
        color: Theme.surfaceHigh
        z: 2

        Text {
            id: tipText

            objectName: "approveMessage"
            x: Theme.spaceM
            y: Theme.spaceS
            width: Math.min(implicitWidth, bar.width - 2 * Theme.spaceM)
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: bar.message
            color: Theme.foreground
            font: Theme.hint
        }
    }

    // A follow-up's chip.
    component Chip: Rectangle {
        id: chip

        property string label: ""
        property bool on: false

        signal clicked

        implicitWidth: chipText.implicitWidth + 2 * Theme.spaceS
        implicitHeight: chipText.implicitHeight + Theme.spaceXs
        radius: height / 2
        color: "transparent"
        border.width: Theme.hairline
        border.color: chipArea.containsMouse ? Theme.text2 : Theme.surfaceHigh

        Text {
            id: chipText

            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: chip.label
            font: Theme.withFont(Theme.hint, {
                strikeout: !chip.on
            })
            color: chip.on ? Theme.foreground : Theme.text3
        }

        MouseArea {
            id: chipArea

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: chip.clicked()
        }
    }

    Row {
        x: Theme.spaceM
        anchors.verticalCenter: parent.verticalCenter
        width: button.x - x - Theme.spaceM
        spacing: Theme.spaceM
        clip: true

        Text {
            id: head

            anchors.verticalCenter: parent.verticalCenter
            textFormat: Text.PlainText
            text: "◧ " + bar.fileName(bar.path) + " · rev " + bar.rev
            color: Theme.ok
            font: Theme.hint
        }

        Text {
            visible: !bar.custom
            anchors.verticalCenter: parent.verticalCenter
            textFormat: Text.PlainText
            text: "then:"
            color: Theme.text3
            font: Theme.hint
        }

        Chip {
            objectName: "pullRequestChip"
            visible: !bar.custom
            anchors.verticalCenter: parent.verticalCenter
            label: "open a PR"
            on: bar.pullRequest
            onClicked: bar.toggled("pullRequest")
        }

        Chip {
            objectName: "codeReviewChip"
            visible: !bar.custom
            anchors.verticalCenter: parent.verticalCenter
            label: "code review"
            on: bar.codeReview
            onClicked: bar.toggled("codeReview")
        }
    }

    Rectangle {
        id: button

        objectName: "approveButton"
        anchors.right: parent.right
        anchors.rightMargin: Theme.spaceM
        anchors.verticalCenter: parent.verticalCenter
        width: label.implicitWidth + 2 * Theme.spaceM
        height: label.implicitHeight + Theme.spaceS
        radius: Theme.radiusRow
        color: bar.locked ? Qt.alpha(Theme.ok, 0.4) : buttonArea.containsMouse ? Theme.hovered(Theme.ok) : Theme.ok

        Text {
            id: label

            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: "Approve"
            color: Theme.background
            font: Theme.withFont(Theme.label, {
                weight: Font.DemiBold
            })
        }

        MouseArea {
            id: buttonArea

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            enabled: !bar.locked
            onClicked: bar.approve()
        }
    }
}
