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

    // The room it has: past this the label elides ("Focus · until tu…"),
    // so it never runs into the heading's "open ›".
    property real maxWidth: Infinity

    // Everything but the label, which is the part that gives way.
    readonly property real chrome: Theme.spaceS + Theme.spaceXs + moon.width + row.spacing + (others > 0 ? row.spacing + othersText.implicitWidth : 0)

    visible: on
    implicitWidth: chrome + labelText.implicitWidth
    width: Math.min(implicitWidth, maxWidth)
    implicitHeight: row.implicitHeight + 2
    radius: height / 2
    color: Qt.alpha(Theme.attention, 0.16)

    Row {
        id: row

        x: Theme.spaceXs
        anchors.verticalCenter: parent.verticalCenter
        spacing: Theme.spaceXs

        Glyph {
            id: moon

            anchors.verticalCenter: parent.verticalCenter
            width: labelText.implicitHeight * 0.85
            height: width
            name: "moon"
            color: Theme.attention
        }

        Text {
            id: labelText

            objectName: "label"
            width: Math.max(0, Math.min(implicitWidth, badge.width - badge.chrome))
            elide: Text.ElideRight
            maximumLineCount: 1
            textFormat: Text.PlainText
            color: Theme.attention
            font: Theme.hint
            text: badge.label
        }

        Text {
            id: othersText

            objectName: "others"
            visible: badge.others > 0
            textFormat: Text.PlainText
            color: Theme.text3
            font: Theme.hint
            text: "+" + badge.others
        }
    }
}
