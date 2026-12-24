// An external tile asking to be shown (#367), under the overlay's tiles
// (SystemTiles): the tile's icon, "<App> wants a tile: “<label>”", its app
// id and kind, and Deny and Allow. The answer goes out as
// `answered(allow)`; strata-core stores it (tiles.approve), so the row
// goes and, if allowed, the tile takes a slot.
//
// `request` is one of the `tiles` part's `requests`: { key, app, id, kind,
// label, glyph, glyphPath, icon, items }. `host` is the overlay
// (Overlay.qml) or null: a press holds the shade through a release of the
// key.
import QtQuick
import ".."

Rectangle {
    id: row

    property var request: ({})
    property string appName
    property string iconImage
    property var host: null

    signal answered(bool allow)

    readonly property string kindText: {
        switch (request.kind) {
        case "toggle":
            return request.items ? "toggle with a menu" : "toggle";
        case "menu":
            return "menu";
        case "button":
            return "button";
        case "slider":
            return "slider";
        default:
            return "information only";
        }
    }

    implicitHeight: Math.max(Theme.tileIconSize, texts.implicitHeight) + 2 * Theme.spaceS
    radius: Theme.radiusCard
    color: Qt.alpha(Theme.surfaceHigh, 0.6)
    border.width: Theme.hairline
    border.color: Qt.alpha(Theme.accent, 0.45)

    TileIcon {
        id: icon

        anchors {
            left: parent.left
            leftMargin: Theme.spaceM
            verticalCenter: parent.verticalCenter
        }
        glyph: row.request.glyph ?? ""
        glyphPath: row.request.glyphPath ?? ""
        image: row.iconImage
    }

    Column {
        id: texts

        anchors {
            left: icon.right
            leftMargin: Theme.spaceS
            right: buttons.left
            rightMargin: Theme.spaceS
            verticalCenter: parent.verticalCenter
        }

        Text {
            objectName: "requestTitle"
            width: parent.width
            textFormat: Text.PlainText
            text: row.appName + " wants a tile: “" + (row.request.label || row.request.id || "") + "”"
            font: Theme.body
            color: Theme.foreground
            elide: Text.ElideRight
        }
        Text {
            width: parent.width
            textFormat: Text.PlainText
            text: (row.request.app ?? "") + " · " + row.kindText
            font: Theme.hint
            color: Theme.text3
            elide: Text.ElideRight
        }
    }

    Row {
        id: buttons

        anchors {
            right: parent.right
            rightMargin: Theme.spaceM
            verticalCenter: parent.verticalCenter
        }
        spacing: Theme.spaceS

        RequestButton {
            objectName: "denyButton"
            text: "Deny"
            onClicked: row.answered(false)
        }
        RequestButton {
            objectName: "allowButton"
            text: "Allow"
            primary: true
            onClicked: row.answered(true)
        }
    }

    component RequestButton: Rectangle {
        id: button

        property string text
        property bool primary: false

        signal clicked

        implicitWidth: label.implicitWidth + 2 * Theme.spaceM
        implicitHeight: label.implicitHeight + Theme.spaceS + Theme.spaceXs
        radius: Theme.radiusRow
        color: {
            if (primary)
                return area.pressed ? Qt.darker(Theme.accent, 1.18) : area.containsMouse ? Theme.hovered(Theme.accent) : Theme.accent;
            return area.pressed || area.containsMouse ? Qt.alpha(Theme.muted, 0.75) : "transparent";
        }
        border.width: primary ? 0 : Theme.hairline
        border.color: Theme.subtle

        Text {
            id: label

            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: button.text
            font: Theme.label
            color: button.primary ? Theme.background : Theme.foreground
        }

        MouseArea {
            id: area

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onPressed: row.host?.pointerPressed()
            onReleased: row.host?.pointerReleased()
            onCanceled: row.host?.pointerReleased()
            onClicked: {
                row.host?.interact();
                button.clicked();
            }
        }
    }
}
