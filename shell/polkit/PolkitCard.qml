// The polkit card (#359): "Authentication required", when something asks
// polkit for a password (pkexec, a privileged D-Bus action). strata-core's
// agent (crates/strata-core/src/polkit) publishes each request in the
// `polkit` part; this shows the oldest, says so (`polkit.shown`), and sends
// what is typed with `polkit.respond`, straight to polkit's helper.
//
// Drawn as the portal card is (glass, the accent border, its buttons),
// headed by a padlock (or the action's icon) and who asks. Then the
// action's message, the unit box for a systemd unit job (systemd's
// description, the name and the verb; for a transient unit, a note that
// strata can't see what it will run), pkexec's command line (collapsed
// behind "Show command" while the screen is shared), other details as hint
// lines, the identity picker when polkit offers
// several, and the field for PAM's prompt. A PAM info message with no
// prompt (a fingerprint reader) shows on its own; a failed attempt empties
// the field, turns it red, and counts toward `maxFailures`.
//
// The password: the field is cleared the moment it is sent, never logged,
// never put anywhere but the call. Only its length is kept, for the dots
// while it is checked.
//
// It holds the keyboard while shown:
//
//   typing      goes into the field from the start
//   Enter       sends the field, only 500 ms after the card appears and
//               never on auto-repeat (an Enter meant for another window
//               must not cost an attempt); nothing with an empty field
//   Esc         cancel
//   Tab         the field, Authenticate, Cancel, Show command (while
//               sharing), the identities
//   Space       press the focused button (in the field it is a space);
//               on Show command, Enter too, and never authenticates
//   ← →         on the identities: the previous or next one
//
// It waits, hidden, while the screen is locked (what was typed is dropped;
// after the unlock it comes up fresh and not armed), and while an older
// portal card is up (polkit.js); the request still counts as shown. Only
// the request on screen talks to PAM (`polkit.visible`): one waiting must
// not wake a fingerprint reader that a touch meant for something else
// would answer.
import Quickshell
import Quickshell.Wayland
import QtQuick
import ".."
import "../agents"
import "../portal"
import "../portal/access.js" as Access
import "polkit.js" as Polkit

