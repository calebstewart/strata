// The desktop's issues card (#407), on a project's workspace: its open
// pull requests, each with its check state, above its open issues, from
// GithubFeed. A row opens it in the browser.
//
//   PULL REQUESTS 3                          owner/repo
//   PR #410  Desktop widgets: issues and pull…    ● running
//   #407  Desktop widgets: issues and pull…         PR #410
//
// A part's numbers take the width of its widest one, so its titles line up.
//
// At most `maxHeight` tall: pull requests take up to `maxPulls` rows, the
// issues the rest, each part's last row saying how many more. Everything
// here was written on GitHub: plain text only.
import QtQuick
import ".."
import "../overlay"
import "desktop.js" as Desktop

DesktopCard {
    id: card

    // GithubFeed.
    property var feed: null
    property real maxHeight: 0
    property int maxPulls: 5

    readonly property var pullRows: feed?.pulls?.pulls ?? []
    readonly property var issueRows: feed?.issues?.issues ?? []
    // The pull request part: its rows, or why they could not be read
    // (unless the issue part says it already).
    readonly property bool pullsFailed: !!feed?.pullsError && !feed?.error && !Desktop.githubAbsent(feed.pullsError.reason)
    readonly property bool hasPulls: pullRows.length > 0 || pullsFailed
    // Issues turned off on the repository: no issue part.
    readonly property bool hasIssues: !(feed?.issuesOff ?? false)
    // The list whose heading carries the repository (or the stale note).
    readonly property var firstList: pullRows.length > 0 ? feed.pulls : feed?.issues ?? null

    // The widest number in `rows`, as `prefix` + it.
    function widest(prefix, rows) {
        return prefix + rows.reduce((m, r) => Math.max(m, r.number ?? 0), 0);
    }

    TextMetrics {
        id: pullNumbers

        font: Theme.hint
        text: card.widest("PR #", card.pullRows)
    }

    TextMetrics {
        id: issueNumbers

        font: Theme.hint
        text: card.widest("#", card.issueRows)
    }

    // A part's height with `n` of its rows shown (Box's implicitHeight
    // less the rows left out).
    function partHeight(box, rows, n) {
        return box.implicitHeight - Math.max(0, rows - n) * box.rowHeight;
    }

    readonly property real pullsHeight: hasPulls ? partHeight(pullsBox, pullRows.length, maxPulls) : 0
    readonly property real gapHeight: hasPulls && hasIssues ? Theme.hairline : 0
    readonly property real issuesHeight: hasIssues ? Math.max(0, Math.min(issuesBox.implicitHeight, maxHeight - pullsHeight - gapHeight)) : 0

    padding: 0
    contentHeight: pullsHeight + gapHeight + issuesHeight

    component GithubRow: Item {
        id: line

        required property var modelData
        // `PR #410` or `#407`, the right-hand text and its colour role.
        property string number
        property string detail
        property string role: ""
        // The part's number column, its widest number.
        property real numberWidth: 0

        height: Theme.spaceXl + Theme.spaceXs

        Rectangle {
            x: -Theme.spaceS
            width: parent.width + 2 * Theme.spaceS
            height: parent.height
            radius: Theme.radiusRow
            color: area.containsMouse ? Theme.surfaceHigh : "transparent"
        }

        Text {
            id: num

            objectName: "number"
            anchors.verticalCenter: parent.verticalCenter
            width: line.numberWidth + Theme.spaceS
            textFormat: Text.PlainText
            color: Theme.text3
            font: Theme.hint
            text: line.number
        }

        Text {
            anchors {
                left: num.right
                right: right.visible ? right.left : parent.right
                rightMargin: right.visible ? Theme.spaceS : 0
                verticalCenter: parent.verticalCenter
            }
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: Theme.foreground
            font: Theme.body
            text: line.modelData.title ?? ""
        }

        Row {
            id: right

            objectName: "detail"
            visible: line.detail !== ""
            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            spacing: Theme.spaceXs + Theme.spaceXs / 2

            Rectangle {
                visible: line.role !== ""
                anchors.verticalCenter: parent.verticalCenter
                width: Theme.dotSize
                height: Theme.dotSize
                radius: Theme.dotSize / 2
                color: line.role !== "" ? Theme[line.role] : "transparent"
            }

            Text {
                textFormat: Text.PlainText
                color: line.role !== "" ? Theme[line.role] : Theme.text3
                font: Theme.hint
                text: line.detail
            }
        }

        MouseArea {
            id: area

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: Qt.openUrlExternally(line.modelData.url)
        }
    }

    Box {
        id: pullsBox

        visible: card.hasPulls
        width: parent.width
        height: card.pullsHeight
        color: "transparent"
        title: card.feed?.pulls ? "Pull requests " + card.feed.pulls.total : "Pull requests"
        emptyText: card.pullsFailed ? Desktop.githubError(card.feed.pullsError, ms => Qt.formatTime(new Date(ms), Theme.clockFormat)) : ""
        rows: card.pullRows

        delegate: GithubRow {
            width: pullsBox.listWidth
            numberWidth: pullNumbers.advanceWidth
            number: "PR #" + modelData.number
            detail: Desktop.checkWord(modelData.checks)
            role: Desktop.checkRole(modelData.checks)
        }
    }

    Rectangle {
        visible: card.hasPulls && card.hasIssues
        y: card.pullsHeight
        x: Theme.spaceM
        width: parent.width - 2 * Theme.spaceM
        height: Theme.hairline
        color: Theme.subtle
    }

    Box {
        id: issuesBox

        visible: card.hasIssues
        y: card.pullsHeight + card.gapHeight
        width: parent.width
        height: card.issuesHeight
        color: "transparent"
        title: card.feed?.issues ? "Issues " + card.feed.issues.total : "Issues"
        emptyText: card.feed?.error ? Desktop.githubError(card.feed.error, ms => Qt.formatTime(new Date(ms), Theme.clockFormat)) : "No open issues"
        rows: card.issueRows

        delegate: GithubRow {
            width: issuesBox.listWidth
            numberWidth: issueNumbers.advanceWidth
            number: "#" + modelData.number
            detail: (modelData.pulls ?? []).length > 0 ? "PR #" + modelData.pulls[0].number : ""
        }
    }

    // The repository, or how old the list is, on the first heading's line.
    Text {
        anchors.right: parent.right
        anchors.rightMargin: Theme.spaceM
        y: Theme.spaceM
        textFormat: Text.PlainText
        color: Theme.text3
        font: Theme.hint
        text: Desktop.freshness(card.firstList, card.feed?.now ?? Date.now())
    }
}
