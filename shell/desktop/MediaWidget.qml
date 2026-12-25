// The desktop's now playing (#403): the overlay's card (MediaCard), on
// glass, while a player plays or is paused and not dismissed. It shares the
// overlay's MediaInfo, so a player dismissed in one is gone from both.
// Hidden (`paused`), it snaps rather than animates, and goes back to the
// first player, as the overlay's does once the shade has gone.
import QtQuick
import ".."
import "../overlay"

DesktopCard {
    id: card

    // MediaInfo (the overlay's SystemInfo.media), or null.
    property var media: null
    property bool paused: false

    padding: Theme.spaceS
    contentHeight: Math.max(0, mediaCard.height)

    MediaCard {
        id: mediaCard

        width: parent.width
        gap: 0
        players: card.media?.players ?? []
        media: card.media
        host: null
        animate: !card.paused
    }

    onPausedChanged: Qt.callLater(() => {
        if (card.paused)
            mediaCard.reset();
    })
}
