// The agenda under the overlay's clock (#261): today's and tomorrow's
// events from the `calendar` part, in the room the system tiles leave
// beside it (agenda.js decides the rows). It never makes the shade taller:
// past what fits, its last row says how many more there are. The lock
// screen shows none of it: its own agenda, off by default, comes cut down
// from strata-core (shell/lock/LockAgenda.qml, #377).
//
// What a click does (#376). With `joinable`, a row with a meeting link
// (Meet, Zoom or Teams: strata-core's calendar/links.rs recognises them)
// has a Join chip at its right, shown while the event is under way or
// starts within 15 minutes, and on hover otherwise. A click on it opens
// the meeting and closes the shade (`host`). With `interactive` (the
// shade, not the desktop card), a click elsewhere on an event row shows
// its detail card in the agenda's place, in the same room: time,
// calendar, location, as much of the description as fits, and Join, Open
// in calendar (the event's page) and Copy link. Showing it pins the shade
// (`host.pin()`), as a tile's list does; "‹ Today" goes back, and `reset`
// (the shade hiding) does too. A link is opened only when agenda.js's
// safeLink takes it, through `openUrl` (Qt's, which hands it to the
// desktop's URL handler): nothing from a feed is ever run.
import QtQuick
import ".."
import "agenda.js" as Agenda

