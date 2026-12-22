// A session tab's menu (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/agent-window-refined-menus.png):
// Stop, Close, Rename…, Open design… and Delete…, each saying what it does.
// The ⋯ on the selected tab opens it, and so does a right-click on any tab.
// On the project tab (an intake conversation, #149) it has Close
// conversation and Park instead: the tab itself cannot be closed.
//
// It covers the window: a click outside it closes it, as does Esc. ↑ ↓ (or
// j k) move, Enter picks. It takes the keyboard while open and gives it
// back through `closed`, so the reply box has it again.
import QtQuick
import ".."

Item {
    id: menu

    // The session it is for (an agents part entry); null while closed.
    property var agent: null
    // Where it hangs from, in this item's coordinates (under its tab).
    property point at: Qt.point(0, 0)
    property int current: 0

    readonly property bool open: agent !== null
    readonly property bool hosted: !!agent && agent.hosted === true
    readonly property bool intake: !!agent && agent.intake === true
    // The intake conversation has been talked to (Close and Park have
    // something to end).
    property bool started: false
    readonly property var items: intake ? intakeItems : sessionItems
    readonly property var intakeItems: [
        {
            action: "intakeClose",
            label: "Close conversation",
            keys: "",
            about: "End it and start a blank one. Its transcript is kept, but nothing from it is carried into the next.",
            enabled: started
        },
        {
            action: "park",
            label: "Park",
            keys: "",
            about: "Put it aside as a parked idea, with a draft brief, to resume later. The tab starts a blank one.",
            enabled: started
        }
    ]
    readonly property var sessionItems: [
        {
            action: "stop",
            label: "Stop",
            keys: "Ctrl+.",
            about: "End the turn and the Claude Code process. The tab stays; the next prompt resumes it.",
            enabled: hosted
        },
        {
            action: "close",
            label: "Close",
            keys: "Ctrl+W",
            about: hosted ? "Stop it and remove the tab. The worktree and branch stay (strata agent worktrees)." : "Remove the tab. The terminal session goes on; the worktree and branch stay.",
            enabled: true
        },
        {
            action: "rename",
            label: "Rename…",
            keys: "F2",
            about: "Renames the session in strata and in Claude Code; the branch keeps its slug.",
            enabled: hosted
        },
        {
            action: "design",
            label: "Open design…",
            keys: "",
            about: "Show one of its designs again, or an .html file from its worktree, in a design window, to pin notes on that go with your next prompt.",
            enabled: hosted && !!agent.worktree
        },
        {
            action: "delete",
            label: "Delete…",
            keys: "",
            about: "Stop it and remove its worktree and branch, after a confirm that names what is lost (uncommitted files, unmerged commits).",
            enabled: hosted && !!agent.worktree,
            danger: true
        }
    ]

    // An item was picked: its `action`, for `agent`.
    signal picked(string action, var agent)
    // It closed; the keyboard can go back.
    signal closed

    function show(a, point) {
        at = point;
        agent = a;
        current = Math.max(0, items.findIndex(i => i.enabled));
        card.forceActiveFocus();
    }

    function close() {
        if (!open)
            return;
        agent = null;
        closed();
    }

    function pick(i) {
        const item = items[i];
        if (!item || !item.enabled)
            return;
        const a = agent;
        close();
        picked(item.action, a);
    }

    function move(delta) {
        for (let n = 1; n <= items.length; n++) {
            const i = (current + delta * n + items.length * n) % items.length;
            if (items[i].enabled) {
                current = i;
                return;
            }
        }
    }

    visible: open
    anchors.fill: parent
    z: 10

    // Outside the menu: closes it, and the click goes no further.
    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onPressed: menu.close()
    }

    Rectangle {
        id: card

        x: Math.max(Theme.spaceS, Math.min(menu.at.x, menu.width - width - Theme.spaceS))
        y: menu.at.y
        width: Math.min(Theme.paletteWidth * 0.5, menu.width - 2 * Theme.spaceS)
        height: list.implicitHeight + 2 * Theme.spaceXs
        radius: Theme.radiusCard
        color: Theme.surface
        border.width: Theme.hairline
        border.color: Theme.surfaceHigh

        Keys.onPressed: event => {
            if (event.key === Qt.Key_Escape)
                menu.close();
            else if (event.key === Qt.Key_Up || event.key === Qt.Key_K)
                menu.move(-1);
            else if (event.key === Qt.Key_Down || event.key === Qt.Key_J)
                menu.move(1);
            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space)
                menu.pick(menu.current);
            else
                return;
            event.accepted = true;
        }

        // Clicks on the card do not reach the outside area.
        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.RightButton
        }

        Column {
            id: list

            x: Theme.spaceXs
            y: Theme.spaceXs
            width: parent.width - 2 * Theme.spaceXs

            Repeater {
                model: menu.items

                Item {
                    id: row

                    required property var modelData
                    required property int index

                    width: list.width
                    height: entry.height + (modelData.danger ? sep.height + Theme.spaceXs : 0)

                    Rectangle {
                        id: sep

                        visible: row.modelData.danger === true
                        x: Theme.spaceS
                        width: parent.width - 2 * Theme.spaceS
                        height: Theme.hairline
                        color: Theme.surfaceHigh
                    }

                    Rectangle {
                        id: entry

                        y: row.modelData.danger ? sep.height + Theme.spaceXs : 0
                        width: parent.width
                        height: words.implicitHeight + 2 * Theme.spaceS
                        radius: Theme.radiusRow
                        color: menu.current === row.index && row.modelData.enabled ? Theme.surfaceHigh : "transparent"
                        opacity: row.modelData.enabled ? 1 : 0.45

                        Column {
                            id: words

                            x: Theme.spaceM
                            y: Theme.spaceS
                            width: parent.width - 2 * Theme.spaceM
                            spacing: Theme.spaceXs

                            Item {
                                width: parent.width
                                height: label.implicitHeight

                                Text {
                                    id: label

                                    textFormat: Text.PlainText
                                    text: row.modelData.label
                                    color: row.modelData.danger ? Theme.error : Theme.foreground
                                    font: Theme.body
                                }

                                Text {
                                    anchors.right: parent.right
                                    anchors.verticalCenter: parent.verticalCenter
                                    textFormat: Text.PlainText
                                    text: row.modelData.keys
                                    color: Theme.text3
                                    font: Theme.hint
                                }
                            }

                            Text {
                                width: parent.width
                                wrapMode: Text.Wrap
                                textFormat: Text.PlainText
                                text: row.modelData.about
                                color: Theme.text2
                                font: Theme.label
                            }
                        }

                        MouseArea {
                            anchors.fill: parent
                            hoverEnabled: true
                            enabled: row.modelData.enabled
                            onEntered: menu.current = row.index
                            onClicked: menu.pick(row.index)
                        }
                    }
                }
            }
        }
    }
}
