// What a prompt carries (#235), as a row of chips that wraps:
//
//   [▣ Pasted image.png  1.8 MiB  ×]  [▤ build.log  20 KiB · contents  ×]
//
// In the reply box (Composer) each chip has × to remove it and, for an
// image, a small thumbnail of the staged copy (`preview`, a file of the
// user's own that strata-core staged under $XDG_RUNTIME_DIR). In the
// conversation the same chips label a sent prompt: no ×, and never an
// image. Images are drawn only from what the user attached here, never
// from a transcript or anything an agent or a tool wrote.
//
// An image over the cap (#267, `oversize`) waits in the reply box for the
// user to choose, and is not sent until they do:
//
//   [▣ Screenshot.png  6.2 MiB · too big  Scale down · Send as path  ×]
//
// Choosing one emits `fit(id, "scaled" | "path")`; while strata-core
// scales it the chip says "scaling…" (`fitting`, set by the window). It
// has no thumbnail: the whole image would be decoded to draw one.
//
// Names come from the user's files or a transcript: plain text, one line,
// elided.
import QtQuick
import ".."

Flow {
    id: root

    // [{id?, name, kind: image|text|file, bytes, preview?, oversize?,
    //   fitting?, pixels?: {width, height}, scaledFrom?, scaled?}]
    property var attachments: []
    // The composer's chips: × and thumbnails.
    property bool editable: false
    // Chips sit at the right end (the conversation's prompts).
    property bool alignRight: false
    // No × for now (a send is on its way with them).
    property bool locked: false

    signal remove(string id)
    // An oversized image's choice: "scaled" or "path".
    signal fit(string id, string how)

    function size(bytes) {
        const b = Number(bytes) || 0;
        if (b >= 1024 * 1024)
            return (b / (1024 * 1024)).toFixed(1) + " MiB";
        if (b >= 1024)
            return Math.ceil(b / 1024) + " KiB";
        return b + " B";
    }

    // What goes: an image as itself, a text file as its contents, any
    // other file as its path.
    function goes(kind) {
        return kind === "text" ? "contents" : kind === "file" ? "path" : "";
    }

    // What a chip says after its size.
    function details(a) {
        if (a.oversize)
            return a.fitting ? "scaling…" : "too big";
        if (a.kind === "image" && (a.scaledFrom || a.scaled))
            return root.editable && a.pixels ? "scaled to " + a.pixels.width + "×" + a.pixels.height : "scaled";
        return root.editable ? root.goes(a.kind) : "";
    }

    spacing: Theme.spaceXs
    layoutDirection: alignRight ? Qt.RightToLeft : Qt.LeftToRight

    Repeater {
        model: root.attachments

        delegate: Rectangle {
            id: chip

            required property var modelData

            readonly property bool thumb: root.editable && modelData.kind === "image" && !modelData.oversize && typeof modelData.preview === "string" && modelData.preview !== ""
            // Waiting for a choice: Scale down · Send as path.
            readonly property bool asking: root.editable && !root.locked && !!modelData.oversize && !modelData.fitting && typeof modelData.id === "string"
            readonly property real maxWidth: Math.max(Theme.rowHeight * 4, root.width * 0.6)

            width: Math.min(row.implicitWidth + 2 * Theme.spaceS, maxWidth)
            height: Theme.rowHeight * 0.8
            radius: Theme.radiusChip
            color: Theme.surface
            border.width: Theme.hairline
            border.color: chip.modelData.oversize && root.editable ? Theme.warn : Theme.surfaceHigh

            Row {
                id: row

                x: Theme.spaceS
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceXs

                // The user's own image, staged: small, scaled, cropped.
                Image {
                    visible: chip.thumb
                    anchors.verticalCenter: parent.verticalCenter
                    width: chip.height - 2 * Theme.spaceXs
                    height: width
                    source: chip.thumb ? "file://" + chip.modelData.preview : ""
                    sourceSize.width: width * 2
                    sourceSize.height: height * 2
                    fillMode: Image.PreserveAspectCrop
                    asynchronous: true
                    cache: false
                }

                Text {
                    visible: !chip.thumb
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: chip.modelData.kind === "image" ? "▣" : "▤"
                    color: Theme.text3
                    font: Theme.hint
                }

                Text {
                    id: name

                    anchors.verticalCenter: parent.verticalCenter
                    width: Math.min(implicitWidth, chip.maxWidth - 2 * Theme.spaceS - details.implicitWidth - (choices.visible ? choices.implicitWidth : 0) - (close.visible ? close.implicitWidth : 0) - Theme.rowHeight)
                    elide: Text.ElideMiddle
                    maximumLineCount: 1
                    textFormat: Text.PlainText
                    text: chip.modelData.name ?? ""
                    color: Theme.foreground
                    font: Theme.hint
                }

                Text {
                    id: details

                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: {
                        const what = root.details(chip.modelData);
                        return root.size(chip.modelData.bytes) + (what !== "" ? " · " + what : "");
                    }
                    color: chip.modelData.oversize && root.editable ? Theme.warn : Theme.text3
                    font: Theme.hint
                }

                Row {
                    id: choices

                    visible: chip.asking
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.spaceXs

                    Repeater {
                        model: [
                            {
                                how: "scaled",
                                label: "Scale down"
                            },
                            {
                                how: "path",
                                label: "Send as path"
                            }
                        ]

                        Row {
                            required property var modelData
                            required property int index

                            spacing: Theme.spaceXs

                            Text {
                                visible: parent.index > 0
                                textFormat: Text.PlainText
                                text: "·"
                                color: Theme.text3
                                font: Theme.hint
                            }

                            Text {
                                objectName: "fit-" + parent.modelData.how
                                textFormat: Text.PlainText
                                text: parent.modelData.label
                                color: fitArea.containsMouse ? Theme.foreground : Theme.accent
                                font: Theme.hint

                                MouseArea {
                                    id: fitArea

                                    anchors.fill: parent
                                    anchors.margins: -Theme.spaceXs / 2
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: root.fit(chip.modelData.id, parent.parent.modelData.how)
                                }
                            }
                        }
                    }
                }

                Text {
                    id: close

                    visible: root.editable && !root.locked && typeof chip.modelData.id === "string"
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "×"
                    color: closeArea.containsMouse ? Theme.foreground : Theme.text3
                    font: Theme.label

                    MouseArea {
                        id: closeArea

                        anchors.fill: parent
                        anchors.margins: -Theme.spaceXs
                        hoverEnabled: true
                        cursorShape: Qt.PointingHandCursor
                        onClicked: root.remove(chip.modelData.id)
                    }
                }
            }
        }
    }
}
