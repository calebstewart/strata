// What the agent host's chip (HostChip) stands for, hung under it: the
// full notice, the builds, and once restarting it did not help, the command
// whose log says why, with Copy.
//
// `show` opens it as a card: a click outside it closes it, as does Esc when
// it has the keyboard (`keyboard`: the agent window gives it the keyboard
// and takes it back through `closed`; the inbox keeps the keyboard itself
// and closes it from its own Esc). `peek` shows just the notice, as a
// tooltip, while the pointer is on a chip whose label is hidden.
//
// It closes by itself once the host is up to date.
import QtQuick
import ".."

Item {
    id: pop

    // The journal of the host's service: what NOTICE_GAVE_UP points to
    // (crates/strata-core/src/agents/upgrade.rs).
    readonly property string command: "journalctl --user -u strata-sidecar"

    readonly property var host: StrataState.parts.agentHost ?? null
    readonly property bool stale: !!host && host.stale === true
    readonly property bool gaveUp: stale && host.gaveUp === true

    property bool open: false
    property bool peeking: false
    // It takes the keyboard while open (Esc closes it).
    property bool keyboard: true
    // The chip's bottom right corner, in this item's coordinates.
    property point at: Qt.point(0, 0)

    signal closed

    function place(chip) {
        at = chip.mapToItem(pop, chip.width, chip.height);
    }

    function show(chip) {
        place(chip);
        peeking = false;
        open = true;
        if (keyboard)
            card.forceActiveFocus();
    }

    function toggle(chip) {
        if (open)
            close();
        else
            show(chip);
    }

    function peek(chip, on) {
        if (on)
            place(chip);
        peeking = on;
    }

    function close() {
        if (!open)
            return;
        open = false;
        closed();
    }

    // "/nix/store/<hash>-strata-sidecar-0.1.0" as "strata-sidecar-0.1.0
    // (1a2b3c4)": two builds of one version still read apart.
    function buildName(path) {
        if (!path)
            return "none reported";
        const base = path.split("/").pop();
        const m = /^([0-9a-z]{32})-(.+)$/.exec(base);
        return m ? m[2] + " (" + m[1].slice(0, 7) + ")" : base;
    }

    onStaleChanged: {
        if (!stale) {
            peeking = false;
            close();
        }
    }

    visible: open || peeking
    anchors.fill: parent
    z: 10

    MouseArea {
        anchors.fill: parent
        enabled: pop.open
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onPressed: pop.close()
    }

    // The tooltip.
    Rectangle {
        visible: pop.peeking && !pop.open
        x: Math.max(Theme.spaceS, Math.min(pop.at.x - width, pop.width - width - Theme.spaceS))
        y: pop.at.y + Theme.spaceXs
        width: tip.implicitWidth + 2 * Theme.spaceS
        height: tip.implicitHeight + Theme.spaceXs
        radius: Theme.radiusChip
        color: Theme.surfaceHigh
        border.width: Theme.hairline
        border.color: Theme.muted

        Text {
            id: tip

            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: pop.host?.notice ?? ""
            color: Theme.foreground
            font: Theme.label
        }
    }

    Rectangle {
        id: card

        visible: pop.open
        x: Math.max(Theme.spaceS, Math.min(pop.at.x - width, pop.width - width - Theme.spaceS))
        y: pop.at.y + Theme.spaceXs
        width: Math.min(Theme.paletteWidth * 0.52, pop.width - 2 * Theme.spaceS)
        height: body.implicitHeight + 2 * Theme.spaceM
        radius: Theme.radiusCard
        color: Theme.surface
        border.width: Theme.hairline
        border.color: Theme.muted

        Keys.onPressed: event => {
            if (event.key === Qt.Key_Escape) {
                pop.close();
                event.accepted = true;
            }
        }

        // Clicks on the card do not reach the outside area.
        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.RightButton
        }

        Column {
            id: body

            x: Theme.spaceM
            y: Theme.spaceM
            width: parent.width - 2 * Theme.spaceM
            spacing: Theme.spaceS

            Row {
                spacing: Theme.spaceS

                Item {
                    anchors.verticalCenter: parent.verticalCenter
                    width: spin.implicitWidth
                    height: spin.implicitHeight

                    Spinner {
                        id: spin

                        anchors.centerIn: parent
                        visible: !pop.gaveUp
                        running: pop.open && !pop.gaveUp
                        color: Theme.text3
                    }

                    Rectangle {
                        visible: pop.gaveUp
                        anchors.centerIn: parent
                        width: Theme.dotSize
                        height: Theme.dotSize
                        radius: Theme.radiusPill
                        color: Theme.error
                    }
                }

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "Agent host is out of date"
                    color: Theme.foreground
                    font: Theme.withFont(Theme.label, {
                        weight: Font.DemiBold
                    })
                }
            }

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: pop.gaveUp ? "Restarting it did not update it, so it still runs an older build than strata, and strata will not restart it again. Its log says why:" : "It runs an older build than strata. It restarts by itself once no agent is busy, and the agents carry on where they were."
                color: Theme.text2
                font: Theme.label
            }

            Rectangle {
                visible: pop.gaveUp
                width: parent.width
                height: cmd.implicitHeight + 2 * Theme.spaceXs + Theme.spaceXs
                radius: Theme.radiusRow
                color: Theme.background
                border.width: Theme.hairline
                border.color: Theme.surfaceHigh

                Text {
                    id: cmd

                    anchors.left: parent.left
                    anchors.leftMargin: Theme.spaceS
                    anchors.right: copy.left
                    anchors.rightMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: pop.command
                    color: Theme.foreground
                    font: Theme.hint
                }

                CopyButton {
                    id: copy

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceXs
                    anchors.verticalCenter: parent.verticalCenter
                    payload: pop.command
                }
            }

            Column {
                width: parent.width

                Text {
                    width: parent.width
                    elide: Text.ElideMiddle
                    textFormat: Text.PlainText
                    text: "runs   " + pop.buildName(pop.host?.build)
                    color: Theme.text3
                    font: Theme.hint
                }

                Text {
                    width: parent.width
                    elide: Text.ElideMiddle
                    textFormat: Text.PlainText
                    text: "wants  " + pop.buildName(pop.host?.expected)
                    color: Theme.text3
                    font: Theme.hint
                }
            }
        }
    }
}
