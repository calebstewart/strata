// The pairing card (#438): what BlueZ asks while strata pairs a device
// from the palette's "Pair a Bluetooth device…". strata-core's agent
// (crates/strata-core/src/bluetooth) publishes the request in the
// `bluetooth` part; this shows it, says so (`bluetooth.shown`), and
// answers with `bluetooth.confirm` (a code that matches, or pairing with
// none) or `bluetooth.respond` (a PIN or passkey typed here). A code to
// type on the device (a keyboard) only shows, the digits typed so far in
// the accent. Esc, or Cancel, calls the pairing off (`bluetooth.cancel`).
//
// Drawn as the polkit card is (glass, the accent border, its buttons),
// over the palette, which keeps its state underneath. It gives way to a
// polkit or portal card while one is up (pairing.js).
//
// A typed PIN: the field is cleared the moment it is sent and never
// logged. It holds the keyboard while shown:
//
//   typing      goes into the field, when there is one
//   Enter       Pair (or the focused button), only 500 ms after the card
//               appears and never on auto-repeat: an Enter meant for the
//               palette must not confirm a code, nor cancel the pairing
//   Esc         cancel the pairing
//   Tab         the field, Pair, Cancel
//   Space       press the focused button, armed as Enter is (in the field
//               it is a space)
//
// While the screen is locked it is hidden and does not say it shows a
// request, so strata-core rejects one that comes then.
import Quickshell
import Quickshell.Wayland
import QtQuick
import ".."
import "../agents"
import "../portal"
import "../portal/access.js" as Access
import "../polkit/polkit.js" as Polkit
import "pairing.js" as Pairing

