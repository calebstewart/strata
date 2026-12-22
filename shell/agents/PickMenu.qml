// A short menu of choices under a control (#98): the model and permission
// mode menus of the status strip and the + new tab. Each entry has a label,
// an optional line saying what it does, a mark on the current one, and the
// warning colour for a choice that lets Claude Code act without asking.
//
// `other` adds a last entry, "Other…", that turns into a field for a value
// typed in full (a full model id); Enter there picks it.
// With no `items`, the menu is that field alone, open for typing, starting
// from `otherText`, under a `heading`: the tab menu's "Open design…" asks
// for a path this way when the session has no designs yet.
//
// Like SessionMenu, it covers the window: a click outside it or Esc closes
// it. ↑ ↓ (or j k) move, Enter picks. It takes the keyboard while open and
// gives it back through `closed`.
import QtQuick
import ".."

Item {
    id: menu

    // [{value, label, about?, warn?}]
    property var items: []
    // The value marked as current.
    property string current: ""
    // The "Other…" entry's placeholder, or "" for none.
    property string other: ""
    // The field's text when it opens, and a line above the entries.
    property string otherText: ""
    property string heading: ""
    // Where it hangs from, in this item's coordinates.
    property point at: Qt.point(0, 0)
    property bool open: false
    property int chosen: 0
    property bool typing: false

    readonly property int count: items.length + (other !== "" ? 1 : 0)

    // A value was picked.
    signal picked(string value)
    // It closed; the keyboard can go back.
    signal closed

    function show(point) {
        at = point;
        typing = items.length === 0 && other !== "";
        otherField.text = otherText;
        chosen = typing ? 0 : Math.max(0, items.findIndex(i => i.value === current));
        open = true;
        if (typing) {
            otherField.cursorPosition = otherField.text.length;
            otherField.forceActiveFocus();
        } else {
            card.forceActiveFocus();
        }
    }

    function close() {
        if (!open)
            return;
        open = false;
        typing = false;
        closed();
    }

    function pick(i) {
        if (i === items.length && other !== "") {
            typing = true;
            otherField.forceActiveFocus();
            return;
        }
        const item = items[i];
        if (!item)
            return;
        close();
        picked(item.value);
    }

    function pickTyped() {
        const value = otherField.text.trim();
        if (value === "")
            return;
        close();
        picked(value);
    }

    visible: open
    anchors.fill: parent
    z: 10

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onPressed: menu.close()
    }

    Rectangle {
        id: card

        x: Math.max(Theme.spaceS, Math.min(menu.at.x, menu.width - width - Theme.spaceS))
        y: Math.max(Theme.spaceS, Math.min(menu.at.y, menu.height - height - Theme.spaceS))
        width: Math.min(Theme.paletteWidth * 0.45, menu.width - 2 * Theme.spaceS)
        height: list.implicitHeight + 2 * Theme.spaceXs
        radius: Theme.radiusCard
        color: Theme.surface
        border.width: Theme.hairline
        border.color: Theme.surfaceHigh

        Keys.onPressed: event => {
            if (event.key === Qt.Key_Escape)
                menu.close();
            else if (event.key === Qt.Key_Up || event.key === Qt.Key_K)
                menu.chosen = (menu.chosen + menu.count - 1) % menu.count;
            else if (event.key === Qt.Key_Down || event.key === Qt.Key_J)
                menu.chosen = (menu.chosen + 1) % menu.count;
            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter || event.key === Qt.Key_Space)
                menu.pick(menu.chosen);
            else
                return;
            event.accepted = true;
        }

        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.LeftButton | Qt.RightButton
        }

        Column {
            id: list

            x: Theme.spaceXs
            y: Theme.spaceXs
            width: parent.width - 2 * Theme.spaceXs

            Text {
                visible: menu.heading !== ""
                width: parent.width
                leftPadding: Theme.spaceM
                rightPadding: Theme.spaceM
                topPadding: Theme.spaceS
                bottomPadding: Theme.spaceXs
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: menu.heading
                color: Theme.text2
                font: Theme.label
            }

            Repeater {
                model: menu.items

                Rectangle {
                    id: entry

                    required property var modelData
                    required property int index

                    width: list.width
                    height: words.implicitHeight + 2 * Theme.spaceS
                    radius: Theme.radiusRow
                    color: menu.chosen === index ? Theme.surfaceHigh : "transparent"

                    Column {
                        id: words

                        x: Theme.spaceM
                        y: Theme.spaceS
                        width: parent.width - 2 * Theme.spaceM
                        spacing: Theme.spaceXs

                        Item {
                            width: parent.width
                            height: label.implicitHeight

                            Text {
                                id: label

                                textFormat: Text.PlainText
                                text: entry.modelData.label
                                color: entry.modelData.warn ? Theme.warn : Theme.foreground
                                font: Theme.body
                            }

                            Text {
                                visible: entry.modelData.value === menu.current
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                textFormat: Text.PlainText
                                text: "✓"
                                color: Theme.accent
                                font: Theme.label
                            }
                        }

                        Text {
                            visible: text !== ""
                            width: parent.width
                            wrapMode: Text.Wrap
                            textFormat: Text.PlainText
                            text: entry.modelData.about ?? ""
                            color: Theme.text2
                            font: Theme.label
                        }
                    }

                    MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        onEntered: menu.chosen = entry.index
                        onClicked: menu.pick(entry.index)
                    }
                }
            }

            // Other…: a field for a value in full.
            Rectangle {
                visible: menu.other !== ""
                width: list.width
                height: otherRow.implicitHeight + 2 * Theme.spaceS
                radius: Theme.radiusRow
                color: menu.chosen === menu.items.length ? Theme.surfaceHigh : "transparent"

                Item {
                    id: otherRow

                    x: Theme.spaceM
                    y: Theme.spaceS
                    width: parent.width - 2 * Theme.spaceM
                    implicitHeight: otherLabel.implicitHeight

                    Text {
                        id: otherLabel

                        visible: !menu.typing
                        textFormat: Text.PlainText
                        text: "Other…"
                        color: Theme.foreground
                        font: Theme.body
                    }

                    TextInput {
                        id: otherField

                        visible: menu.typing
                        anchors.fill: parent
                        clip: true
                        maximumLength: 1024
                        color: Theme.foreground
                        selectionColor: Theme.accent
                        selectedTextColor: Theme.background
                        font: Theme.body

                        Keys.onPressed: event => {
                            if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter)
                                menu.pickTyped();
                            else if (event.key === Qt.Key_Escape)
                                menu.close();
                            else
                                return;
                            event.accepted = true;
                        }

                        Text {
                            visible: !otherField.text
                            textFormat: Text.PlainText
                            text: menu.other
                            color: Theme.text3
                            font: Theme.body
                        }
                    }
                }

                MouseArea {
                    visible: !menu.typing
                    anchors.fill: parent
                    hoverEnabled: true
                    onEntered: menu.chosen = menu.items.length
                    onClicked: menu.pick(menu.items.length)
                }
            }
        }
    }
}
