// The chevron on a system tile that has a list. Open, it points up on an
// accent tint. As a button (`interactive`, volume's output list) it is its own
// target, with a hit area wider and taller than it draws (`hitWidth`,
// `hitHeight`, centred on it), because the rest of its tile sets the level. On
// Wi-Fi and Bluetooth it is only a hint: the whole tile opens the list.
import QtQuick
import ".."

Rectangle {
    id: chevron

    property bool open: false
    property bool interactive: false
    property var host: null
    // The hit area, centred on the chevron. Set by the tile, usually to its
    // own height.
    property real hitWidth: width + 2 * Theme.spaceS
    property real hitHeight: height + 2 * Theme.spaceS

    readonly property alias hovered: area.containsMouse
    readonly property alias pressed: area.pressed

    signal clicked

    implicitWidth: Theme.tileIconSize - Theme.spaceXs
    implicitHeight: implicitWidth
    radius: Theme.radiusChip
    color: open ? Qt.alpha(Theme.accent, 0.2) : hovered ? Qt.alpha(Theme.foreground, 0.08) : "transparent"

    Glyph {
        anchors.centerIn: parent
        width: Theme.spaceM
        height: Theme.spaceM
        name: "chevron"
        color: chevron.open ? Theme.accent : chevron.hovered ? Theme.text2 : Theme.text3
        rotation: chevron.open ? 180 : 0
    }

    MouseArea {
        id: area

        anchors.centerIn: parent
        width: chevron.hitWidth
        height: chevron.hitHeight
        enabled: chevron.interactive && chevron.visible
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onPressed: chevron.host?.pointerPressed()
        onReleased: chevron.host?.pointerReleased()
        onCanceled: chevron.host?.pointerReleased()
        onClicked: chevron.clicked()
    }
}
