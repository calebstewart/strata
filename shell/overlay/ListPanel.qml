// A system tile's list, open below the control block's rows and as wide as
// the block (SystemTiles): the outputs, networks or devices to choose from,
// two to a line, over a footer with the list's title and how to close it.
//
// `rows` is a list of plain objects, one per row:
//   key        identifies the row to the list's owner (`activated`)
//   glyph      the row's icon (Glyph): "check" on the current one, say
//   name       the row's name, elided
//   meta       small, at the right end ("built-in · default", "saved")
//   bars       signal strength bars before meta, 1 to 4; 0 or absent for none
//   hoverMeta  appended to meta while hovered ("make default", "connect")
//   current    tinted with the accent (the default output, the network in use)
//   dim        in text3, and takes no click (an unsaved network)
//   pending    takes no click; meta says what it waits for ("connecting…")
//   error      shown in place of meta, in the error colour
//   inert      only says something: takes no click, never lights up
//   metaColor  meta's colour, instead of text3 (a limit past its warning)
//   swatch     a dot of this colour in place of the glyph (a project's hue)
//   spacer     an empty cell, so the next row starts a new line (a group)
//   heading    a group's name in eyebrow type over the rows after it (with
//              a spacer after it); takes no click
// A click on any other row emits `activated(row)`. `host` is the overlay
// (Overlay.qml) or null: a press holds the shade through a release of the key.
import QtQuick
import ".."

Rectangle {
    id: panel

    property string title
    property var rows: []
    property var host: null

    signal activated(var row)

    implicitHeight: content.implicitHeight + 2 * Theme.spaceS
    radius: Theme.radiusCard
    color: Qt.alpha(Theme.surfaceHigh, 0.45)
    border.width: Theme.hairline
    border.color: Qt.alpha(Theme.accent, 0.25)

    Column {
        id: content

        anchors {
            top: parent.top
            left: parent.left
            right: parent.right
            margins: Theme.spaceS
        }
        spacing: Theme.spaceXs

        Grid {
            id: grid

            readonly property real cellWidth: (width - columnSpacing) / 2

            width: parent.width
            columns: 2
            columnSpacing: Theme.spaceS
            rowSpacing: Theme.hairline * 2

            Repeater {
                model: panel.rows ?? []

                Rectangle {
                    id: row

                    required property var modelData

                    readonly property bool clickable: !modelData.dim && !modelData.pending && !modelData.inert && !modelData.spacer && !modelData.heading
                    readonly property bool hovered: clickable && area.containsMouse
                    readonly property string meta: {
                        const d = modelData;
                        if (d.error)
                            return d.error;
                        if (hovered && d.hoverMeta)
                            return d.meta ? d.meta + " · " + d.hoverMeta : d.hoverMeta;
                        return d.meta ?? "";
                    }

                    width: grid.cellWidth
                    height: Theme.rowHeight - Theme.spaceXs
                    // Still laid out (the Grid skips invisible cells), but
                    // drawn as nothing.
                    opacity: modelData.spacer ? 0 : 1
                    radius: Theme.radiusRow
                    color: hovered ? Qt.alpha(Theme.muted, 0.75) : modelData.current ? Qt.alpha(Theme.accent, 0.14) : "transparent"

                    Glyph {
                        id: rowIcon

                        anchors {
                            left: parent.left
                            leftMargin: Theme.spaceS
                            verticalCenter: parent.verticalCenter
                        }
                        name: row.modelData.swatch ? "" : row.modelData.glyph ?? ""
                        color: row.modelData.dim ? Theme.text3 : Theme.text2

                        Rectangle {
                            visible: !!row.modelData.swatch
                            anchors.centerIn: parent
                            width: Theme.spaceS
                            height: width
                            radius: width / 2
                            color: row.modelData.swatch ?? "transparent"
                        }
                    }

                    Text {
                        anchors {
                            left: row.modelData.heading ? parent.left : rowIcon.right
                            leftMargin: Theme.spaceS
                            right: rowBars.visible ? rowBars.left : metaText.left
                            rightMargin: Theme.spaceS
                            verticalCenter: parent.verticalCenter
                            verticalCenterOffset: row.modelData.heading ? Theme.spaceXs : 0
                        }
                        textFormat: Text.PlainText
                        text: row.modelData.name ?? ""
                        font: row.modelData.heading ? Theme.eyebrow : Theme.body
                        color: row.modelData.dim || row.modelData.heading ? Theme.text3 : Theme.foreground
                        elide: Text.ElideRight
                    }

                    // Signal strength, as on the tile.
                    Row {
                        id: rowBars

                        visible: (row.modelData.bars ?? 0) > 0 && !row.modelData.error
                        anchors {
                            right: metaText.left
                            rightMargin: Theme.spaceXs
                            verticalCenter: parent.verticalCenter
                        }
                        spacing: Theme.hairline

                        Repeater {
                            model: 4

                            Rectangle {
                                required property int index

                                anchors.bottom: parent.bottom
                                width: Theme.trackHeight
                                height: Theme.spaceM * (index + 1) / 4
                                radius: Theme.hairline
                                color: index < row.modelData.bars ? Theme.text2 : Theme.muted
                            }
                        }
                    }

                    Text {
                        id: metaText

                        anchors {
                            right: parent.right
                            rightMargin: Theme.spaceS
                            verticalCenter: parent.verticalCenter
                        }
                        width: Math.min(implicitWidth, parent.width / 2)
                        textFormat: Text.PlainText
                        text: row.meta
                        font: Theme.hint
                        color: row.modelData.error ? Theme.error : row.modelData.metaColor ? row.modelData.metaColor : row.modelData.pending ? Theme.text2 : Theme.text3
                        elide: Text.ElideRight
                    }

                    MouseArea {
                        id: area

                        anchors.fill: parent
                        enabled: row.clickable
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onPressed: panel.host?.pointerPressed()
                        onReleased: panel.host?.pointerReleased()
                        onCanceled: panel.host?.pointerReleased()
                        onClicked: {
                            panel.host?.interact();
                            panel.activated(row.modelData);
                        }
                    }
                }
            }
        }

        // The footer, over a hairline.
        Rectangle {
            width: parent.width
            height: Theme.hairline
            color: Qt.alpha(Theme.subtle, 0.35)
        }

        Item {
            width: parent.width
            height: footerTitle.implicitHeight

            Text {
                id: footerTitle

                anchors {
                    left: parent.left
                    leftMargin: Theme.spaceS
                    right: closeHint.left
                    rightMargin: Theme.spaceS
                }
                textFormat: Text.PlainText
                text: panel.title
                font: Theme.hint
                color: Theme.text3
                elide: Text.ElideRight
            }
            Text {
                id: closeHint

                anchors {
                    right: parent.right
                    rightMargin: Theme.spaceS
                }
                textFormat: Text.PlainText
                text: "Esc or click outside to close"
                font: Theme.hint
                color: Theme.text3
            }
        }
    }
}