PanelWindow {
    id: root

    property bool locked: StrataState.parts.notifications?.locked === true

    // Nothing while strata-core is away: a card left up would hold the
    // keyboard with no way to answer.
    readonly property var request: StrataState.connected ? Pairing.request(StrataState.parts.bluetooth) : null
    readonly property int requestId: request?.id ?? -1
    readonly property string kind: request?.kind ?? ""
    readonly property bool waiting: Pairing.waits(request, Polkit.queue(StrataState.parts.polkit), Access.queue(StrataState.parts.portalDialogs ?? []))
    readonly property bool showing: request !== null && !locked && !waiting
    readonly property bool canSend: Pairing.answers(kind) && (!Pairing.typed(kind) || Pairing.valid(kind, field.text))

    property bool armed: false
    // 0 the field, 1 Pair, 2 Cancel.
    property int focusIndex: 1
    // Requests a shell said it shows, so each is said once.
    property var shownIds: ({})
    // An answer is out for this request.
    property bool sent: false

    onRequestIdChanged: reset()
    onShowingChanged: if (showing)
        rearm()
    // Later, not at once: `request` and `locked` both follow the parts,
    // and one may change before the other has.
    onLockedChanged: {
        if (locked)
            field.text = "";
        Qt.callLater(markShown);
    }
    onRequestChanged: Qt.callLater(markShown)

    function reset() {
        field.text = "";
        sent = false;
        focusIndex = Pairing.ring(kind)[0];
        rearm();
    }

    function rearm() {
        armed = false;
        if (showing) {
            arming.restart();
            takeKeys();
        }
    }

    function takeKeys() {
        if (focusIndex === 0 && Pairing.typed(kind))
            field.forceActiveFocus();
        else
            keys.forceActiveFocus();
    }
    onFocusIndexChanged: if (showing)
        takeKeys()

    // Said once a request is listed and the screen is not locked, also
    // while it waits behind another card (strata-core rejects one no
    // shell shows; a locked screen should).
    function markShown() {
        const r = request;
        if (!r || locked || shownIds[r.id])
            return;
        const next = Object.assign({}, shownIds);
        next[r.id] = true;
        shownIds = next;
        StrataState.call("bluetooth.shown", { id: r.id }, err => {
            if (err)
                console.warn("strata: bluetooth.shown failed:", JSON.stringify(err));
        });
    }

    function pair() {
        if (!request || sent || !canSend)
            return;
        const id = requestId;
        sent = true;
        if (Pairing.typed(kind)) {
            const text = field.text;
            field.text = "";
            // The error is about the call, never what it carried.
            StrataState.call("bluetooth.respond", { id: id, text: text }, err => {
                if (err) {
                    console.warn("strata: bluetooth.respond failed:", err.code ?? "");
                    if (id === root.requestId)
                        root.sent = false;
                }
            });
        } else {
            StrataState.call("bluetooth.confirm", { id: id }, err => {
                if (err)
                    console.warn("strata: bluetooth.confirm failed:", JSON.stringify(err));
            });
        }
    }

    function cancel() {
        if (!request)
            return;
        field.text = "";
        StrataState.call("bluetooth.cancel", {}, err => {
            if (err)
                console.warn("strata: bluetooth.cancel failed:", JSON.stringify(err));
        });
    }

    function handleKey(event) {
        const key = event.key;
        if (key === Qt.Key_Escape) {
            cancel();
        } else if (key === Qt.Key_Return || key === Qt.Key_Enter) {
            // Armed for Cancel too: a card that opens on it (a code to type
            // on a keyboard) must not take the Enter that started pairing.
            if (!armed || event.isAutoRepeat)
                ;
            else if (focusIndex === 2)
                cancel();
            else
                pair();
        } else if (key === Qt.Key_Tab || key === Qt.Key_Backtab) {
            const step = key === Qt.Key_Backtab || (event.modifiers & Qt.ShiftModifier) ? -1 : 1;
            focusIndex = Pairing.nextFocus(focusIndex, step, kind);
        } else if (key === Qt.Key_Space && (focusIndex === 1 || focusIndex === 2)) {
            if (armed && !event.isAutoRepeat) {
                if (focusIndex === 1)
                    pair();
                else
                    cancel();
            }
        } else {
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
            root.reset();
            root.markShown();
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
    WlrLayershell.namespace: "strata-bluetooth"
    WlrLayershell.keyboardFocus: visible ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None
    // No anchors: the compositor centres it. Room around for the shadow.
    implicitWidth: card.width + 2 * card.shadowRoom
    implicitHeight: card.height + 2 * card.shadowRoom

    // Holds the keyboard when the field does not.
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
        width: Math.min(Theme.paletteWidth * 0.6, (root.screen?.width ?? 1200) - 2 * Theme.spaceXl)
        height: content.implicitHeight + 2 * Theme.spaceL
        radius: Theme.radiusCard
        border.color: Qt.alpha(Theme.accent, 0.6)

        Column {
            id: content

            x: Theme.spaceL
            y: Theme.spaceL
            width: parent.width - 2 * x
            spacing: Theme.spaceS

            // The device's icon (or the Bluetooth rune) and its name.
            Row {
                spacing: Theme.spaceS
                width: parent.width

                Rectangle {
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.tileIconSize
                    height: width
                    radius: Theme.radiusRow
                    color: themed.status === Image.Ready ? "transparent" : Qt.alpha(Theme.accent, 0.16)

                    Image {
                        id: themed

                        anchors.fill: parent
                        source: root.request?.icon ? Quickshell.iconPath(root.request.icon, true) : ""
                        sourceSize.width: width
                        sourceSize.height: height
                        fillMode: Image.PreserveAspectFit
                        asynchronous: true
                        visible: status === Image.Ready
                    }

                    Text {
                        visible: themed.status !== Image.Ready
                        anchors.centerIn: parent
                        textFormat: Text.PlainText
                        text: "ᛒ"
                        color: Theme.accent
                        font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
                    }
                }

                Column {
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - Theme.tileIconSize - parent.spacing

                    Text {
                        objectName: "pairTitle"

                        width: parent.width
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: Pairing.title(root.request)
                        color: Theme.accent
                        font: Theme.withFont(Theme.label, { weight: Font.DemiBold })
                    }
                    Text {
                        width: parent.width
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: Pairing.subtitle(root.request)
                        color: Theme.text3
                        font: Theme.hint
                    }
                }
            }

            // The code: to compare, or to type on the device.
            Text {
                objectName: "pairCode"

                readonly property var parts: Pairing.codeParts(root.request)

                visible: (root.request?.code ?? "") !== ""
                width: parent.width
                horizontalAlignment: Text.AlignHCenter
                topPadding: Theme.spaceS
                bottomPadding: Theme.spaceS
                textFormat: Text.StyledText
                // Digits only (strata-core makes them), so nothing to escape
                // but the PIN BlueZ gave, which may be anything.
                text: "<font color=\"" + Theme.accent + "\">" + escaped(parts.done) + "</font>" + escaped(parts.rest)
                color: Theme.foreground
                font: Theme.withFont(Theme.display, { family: Theme.mono })

                function escaped(s) {
                    return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
                }
            }

            Text {
                objectName: "pairMessage"

                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: Pairing.message(root.request)
                color: Theme.text2
                font: Theme.label
            }

            // A PIN or passkey typed here.
            Rectangle {
                visible: Pairing.typed(root.kind)
                width: parent.width
                height: Theme.controlHeight
                radius: Theme.radiusRow
                color: Theme.background
                opacity: root.sent ? 0.55 : 1
                border.width: root.focusIndex === 0 ? 2 * Theme.hairline : Theme.hairline
                border.color: root.focusIndex === 0 ? Theme.accent : Theme.surfaceHigh

                TextInput {
                    id: field

                    objectName: "pinField"

                    x: Theme.spaceM
                    anchors.verticalCenter: parent.verticalCenter
                    width: parent.width - 2 * x
                    clip: true
                    readOnly: root.sent
                    maximumLength: root.kind === "passkey" ? 6 : 16
                    echoMode: root.kind === "pin" ? TextInput.Password : TextInput.Normal
                    passwordCharacter: "•"
                    inputMethodHints: Qt.ImhSensitiveData | Qt.ImhNoPredictiveText | (root.kind === "passkey" ? Qt.ImhDigitsOnly : Qt.ImhNoAutoUppercase)
                    color: Theme.foreground
                    selectionColor: Theme.accent
                    selectedTextColor: Theme.background
                    font: Theme.withFont(Theme.body, { family: Theme.mono })
                    Keys.onPressed: event => root.handleKey(event)

                    TapHandler {
                        onTapped: root.focusIndex = 0
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: field.text === ""
                        textFormat: Text.PlainText
                        text: Pairing.placeholder(root.kind)
                        color: Theme.text3
                        font: Theme.body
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
                        visible: Pairing.answers(root.kind)
                        on: root.focusIndex === 1
                        ChatButton {
                            objectName: "pairButton"

                            label: "Pair"
                            primary: true
                            tone: Theme.accent
                            available: root.canSend && !root.sent
                            onClicked: root.pair()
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
                    anchors.right: parent.right
                    anchors.verticalCenter: buttons.verticalCenter
                    textFormat: Text.PlainText
                    text: Pairing.hint(root.request, root.focusIndex)
                    color: root.armed ? Theme.text2 : Theme.text3
                    font: Theme.hint
                }
            }
        }
    }
}
