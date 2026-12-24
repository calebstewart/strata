// A card in the system monitor: the raised surface the CPU, memory and
// network figures sit on. Its children go in a column inside.
import QtQuick
import ".."

Rectangle {
    id: card

    default property alias content: inner.data

    implicitHeight: inner.implicitHeight + 2 * Theme.spaceM
    radius: Theme.radiusCard
    color: Qt.alpha(Theme.surfaceHigh, 0.55)

    Column {
        id: inner

        x: Theme.spaceM
        y: Theme.spaceM
        width: card.width - 2 * Theme.spaceM
        spacing: Theme.spaceS
    }
}