Item {
    id: root

    // The `calendar` part, or null without strata-core.
    property var part: null
    property date now: new Date()
    // Rows open their detail card.
    property bool interactive: false
    // Rows with a meeting show the Join chip.
    property bool joinable: false
    // The overlay (Overlay.qml), or null: a press holds the shade, opening
    // a link closes it, and the detail card pins it.
    property var host: null
    // How a link is opened; tests replace it.
    property var openUrl: url => Qt.openUrlExternally(url)
    // The event row whose detail card shows, or null.
    property var selected: null

    readonly property real rowHeight: Math.round(Theme.bodySize * 1.9)
    readonly property int maxRows: Math.max(0, Math.floor(height / rowHeight))
    readonly property var rows: Agenda.rows(part, now.getTime(), maxRows, ms => Qt.formatTime(new Date(ms), Theme.clockFormat))

    // Back to the list.
    function reset() {
        selected = null;
    }

    function show(row) {
        selected = row;
        host?.pin();
    }

    // Opens `url` if it is a safe link, closing the shade first.
    function open(url) {
        if (!Agenda.safeLink(url))
            return;
        host?.close();
        openUrl(url);
    }

    // Qt's TextEdit is the clipboard writer available to plain QML, as in
    // CopyButton.qml.
    function copy(text) {
        sink.text = text;
        sink.selectAll();
        sink.copy();
        sink.text = "";
        copied.restart();
    }

    TextEdit {
        id: sink

        visible: false
        textFormat: TextEdit.PlainText
    }

    // "✓ Copied" for a moment.
    Timer {
        id: copied

        interval: 1500
    }

    // The detail card goes when the calendar does.
    onPartChanged: {
        if (!part || !part.configured)
            reset();
    }

    component Chip: Rectangle {
        id: chip

        property string label
        property bool primary: false
        readonly property bool hovered: chipArea.containsMouse
        signal clicked

        implicitWidth: chipText.implicitWidth + 2 * Theme.spaceS
        implicitHeight: chipText.implicitHeight + Theme.spaceXs
        radius: Theme.radiusRow
        color: primary || chipArea.containsMouse ? (primary ? Theme.accent : Theme.surfaceHigh) : Theme.background
        border.width: Theme.hairline
        border.color: primary ? Theme.accent : Theme.surfaceHigh

        Text {
            id: chipText

            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: chip.label
            color: chip.primary ? Theme.background : Theme.accent
            font: Theme.hint
        }

        MouseArea {
            id: chipArea

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onPressed: root.host?.pointerPressed()
            onReleased: root.host?.pointerReleased()
            onCanceled: root.host?.pointerReleased()
            onClicked: chip.clicked()
        }
    }

    Column {
        width: parent.width
        visible: root.selected === null

        Repeater {
            model: root.rows

            Item {
                id: row

                required property var modelData
                readonly property bool isEvent: modelData.kind === "event"
                readonly property bool hasJoin: root.joinable && isEvent && (modelData.meeting ?? "") !== ""

                objectName: isEvent ? "event:" + modelData.title : ""
                width: parent.width
                height: root.rowHeight

                // Today, Tomorrow.
                Text {
                    visible: row.modelData.kind === "head"
                    anchors.bottom: parent.bottom
                    anchors.bottomMargin: Theme.spaceXs
                    textFormat: Text.PlainText
                    text: row.modelData.label ?? ""
                    color: Theme.text3
                    font: Theme.eyebrow
                }

                // How many more, nothing left today, or what went wrong.
                Text {
                    visible: row.modelData.kind === "note"
                    width: parent.width
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    text: row.modelData.text ?? ""
                    color: Theme.text3
                    font: Theme.hint
                }

                // An event: the ongoing one tinted, with its time left.
                Rectangle {
                    visible: row.isEvent
                    x: -Theme.spaceS
                    width: parent.width + 2 * Theme.spaceS
                    height: parent.height
                    radius: Theme.radiusRow
                    color: row.modelData.now ? Qt.alpha(Theme.accent, rowArea.containsMouse && root.interactive ? 0.24 : 0.14) : rowArea.containsMouse && root.interactive ? Qt.alpha(Theme.surfaceHigh, 0.7) : "transparent"

                    MouseArea {
                        id: rowArea

                        anchors.fill: parent
                        enabled: row.isEvent && (root.interactive || row.hasJoin)
                        hoverEnabled: true
                        cursorShape: root.interactive ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onPressed: root.host?.pointerPressed()
                        onReleased: root.host?.pointerReleased()
                        onCanceled: root.host?.pointerReleased()
                        onClicked: {
                            if (root.interactive)
                                root.show(row.modelData);
                        }
                    }

                    Text {
                        id: time

                        x: Theme.spaceS
                        width: Theme.bodySize * 3.6
                        anchors.verticalCenter: parent.verticalCenter
                        textFormat: Text.PlainText
                        text: row.modelData.time ?? ""
                        color: row.modelData.now ? Theme.accent : Theme.text2
                        font: Theme.hint
                    }

                    Rectangle {
                        id: dot

                        anchors.left: time.right
                        anchors.leftMargin: Theme.spaceXs
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.dotSize
                        height: width
                        radius: width / 2
                        color: Theme.projectColor(row.modelData.color ?? 0)
                    }

                    Text {
                        anchors.left: dot.right
                        anchors.leftMargin: Theme.spaceS
                        anchors.right: timeLeft.left
                        anchors.rightMargin: timeLeft.text === "" ? 0 : Theme.spaceS
                        anchors.verticalCenter: parent.verticalCenter
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        text: row.modelData.title ?? ""
                        color: Theme.foreground
                        font: Theme.body
                    }

                    Text {
                        id: timeLeft

                        anchors.right: join.visible ? join.left : parent.right
                        anchors.rightMargin: Theme.spaceS
                        anchors.verticalCenter: parent.verticalCenter
                        textFormat: Text.PlainText
                        text: row.modelData.left ?? ""
                        color: Theme.accent
                        font: Theme.hint
                    }

                    // Its room is kept while it is hidden, so a hover does
                    // not move the title.
                    Chip {
                        id: join

                        objectName: "join"
                        visible: row.hasJoin
                        opacity: row.modelData.soon || rowArea.containsMouse || hovered ? 1 : 0
                        anchors.right: parent.right
                        anchors.rightMargin: Theme.spaceS
                        anchors.verticalCenter: parent.verticalCenter
                        label: "Join"
                        primary: row.modelData.now === true
                        onClicked: root.open(row.modelData.meeting)
                    }
                }
            }
        }
    }

    // The detail card, in the list's place.
    Item {
        id: card

        objectName: "detail"
        anchors.fill: parent
        visible: root.selected !== null
        clip: true

        readonly property var e: root.selected ?? ({})
        readonly property string link: (e.meeting ?? "") !== "" ? e.meeting : (e.url ?? "")

        Text {
            id: back

            objectName: "back"
            textFormat: Text.PlainText
            text: "‹ " + (card.e.day ?? "Today")
            color: backArea.containsMouse ? Theme.text2 : Theme.text3
            font: Theme.hint

            MouseArea {
                id: backArea

                anchors.fill: parent
                anchors.margins: -Theme.spaceXs
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onPressed: root.host?.pointerPressed()
                onReleased: root.host?.pointerReleased()
                onCanceled: root.host?.pointerReleased()
                onClicked: root.reset()
            }
        }

        Column {
            id: facts

            anchors.top: back.bottom
            anchors.topMargin: Theme.spaceXs
            width: parent.width

            Row {
                width: parent.width
                spacing: Theme.spaceS

                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.dotSize
                    height: width
                    radius: width / 2
                    color: Theme.projectColor(card.e.color ?? 0)
                }

                Text {
                    width: parent.width - Theme.dotSize - Theme.spaceS
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    text: card.e.title ?? ""
                    color: Theme.foreground
                    font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
                }
            }

            Text {
                width: parent.width
                textFormat: Text.PlainText
                elide: Text.ElideRight
                text: [card.e.range ?? "", card.e.calendar ?? ""].filter(s => s !== "").join(" · ")
                color: Theme.text2
                font: Theme.hint
            }

            Text {
                width: parent.width
                visible: text !== ""
                textFormat: Text.PlainText
                elide: Text.ElideRight
                text: card.e.location ?? ""
                color: Theme.text2
                font: Theme.hint
            }
        }

        // As much of the description as fits above the buttons.
        Text {
            objectName: "description"
            anchors.top: facts.bottom
            anchors.topMargin: Theme.spaceS
            anchors.bottom: buttons.visible ? buttons.top : parent.bottom
            anchors.bottomMargin: buttons.visible ? Theme.spaceS : 0
            width: parent.width
            visible: text !== ""
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            elide: Text.ElideRight
            maximumLineCount: Math.max(1, Math.floor(height / Math.max(1, fontMetrics.height)))
            text: card.e.description ?? ""
            color: Theme.text2
            font: Theme.hint

            FontMetrics {
                id: fontMetrics

                font: Theme.hint
            }
        }

        Row {
            id: buttons

            anchors.bottom: parent.bottom
            spacing: Theme.spaceXs
            visible: card.link !== ""

            Chip {
                objectName: "detailJoin"
                visible: (card.e.meeting ?? "") !== ""
                label: "Join"
                primary: true
                onClicked: root.open(card.e.meeting)
            }

            Chip {
                objectName: "openPage"
                visible: (card.e.url ?? "") !== ""
                label: "Open in calendar"
                onClicked: root.open(card.e.url)
            }

            Chip {
                objectName: "copyLink"
                label: copied.running ? "✓ Copied" : "Copy link"
                onClicked: root.copy(card.link)
            }
        }
    }
}
