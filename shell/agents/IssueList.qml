// The project tab's open GitHub issues, under the snapshot's two columns
// (docs/protocol.md, "Open issues"): the repository `origin` points to.
//
//   OPEN ISSUES 24  owner/repo                         updated ▾ · 3m ago ↻
//   [all 24] [● agents 10] [● overlay 6] [● palette 3] [+3]
//   #261  Overlay: agenda under the clock          [Start] [Open ↗]   (hovered)
//         ● area: overlay  ● size: L  ● priority: low
//   #260  Agents: approve requests from a phone           💬 4  +1 3  2h
//         ● area: agents  ● question
//   TAKEN 2
//   #257  Projects: default model per project      ● done · review    2h
//   #246  Diff review: push and open a pull request  PR #263 open ↗  1d
//
// A row's click asks for its card (`openCard`); Start on hover starts it at
// once (`quickStart`); Open ↗ opens the issue on GitHub (`openUrl`). A
// taken row has no Start: its click goes to what took it, the session's
// tab or the pull request. Labels on nearly every listed issue are left
// out, as noise. The window fetches (`refresh`, `sortClicked`,
// `labelPicked`); this only draws what it was given.
//
// Everything here was written on GitHub: plain text only.
import QtQuick
import ".."

Item {
    id: root

    // `project.issues`' answer, or null before the first one.
    property var list: null
    // The last fetch's error: {reason, message, until?}, or null.
    property var error: null
    property bool loading: false
    // The order (`updated`, `newest`, ...) and the label filter ("": all).
    property string sort: "updated"
    property string label: ""
    // Labels for the chips: [{name, color, count}], from the unfiltered
    // list, and how many issues that list had.
    property var chipLabels: []
    property int chipTotal: 0
    // The issue whose card is being fetched, and the one whose card shows.
    property int loadingIssue: 0
    property int selectedIssue: 0
    // The agents part, for a taken session's live state.
    property var agents: []
    // When the list was asked for; `time` moves on from it while the list
    // shows (`ticked`), so ages and a rate limit's end keep up.
    property real now: Date.now()
    property real ticked: 0
    readonly property real time: Math.max(now, ticked)

    signal refresh
    signal sortClicked(Item chip)
    signal labelPicked(string label)
    signal moreLabelsClicked(Item chip, var labels)
    signal openCard(int issue)
    signal quickStart(int issue)
    signal openUrl(string url)
    signal openSession(string agent)

    readonly property var issues: list ? list.issues ?? [] : []
    readonly property var free: issues.filter(i => !i.taken)
    readonly property var taken: issues.filter(i => !!i.taken)
    // Labels on more than 80% of the listed issues (with 5 or more): noise.
    readonly property var ubiquitous: {
        const out = {};
        const n = issues.length;
        if (n < 5)
            return out;
        const counts = {};
        for (const i of issues)
            for (const l of i.labels ?? [])
                counts[l.name] = (counts[l.name] ?? 0) + 1;
        for (const name in counts)
            if (counts[name] / n > 0.8)
                out[name] = true;
        return out;
    }
    // The chips: the most used labels, less the ubiquitous ones, without
    // their prefix when they all share one (`area: agents` as `agents`).
    // Only labels strata-core can filter by (at most 50 characters, no
    // quotes, backslashes or control characters): a chip that always fails
    // is no chip.
    readonly property var chips: chipLabels.filter(l => !(chipTotal >= 5 && l.count / chipTotal > 0.8) && filterable(l.name))
    readonly property string chipPrefix: {
        if (chips.length < 2)
            return "";
        const prefix = l => {
            const at = l.name.indexOf(":");
            return at > 0 ? l.name.slice(0, at + 1) : "";
        };
        const first = prefix(chips[0]);
        return first !== "" && chips.every(l => prefix(l) === first) ? first : "";
    }
    readonly property int maxChips: 5

    implicitHeight: body.implicitHeight

    // The row of issue `n`, or null.
    function rowOf(n) {
        const find = item => {
            for (const child of item.children) {
                if (child.objectName === "issueRow" && child.issue && child.issue.number === n)
                    return child;
                const found = find(child);
                if (found)
                    return found;
            }
            return null;
        };
        return find(body);
    }

    function filterable(name) {
        return name.length > 0 && name.length <= 50 && !/["\\\u0000-\u001f\u007f]/.test(name);
    }

    function chipName(name) {
        return chipPrefix !== "" && name.startsWith(chipPrefix) ? name.slice(chipPrefix.length).trim() : name;
    }

    // 3m, 5h, 9d.
    function age(ms) {
        if (typeof ms !== "number")
            return "";
        const s = Math.max(0, (time - ms) / 1000);
        if (s < 3600)
            return Math.max(1, Math.round(s / 60)) + "m";
        if (s < 86400)
            return Math.round(s / 3600) + "h";
        return Math.round(s / 86400) + "d";
    }

    function clock(ms) {
        return Qt.formatTime(new Date(ms), Theme.clockFormat);
    }

    function labelColor(l) {
        return /^[0-9a-f]{6}$/.test(l.color ?? "") ? "#" + l.color : Theme.text3;
    }

    function live(agentId) {
        return agents.find(a => a.id === agentId) ?? null;
    }

    // As IntakeSnapshot words a session's state.
    function stateWord(state, review) {
        return ({
                running: "working",
                needs_permission: "needs you",
                waiting_input: "needs you",
                done: review ? "done · review" : "done",
                failed: "failed",
                idle: "idle"
            })[state] ?? (state ?? "");
    }

    function stateColor(state) {
        return ({
                running: Theme.accent,
                needs_permission: Theme.attention,
                waiting_input: Theme.attention,
                done: Theme.ok,
                failed: Theme.error
            })[state] ?? Theme.text3;
    }

    // The header's freshness: when it was read, or why it is the old list.
    readonly property string freshness: {
        if (!list)
            return "";
        const stale = list.stale;
        if (stale && stale.reason === "rate_limited")
            return typeof stale.until === "number" ? "rate limited until " + clock(stale.until) : "rate limited";
        if (stale && stale.reason === "unreachable")
            return "offline · from " + age(list.fetchedAt) + " ago";
        if (stale)
            return "from " + age(list.fetchedAt) + " ago";
        return age(list.fetchedAt) + " ago";
    }
    readonly property bool canRefresh: !loading && !(list && list.stale && list.stale.reason === "rate_limited" && typeof list.stale.until === "number" && list.stale.until > time)

    // Why there is no list, in a line.
    readonly property string errorText: {
        if (!error)
            return "";
        switch (error.reason) {
        case "no_origin":
        case "not_github":
            return "This project's origin isn't on github.com, so there are no issues to list.";
        case "no_token":
            return "Sign in with gh auth login, or set GITHUB_TOKEN, to list this repository's issues.";
        case "refused":
            return "GitHub refused strata's token. It may have expired: sign in again with gh auth login.";
        case "no_access":
            return "GitHub doesn't show this repository's issues to this account (private, or issues are turned off).";
        case "rate_limited":
            return "GitHub's rate limit is used up" + (typeof error.until === "number" ? " until " + clock(error.until) : "") + ".";
        case "unreachable":
            return "Can't reach GitHub.";
        case "old_core":
            return "Open issues need a newer strata-core.";
        default:
            return error.message ?? "GitHub could not be read.";
        }
    }
    // A rate limit can be tried again once it has reset (or if GitHub did
    // not say when).
    readonly property bool retryable: !!error && (["no_token", "refused", "unreachable", "other", undefined].indexOf(error.reason) >= 0 || (error.reason === "rate_limited" && !(typeof error.until === "number" && error.until > time)))

    Timer {
        interval: 30000
        repeat: true
        running: root.visible && (!!root.list || !!root.error)
        onTriggered: root.ticked = Date.now()
    }

    Column {
        id: body

        width: parent.width
        leftPadding: Theme.spaceL + Theme.spaceXs
        rightPadding: Theme.spaceL + Theme.spaceXs
        spacing: Theme.spaceS

        readonly property real inner: width - leftPadding - rightPadding

        // ---- The header ----
        Item {
            width: body.inner
            height: Math.max(heading.implicitHeight, sortLink.implicitHeight)

            Row {
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceM

                Text {
                    id: heading

                    textFormat: Text.PlainText
                    text: "Open issues" + (root.list ? "  " + root.list.total : "")
                    color: Theme.text3
                    font: Theme.eyebrow
                }

                Text {
                    visible: !!root.list
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: root.list ? root.list.repo : ""
                    color: Theme.text3
                    font: Theme.hint
                }
            }

            Row {
                visible: !!root.list
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceS

                Text {
                    id: sortLink

                    objectName: "issueSort"
                    textFormat: Text.PlainText
                    text: root.sort + " ▾"
                    color: sortArea.containsMouse ? Theme.foreground : Theme.text3
                    font: Theme.hint

                    MouseArea {
                        id: sortArea

                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.sortClicked(sortLink)
                    }
                }

                Text {
                    textFormat: Text.PlainText
                    text: "·"
                    color: Theme.text3
                    font: Theme.hint
                }

                Text {
                    objectName: "issueFreshness"
                    textFormat: Text.PlainText
                    text: root.loading ? "reading…" : root.freshness
                    color: root.list && root.list.stale ? Theme.warn : Theme.text3
                    font: Theme.hint
                }

                Text {
                    objectName: "issueRefresh"
                    visible: root.canRefresh
                    textFormat: Text.PlainText
                    text: "↻"
                    color: refreshArea.containsMouse ? Theme.foreground : Theme.text3
                    font: Theme.hint

                    MouseArea {
                        id: refreshArea

                        anchors.fill: parent
                        anchors.margins: -Theme.spaceXs
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.refresh()
                    }
                }
            }
        }

        // ---- The label chips ----
        Flow {
            visible: !!root.list && root.chips.length > 0
            width: body.inner
            spacing: Theme.spaceXs + 2

            Chip {
                text: "all"
                count: root.label === "" && root.list ? root.list.total : -1
                on: root.label === ""
                onClicked: root.labelPicked("")
            }

            Repeater {
                model: root.chips.slice(0, root.maxChips)

                Chip {
                    required property var modelData

                    objectName: "labelChip"
                    text: root.chipName(modelData.name)
                    dot: root.labelColor(modelData)
                    count: modelData.count
                    on: root.label === modelData.name
                    onClicked: root.labelPicked(modelData.name)
                }
            }

            // The selected label when it is not among the chips shown.
            Chip {
                readonly property bool shown: root.label !== "" && !root.chips.slice(0, root.maxChips).some(l => l.name === root.label)

                visible: shown
                text: root.chipName(root.label)
                count: -1
                on: true
                onClicked: root.labelPicked("")
            }

            Chip {
                id: moreChip

                visible: root.chips.length > root.maxChips
                text: "+" + (root.chips.length - root.maxChips)
                count: -1
                onClicked: root.moreLabelsClicked(moreChip, root.chips.slice(root.maxChips))
            }
        }

        // ---- No list: loading, or why ----
        Column {
            visible: !root.list && root.loading
            width: body.inner
            spacing: Theme.spaceS
            topPadding: Theme.spaceXs

            Repeater {
                model: [0.62, 0.48, 0.55]

                Rectangle {
                    required property real modelData

                    width: body.inner * modelData
                    height: Theme.spaceM
                    radius: Theme.radiusChip
                    color: Qt.alpha(Theme.surfaceHigh, 0.6)
                }
            }
        }

        Row {
            visible: !root.list && !root.loading && root.errorText !== ""
            width: body.inner
            spacing: Theme.spaceS

            Text {
                objectName: "issueError"
                width: Math.min(implicitWidth, parent.width - (retry.visible ? retry.width + parent.spacing : 0))
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.errorText
                color: Theme.text3
                font: Theme.label
            }

            Text {
                id: retry

                visible: root.retryable
                textFormat: Text.PlainText
                text: "Try again"
                color: retryArea.containsMouse ? Theme.foreground : Theme.text2
                font: Theme.label

                MouseArea {
                    id: retryArea

                    anchors.fill: parent
                    hoverEnabled: true
                    cursorShape: Qt.PointingHandCursor
                    onClicked: root.refresh()
                }
            }
        }

        Text {
            visible: !!root.list && root.issues.length === 0
            width: body.inner
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            text: root.label === "" ? "No open issues." : "None labelled " + root.chipName(root.label) + "."
            color: Theme.text3
            font: Theme.label
        }

        // ---- The issues ----
        Column {
            width: body.inner
            spacing: Theme.spaceXs

            Repeater {
                model: root.free

                IssueRow {}
            }
        }

        Column {
            visible: root.taken.length > 0
            width: body.inner
            spacing: Theme.spaceXs
            topPadding: Theme.spaceS

            Text {
                textFormat: Text.PlainText
                text: "Taken  " + root.taken.length
                color: Theme.text3
                font: Theme.eyebrow
                bottomPadding: Theme.spaceXs
            }

            Repeater {
                model: root.taken

                IssueRow {}
            }
        }

        Text {
            id: moreLink

            readonly property int more: root.list ? root.list.total - root.issues.length : 0

            visible: more > 0
            textFormat: Text.PlainText
            text: "and " + more + " more on GitHub ↗"
            color: moreArea.containsMouse ? Theme.foreground : Theme.text3
            font: Theme.hint

            MouseArea {
                id: moreArea

                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: root.openUrl("https://github.com/" + root.list.repo + "/issues")
            }
        }
    }

    // The widest number, so titles line up.
    TextMetrics {
        id: numberMetrics

        font: Theme.hint
        text: "#" + root.issues.reduce((m, i) => Math.max(m, i.number), 0)
    }

    // A button's height, so a row does not jump when its buttons show.
    ChatButton {
        id: buttonProbe

        visible: false
        label: "Start"
    }

    // A label filter chip.
    component Chip: Rectangle {
        id: chip

        property string text
        property color dot: "transparent"
        property int count: -1
        property bool on: false
        signal clicked

        implicitWidth: chipRow.implicitWidth + 2 * Theme.spaceS
        implicitHeight: chipRow.implicitHeight + Theme.spaceXs
        radius: Theme.radiusChip
        color: on ? Qt.alpha(Theme.accent, 0.12) : chipArea.containsMouse ? Qt.alpha(Theme.surfaceHigh, 0.5) : "transparent"
        border.width: Theme.hairline
        border.color: on ? Theme.accent : Theme.surfaceHigh

        Row {
            id: chipRow

            anchors.centerIn: parent
            spacing: Theme.spaceXs + 1

            Rectangle {
                visible: chip.dot.a > 0
                anchors.verticalCenter: parent.verticalCenter
                width: Theme.dotSize * 0.75
                height: width
                radius: Theme.radiusPill
                color: chip.dot
            }

            Text {
                textFormat: Text.PlainText
                text: chip.text
                color: chip.on ? Theme.foreground : Theme.text2
                font: Theme.withFont(Theme.hint, { family: Theme.sans })
            }

            Text {
                visible: chip.count >= 0
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                text: String(chip.count)
                color: Theme.text3
                font: Theme.hint
            }
        }

        MouseArea {
            id: chipArea

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: chip.clicked()
        }
    }

    // One issue: number and title, then its labels; counts and age on the
    // right, or Start and Open ↗ while hovered.
    component IssueRow: Item {
        id: row

        required property var modelData
        readonly property var issue: modelData
        readonly property var takenBy: issue.taken ?? null
        readonly property var agent: takenBy && takenBy.kind === "session" ? root.live(takenBy.agent) : null
        readonly property string agentState: agent ? agent.state : takenBy ? takenBy.state ?? "" : ""
        readonly property bool hovered: hover.hovered
        readonly property bool selected: root.selectedIssue === issue.number
        readonly property var labels: (issue.labels ?? []).filter(l => !root.ubiquitous[l.name])

        objectName: "issueRow"
        width: parent ? parent.width : 0
        height: rowBody.implicitHeight + 2 * Theme.spaceXs
        opacity: takenBy ? 0.55 : 1

        Rectangle {
            anchors.fill: parent
            anchors.leftMargin: -Theme.spaceS
            anchors.rightMargin: -Theme.spaceS
            radius: Theme.radiusRow
            color: row.hovered || row.selected ? Qt.alpha(Theme.surfaceHigh, 0.5) : "transparent"

            Rectangle {
                visible: row.selected
                width: 2 * Theme.hairline
                height: parent.height - 2 * Theme.spaceS
                anchors.verticalCenter: parent.verticalCenter
                color: Theme.accent
            }
        }

        HoverHandler {
            id: hover
        }

        // The row's click: its card, or what took it.
        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: {
                if (!row.takenBy)
                    root.openCard(row.issue.number);
                else if (row.takenBy.kind === "session")
                    root.openSession(row.takenBy.agent);
                else
                    root.openUrl(row.takenBy.url);
            }
        }

        Column {
            id: rowBody

            y: Theme.spaceXs
            width: parent.width
            spacing: Theme.spaceXs / 2

            Item {
                width: parent.width
                height: Math.max(rowTitle.implicitHeight, buttonProbe.implicitHeight)

                Item {
                    id: numberSlot

                    anchors.verticalCenter: parent.verticalCenter
                    width: numberMetrics.advanceWidth
                    height: rowNumber.implicitHeight

                    Text {
                        id: rowNumber

                        visible: root.loadingIssue !== row.issue.number
                        textFormat: Text.PlainText
                        text: "#" + row.issue.number
                        color: Theme.text3
                        font: Theme.hint
                    }

                    Spinner {
                        visible: root.loadingIssue === row.issue.number
                        anchors.verticalCenter: parent.verticalCenter
                        running: visible
                        color: Theme.accent
                    }
                }

                Text {
                    id: rowTitle

                    objectName: "issueTitle"
                    x: numberSlot.width + Theme.spaceM
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - x - rightSide.width - Theme.spaceM
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: row.issue.title
                    color: Theme.foreground
                    font: Theme.body
                }

                // The line's full height, so a press on a button that has
                // just shown is inside it before the Row lays out again.
                Row {
                    id: rightSide

                    anchors.right: parent.right
                    height: parent.height
                    spacing: Theme.spaceM

                    // What took it.
                    Row {
                        visible: !!row.takenBy
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.spaceXs + 2

                        Item {
                            visible: !!row.agent || (row.takenBy && row.takenBy.kind === "session")
                            anchors.verticalCenter: parent.verticalCenter
                            width: takenSpin.implicitWidth
                            height: takenSpin.implicitHeight

                            Spinner {
                                id: takenSpin

                                anchors.centerIn: parent
                                visible: row.agentState === "running"
                                running: visible
                                color: root.stateColor(row.agentState)
                            }

                            Rectangle {
                                visible: row.agentState !== "running"
                                anchors.centerIn: parent
                                width: Theme.dotSize
                                height: Theme.dotSize
                                radius: Theme.radiusPill
                                color: root.stateColor(row.agentState)
                            }
                        }

                        Text {
                            objectName: "takenBy"
                            textFormat: Text.PlainText
                            text: !row.takenBy ? "" : row.takenBy.kind === "session" ? "in flight · " + root.stateWord(row.agentState, !!row.agent && row.agent.awaitingReview === true) : "PR #" + row.takenBy.number + " open ↗"
                            color: Theme.text2
                            font: Theme.hint
                        }
                    }

                    // Counts and age, while not hovered.
                    Row {
                        visible: !row.hovered
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.spaceM

                        Text {
                            visible: !row.takenBy && row.issue.comments > 0
                            textFormat: Text.PlainText
                            text: "💬 " + row.issue.comments
                            color: Theme.text3
                            font: Theme.hint
                        }

                        Text {
                            visible: !row.takenBy && row.issue.plusOne > 0
                            textFormat: Text.PlainText
                            text: "+1 " + row.issue.plusOne
                            color: Theme.text3
                            font: Theme.hint
                        }

                        Text {
                            textFormat: Text.PlainText
                            text: root.age(row.issue.updatedAt)
                            color: Theme.text3
                            font: Theme.hint
                        }
                    }

                    Row {
                        visible: row.hovered
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.spaceS

                        ChatButton {
                            objectName: "issueStart"
                            visible: !row.takenBy
                            label: "Start"
                            primary: true
                            tone: Theme.accent
                            available: root.loadingIssue === 0
                            onClicked: root.quickStart(row.issue.number)
                        }

                        ChatButton {
                            objectName: "issueOpen"
                            label: "Open ↗"
                            onClicked: root.openUrl(row.issue.url)
                        }
                    }
                }
            }

            // The labels, on a quiet second line.
            Row {
                visible: !row.takenBy && row.labels.length > 0
                x: rowTitle.x
                width: parent.width - x
                spacing: Theme.spaceM
                clip: true

                Repeater {
                    model: row.labels.slice(0, 3)

                    Row {
                        required property var modelData

                        spacing: Theme.spaceXs

                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: Theme.dotSize * 0.75
                            height: width
                            radius: Theme.radiusPill
                            color: root.labelColor(modelData)
                        }

                        Text {
                            textFormat: Text.PlainText
                            text: modelData.name
                            color: Theme.text2
                            font: Theme.withFont(Theme.hint, { family: Theme.sans })
                        }
                    }
                }

                Text {
                    visible: row.labels.length > 3
                    textFormat: Text.PlainText
                    text: "+" + (row.labels.length - 3)
                    color: Theme.text3
                    font: Theme.hint
                }
            }
        }
    }
}
