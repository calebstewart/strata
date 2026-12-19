// A box on the shade (Agents, Notifications): a small caps heading over a
// list of one-line rows that never overflows. It shows as many rows as fit
// its height and says how many more there are; its implicitHeight fits
// them all. `rows` is the full list;
// `delegate` draws one row: it takes a required `modelData` and should be
// `listWidth` wide and `rowHeight` tall.
import QtQuick
import ".."

Rectangle {
    id: root

    property string title
    property var rows: []
    property Component delegate
    property string emptyText

    readonly property real listWidth: list.width
    readonly property real rowHeight: Theme.spaceXl + Theme.spaceXs
    readonly property int fits: Math.max(0, Math.floor((list.height + 0.5) / rowHeight))
    // Leave the last row for the "+N more" line when there are too many.
    readonly property int shown: rows.length <= fits ? rows.length : Math.max(0, fits - 1)

    // Tall enough for every row (or the empty line).
    implicitHeight: list.anchors.topMargin + heading.y + heading.implicitHeight + Math.max(1, rows.length) * rowHeight + list.anchors.bottomMargin
    radius: Theme.radiusCard
    color: Qt.alpha(Theme.surfaceHigh, 0.45)
    clip: true

    Text {
        id: heading

        x: Theme.spaceM
        y: Theme.spaceM
        color: Theme.text3
        font: Theme.eyebrow
        text: root.title
    }

    Column {
        id: list

        anchors {
            top: heading.bottom
            topMargin: Theme.spaceXs
            left: parent.left
            right: parent.right
            bottom: parent.bottom
            leftMargin: Theme.spaceM
            rightMargin: Theme.spaceM
            bottomMargin: Theme.spaceS
        }

        Text {
            visible: root.rows.length === 0
            height: root.rowHeight
            verticalAlignment: Text.AlignVCenter
            color: Theme.text3
            font: Theme.body
            text: root.emptyText
        }

        Repeater {
            model: root.rows.slice(0, root.shown)
            delegate: root.delegate
        }

        Text {
            visible: root.shown < root.rows.length
            height: root.rowHeight
            verticalAlignment: Text.AlignVCenter
            color: Theme.text3
            font: Theme.hint
            text: "+" + (root.rows.length - root.shown) + " more"
        }
    }
}
