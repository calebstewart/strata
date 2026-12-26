// The desktop's agenda (#403): an "Agenda" heading, as the other cards
// have (there even when the day is empty), over the overlay's (Agenda,
// agenda.js), as tall as its rows, up to `maxRows`. Past those, its last
// row says how many more.
// A row with a meeting link has the overlay's Join chip (#376), which
// opens the meeting; rows open no detail card here, which needs the
// shade's pin to stay up while it is read.
import QtQuick
import ".."
import "../overlay"
import "../overlay/agenda.js" as AgendaRows

DesktopCard {
    id: card

    // The `calendar` part.
    property var part: null
    property date now: new Date()
    property int maxRows: 10
    // The desktop is hidden: nothing is asked for.
    property bool paused: false

    readonly property int rowCount: AgendaRows.rows(part, now.getTime(), maxRows, ms => Qt.formatTime(new Date(ms), Theme.clockFormat)).length

    contentHeight: heading.implicitHeight + Theme.spaceS + agenda.rowHeight * rowCount

    // Each time the desktop shows, the calendars are read again if they are
    // a few minutes old (strata-core decides), as when the overlay opens.
    function refresh() {
        if (!paused)
            StrataState.call("calendar.refresh", {});
    }

    onPausedChanged: refresh()
    Component.onCompleted: refresh()

    Column {
        width: parent.width
        spacing: Theme.spaceS

        Text {
            id: heading

            objectName: "heading"
            textFormat: Text.PlainText
            color: Theme.text3
            font: Theme.eyebrow
            text: "Agenda"
        }

        // Exactly its rows tall, so it shows the same rows as rowCount.
        Agenda {
            id: agenda

            width: parent.width
            height: agenda.rowHeight * card.rowCount
            part: card.part
            now: card.now
            joinable: true
        }
    }
}
