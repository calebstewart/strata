// The desktop's weather (#406), from strata-core's `weather` part (only
// there with programs.strata.location set): now in the clock's display
// type with today's high and low, the next six hours, and a line when rain
// is due in the next twelve. A reading over two hours old shows its age
// ("as of 07:10 · offline"); before any reading, one line says why.
// Not clickable.
import QtQuick
import ".."
import "../overlay"
import "weather.js" as Weather

DesktopCard {
    id: card

    // The `weather` part.
    property var part: null
    property date now: new Date()
    property int hourCount: 6

    readonly property double nowMs: now.getTime()
    readonly property bool hasReading: typeof part?.at === "number" && part?.now !== null
    readonly property bool stale: Weather.stale(part, nowMs)
    readonly property var hours: Weather.hours(part, nowMs, hourCount)
    readonly property string rain: Weather.rainLine(part, nowMs, ms => Qt.formatTime(new Date(ms), Theme.clockFormat), (a, b) => new Date(a).toDateString() === new Date(b).toDateString())
    // Out of date, it is read in the text's quieter colours.
    readonly property color main: stale ? Theme.text2 : Theme.foreground
    readonly property color quiet: stale ? Theme.text3 : Theme.text2

    contentHeight: column.implicitHeight

    Column {
        id: column

        width: parent.width
        spacing: Theme.spaceM

        Row {
            width: parent.width
            spacing: Theme.spaceS

            Glyph {
                visible: !card.hasReading
                anchors.verticalCenter: parent.verticalCenter
                name: "cloud-off"
                color: Theme.text3
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                color: Theme.text3
                font: Theme.eyebrow
                text: "Weather"
            }
            Text {
                id: status

                objectName: "status"

                width: parent.width - x
                anchors.verticalCenter: parent.verticalCenter
                visible: text !== ""
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: card.stale ? Theme.warn : Theme.text3
                font: Theme.hint
                text: {
                    if (!card.hasReading)
                        return "· " + (card.part?.error ?? "no reading yet");
                    if (card.stale)
                        return "· as of " + Qt.formatTime(new Date(card.part.at), Theme.clockFormat) + " · offline";
                    return "";
                }
            }
        }

        Row {
            visible: card.hasReading
            spacing: Theme.spaceM

            Glyph {
                anchors.verticalCenter: parent.verticalCenter
                width: Theme.weatherGlyphSize
                height: Theme.weatherGlyphSize
                weight: Theme.iconSize / Theme.tileIconSize
                name: Weather.glyph(card.part?.now?.code, card.part?.now?.isDay !== false)
                color: card.main
            }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                textFormat: Text.PlainText
                color: card.main
                font: Theme.display
                text: Weather.degrees(card.part?.now?.temp)
            }
            Column {
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceXs

                Text {
                    textFormat: Text.PlainText
                    color: card.main
                    font: Theme.title
                    text: Weather.condition(card.part?.now?.code)
                }
                Text {
                    visible: card.part?.today != null
                    textFormat: Text.PlainText
                    color: card.quiet
                    font: Theme.hint
                    text: "H " + Weather.degrees(card.part?.today?.high) + " · L " + Weather.degrees(card.part?.today?.low)
                }
            }
        }

        Row {
            id: strip

            visible: card.hasReading && card.hours.length > 0
            width: parent.width

            Repeater {
                model: card.hours

                Column {
                    required property var modelData

                    width: strip.width / card.hourCount
                    spacing: Theme.spaceXs

                    Text {
                        anchors.horizontalCenter: parent.horizontalCenter
                        textFormat: Text.PlainText
                        color: Theme.text3
                        font: Theme.hint
                        text: Qt.formatTime(new Date(modelData.at), Theme.clockFormat).split(":")[0]
                    }
                    Glyph {
                        anchors.horizontalCenter: parent.horizontalCenter
                        name: Weather.glyph(modelData.code, modelData.isDay !== false)
                        color: modelData.rain ? Theme.accent : card.quiet
                    }
                    Text {
                        anchors.horizontalCenter: parent.horizontalCenter
                        textFormat: Text.PlainText
                        color: card.main
                        font: Theme.label
                        text: Weather.degrees(modelData.temp)
                    }
                }
            }
        }

        Rectangle {
            visible: card.hasReading && card.rain !== ""
            width: parent.width
            height: rainRow.implicitHeight + 2 * Theme.spaceS
            radius: Theme.radiusRow
            color: Qt.alpha(Theme.accent, 0.12)

            Row {
                id: rainRow

                anchors {
                    left: parent.left
                    leftMargin: Theme.spaceM
                    verticalCenter: parent.verticalCenter
                }
                spacing: Theme.spaceS

                Glyph {
                    anchors.verticalCenter: parent.verticalCenter
                    name: "drop"
                    color: Theme.accent
                }
                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    color: Theme.accent
                    font: Theme.label
                    text: card.rain
                }
            }
        }
    }
}
