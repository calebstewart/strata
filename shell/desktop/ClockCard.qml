// The desktop's clock and date (#403), in the overlay's type.
import QtQuick
import ".."

DesktopCard {
    id: card

    property date now: new Date()

    contentHeight: column.implicitHeight

    Column {
        id: column

        width: parent.width
        spacing: Theme.spaceXs

        Text {
            textFormat: Text.PlainText
            color: Theme.foreground
            font: Theme.display
            text: Qt.formatTime(card.now, Theme.clockFormat)
        }
        Text {
            width: parent.width
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: Theme.text2
            font: Theme.withFont(Theme.title, {
                weight: Font.Normal
            })
            text: Qt.formatDate(card.now, Theme.dateFormat)
        }
    }
}
