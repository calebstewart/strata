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
// Names come from the user's files or a transcript: plain text, one line,
// elided.
import QtQuick
import ".."

Flow {
    id: root

    // [{id?, name, kind: image|text|file, bytes, preview?}]
    property var attachments: []
    // The composer's chips: × and thumbnails.
    property bool editable: false
    // Chips sit at the right end (the conversation's prompts).
    property bool alignRight: false
    // No × for now (a send is on its way with them).
    property bool locked: false

    signal remove(string id)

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

    spacing: Theme.spaceXs
    layoutDirection: alignRight ? Qt.RightToLeft : Qt.LeftToRight

    Repeater {
        model: root.attachments

        delegate: Rectangle {
            id: chip

            required property var modelData

            readonly property bool thumb: root.editable && modelData.kind === "image" && typeof modelData.preview === "string" && modelData.preview !== ""
            readonly property real maxWidth: Math.max(Theme.rowHeight * 4, root.width * 0.6)

            width: Math.min(row.implicitWidth + 2 * Theme.spaceS, maxWidth)
            height: Theme.rowHeight * 0.8
            radius: Theme.radiusChip
            color: Theme.surface
            border.width: Theme.hairline
            border.color: Theme.surfaceHigh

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
                    width: Math.min(implicitWidth, chip.maxWidth - 2 * Theme.spaceS - details.implicitWidth - (close.visible ? close.implicitWidth : 0) - Theme.rowHeight)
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
                        const what = root.goes(chip.modelData.kind);
                        return root.size(chip.modelData.bytes) + (root.editable && what !== "" ? " · " + what : "");
                    }
                    color: Theme.text3
                    font: Theme.hint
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
