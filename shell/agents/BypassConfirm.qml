// The confirm before Bypass (#98): picking it in the mode menu, for a
// session or for the agent the + new tab is about to start, says what it
// means first.
//
// Cancel is the default: it has the keyboard, so Enter and Esc both keep the
// mode as it was. Turning Bypass on takes a click, or Tab to it and then
// Enter.
import QtQuick
import ".."

Item {
    id: confirm

    // Who it is for: a session's title, or "" for the new agent.
    property string who: ""
    property bool open: false

    // Bypass was confirmed.
    signal confirmed
    // It closed; the keyboard can go back.
    signal closed

    function show(title) {
        who = title;
        open = true;
        cancelButton.forceActiveFocus();
    }

    function close() {
        if (!open)
            return;
        open = false;
        closed();
    }

    function accept() {
        if (!open)
            return;
        close();
        confirmed();
    }

    visible: open
    anchors.fill: parent
    z: 11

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
        anchors.centerIn: parent
        width: Math.min(Theme.paletteWidth * 0.6, parent.width - 2 * Theme.spaceL)
        height: body.implicitHeight + 2 * Theme.spaceL
        radius: Theme.radiusCard
        color: Theme.surface
        border.width: Theme.hairline
        border.color: Theme.warn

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
                text: confirm.who !== "" ? "Turn on Bypass for " + confirm.who + "?" : "Start the new agent in Bypass?"
                color: Theme.foreground
                font: Theme.title
            }

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "Claude Code will run every tool without asking, including commands and edits, in this agent's worktree. strata will not be asked about anything it does until you change the mode back."
                color: Theme.text2
                font: Theme.body
            }

            Text {
                visible: confirm.who !== ""
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "A session that did not start in Bypass restarts for it: it stops now and resumes in Bypass at its next prompt. While a turn runs, stop it first."
                color: Theme.text3
                font: Theme.label
            }

            Row {
                anchors.right: parent.right
                spacing: Theme.spaceS

                Button {
                    id: cancelButton

                    label: "Cancel"
                    other: bypassButton
                    onActivated: confirm.close()
                }

                Button {
                    id: bypassButton

                    label: "Turn on Bypass"
                    danger: true
                    other: cancelButton
                    onActivated: confirm.accept()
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
        color: activeFocus ? (danger ? Theme.warn : Theme.surfaceHigh) : "transparent"
        border.width: Theme.hairline
        border.color: danger ? Theme.warn : Theme.subtle

        Keys.onPressed: event => {
            if (event.key === Qt.Key_Escape)
                confirm.close();
            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space)
                button.activated();
            else if ([Qt.Key_Tab, Qt.Key_Backtab, Qt.Key_Left, Qt.Key_Right].indexOf(event.key) >= 0)
                button.other.forceActiveFocus();
            else
                return;
            event.accepted = true;
        }

        Text {
            id: buttonLabel

            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: button.label
            color: button.activeFocus && button.danger ? Theme.background : button.danger ? Theme.warn : Theme.foreground
            font: Theme.label
        }

        MouseArea {
            anchors.fill: parent
            onClicked: button.activated()
        }
    }
}
