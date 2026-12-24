// One open design's window: a header (where the design is, its revision
// and what changed in it, Changes, Annotate | Explore, reload, the remote
// policy), the page (DesignView), and a footer with the note count, the
// notes the page has no place for now (each opens its card), and how to
// pin one.
//
// Revisions (#132). The header's second line is the path, `rev N` and the
// revision's summary (from the page's marker: plain text). A click on the
// rev lists the revisions it was opened at, newest first. Changes, shown
// only when the page marks blocks with the current revision, outlines
// them; off by default, and again after the window is made.
//
// A normal window, tiled. It maps titled `strata-design:<agent>`, which is
// how strata-core finds it and moves it, once and without focus, to the
// agent's project's workspace; Hyprland's rule for the app id
// `strata-design` keeps it from taking focus when it maps (nix/hm/design.nix).
// The title never changes, so the readable name is in the header instead.
//
// Closing the window closes the design (`agent.design.close`), dropping its
// unsent notes. Nothing here moves focus: only the user's clicks and keys.
import Quickshell
import QtQuick

FloatingWindow {
    id: win

    // The agent's id (a key of the `designs` part).
    required property var modelData
    readonly property string agentId: modelData
    readonly property var design: StrataState.parts.designs?.[agentId] ?? null
    readonly property var project: design ? StrataState.projects.find(p => p.id === design.project) ?? null : null
    readonly property int noteCount: design?.notes?.length ?? 0
    readonly property int answerCount: (design?.notes ?? []).filter(n => n.kind === "answer").length

    // Annotate (clicks pin notes, #129) or Explore (clicks go to the page).
    property bool exploring: false
    // The blocks changed in this revision are outlined (#132).
    property bool showChanges: false
    // The revision history is open.
    property bool historyOpen: false

    // "3 min ago" for a Unix ms time.
    function ago(ms) {
        const s = Math.max(0, Math.round((Date.now() - ms) / 1000));
        if (s < 60)
            return "just now";
        if (s < 3600)
            return Math.floor(s / 60) + " min ago";
        if (s < 86400)
            return Math.floor(s / 3600) + " h ago";
        return Math.floor(s / 86400) + " d ago";
    }
    property string status: ""

    title: "strata-design:" + agentId
    color: Theme.background
    // Only a floating window uses these; tiled, Hyprland sizes it.
    implicitWidth: Theme.paletteWidth
    implicitHeight: Theme.paletteWidth * 0.75

    // Set while the window is shown again after losing its graphics
    // resources, which hides it.
    property bool remapping: false

    // The user closed it (or the compositor did). Not emitted when the
    // design closed elsewhere and Variants destroys the window.
    onClosed: {
        if (!remapping)
            StrataState.call("agent.design.close", {
                agent: agentId
            });
    }

    // A lost GPU context hides the window too; that is no reason to close
    // the design. Map it again.
    onResourcesLost: {
        console.warn("strata-design: the window lost its graphics resources; showing it again");
        remapping = true;
        Qt.callLater(() => {
            visible = true;
            remapping = false;
        });
    }

    function report(err) {
        status = err ? (err.message ?? "failed") : "";
    }

    Item {
        anchors.fill: parent

        Rectangle {
            id: header

            width: parent.width
            height: Math.max(headerText.implicitHeight, controls.implicitHeight) + 2 * Theme.spaceS
            color: Theme.surface

            Column {
                id: headerText

                anchors.left: parent.left
                anchors.leftMargin: Theme.spaceL
                anchors.right: controls.left
                anchors.rightMargin: Theme.spaceM
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.hairline

                // Design · <workspace> · <agent's title>
                Text {
                    width: parent.width
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: "Design · " + (win.project ? win.project.workspace : "?") + " · " + (win.design?.title ?? "")
                    color: Theme.foreground
                    font: Theme.withFont(Theme.body, {
                        weight: Font.DemiBold
                    })
                }

                // path · rev N · summary; the rev opens the history.
                Row {
                    width: parent.width
                    spacing: 0

                    Text {
                        id: pathText

                        width: Math.min(implicitWidth, parent.width * 0.5)
                        elide: Text.ElideMiddle
                        textFormat: Text.PlainText
                        text: (win.design?.path ?? "") + "  ·  "
                        color: Theme.text3
                        font: Theme.hint
                    }

                    Text {
                        id: revText

                        objectName: "revision"
                        textFormat: Text.PlainText
                        text: "rev " + (win.design?.rev ?? 0)
                        color: revArea.containsMouse || win.historyOpen ? Theme.foreground : Theme.text3
                        font: Theme.withFont(Theme.hint, {
                            underline: (win.design?.revisions?.length ?? 0) > 1
                        })

                        MouseArea {
                            id: revArea

                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: win.historyOpen = !win.historyOpen
                        }
                    }

                    Text {
                        objectName: "revisionSummary"
                        width: Math.max(0, parent.width - pathText.width - revText.width)
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: (win.design?.revSummary ?? "") !== "" ? "  ·  " + win.design.revSummary : ""
                        color: Theme.text3
                        font: Theme.hint
                    }
                }
            }

            Row {
                id: controls

                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceS

                // Remote resources: off until allowed for this design.
                // QML cannot see which loads Chromium blocked (and the
                // page's console is not to be trusted), so this says the
                // policy, not a count.
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: win.design?.remote ? "remote loads allowed" : "remote loads are off"
                    color: Theme.text3
                    font: Theme.hint
                }

                DesignButton {
                    visible: !(win.design?.remote ?? true)
                    anchors.verticalCenter: parent.verticalCenter
                    label: "Allow"
                    onClicked: StrataState.call("design.remote.allow", {
                        agent: win.agentId
                    }, err => win.report(err))
                }

                // Changes: only when the page marks blocks with this
                // revision.
                DesignButton {
                    objectName: "changes"
                    visible: view.changeCount > 0
                    anchors.verticalCenter: parent.verticalCenter
                    label: "Changes"
                    primary: win.showChanges
                    onClicked: win.showChanges = !win.showChanges
                }

                // Annotate | Explore.
                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: modes.implicitWidth + 2 * Theme.hairline + Theme.spaceXs
                    height: modes.implicitHeight + 2 * Theme.hairline + Theme.spaceXs
                    radius: Theme.radiusRow
                    color: "transparent"
                    border.width: Theme.hairline
                    border.color: Theme.surfaceHigh

                    Row {
                        id: modes

                        anchors.centerIn: parent
                        spacing: Theme.hairline

                        Repeater {
                            model: [
                                {
                                    label: "Annotate",
                                    exploring: false
                                },
                                {
                                    label: "Explore",
                                    exploring: true
                                }
                            ]

                            Rectangle {
                                id: mode

                                required property var modelData
                                readonly property bool on: win.exploring === modelData.exploring

                                width: modeLabel.implicitWidth + 2 * Theme.spaceS
                                height: modeLabel.implicitHeight + Theme.spaceXs
                                radius: Theme.radiusChip
                                color: on ? Theme.surfaceHigh : modeArea.containsMouse ? Qt.alpha(Theme.surfaceHigh, 0.5) : "transparent"

                                Text {
                                    id: modeLabel

                                    anchors.centerIn: parent
                                    textFormat: Text.PlainText
                                    text: mode.modelData.label
                                    color: mode.on ? Theme.foreground : Theme.text3
                                    font: Theme.label
                                }

                                MouseArea {
                                    id: modeArea

                                    anchors.fill: parent
                                    hoverEnabled: true
                                    onClicked: win.exploring = mode.modelData.exploring
                                }
                            }
                        }
                    }
                }

                DesignButton {
                    anchors.verticalCenter: parent.verticalCenter
                    label: "Reload"
                    onClicked: view.reload()
                }
            }

            Rectangle {
                anchors.bottom: parent.bottom
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }
        }

        DesignView {
            id: view

            anchors.top: header.bottom
            anchors.bottom: footer.top
            width: parent.width
            agentId: win.agentId
            design: win.design
            exploring: win.exploring
            showChanges: win.showChanges
        }

        // The revision history, under the rev.
        Rectangle {
            id: history

            objectName: "revisionHistory"
            visible: win.historyOpen
            z: 2
            x: Math.min(header.x + Theme.spaceL + revText.x, parent.width - width - Theme.spaceM)
            y: header.height
            width: Math.min(Theme.toastWidth, parent.width - 2 * Theme.spaceM)
            height: historyList.implicitHeight + 2 * Theme.spaceS
            radius: Theme.radiusCard
            color: Theme.surface
            border.width: Theme.hairline
            border.color: Theme.surfaceHigh

            Column {
                id: historyList

                anchors.fill: parent
                anchors.margins: Theme.spaceS

                Repeater {
                    model: win.design?.revisions ?? []

                    Rectangle {
                        id: revRow

                        required property var modelData

                        width: historyList.width
                        height: revLine.implicitHeight + Theme.spaceXs
                        radius: Theme.radiusRow
                        color: modelData.rev === win.design?.rev ? Theme.surfaceHigh : "transparent"

                        Text {
                            id: revLine

                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.leftMargin: Theme.spaceS
                            anchors.rightMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: "rev " + revRow.modelData.rev + (revRow.modelData.summary ? "  ·  " + revRow.modelData.summary : "") + "  ·  " + win.ago(revRow.modelData.openedAt)
                            color: Theme.text2
                            font: Theme.hint
                        }
                    }
                }
            }

            MouseArea {
                anchors.fill: parent
                onClicked: win.historyOpen = false
            }
        }

        Rectangle {
            id: footer

            anchors.bottom: parent.bottom
            width: parent.width
            height: footerText.implicitHeight + 2 * Theme.spaceS
            color: Theme.surface

            Rectangle {
                anchors.top: parent.top
                width: parent.width
                height: Theme.hairline
                color: Theme.surfaceHigh
            }

            Text {
                id: footerText

                anchors.left: parent.left
                anchors.leftMargin: Theme.spaceL
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, parent.width - 2 * Theme.spaceL)
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: {
                    if (win.status !== "")
                        return win.status;
                    if (view.noteStatus !== "")
                        return view.noteStatus;
                    const notes = win.noteCount - win.answerCount;
                    const saved = (notes === 1 ? "1 note" : notes + " notes") + (win.answerCount === 0 ? "" : win.answerCount === 1 ? ", 1 answer" : ", " + win.answerCount + " answers");
                    return saved + (view.draft && view.draft.id === 0 ? ", 1 being written" : "");
                }
                color: win.status !== "" || view.noteStatus !== "" ? Theme.error : Theme.text3
                font: Theme.hint
            }

            // Notes the page has no place for now: listed, never dropped.
            // Each opens its card, to edit or remove it.
            Row {
                id: unplaced

                anchors.left: footerText.right
                anchors.leftMargin: Theme.spaceM
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceXs
                visible: view.unplacedNotes.length > 0

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "unplaced:"
                    color: Theme.warn
                    font: Theme.hint
                }

                Repeater {
                    model: view.unplacedNotes

                    Rectangle {
                        id: chip

                        required property var modelData

                        anchors.verticalCenter: parent.verticalCenter
                        width: chipText.implicitWidth + 2 * Theme.spaceXs
                        height: chipText.implicitHeight
                        radius: Theme.radiusChip
                        color: chipArea.containsMouse ? Theme.surfaceHigh : "transparent"
                        border.width: Theme.hairline
                        border.color: Theme.warn

                        Text {
                            id: chipText

                            anchors.centerIn: parent
                            textFormat: Text.PlainText
                            text: String(view.notes.findIndex(n => n.id === chip.modelData.id) + 1)
                            color: Theme.warn
                            font: Theme.hint
                        }

                        MouseArea {
                            id: chipArea

                            anchors.fill: parent
                            hoverEnabled: true
                            enabled: chip.modelData.kind !== "answer"
                            cursorShape: Qt.PointingHandCursor
                            onClicked: view.openNote(chip.modelData.id)
                        }
                    }
                }
            }

            Text {
                anchors.right: parent.right
                anchors.rightMargin: Theme.spaceL
                anchors.verticalCenter: parent.verticalCenter
                visible: x > unplaced.x + (unplaced.visible ? unplaced.width : 0) + Theme.spaceM && x > footerText.x + footerText.width + Theme.spaceM
                textFormat: Text.PlainText
                text: (win.exploring ? "Explore: clicks go to the page" : "click: element · drag: text") + "  ·  sent from the agent window"
                color: Theme.text3
                font: Theme.hint
            }
        }
    }
}
