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
//
// App shortcuts (#293) use the same card: a `shortcuts` dialog lists the
// shortcuts an app asks for (shortcuts.js), each with a checkbox, its
// description and its key. A key some bind already has is shown as taken
// and cannot be ticked. On a shortcut:
//
//   Space       tick or untick it
//   Enter       change its key: the next key pressed (with its modifiers)
//               is the new one, checked with strata-core; Esc keeps the old
//
// While a key is being taken, Hyprland is in an empty submap
// (`shortcuts.capture`), so Super+Q and the like reach the card.
//
// An app running in the background (#297) uses it too: a `background`
// dialog asks about an app the portal found running with no window, with
// three buttons (background.js): Always allow, This time, Stop it. It comes
// unasked, and Stop it kills the app, so "This time" has the keyboard when
// it appears and Esc picks it:
//
//   Enter       the focused button (500 ms after the card appears)
//   Space       the focused button
//   Esc         this time
//   Tab         move between the buttons
//
// Hyprland's own dialogs (#456) use it too: a `hyprland` dialog is one
// Hyprland asked through strata's stand-in hyprland-dialog, with its
// buttons (hyprdialog.js). One about a window that stopped responding is
// worded as strata words things, Force quit and Wait, with the keyboard on
// Wait; any other shows Hyprland's title, text (bold, italics and line
// breaks kept) and buttons, none focused:
//
//   Enter       the focused button (500 ms after the card appears)
//   Space       the focused button
//   Esc         Wait (not responding), else close with no button
//   Tab         move between the buttons
//
// An app's permissions on one card (Permissions1) use it too: a
// `permissions` dialog lists the grants an app asks for (permissions.js),
// each with a checkbox, its name and its own card's lines, and those it
// has already, locked. Its buttons are Allow N, Deny all and Not now. Not
// now stores nothing, so Esc is Not now:
//
//   Space       tick or untick a row, or press a button
//   Enter       the focused button, else Allow (500 ms after the card
//               appears)
//   Esc         not now
//   Tab, ↑ ↓    move between the rows and the buttons
//
// One exclusive card at a time with the polkit card (#359): this one waits
// while an older polkit request shows (polkit.js), and comes up fresh, not
// armed, when it is gone.
//
// The card tells strata-core what it has (dialogs.js, `acks`): every
// dialog in its queue is taken (`portal.dialog.shown`), also one waiting
// its turn or under the lock, and the one on screen is said to be
// (`portal.dialog.visible`). A card that failed to load takes nothing, so
// the dialog times out as with no shell.
import Quickshell
import Quickshell.Wayland
import Quickshell.Widgets
import QtQuick
import ".."
import "../agents"
import "access.js" as Access
import "background.js" as Background
import "dialogs.js" as Dialogs
import "hyprdialog.js" as HyprDialog
import "permissions.js" as Batch
import "shortcuts.js" as Shortcuts
import "../polkit/polkit.js" as Polkit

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
    // An app's global shortcuts (#293), not an Access dialog.
    readonly property bool isShortcuts: dialog?.kind === "shortcuts"
    // An app running in the background (#297), not an Access dialog.
    readonly property bool isBackground: dialog?.kind === "background"
    // One of Hyprland's dialogs (#456), not a portal's.
    readonly property bool isHyprland: dialog?.kind === "hyprland"
    // An app's permissions on one card (Permissions1).
    readonly property bool isPermissions: dialog?.kind === "permissions"
    readonly property var hyprButtons: isHyprland ? HyprDialog.buttons(body) : []
    readonly property var choices: isShortcuts || isBackground || isHyprland || isPermissions ? [] : body.choices ?? []
    readonly property int dialogId: dialog?.id ?? -1
    // An older polkit request has the screen (#359).
    readonly property bool waiting: Polkit.portalWaits(dialog, Polkit.queue(StrataState.parts.polkit), StrataState.parts.notifications?.locked === true)

    // On screen: shown, not behind the lock.
    readonly property int onScreenId: visible && dialog && StrataState.parts.notifications?.locked !== true ? dialog.id : -1
    // What was said to strata-core (dialogs.js, `acks`).
    property var acked: ({})

    function ack() {
        const result = Dialogs.acks(queue.map(d => d.id), onScreenId, acked);
        acked = result.acked;
        for (const c of result.calls)
            StrataState.call(c.method, c.params, err => {
                if (err)
                    console.warn("strata: " + c.method + " failed:", JSON.stringify(err));
            });
    }

    // Once the bindings have settled: a new queue moves `visible` and
    // `waiting` too.
    onQueueChanged: Qt.callLater(ack)
    onOnScreenIdChanged: Qt.callLater(ack)
    Component.onCompleted: Qt.callLater(ack)

    property var values: ({})
    // A shortcuts dialog's rows (shortcuts.js).
    property var rows: []
    // A permissions dialog's rows (permissions.js), and those locked.
    property var grantRows: []
    readonly property var lockedRows: isPermissions ? Batch.lockedRows(body) : []
    readonly property var batchButtons: isPermissions ? Batch.buttons(grantRows) : []
    property bool armed: false
    property bool answering: false
    // Which control has the keyboard: a choice's (or shortcut's) index,
    // then Allow and Deny; -1 is none.
    property int focusIndex: -1
    // The list choice that is open, or -1.
    property int openList: -1
    // The shortcut whose new key is being taken, or -1, and what is held.
    property int capturing: -1
    property int heldMods: 0

    readonly property int itemCount: isShortcuts ? rows.length : isPermissions ? grantRows.length : choices.length
    readonly property int grantIndex: itemCount
    readonly property int denyIndex: itemCount + 1

    readonly property var entry: dialog && dialog.appId ? DesktopEntries.byId(dialog.appId) ?? DesktopEntries.heuristicLookup(dialog.appId) : null
    // A background dialog names the app as the frontend does when no
    // desktop entry does.
    readonly property var head: isHyprland ? HyprDialog.header(body, entry?.name ?? "") : Access.header(entry?.name || (isBackground ? body.name ?? "" : ""), dialog?.appId ?? "")

    readonly property string title: isHyprland ? HyprDialog.title(body, head.name) : isShortcuts ? head.name + " wants keys that work everywhere" : isBackground ? Background.title(head.name) : body.title ?? ""
    readonly property string subtitle: isHyprland ? HyprDialog.subtitle(body) : isShortcuts ? "They work in every project, even when " + head.name + " is not focused." : isBackground ? Background.subtitle : body.subtitle ?? ""
    readonly property string bodyText: isHyprland ? HyprDialog.bodyText(body) : isShortcuts ? (body.persistent === false ? "This app has no id, so these last only until it quits." : "") : isBackground ? "" : body.body ?? ""
    // That a denial is not enforced (#588). The other kinds have none: a
    // `permissions` dialog says it on each row.
    readonly property string advisoryNote: dialog?.kind === "access" ? Access.advisoryNote(body) : ""
    readonly property string grantLabel: isShortcuts ? (Shortcuts.allowed(rows) > 0 ? "Allow " + Shortcuts.allowed(rows) : "Allow none") : body.grantLabel || "Allow"

    onDialogIdChanged: reset()

    // A new dialog starts fresh and unarmed. Also after a resync: a
    // restarted strata-core may list another dialog under an old id.
    function reset() {
        endCapture();
        values = Access.initialValues(body);
        rows = isShortcuts ? Shortcuts.initialRows(body) : [];
        grantRows = isPermissions ? Batch.initialRows(body) : [];
        armed = false;
        answering = false;
        focusIndex = isBackground ? Background.firstFocus : isHyprland ? HyprDialog.firstFocus(body) : -1;
        openList = -1;
        if (dialog) {
            arming.restart();
            keys.forceActiveFocus();
        }
    }

    function startCapture(index) {
        if (index < 0 || index >= rows.length || answering)
            return;
        capturing = index;
        heldMods = 0;
        focusIndex = index;
        StrataState.call("shortcuts.capture", { on: true }, err => {
            if (err)
                console.warn("strata: shortcuts.capture failed:", JSON.stringify(err));
        });
    }

    function endCapture() {
        if (capturing < 0)
            return;
        capturing = -1;
        heldMods = 0;
        StrataState.call("shortcuts.capture", { on: false }, err => {
            if (err)
                console.warn("strata: shortcuts.capture failed:", JSON.stringify(err));
        });
    }

    // A key while one is being taken: modifiers are shown as they are held,
    // Esc keeps the old key, anything else is checked with strata-core.
    function captureKey(event) {
        const c = Shortcuts.captured(event.key, event.modifiers);
        if (c.cancel) {
            endCapture();
            return;
        }
        if (!c.done) {
            heldMods = event.modifiers;
            return;
        }
        const index = capturing;
        const id = dialogId;
        endCapture();
        if (!c.key) {
            rows = Shortcuts.withKey(rows, index, { problem: "unreadable" });
            return;
        }
        StrataState.call("shortcuts.check", { key: c.key }, (err, checked) => {
            if (err || id !== root.dialogId)
                return;
            root.rows = Shortcuts.withKey(root.rows, index, checked);
        });
    }

    Connections {
        target: StrataState
        // Also a strata-core that restarted, with new dialogs under old ids:
        // each is taken again.
        function onResynced() {
            root.reset();
            root.acked = {};
            Qt.callLater(root.ack);
        }
        // strata-core left the capture submap on its own (no key in time):
        // the old key stays, and keys go to the card again.
        function onEvent(method, params) {
            if (method === "shortcuts.captureEnded" && root.capturing >= 0) {
                root.capturing = -1;
                root.heldMods = 0;
            }
        }
    }

    function answer(granted) {
        if (!dialog || answering)
            return;
        endCapture();
        answering = true;
        const params = isShortcuts ? Shortcuts.answer(dialog.id, granted, rows) : Access.answer(dialog.id, granted, values);
        StrataState.call("portal.dialog.answer", params, err => {
            answering = false;
            if (err)
                console.warn("strata: portal.dialog.answer failed:", JSON.stringify(err));
        });
    }

    // A background dialog's answer: Background.forbid, allow or once.
    function answerBackground(result) {
        if (!dialog || answering)
            return;
        answering = true;
        StrataState.call("portal.dialog.answer", Background.answer(dialog.id, result), err => {
            answering = false;
            if (err)
                console.warn("strata: portal.dialog.answer failed:", JSON.stringify(err));
        });
    }

    // A permissions dialog's answer: Batch.allow, deny or dismiss.
    function answerPermissions(result) {
        if (!dialog || answering)
            return;
        answering = true;
        StrataState.call("portal.dialog.answer", Batch.answer(dialog.id, result, grantRows), err => {
            answering = false;
            if (err)
                console.warn("strata: portal.dialog.answer failed:", JSON.stringify(err));
        });
    }

    function permissionsKey(event) {
        const key = event.key;
        const shift = (event.modifiers & Qt.ShiftModifier) !== 0;
        const name = key === Qt.Key_Escape ? "escape" : key === Qt.Key_Backtab || (key === Qt.Key_Tab && shift) ? "backtab" : key === Qt.Key_Tab ? "tab" : key === Qt.Key_Return || key === Qt.Key_Enter ? "enter" : key === Qt.Key_Space ? "space" : key === Qt.Key_Up ? "up" : key === Qt.Key_Down ? "down" : "";
        if (name === "")
            return;
        const r = Batch.key(name, focusIndex, grantRows, armed, event.isAutoRepeat);
        focusIndex = r.focus;
        grantRows = r.rows;
        if (r.result !== null)
            answerPermissions(r.result);
        event.accepted = true;
    }

    // A Hyprland dialog's answer: a button's index (Hyprland's), or
    // "close" for none.
    function answerHyprland(result) {
        if (!dialog || answering)
            return;
        answering = true;
        const params = result === "close" ? HyprDialog.closed(dialog.id) : HyprDialog.answer(dialog.id, result);
        StrataState.call("portal.dialog.answer", params, err => {
            answering = false;
            if (err)
                console.warn("strata: portal.dialog.answer failed:", JSON.stringify(err));
        });
    }

    function hyprlandKey(event) {
        const key = event.key;
        const shift = (event.modifiers & Qt.ShiftModifier) !== 0;
        const name = key === Qt.Key_Escape ? "escape" : key === Qt.Key_Backtab || (key === Qt.Key_Tab && shift) ? "backtab" : key === Qt.Key_Tab ? "tab" : key === Qt.Key_Return || key === Qt.Key_Enter ? "enter" : key === Qt.Key_Space ? "space" : "";
        if (name === "")
            return;
        const r = HyprDialog.key(body, name, focusIndex, armed, event.isAutoRepeat);
        focusIndex = r.focus;
        if (r.result !== null)
            answerHyprland(r.result);
        event.accepted = true;
    }

    function backgroundKey(event) {
        const key = event.key;
        const shift = (event.modifiers & Qt.ShiftModifier) !== 0;
        const name = key === Qt.Key_Escape ? "escape" : key === Qt.Key_Backtab || (key === Qt.Key_Tab && shift) ? "backtab" : key === Qt.Key_Tab ? "tab" : key === Qt.Key_Return || key === Qt.Key_Enter ? "enter" : key === Qt.Key_Space ? "space" : "";
        if (name === "")
            return;
        const r = Background.key(name, focusIndex, armed, event.isAutoRepeat);
        focusIndex = r.focus;
        if (r.result !== null)
            answerBackground(r.result);
        event.accepted = true;
    }

    function activate(index) {
        if (index === grantIndex)
            answer(true);
        else if (index === denyIndex)
            answer(false);
        else if (isShortcuts && index >= 0 && index < rows.length)
            rows = Shortcuts.toggled(rows, index);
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
        if (isBackground) {
            backgroundKey(event);
            return;
        }
        if (isHyprland) {
            hyprlandKey(event);
            return;
        }
        if (isPermissions) {
            permissionsKey(event);
            return;
        }
        if (capturing >= 0) {
            if (!event.isAutoRepeat)
                captureKey(event);
            event.accepted = true;
            return;
        }
        if (isShortcuts && (key === Qt.Key_Return || key === Qt.Key_Enter) && focusIndex >= 0 && focusIndex < rows.length) {
            if (!event.isAutoRepeat)
                startCapture(focusIndex);
            event.accepted = true;
            return;
        }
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
            const n = itemCount + 2;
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
    visible: dialog !== null && !waiting
    // Back from waiting: armed again only after the delay, so an Enter
    // meant for the polkit card does not allow.
    onWaitingChanged: if (!waiting && dialog) {
        armed = false;
        arming.restart();
        keys.forceActiveFocus();
    }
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
                        icons: [root.entry?.icon ?? "", root.isHyprland ? (root.body.window ? "" : "hyprland") : root.body.icon ?? ""]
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
                    text: root.title
                    color: Theme.foreground
                    font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
                }
                Text {
                    visible: text !== ""
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: root.subtitle
                    color: Theme.text2
                    font: Theme.label
                }
                Text {
                    visible: text !== ""
                    width: parent.width
                    wrapMode: Text.Wrap
                    // Hyprland's text keeps its bold, italics and breaks
                    // (hyprdialog.js escapes the rest); all else is plain.
                    textFormat: root.isHyprland ? Text.StyledText : Text.PlainText
                    text: root.bodyText
                    color: Theme.text3
                    font: Theme.hint
                }

                Text {
                    visible: text !== ""
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: root.advisoryNote
                    color: Theme.text3
                    font: Theme.hint
                }

                // A shortcuts dialog: a row per shortcut.
                Repeater {
                    model: root.isShortcuts ? root.rows : []

                    Rectangle {
                        id: shortcut

                        required property var modelData
                        required property int index
                        readonly property bool focused: root.focusIndex === index
                        readonly property bool taking: root.capturing === index
                        readonly property bool blocked: modelData.problem !== ""

                        width: content.width
                        height: Math.max(Theme.rowHeight, shortcutText.implicitHeight + 2 * Theme.spaceXs)
                        radius: Theme.radiusRow
                        color: focused ? Theme.surfaceHigh : "transparent"

                        Rectangle {
                            id: tick

                            anchors.left: parent.left
                            anchors.leftMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            width: Theme.iconSize
                            height: width
                            radius: Theme.radiusChip
                            color: shortcut.modelData.on ? Theme.accent : "transparent"
                            opacity: shortcut.blocked ? 0.5 : 1
                            border.width: Theme.hairline
                            border.color: shortcut.modelData.on ? Theme.accent : Theme.subtle

                            Text {
                                anchors.centerIn: parent
                                visible: shortcut.modelData.on
                                text: "✓"
                                color: Theme.background
                                font: Theme.hint
                            }

                            TapHandler {
                                onTapped: {
                                    root.focusIndex = shortcut.index;
                                    root.rows = Shortcuts.toggled(root.rows, shortcut.index);
                                }
                            }
                        }

                        Column {
                            id: shortcutText

                            anchors.left: tick.right
                            anchors.leftMargin: Theme.spaceS
                            anchors.right: keyChip.left
                            anchors.rightMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter

                            Text {
                                width: parent.width
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                text: shortcut.modelData.description
                                color: Theme.foreground
                                font: Theme.label
                            }
                            Text {
                                visible: text !== ""
                                width: parent.width
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                text: shortcut.taking ? "Press the new key · Esc keeps the old" : Shortcuts.note(shortcut.modelData)
                                color: shortcut.blocked && !shortcut.taking ? Theme.error : Theme.text3
                                font: Theme.hint
                            }
                        }

                        // The key: the one it will have, what is held while
                        // one is taken, or "no key".
                        Rectangle {
                            id: keyChip

                            anchors.right: parent.right
                            anchors.rightMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            width: keyText.implicitWidth + 2 * Theme.spaceS
                            height: keyText.implicitHeight + 2 * Theme.spaceXs
                            radius: Theme.radiusChip
                            color: Theme.background
                            border.width: shortcut.taking ? 2 * Theme.hairline : Theme.hairline
                            border.color: shortcut.taking ? Theme.accent : shortcut.blocked ? Theme.error : Theme.muted

                            Text {
                                id: keyText

                                anchors.centerIn: parent
                                textFormat: Text.PlainText
                                text: shortcut.taking ? Shortcuts.held(root.heldMods) : shortcut.modelData.display || "no key"
                                color: shortcut.taking ? Theme.accent : shortcut.blocked ? Theme.error : shortcut.modelData.display ? Theme.foreground : Theme.text3
                                font: Theme.hint
                            }

                            TapHandler {
                                onTapped: root.startCapture(shortcut.index)
                            }
                        }
                    }
                }

                // A permissions dialog: a row per grant asked for.
                Repeater {
                    model: root.isPermissions ? root.grantRows : []

                    Rectangle {
                        id: grantRow

                        required property var modelData
                        required property int index
                        readonly property bool focused: root.focusIndex === index

                        width: content.width
                        height: grantText.implicitHeight + 2 * Theme.spaceXs
                        radius: Theme.radiusRow
                        color: focused ? Theme.surfaceHigh : "transparent"

                        Rectangle {
                            id: grantTick

                            anchors.left: parent.left
                            anchors.leftMargin: Theme.spaceS
                            y: Theme.spaceXs + Theme.hairline
                            width: Theme.iconSize
                            height: width
                            radius: Theme.radiusChip
                            color: grantRow.modelData.on ? Theme.accent : "transparent"
                            border.width: Theme.hairline
                            border.color: grantRow.modelData.on ? Theme.accent : Theme.subtle

                            Text {
                                anchors.centerIn: parent
                                visible: grantRow.modelData.on
                                text: "✓"
                                color: Theme.background
                                font: Theme.hint
                            }
                        }

                        TapHandler {
                            onTapped: {
                                root.focusIndex = grantRow.index;
                                root.grantRows = Batch.toggled(root.grantRows, grantRow.index);
                            }
                        }

                        Column {
                            id: grantText

                            anchors.left: grantTick.right
                            anchors.leftMargin: Theme.spaceS
                            anchors.right: parent.right
                            anchors.rightMargin: Theme.spaceS
                            y: Theme.spaceXs

                            Text {
                                width: parent.width
                                elide: Text.ElideRight
                                textFormat: Text.PlainText
                                text: grantRow.modelData.name
                                color: Theme.foreground
                                font: Theme.label
                            }
                            Repeater {
                                model: grantRow.modelData.lines

                                Text {
                                    required property var modelData

                                    width: grantText.width
                                    wrapMode: Text.Wrap
                                    textFormat: Text.PlainText
                                    text: "· " + modelData
                                    color: Theme.text2
                                    font: Theme.hint
                                }
                            }
                            Text {
                                visible: text !== ""
                                width: parent.width
                                wrapMode: Text.Wrap
                                textFormat: Text.PlainText
                                text: Access.advisoryNote(grantRow.modelData)
                                color: Theme.text3
                                font: Theme.hint
                            }
                        }
                    }
                }

                // What the app has already: locked.
                Text {
                    visible: root.lockedRows.length > 0
                    textFormat: Text.PlainText
                    text: "Already allowed"
                    color: Theme.text3
                    font: Theme.hint
                }
                Repeater {
                    model: root.lockedRows

                    Item {
                        id: lockedRow

                        required property var modelData

                        width: content.width
                        height: Theme.rowHeight

                        Rectangle {
                            id: lockedTick

                            anchors.left: parent.left
                            anchors.leftMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            width: Theme.iconSize
                            height: width
                            radius: Theme.radiusChip
                            color: "transparent"
                            border.width: Theme.hairline
                            border.color: Theme.muted

                            Text {
                                anchors.centerIn: parent
                                text: "✓"
                                color: Theme.text3
                                font: Theme.hint
                            }
                        }
                        Text {
                            anchors.left: lockedTick.right
                            anchors.leftMargin: Theme.spaceS
                            anchors.right: lockedState.left
                            anchors.rightMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            text: lockedRow.modelData.name
                            color: Theme.text3
                            font: Theme.label
                        }
                        Text {
                            id: lockedState

                            anchors.right: parent.right
                            anchors.rightMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            textFormat: Text.PlainText
                            text: lockedRow.modelData.state
                            color: Theme.text3
                            font: Theme.hint
                        }
                    }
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
                    // The hint beside the buttons when both fit, else on a
                    // line of its own under them (three buttons, #297).
                    readonly property bool hintBeside: buttons.width + Theme.spaceL + hint.implicitWidth <= width
                    height: buttons.height + Theme.spaceXs + (hintBeside ? 0 : hint.implicitHeight + Theme.spaceS)

                    Row {
                        id: buttons

                        objectName: "cardButtons"

                        y: Theme.spaceXs
                        spacing: Theme.spaceS

                        // A Hyprland dialog's (#456).
                        Repeater {
                            model: root.hyprButtons

                            FocusRing {
                                required property var modelData
                                required property int index

                                on: root.focusIndex === index
                                ChatButton {
                                    label: modelData.label
                                    primary: modelData.primary
                                    tone: modelData.danger ? Theme.error : Theme.accent
                                    tinted: modelData.danger
                                    available: !root.answering
                                    onClicked: root.answerHyprland(modelData.index)
                                }
                            }
                        }

                        // A permissions dialog's three.
                        Repeater {
                            model: root.batchButtons

                            FocusRing {
                                required property var modelData
                                required property int index

                                on: root.focusIndex === root.grantRows.length + index
                                ChatButton {
                                    label: modelData.label
                                    primary: modelData.primary
                                    tone: Theme.accent
                                    available: !root.answering && modelData.available
                                    onClicked: root.answerPermissions(modelData.result)
                                }
                            }
                        }

                        // A background dialog's three.
                        Repeater {
                            model: root.isBackground ? Background.buttons : []

                            FocusRing {
                                required property var modelData
                                required property int index

                                on: root.focusIndex === index
                                ChatButton {
                                    label: modelData.label
                                    primary: modelData.primary
                                    tone: modelData.danger ? Theme.error : Theme.accent
                                    tinted: modelData.danger
                                    available: !root.answering
                                    onClicked: root.answerBackground(modelData.result)
                                }
                            }
                        }

                        FocusRing {
                            visible: !root.isBackground && !root.isHyprland && !root.isPermissions
                            on: root.focusIndex === root.grantIndex
                            ChatButton {
                                label: root.grantLabel
                                primary: true
                                tone: Theme.accent
                                available: !root.answering
                                onClicked: root.answer(true)
                            }
                        }
                        FocusRing {
                            visible: !root.isBackground && !root.isHyprland && !root.isPermissions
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
                        id: hint

                        objectName: "cardHint"

                        anchors.right: parent.right
                        y: parent.hintBeside ? buttons.y + (buttons.height - height) / 2 : buttons.y + buttons.height + Theme.spaceS
                        textFormat: Text.PlainText
                        text: root.isHyprland ? HyprDialog.hint(root.body) : root.isPermissions ? Batch.hint(root.focusIndex, root.grantRows) : root.isBackground ? "Enter picks · Esc lets it run this time" : root.capturing >= 0 ? "Press the new key · Esc keeps the old" : root.isShortcuts && root.focusIndex >= 0 && root.focusIndex < root.rows.length ? "Space ticks · Enter changes the key" : "Enter allows · Esc denies"
                        color: root.armed ? Theme.text2 : Theme.text3
                        font: Theme.hint
                    }
                }
            }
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
