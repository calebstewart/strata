// The Access card (#291): an app asks "may I…?" (the camera, …) through
// the portal's AccessDialog, and this answers it.
//
// It is drawn as agent requests are (glass, the same buttons) but in the
// accent, not the agents' mauve, and headed by the app's icon and name, so
// it is never taken for an agent. The title, subtitle, body and button
// labels are the frontend's, plain text, never markup.
//
// One card at a time, the oldest dialog first, centred on the dialog's
// monitor ("1 of N" when more wait). It holds the keyboard while shown:
//
//   Enter       allow (deny, with Deny focused); counts only 500 ms after
//               the card appears, and never on auto-repeat, so a stray
//               Enter while typing does not allow
//   Esc         deny (or close an open list first)
//   Tab         move between the choices and the buttons
//   Space       toggle a checkbox, next option of a combo, press a button
//   ← →         a combo's previous or next option
//
// Choices (access.js): a checkbox, a segmented row of up to four options,
// or a list that opens in the card for more.
import Quickshell
import Quickshell.Wayland
import Quickshell.Widgets
import QtQuick
import ".."
import "../agents"
import "access.js" as Access

PanelWindow {
    id: root

    // The `portalDialogs` part.
    required property var dialogs

    // Nothing while strata-core is away: the part keeps its last value
    // then, and a card left up would hold the keyboard with no way to
    // answer.
    readonly property var queue: StrataState.connected ? Access.queue(dialogs) : []
    readonly property var dialog: queue[0] ?? null
    readonly property var body: dialog?.body ?? ({})
    readonly property var choices: body.choices ?? []
    readonly property int dialogId: dialog?.id ?? -1

    property var values: ({})
    property bool armed: false
    property bool answering: false
    // Which control has the keyboard: a choice's index, then Allow
    // (choices.length) and Deny (choices.length + 1); -1 is none.
    property int focusIndex: -1
    // The list choice that is open, or -1.
    property int openList: -1

    readonly property int grantIndex: choices.length
    readonly property int denyIndex: choices.length + 1

    readonly property var entry: dialog && dialog.appId ? DesktopEntries.byId(dialog.appId) ?? DesktopEntries.heuristicLookup(dialog.appId) : null
    readonly property var head: Access.header(entry?.name ?? "", dialog?.appId ?? "")

    onDialogIdChanged: reset()

    // A new dialog starts fresh and unarmed. Also after a resync: a
    // restarted strata-core may list another dialog under an old id.
    function reset() {
        values = Access.initialValues(body);
        armed = false;
        answering = false;
        focusIndex = -1;
        openList = -1;
        if (dialog) {
            arming.restart();
            keys.forceActiveFocus();
        }
    }

    Connections {
        target: StrataState
        function onResynced() {
            root.reset();
        }
    }

    function answer(granted) {
        if (!dialog || answering)
            return;
        answering = true;
        const params = Access.answer(dialog.id, granted, values);
        StrataState.call("portal.dialog.answer", params, err => {
            answering = false;
            if (err)
                console.warn("strata: portal.dialog.answer failed:", JSON.stringify(err));
        });
    }

    function activate(index) {
        if (index === grantIndex)
            answer(true);
        else if (index === denyIndex)
            answer(false);
        else if (index >= 0 && index < choices.length) {
            const c = choices[index];
            if (Access.kindOf(c) === "list")
                openList = openList === index ? -1 : index;
            else
                values = Access.stepped(values, c, 1);
        }
    }

    function handleKey(event) {
        const key = event.key;
        if (key === Qt.Key_Escape) {
            if (openList >= 0)
                openList = -1;
            else
                answer(false);
        } else if (key === Qt.Key_Return || key === Qt.Key_Enter) {
            if (openList >= 0)
                openList = -1;
            else if (focusIndex === denyIndex)
                answer(false);
            else if (armed && !event.isAutoRepeat)
                answer(true);
        } else if (key === Qt.Key_Tab || key === Qt.Key_Backtab) {
            const n = choices.length + 2;
            const step = key === Qt.Key_Backtab || (event.modifiers & Qt.ShiftModifier) ? -1 : 1;
            openList = -1;
            focusIndex = focusIndex < 0 ? (step > 0 ? 0 : n - 1) : (focusIndex + step + n) % n;
        } else if (key === Qt.Key_Space) {
            if (!event.isAutoRepeat)
                activate(focusIndex);
        } else if ((key === Qt.Key_Left || key === Qt.Key_Right || key === Qt.Key_Up || key === Qt.Key_Down) && focusIndex >= 0 && focusIndex < choices.length) {
            const c = choices[focusIndex];
            if (Access.kindOf(c) !== "checkbox")
                values = Access.stepped(values, c, key === Qt.Key_Left || key === Qt.Key_Up ? -1 : 1);
        } else {
            return;
        }
        event.accepted = true;
    }

    Timer {
        id: arming

        interval: 500
        onTriggered: root.armed = true
    }

    screen: Quickshell.screens.find(s => s.name === root.dialog?.monitor) ?? FocusedScreen.screen
    visible: dialog !== null
    color: "transparent"
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-portal"
    WlrLayershell.keyboardFocus: visible ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
    // No anchors: the compositor centres it. Room around the card for its
    // shadow.
    implicitWidth: card.width + 2 * card.shadowRoom
    implicitHeight: card.height + 2 * card.shadowRoom

    // Holds the keyboard while a card is up.
    Item {
        id: keys

        anchors.fill: parent
        focus: true
        Keys.onPressed: event => root.handleKey(event)

        GlassPanel {
            id: card

            x: shadowRoom
            y: shadowRoom
            width: Math.min(Theme.paletteWidth * 0.75, (root.screen?.width ?? 1200) - 2 * Theme.spaceXl)
            height: content.implicitHeight + 2 * Theme.spaceL
            radius: Theme.radiusCard
            border.color: Qt.alpha(Theme.accent, 0.6)

            Text {
                visible: root.queue.length > 1
                anchors.top: parent.top
                anchors.right: parent.right
                anchors.margins: Theme.spaceM
                textFormat: Text.PlainText
                text: "1 of " + root.queue.length
                color: Theme.text3
                font: Theme.hint
            }

            Column {
                id: content

                x: Theme.spaceL
                y: Theme.spaceL
                width: parent.width - 2 * x
                spacing: Theme.spaceS

                // Who asks: the app's icon and name.
                Row {
                    spacing: Theme.spaceS
                    width: parent.width

                    AppIcon {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.tileIconSize
                        height: width
                        name: root.head.name
                        icons: [root.entry?.icon ?? "", root.body.icon ?? ""]
                    }

                    Column {
                        anchors.verticalCenter: parent.verticalCenter
                        width: parent.width - Theme.tileIconSize - parent.spacing

                        Text {
                            width: parent.width
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: root.head.name
                            color: root.head.known ? Theme.accent : Theme.text3
                            font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
                        }
                        Text {
                            visible: root.head.appId !== ""
                            width: parent.width
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: root.head.appId
                            color: Theme.text3
                            font: Theme.hint
                        }
                    }
                }

                Text {
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: root.body.title ?? ""
                    color: Theme.foreground
                    font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
                }
                Text {
                    visible: text !== ""
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: root.body.subtitle ?? ""
                    color: Theme.text2
                    font: Theme.label
                }
                Text {
                    visible: text !== ""
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: root.body.body ?? ""
                    color: Theme.text3
                    font: Theme.hint
                }

                Repeater {
                    model: root.choices

                    Column {
                        id: choice

                        required property var modelData
                        required property int index
                        readonly property string kind: Access.kindOf(modelData)
                        readonly property string value: root.values[modelData.id] ?? ""
                        readonly property bool focused: root.focusIndex === index

                        width: content.width
                        spacing: Theme.spaceXs

                        // A checkbox: the box and its label.
                        Row {
                            visible: choice.kind === "checkbox"
                            spacing: Theme.spaceS

                            Rectangle {
                                anchors.verticalCenter: parent.verticalCenter
                                width: Theme.iconSize
                                height: width
                                radius: Theme.radiusChip
                                color: choice.value === "true" ? Theme.accent : "transparent"
                                border.width: choice.focused ? 2 * Theme.hairline : Theme.hairline
                                border.color: choice.focused || choice.value === "true" ? Theme.accent : Theme.subtle

                                Text {
                                    anchors.centerIn: parent
                                    visible: choice.value === "true"
                                    text: "✓"
                                    color: Theme.background
                                    font: Theme.hint
                                }
                            }
                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                textFormat: Text.PlainText
                                text: choice.modelData.label ?? ""
                                color: Theme.text2
                                font: Theme.label
                            }

                            TapHandler {
                                onTapped: root.values = Access.toggled(root.values, choice.modelData.id)
                            }
                        }

                        // A combo: its label, then the options.
                        Row {
                            visible: choice.kind !== "checkbox"
                            spacing: Theme.spaceS

                            Text {
                                anchors.verticalCenter: parent.verticalCenter
                                textFormat: Text.PlainText
                                text: choice.modelData.label ?? ""
                                color: Theme.text2
                                font: Theme.label
                            }

                            // Up to four: all of them, side by side.
                            Rectangle {
                                visible: choice.kind === "segments"
                                width: segments.implicitWidth + 2 * border.width
                                height: segments.implicitHeight + 2 * border.width
                                radius: Theme.radiusRow
                                color: "transparent"
                                border.width: choice.focused ? 2 * Theme.hairline : Theme.hairline
                                border.color: choice.focused ? Theme.accent : Theme.surfaceHigh

                                Row {
                                    id: segments

                                    x: parent.border.width
                                    y: parent.border.width

                                    Repeater {
                                        model: choice.modelData.options ?? []

                                        Rectangle {
                                            required property var modelData

                                            width: optionText.implicitWidth + 2 * Theme.spaceS
                                            height: optionText.implicitHeight + Theme.spaceXs * 2
                                            radius: Theme.radiusRow - Theme.hairline
                                            color: choice.value === modelData.id ? Theme.surfaceHigh : "transparent"

                                            Text {
                                                id: optionText

                                                anchors.centerIn: parent
                                                textFormat: Text.PlainText
                                                text: parent.modelData.label ?? ""
                                                color: choice.value === parent.modelData.id ? Theme.foreground : Theme.text2
                                                font: Theme.label
                                            }

                                            TapHandler {
                                                onTapped: root.values = Access.picked(root.values, choice.modelData.id, parent.modelData.id)
                                            }
                                        }
                                    }
                                }
                            }

                            // More: the chosen one, which opens the list.
                            Rectangle {
                                visible: choice.kind === "list"
                                width: listText.implicitWidth + 2 * Theme.spaceM
                                height: listText.implicitHeight + 2 * Theme.spaceXs
                                radius: Theme.radiusRow
                                color: "transparent"
                                border.width: choice.focused ? 2 * Theme.hairline : Theme.hairline
                                border.color: choice.focused ? Theme.accent : Theme.surfaceHigh

                                Text {
                                    id: listText

                                    anchors.centerIn: parent
                                    textFormat: Text.PlainText
                                    text: Access.optionLabel(choice.modelData, choice.value) + "  ▾"
                                    color: Theme.foreground
                                    font: Theme.label
                                }

                                TapHandler {
                                    onTapped: root.openList = root.openList === choice.index ? -1 : choice.index
                                }
                            }
                        }

                        // The open list.
                        Rectangle {
                            visible: choice.kind === "list" && root.openList === choice.index
                            width: parent.width
                            height: visible ? listColumn.implicitHeight + 2 * Theme.spaceXs : 0
                            radius: Theme.radiusRow
                            color: Theme.surface
                            border.width: Theme.hairline
                            border.color: Theme.surfaceHigh

                            Column {
                                id: listColumn

                                x: Theme.spaceXs
                                y: Theme.spaceXs
                                width: parent.width - 2 * x

                                Repeater {
                                    model: choice.kind === "list" ? choice.modelData.options : []

                                    Rectangle {
                                        required property var modelData

                                        width: listColumn.width
                                        height: Theme.rowHeight
                                        radius: Theme.radiusChip
                                        color: choice.value === modelData.id ? Theme.surfaceHigh : "transparent"

                                        Text {
                                            anchors.verticalCenter: parent.verticalCenter
                                            x: Theme.spaceS
                                            width: parent.width - 2 * x
                                            elide: Text.ElideRight
                                            textFormat: Text.PlainText
                                            text: parent.modelData.label ?? ""
                                            color: choice.value === parent.modelData.id ? Theme.foreground : Theme.text2
                                            font: Theme.label
                                        }

                                        TapHandler {
                                            onTapped: {
                                                root.values = Access.picked(root.values, choice.modelData.id, parent.modelData.id);
                                                root.openList = -1;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                Item {
                    width: parent.width
                    height: buttons.height + Theme.spaceXs

                    Row {
                        id: buttons

                        y: Theme.spaceXs
                        spacing: Theme.spaceS

                        FocusRing {
                            on: root.focusIndex === root.grantIndex
                            ChatButton {
                                label: root.body.grantLabel || "Allow"
                                primary: true
                                tone: Theme.accent
                                available: !root.answering
                                onClicked: root.answer(true)
                            }
                        }
                        FocusRing {
                            on: root.focusIndex === root.denyIndex
                            ChatButton {
                                label: root.body.denyLabel || "Deny"
                                tone: Theme.accent
                                available: !root.answering
                                onClicked: root.answer(false)
                            }
                        }
                    }

                    Text {
                        anchors.right: parent.right
                        anchors.verticalCenter: buttons.verticalCenter
                        textFormat: Text.PlainText
                        text: "Enter allows · Esc denies"
                        color: root.armed ? Theme.text2 : Theme.text3
                        font: Theme.hint
                    }
                }
            }
        }
    }

    // A button with the keyboard: an accent outline around it.
    component FocusRing: Item {
        property bool on: false
        default property alias inner: holder.data

        implicitWidth: holder.childrenRect.width
        implicitHeight: holder.childrenRect.height

        Item {
            id: holder

            anchors.fill: parent
        }
        Rectangle {
            visible: parent.on
            anchors.fill: parent
            anchors.margins: -2 * Theme.hairline
            radius: Theme.radiusRow + 2 * Theme.hairline
            color: "transparent"
            border.width: 2 * Theme.hairline
            border.color: Theme.accent
        }
    }

    // The app's icon: the desktop entry's, else the frontend's `icon`, else
    // the name's first letter.
    component AppIcon: ClippingRectangle {
        id: icon

        property string name: ""
        property var icons: []
        // A themed name or an absolute path.
        readonly property var candidates: icons.filter(s => s).map(s => s.startsWith("/") ? "file://" + s : Quickshell.iconPath(s, true)).filter(s => s)
        property int attempt: 0
        onCandidatesChanged: attempt = 0

        radius: Theme.radiusRow
        color: picture.status === Image.Ready ? "transparent" : Theme.surfaceHigh

        Image {
            id: picture

            anchors.fill: parent
            source: icon.candidates[icon.attempt] ?? ""
            sourceSize.width: width
            sourceSize.height: height
            fillMode: Image.PreserveAspectFit
            asynchronous: true
            visible: status === Image.Ready
            onStatusChanged: {
                if (status === Image.Error && icon.attempt < icon.candidates.length)
                    icon.attempt++;
            }
        }
        Text {
            anchors.centerIn: parent
            visible: picture.status !== Image.Ready
            text: (icon.name || "?").charAt(0).toUpperCase()
            textFormat: Text.PlainText
            color: Theme.accent
            font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
        }
    }
}
