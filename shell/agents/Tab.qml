// One tab in the agent window's tab bar: the project's own tab (its colour
// and name, where intake happens, #149) and each session's. Both are drawn
// here, so they share the selected background and the hover.
//
//   ● strata         the project tab: outlined in the project's colour, no ×
//   ◜ Toast deny ×   a session: its state dot (turning while it works)
//
// The selected tab shows ⋯ for its menu; the others show × (a session) or
// nothing (the project). A right-click opens the menu on any tab. The
// project tab, when another tab is selected, can show a second dot after
// its name (`badge`): something is waiting in intake.
//
// Clicking never takes the keyboard: the reply box keeps it, and
// Ctrl+Tab and Ctrl+1…9 switch tabs from there.
import QtQuick
import ".."

Rectangle {
    id: tab

    // The words on it (plain text: titles are the agents' own).
    property string label
    property bool on: false
    // The dot before the label, and whether it turns.
    property color dotColor: Theme.text3
    property bool spinning: false
    // The project's own tab: outlined in `pin`, its name in it, and no ×.
    property bool pinned: false
    property color pin: Theme.accent
    // A dot after the label ("transparent": none).
    property color badge: "transparent"
    // The tab's menu is open (⋯ shows pressed).
    property bool menuOpen: false
    // The longest the label may be before it is cut.
    property real maxLabelWidth: Theme.paletteWidth * 0.3

    readonly property string glyph: on ? "⋯" : pinned ? "" : "×"
    readonly property bool hovered: area.containsMouse || buttonArea.containsMouse
    readonly property bool hasBadge: badge.a > 0

    // A click on the tab, a right-click (the menu), and a click on its ⋯
    // (the menu) or × (close).
    signal clicked
    signal menuRequested
    signal closeRequested

    implicitWidth: row.implicitWidth + Theme.spaceM + (glyph === "" ? Theme.spaceM : Theme.spaceXs)
    implicitHeight: row.implicitHeight + 2 * Theme.spaceXs
    width: implicitWidth
    height: implicitHeight
    radius: Theme.radiusRow
    color: {
        const base = pinned ? Qt.tint(Theme.surfaceHigh, Qt.alpha(pin, 0.16)) : Theme.surfaceHigh;
        return on ? base : hovered ? Qt.alpha(base, 0.5) : "transparent";
    }
    border.width: pinned ? Theme.hairline : 0
    border.color: Qt.alpha(pin, 0.55)

    Row {
        id: row

        anchors.verticalCenter: parent.verticalCenter
        x: Theme.spaceM
        spacing: Theme.spaceS

        Item {
            anchors.verticalCenter: parent.verticalCenter
            width: spin.implicitWidth
            height: spin.implicitHeight

            Spinner {
                id: spin

                anchors.centerIn: parent
                visible: tab.spinning
                running: tab.spinning
                color: tab.dotColor
            }

            Rectangle {
                visible: !tab.spinning
                anchors.centerIn: parent
                width: Theme.dotSize
                height: Theme.dotSize
                radius: Theme.radiusPill
                color: tab.dotColor
            }
        }

        Text {
            id: text

            anchors.verticalCenter: parent.verticalCenter
            width: Math.min(implicitWidth, tab.maxLabelWidth)
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: tab.label
            color: tab.on ? Theme.foreground : tab.pinned ? tab.pin : Theme.text2
            font: tab.pinned ? Theme.withFont(Theme.label, { weight: Font.DemiBold }) : Theme.label
        }

        // Something waits in intake while another tab is shown.
        Rectangle {
            objectName: "badge"
            visible: tab.hasBadge
            anchors.verticalCenter: parent.verticalCenter
            width: Theme.dotSize
            height: Theme.dotSize
            radius: Theme.radiusPill
            color: tab.badge
        }

        Rectangle {
            id: button

            visible: tab.glyph !== ""
            anchors.verticalCenter: parent.verticalCenter
            width: visible ? glyphText.implicitWidth + Theme.spaceS : 0
            height: glyphText.implicitHeight
            radius: Theme.radiusChip
            color: buttonArea.containsMouse || (tab.on && tab.menuOpen) ? Theme.muted : tab.on ? Theme.surface : "transparent"

            Text {
                id: glyphText

                anchors.centerIn: parent
                textFormat: Text.PlainText
                text: tab.glyph
                color: buttonArea.containsMouse ? Theme.foreground : Theme.text3
                font: Theme.label
            }
        }
    }

    MouseArea {
        id: area

        anchors.fill: parent
        hoverEnabled: true
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onClicked: mouse => {
            if (mouse.button === Qt.RightButton)
                tab.menuRequested();
            else
                tab.clicked();
        }
    }

    MouseArea {
        id: buttonArea

        visible: button.visible
        x: row.x + button.x
        width: button.width
        height: parent.height
        hoverEnabled: true
        onClicked: tab.on ? tab.menuRequested() : tab.closeRequested()
    }
}
