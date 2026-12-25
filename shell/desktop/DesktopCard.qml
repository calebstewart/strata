// One desktop widget's surface (#403): a glass panel, so it reads on any
// wallpaper, with its content inside `padding`. A card sets
// `contentHeight` to what its content needs; its implicitHeight follows,
// for the columns to lay out (DesktopWidgets).
import QtQuick
import ".."

GlassPanel {
    id: card

    default property alias content: inner.data
    property real padding: Theme.spaceL
    property real contentHeight: 0

    implicitHeight: contentHeight + 2 * padding

    Item {
        id: inner

        anchors {
            fill: parent
            margins: card.padding
        }
    }
}
