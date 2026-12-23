// Focus mode in the Notifications box's heading (#335): a pill when focus
// mode is on for the focused project, "Focus · until 15:30" or "Focus ·
// until turned off", with "+2" after it while two other projects are in
// focus too. Nothing at all when it is off, when no project is focused, or
// while strata-core is down (`notes` null): off is the usual state.
//
// Only an indicator: a click goes through to the box, which opens the
// centre, whose Focus chip toggles it. A timed focus needs no timer here:
// strata-core drops the project from `focus` when its time is up, and the
// part that says so hides the pill. Plain QtQuick, so nix/tests/overlay-focus
// drives it offscreen.
import QtQuick
import ".."
import "../notifications/centre.js" as Centre

Rectangle {
    id: badge

    // strata-core's `notifications` part, or null while it is down.
    property var notes: null
    // The focused project's id, or null.
    property var project: null

    // The projects in focus mode, ids as text.
    readonly property var projects: (notes?.focus ?? []).map(String)
    readonly property bool on: notes !== null && project !== null && projects.indexOf(String(project)) >= 0
    // When it ends (unix ms), or null for until turned off.
    readonly property var until: on ? Centre.focusUntil(notes, project) : null
    // Other projects in focus mode.
    readonly property int others: on ? projects.length - 1 : 0
    readonly property string label: "Focus · " + Centre.focusWhen(until, Theme.clockFormat)

    visible: on
    implicitWidth: row.implicitWidth + Theme.spaceS + Theme.spaceXs
    implicitHeight: row.implicitHeight + 2
    radius: height / 2
    color: Qt.alpha(Theme.attention, 0.16)

    Row {
        id: row

        x: Theme.spaceXs
        anchors.verticalCenter: parent.verticalCenter
        spacing: Theme.spaceXs

        Glyph {
            anchors.verticalCenter: parent.verticalCenter
            width: labelText.implicitHeight * 0.85
            height: width
            name: "moon"
            color: Theme.attention
        }

        Text {
            id: labelText

            objectName: "label"
            textFormat: Text.PlainText
            color: Theme.attention
            font: Theme.hint
            text: badge.label
        }

        Text {
            objectName: "others"
            visible: badge.others > 0
            textFormat: Text.PlainText
            color: Theme.text3
            font: Theme.hint
            text: "+" + badge.others
        }
    }
}