PanelWindow {
    id: root

    // The `polkit` part.
    property var part: StrataState.parts.polkit ?? null
    // The portal card's queue, to take turns with.
    property var portalQueue: Access.queue(StrataState.parts.portalDialogs ?? [])
    property bool locked: StrataState.parts.notifications?.locked === true
    property var capture: StrataState.parts.capture ?? null

    // Nothing while strata-core is away: a card left up would hold the
    // keyboard with no way to answer.
    readonly property var queue: StrataState.connected ? Polkit.queue(part) : []
    readonly property var request: queue[0] ?? null
    readonly property int requestId: request?.id ?? -1
    readonly property bool waiting: Polkit.polkitWaits(request, portalQueue)
    readonly property bool showing: request !== null && !locked && !waiting

    readonly property bool canType: request !== null && request.prompt !== null && !request.checking
    readonly property bool multiple: (request?.identities ?? []).length > 1
    readonly property bool sharing: Polkit.sharing(capture)
    readonly property string errorText: Polkit.errorText(request)
    readonly property bool hasCommand: (request?.commandLine ?? "") !== ""
    // While sharing, the command waits behind a toggle, closed for each
    // new request.
    readonly property bool commandToggle: hasCommand && sharing
    property bool commandOpen: false
    readonly property bool commandShown: hasCommand && (!sharing || commandOpen)
    onCommandToggleChanged: if (!commandToggle && focusIndex === 4)
        focusIndex = 0

    property bool armed: false
    // 0 the field, 1 Authenticate, 2 Cancel, 3 the identities, 4 the
    // command's Show/Hide.
    property int focusIndex: 0
    // How long the sent answer was, for the dots while it is checked.
    property int sentLength: 0
    // The field went red with a failure; back to the accent at a key.
    property bool flagged: false
    // Requests a shell said it shows, so each is said once.
    property var shownIds: ({})

    // The request on screen, as strata-core was last told.
    readonly property int onScreenId: showing ? requestId : -1
    property int toldOnScreen: -1
    onOnScreenIdChanged: tellOnScreen()

    onRequestIdChanged: reset()
    onShowingChanged: if (showing)
        rearm()
    onLockedChanged: if (locked)
        field.text = ""
    onQueueChanged: markShown()

    // A new request starts empty and unarmed.
    function reset() {
        field.text = "";
        sentLength = 0;
        flagged = false;
        focusIndex = 0;
        commandOpen = false;
        rearm();
    }

    function rearm() {
        armed = false;
        if (showing) {
            arming.restart();
            takeKeys();
        }
    }

    // The field has the keys while it shows; else the card does (no
    // prompt yet, or a fingerprint reader waiting), so Esc still cancels.
    function takeKeys() {
        if (request?.prompt != null)
            field.forceActiveFocus();
        else
            keys.forceActiveFocus();
    }
    readonly property bool prompted: request?.prompt != null
    onPromptedChanged: if (showing)
        takeKeys()

    // Every request listed is said to be shown, even while it waits (the
    // lock, a portal card): strata-core fails one no shell shows.
    function markShown() {
        let next = null;
        for (const r of queue) {
            if (shownIds[r.id])
                continue;
            next = next ?? Object.assign({}, shownIds);
            next[r.id] = true;
            StrataState.call("polkit.shown", { id: r.id }, err => {
                if (err)
                    console.warn("strata: polkit.shown failed:", JSON.stringify(err));
            });
        }
        if (next)
            shownIds = next;
    }

    // Tells strata-core which request is on screen: the one before is not
    // (it may be gone already, which is fine), this one is.
    function tellOnScreen() {
        if (toldOnScreen === onScreenId)
            return;
        const was = toldOnScreen;
        toldOnScreen = onScreenId;
        if (was >= 0)
            StrataState.call("polkit.visible", { id: was, visible: false }, () => {});
        if (onScreenId >= 0)
            StrataState.call("polkit.visible", { id: onScreenId, visible: true }, err => {
                if (err)
                    console.warn("strata: polkit.visible failed:", JSON.stringify(err));
            });
    }

    // A failure arrived: the field empties and goes red.
    property int failures: request?.failures ?? 0
    onFailuresChanged: if (failures > 0) {
        field.text = "";
        flagged = true;
    }
    property bool checking: request?.checking ?? false
    onCheckingChanged: if (!checking)
        sentLength = 0

    function respond() {
        if (!canType || field.text === "")
            return;
        const id = requestId;
        const text = field.text;
        sentLength = text.length;
        field.text = "";
        flagged = false;
        // The error is about the call, never what it carried.
        StrataState.call("polkit.respond", { id: id, text: text }, err => {
            if (err)
                console.warn("strata: polkit.respond failed:", err.code ?? "");
        });
    }

    function cancel() {
        if (!request)
            return;
        field.text = "";
        StrataState.call("polkit.cancel", { id: requestId }, err => {
            if (err)
                console.warn("strata: polkit.cancel failed:", JSON.stringify(err));
        });
    }

    function pick(uid) {
        if (!request || uid === null || uid === request.uid)
            return;
        field.text = "";
        flagged = false;
        StrataState.call("polkit.identity", { id: requestId, uid: uid }, err => {
            if (err)
                console.warn("strata: polkit.identity failed:", JSON.stringify(err));
        });
    }

    function handleKey(event) {
        const key = event.key;
        if (key === Qt.Key_Escape) {
            cancel();
        } else if (focusIndex === 4 && (key === Qt.Key_Return || key === Qt.Key_Enter || key === Qt.Key_Space)) {
            if (!event.isAutoRepeat)
                commandOpen = !commandOpen;
        } else if (key === Qt.Key_Return || key === Qt.Key_Enter) {
            if (focusIndex === 2)
                cancel();
            else if (focusIndex !== 3 && armed && !event.isAutoRepeat)
                respond();
        } else if (key === Qt.Key_Tab || key === Qt.Key_Backtab) {
            const step = key === Qt.Key_Backtab || (event.modifiers & Qt.ShiftModifier) ? -1 : 1;
            focusIndex = Polkit.nextFocus(focusIndex, step, request?.identities?.length ?? 0, commandToggle);
        } else if (key === Qt.Key_Space && (focusIndex === 1 || focusIndex === 2)) {
            if (!event.isAutoRepeat) {
                if (focusIndex === 1)
                    respond();
                else
                    cancel();
            }
        } else if ((key === Qt.Key_Left || key === Qt.Key_Right) && focusIndex === 3) {
            pick(Polkit.steppedUid(request, key === Qt.Key_Left ? -1 : 1));
        } else {
            // Typing: into the field, and the red goes.
            flagged = false;
            return;
        }
        event.accepted = true;
    }

    Connections {
        target: StrataState
        // strata-core restarted, or this client fell behind: its ids may be
        // new ones under old numbers.
        function onResynced() {
            root.shownIds = {};
            root.toldOnScreen = -1;
            root.reset();
            root.markShown();
            root.tellOnScreen();
        }
    }

    Timer {
        id: arming

        interval: 500
        onTriggered: root.armed = true
    }

    screen: FocusedScreen.screen
    visible: showing
    color: "transparent"
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-polkit"
    WlrLayershell.keyboardFocus: visible ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
    // No anchors: the compositor centres it. Room around for the shadow.
    implicitWidth: card.width + 2 * card.shadowRoom
    implicitHeight: card.height + 2 * card.shadowRoom

    // Holds the keyboard when the field does not (the field is not inside
    // it, so a key reaches one of them, never both).
    Item {
        id: keys

        anchors.fill: parent
        focus: true
        Keys.onPressed: event => root.handleKey(event)
    }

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

            // A padlock, or the action's icon, and who asks.
            Row {
                spacing: Theme.spaceS
                width: parent.width

                Rectangle {
                    id: icon

                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.tileIconSize
                    height: width
                    radius: Theme.radiusRow
                    color: themed.status === Image.Ready ? "transparent" : Theme.surfaceHigh

                    Image {
                        id: themed

                        anchors.fill: parent
                        source: root.request?.iconName ? Quickshell.iconPath(root.request.iconName, true) : ""
                        sourceSize.width: width
                        sourceSize.height: height
                        fillMode: Image.PreserveAspectFit
                        asynchronous: true
                        visible: status === Image.Ready
                    }

                    // The padlock: its shackle and its body.
                    Item {
                        visible: themed.status !== Image.Ready
                        anchors.centerIn: parent
                        width: Theme.iconSize
                        height: Theme.iconSize

                        Rectangle {
                            x: parent.width * 0.28
                            y: parent.height * 0.06
                            width: parent.width * 0.44
                            height: parent.height * 0.6
                            radius: width / 2
                            color: "transparent"
                            border.width: 1.5 * Theme.hairline
                            border.color: Theme.accent
                        }
                        Rectangle {
                            x: parent.width * 0.16
                            y: parent.height * 0.42
                            width: parent.width * 0.68
                            height: parent.height * 0.5
                            // A chip's corner at icon size.
                            radius: Theme.radiusChip / 2
                            color: Theme.surfaceHigh
                            border.width: 1.5 * Theme.hairline
                            border.color: Theme.accent
                        }
                    }
                }

                Column {
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - Theme.tileIconSize - parent.spacing

                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: "Authentication required"
                        color: Theme.accent
                        font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
                    }
                    Text {
                        visible: text !== ""
                        width: parent.width
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: Polkit.who(root.request)
                        color: Theme.text3
                        font: Theme.hint
                    }
                }
            }

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.request?.message ?? ""
                color: Theme.foreground
                font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
            }

            // A systemd unit job: what the unit is, and what happens to it.
            Rectangle {
                objectName: "unitBox"

                visible: root.request?.unit != null
                width: parent.width
                height: unitColumn.implicitHeight + 2 * Theme.spaceS
                radius: Theme.radiusRow
                color: Theme.background
                border.width: Theme.hairline
                border.color: Theme.muted

                Column {
                    id: unitColumn

                    x: Theme.spaceS
                    y: Theme.spaceS
                    width: parent.width - 2 * x
                    spacing: Theme.spaceXs

                    Text {
                        objectName: "unitTitle"

                        visible: text !== ""
                        width: parent.width
                        wrapMode: Text.Wrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: Polkit.unitTitle(root.request)
                        color: root.request?.unit?.transient ? Theme.text2 : Theme.foreground
                        font: root.request?.unit?.transient ? Theme.label : Theme.withFont(Theme.label, { weight: Font.DemiBold })
                    }
                    Text {
                        objectName: "unitLine"

                        width: parent.width
                        elide: Text.ElideMiddle
                        textFormat: Text.PlainText
                        text: Polkit.unitLine(root.request)
                        color: Theme.text2
                        font: Theme.withFont(Theme.hint, { family: Theme.mono })
                    }
                }
            }

            // pkexec's command: what will run as another user. While the
            // screen is shared it is one step away, never gone: approving
            // something unseen is worse than the share seeing it.
            Rectangle {
                objectName: "commandLine"

                visible: root.hasCommand
                width: parent.width
                height: Math.max(commandText.visible ? commandText.implicitHeight : 0, toggle.visible ? toggle.implicitHeight : 0, collapsed.visible ? collapsed.implicitHeight : 0) + 3 * Theme.spaceXs
                radius: Theme.radiusRow
                color: Theme.background
                border.width: root.focusIndex === 4 ? 2 * Theme.hairline : Theme.hairline
                border.color: root.focusIndex === 4 ? Theme.accent : Theme.muted

                Text {
                    id: commandText

                    objectName: "commandText"

                    visible: root.commandShown
                    x: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 2 * x - (toggle.visible ? toggle.implicitWidth + Theme.spaceS : 0)
                    // All of it, however long: the message may only point
                    // here, and the end of a command can change what it does.
                    wrapMode: Text.WrapAnywhere
                    textFormat: Text.PlainText
                    text: root.request?.commandLine ?? ""
                    color: Theme.foreground
                    font: Theme.hint
                }

                Text {
                    id: collapsed

                    visible: !root.commandShown
                    x: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 2 * x - toggle.implicitWidth - Theme.spaceS
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: "Command hidden while the screen is shared"
                    color: Theme.text3
                    font: Theme.hint
                }

                Text {
                    id: toggle

                    objectName: "commandToggle"

                    visible: root.commandToggle
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: root.commandOpen ? "Hide ▾" : "Show command ▸"
                    color: Theme.accent
                    font: Theme.hint

                    TapHandler {
                        onTapped: root.commandOpen = !root.commandOpen
                    }
                }
            }

            // The identity picker, when polkit offers more than one.
            Row {
                visible: root.multiple
                spacing: Theme.spaceS

                Text {
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: "Authenticate as"
                    color: Theme.text2
                    font: Theme.label
                }

                Rectangle {
                    width: people.implicitWidth + 2 * border.width
                    height: people.implicitHeight + 2 * border.width
                    radius: Theme.radiusRow
                    color: "transparent"
                    border.width: root.focusIndex === 3 ? 2 * Theme.hairline : Theme.hairline
                    border.color: root.focusIndex === 3 ? Theme.accent : Theme.surfaceHigh

                    Row {
                        id: people

                        x: parent.border.width
                        y: parent.border.width

                        Repeater {
                            model: root.multiple ? root.request.identities : []

                            Rectangle {
                                required property var modelData
                                readonly property bool chosen: modelData.uid === root.request?.uid

                                width: personText.implicitWidth + 2 * Theme.spaceS
                                height: personText.implicitHeight + 2 * Theme.spaceXs
                                radius: Theme.radiusRow - Theme.hairline
                                color: chosen ? Theme.surfaceHigh : "transparent"

                                Text {
                                    id: personText

                                    anchors.centerIn: parent
                                    textFormat: Text.PlainText
                                    text: Polkit.identityLabel(parent.modelData)
                                    color: parent.chosen ? Theme.foreground : Theme.text2
                                    font: Theme.label
                                }

                                TapHandler {
                                    onTapped: root.pick(parent.modelData.uid)
                                }
                            }
                        }
                    }
                }
            }

            // A PAM info message with no prompt: a fingerprint reader, or
            // anything else PAM says while it waits.
            Rectangle {
                objectName: "infoPanel"

                visible: root.request !== null && root.request.prompt === null && (root.request.info ?? "") !== ""
                width: parent.width
                height: Math.max(Theme.controlHeight, infoText.implicitHeight + 2 * Theme.spaceS)
                radius: Theme.radiusRow
                color: Theme.background
                // A fingerprint reader waiting: the accent, as a field
                // waiting for typing has.
                border.width: Polkit.isFingerprint(root.request?.info) ? 2 * Theme.hairline : Theme.hairline
                border.color: Polkit.isFingerprint(root.request?.info) ? Theme.accent : Theme.surfaceHigh

                Text {
                    id: infoText

                    x: Theme.spaceM
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 2 * x
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: root.request?.info ?? ""
                    color: Theme.foreground
                    font: Theme.label
                }
            }

            // PAM's prompt and the field.
            Text {
                visible: root.request?.prompt != null
                width: parent.width
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: Polkit.promptLabel(root.request)
                color: Theme.text2
                font: Theme.label
            }

            Rectangle {
                id: fieldBox

                readonly property bool bad: root.flagged && root.errorText !== ""

                visible: root.request?.prompt != null
                width: parent.width
                height: Theme.controlHeight
                radius: Theme.radiusRow
                color: Theme.background
                opacity: root.request?.checking ? 0.55 : 1
                border.width: bad || root.focusIndex === 0 ? 2 * Theme.hairline : Theme.hairline
                border.color: bad ? Theme.error : root.focusIndex === 0 ? Theme.accent : Theme.surfaceHigh

                TextInput {
                    id: field

                    objectName: "passwordField"

                    x: Theme.spaceM
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 2 * x - tail.implicitWidth - Theme.spaceS
                    focus: true
                    clip: true
                    readOnly: !root.canType
                    echoMode: root.request?.prompt?.echo ? TextInput.Normal : TextInput.Password
                    passwordCharacter: "•"
                    inputMethodHints: Qt.ImhSensitiveData | Qt.ImhNoPredictiveText | Qt.ImhNoAutoUppercase | (root.request?.prompt?.echo ? 0 : Qt.ImhHiddenText)
                    color: Theme.foreground
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.background
                    font: Theme.body
                    Keys.onPressed: event => root.handleKey(event)

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: field.text === ""
                        textFormat: Text.PlainText
                        // While checking: the dots of what was sent.
                        text: root.request?.checking ? "•".repeat(Math.min(root.sentLength, 32)) : (root.request?.prompt?.echo ? "" : "Password")
                        color: root.request?.checking ? Theme.foreground : Theme.text3
                        font: Theme.body
                    }
                }

                Text {
                    id: tail

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceM
                    anchors.verticalCenter: parent.verticalCenter
                    textFormat: Text.PlainText
                    text: root.request?.checking ? "checking…" : Polkit.attempt(root.request)
                    color: Theme.text3
                    font: Theme.hint
                }
            }

            // PAM's error, or ours after a failure; then PAM's info while a
            // prompt is up.
            Text {
                objectName: "errorLine"

                visible: text !== ""
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.errorText
                color: Theme.error
                font: Theme.hint
            }
            Text {
                visible: text !== ""
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.request?.prompt != null ? (root.request?.info ?? "") : ""
                color: Theme.text2
                font: Theme.hint
            }

            Item {
                width: parent.width
                readonly property bool hintBeside: buttons.width + Theme.spaceL + hint.implicitWidth <= width
                height: buttons.height + Theme.spaceXs + (hintBeside ? 0 : hint.implicitHeight + Theme.spaceS)

                Row {
                    id: buttons

                    y: Theme.spaceXs
                    spacing: Theme.spaceS

                    FocusRing {
                        visible: root.request?.prompt != null
                        on: root.focusIndex === 1
                        ChatButton {
                            label: "Authenticate"
                            primary: true
                            tone: Theme.accent
                            available: root.canType && field.text !== ""
                            onClicked: root.respond()
                        }
                    }
                    FocusRing {
                        on: root.focusIndex === 2
                        ChatButton {
                            label: "Cancel"
                            tone: Theme.accent
                            onClicked: root.cancel()
                        }
                    }
                }

                Text {
                    id: hint

                    anchors.right: parent.right
                    y: parent.hintBeside ? buttons.y + (buttons.height - height) / 2 : buttons.y + buttons.height + Theme.spaceS
                    textFormat: Text.PlainText
                    text: Polkit.hint(root.request, root.focusIndex)
                    color: root.armed ? Theme.text2 : Theme.text3
                    font: Theme.hint
                }
            }

            // The action and the other details, as hint lines.
            Repeater {
                model: root.request ? [root.request.actionId].concat(Polkit.detailLines(root.request)) : []

                Text {
                    required property var modelData

                    width: content.width
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: modelData
                    color: Theme.text3
                    font: Theme.hint
                }
            }
        }
    }
}
