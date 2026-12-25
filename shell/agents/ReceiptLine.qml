// strata's note on how the user answered one of intake's cards, as a sent
// prompt carried it (a prompt item's `receipts`, from strata-core's
// agents/receipts.rs): a quiet line under the prompt, not the note as the
// user's words.
//
//   ✓ Filed #352 "Drawer"   [Start session]  edit first…  open on GitHub ↗
//   ✕ Commented "Duplicate of #43" on #41, but did not close it   open on GitHub ↗
//   Declined: closing #41 as a duplicate of #43
//
// `receipt`: {status, ok, text, url, number, repo, created}. Green for a
// write that went as asked, red for one GitHub took in part or may not
// have taken, grey for a decline or a closed proposal. A filed issue's line
// offers a session for it, as the folded write card does (#383): Start
// session (startSession), edit first… (editSession), or go to session
// while one is open for it (`sessionAgent`). Only the newest prompt's line
// (`fresh`) starts one in a click: an older one's issue may be closed or
// done since, so it offers start session…, which shows the issue's card
// first (editSession). A session's proposal the user started
// (`proposal_started`) offers go to session while that session is open.
// Plain text only: the orchestrator and GitHub wrote it.
import QtQuick
import ".."

Item {
    id: line

    property var receipt: null
    property string sessionAgent: ""
    property bool startingSession: false
    // On the conversation's newest prompt.
    property bool fresh: true

    signal startSession(int issue, string repo)
    signal editSession(int issue, string repo)
    signal openSession(string agent)
    signal openUrl(string url)

    readonly property string status: receipt ? receipt.status ?? "" : ""
    readonly property bool quiet: status === "declined" || status === "proposal_closed"
    readonly property bool offersSession: !!receipt && receipt.created === true && (receipt.number ?? 0) > 0

    implicitHeight: Math.max(label.implicitHeight, actions.implicitHeight)
    implicitWidth: label.implicitWidth + (actions.width > 0 ? Theme.spaceM + actions.width : 0)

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

    Text {
        id: label

        objectName: "receiptLine"
        anchors.right: actions.width > 0 ? actions.left : parent.right
        anchors.rightMargin: actions.width > 0 ? Theme.spaceM : 0
        anchors.verticalCenter: parent.verticalCenter
        width: Math.min(implicitWidth, line.width - (actions.width > 0 ? actions.width + Theme.spaceM : 0))
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        text: !line.receipt ? "" : (line.quiet ? "" : line.receipt.ok ? "✓ " : "✕ ") + (line.receipt.text ?? "")
        color: line.quiet ? Theme.text3 : line.receipt && line.receipt.ok ? Theme.ok : Theme.error
        font: Theme.hint
    }

    Row {
        id: actions

        anchors.right: parent.right
        anchors.verticalCenter: parent.verticalCenter
        spacing: Theme.spaceM

        ChatButton {
            objectName: "receiptStart"
            visible: line.offersSession && line.fresh && line.sessionAgent === ""
            label: line.startingSession ? "Starting…" : "Start session"
            primary: true
            tone: Theme.accent
            available: !line.startingSession
            onClicked: {
                if (!line.startingSession)
                    line.startSession(line.receipt.number, line.receipt.repo ?? "");
            }
        }

        Link {
            objectName: "receiptEdit"
            visible: line.offersSession && line.sessionAgent === "" && !line.startingSession
            text: line.fresh ? "edit first…" : "start session…"
            onClicked: line.editSession(line.receipt.number, line.receipt.repo ?? "")
        }

        Link {
            objectName: "receiptGoTo"
            visible: (line.offersSession || line.status === "proposal_started") && line.sessionAgent !== ""
            text: "go to session"
            onClicked: line.openSession(line.sessionAgent)
        }

        Link {
            objectName: "receiptLink"
            visible: !!line.receipt && (line.receipt.url ?? "") !== ""
            text: "open on GitHub ↗"
            onClicked: line.openUrl(line.receipt.url)
        }
    }
}
