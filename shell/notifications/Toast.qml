// One toast. `toast` is a `notifications.toast` event's params.
//
// Left: an icon. Right: the summary with its age (or ×), the body on one
// line, and a mono hint (`Signal · Reply`). Agents are in the attention
// colour, critical toasts in the error colour.
//
// Left click: the notification's default action if it has one, otherwise
// dismiss. Right click or the close mark: dismiss. Other actions, and the
// inline reply, are buttons that show while the pointer is on the toast;
// the pointer on it also stops its timeout (`notifications.hold`).
//
// A hosted agent's permission request or question (`request`) differs: its
// buttons (Allow, Deny, Open) are always showing, and the body is the
// agent's own text, shown as plain text in a mono block, never as markup.
// Nothing here takes the keyboard: a request is answered with the pointer.
//
// The body is `bodyMarkup`: strata-core's sanitised subset of StyledText
// (b, i, u and http/https/mailto links; docs/protocol.md). It is never
// rendered as anything richer, and a link's scheme is checked again here.
//
// The notification centre (Drawer.qml) draws each notification with this
// too, `inDrawer`, from its history entry: there it is simply there (no
// slide or fade), shows its age and × together, shows its buttons while
// `selected` as well, and a left click on it is `activated` (the drawer
// opens it: its default action, else its project or app) rather than a
// dismissal. × dismisses it in both (`notifications.dismiss`), which
// takes it out of the history.
import QtQuick
import ".."

GlassPanel {
    id: card

    required property var toast
    property bool replying: false
    // Within the first few toasts, so drawn. A toast queued behind them
    // waits, invisible, and only slides in once it moves up.
    property bool shown: true
    // Drawn in the notification centre rather than as a toast (above).
    property bool inDrawer: false
    // The drawer's keyboard selection.
    property bool selected: false
    signal activated

    signal startReply
    signal endReply
    // Drop this toast locally: the user dismissed it, or the daemon no
    // longer knows it (its `closed` event was lost).
    signal stale
    // Set by Toasts when the toast is going away: it fades out, then `gone`.
    property bool exiting: false
    signal gone

    readonly property real pad: Theme.spaceM
    readonly property real iconSize: Theme.spaceXxl
    readonly property var actions: toast.actions ?? []
    readonly property bool hasDefault: actions.some(a => a.key === "default")
    readonly property var buttons: actions.filter(a => a.key !== "default")

    readonly property bool agent: toast.source === "agent"
    // A hosted agent's permission request or question: its buttons show
    // without the pointer on it, and its body is the agent's text in a block
    // of its own (below).
    readonly property bool request: toast.request === true
    readonly property bool critical: toast.urgency === "critical"
    // No timeout: it stays until dismissed.
    readonly property bool sticky: toast.timeoutMs === null || toast.timeoutMs === undefined
    readonly property color tint: critical ? Theme.error : (agent ? Theme.attention : Theme.text2)
    readonly property bool hovered: hover.hovered

    // `notifications.toast` carries a time; a toast rebuilt from the
    // history (Toasts.resync) does too.
    property real now: Date.now()
    readonly property string age: {
        const s = Math.max(0, Math.round((now - (toast.time ?? now)) / 1000));
        if (s < 60)
            return "now";
        if (s < 3600)
            return Math.floor(s / 60) + "m";
        return Math.floor(s / 3600) + "h";
    }

    // App · project · the click action; agents and critical toasts say
    // what they are instead.
    readonly property string hint: {
        if (critical && sticky && !inDrawer)
            return "critical · stays until dismissed";
        const parts = [];
        if (agent) {
            // Its project: as named now, else as sent ("<project> agents").
            const sent = toast.project === null || toast.project === undefined ? "" : (toast.app ?? "").replace(/ agents$/, "");
            parts.push(toast.projectName || sent, "agent");
        } else {
            parts.push(toast.app || "");
            if (toast.projectName)
                parts.push(toast.projectName);
        }
        const action = toast.reply ? (toast.reply.label || "Reply") : (actions.find(a => a.key === "default")?.label ?? "");
        if (action)
            parts.push(action);
        return parts.filter(p => p.length > 0).join(" · ");
    }

    function escapeText(text) {
        return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    }

    // One line: newlines (never inside the daemon's tags) become spaces.
    readonly property string bodyMarkup: (toast.bodyMarkup ?? escapeText(toast.body ?? "")).replace(/\s*\n\s*/g, " ")

    function call(method, params) {
        StrataState.call(method, params, err => {
            if (!err)
                return;
            console.warn("strata toasts:", method, "failed:", err.message);
            // Not after dismiss: the toast is already gone then.
            if (err.code === -32001 && method !== "notifications.dismiss")
                card.stale();
        });
    }

    function dismiss() {
        call("notifications.dismiss", { id: toast.id });
        // Without waiting for `closed`: a toast the daemon has already
        // hidden would never get one, and must still go away.
        stale();
    }

    function invoke(key) {
        call("notifications.invoke", { id: toast.id, action: key });
    }

    function sendReply() {
        const text = replyInput.text;
        replyInput.text = "";
        endReply();
        if (text.length > 0)
            call("notifications.reply", { id: toast.id, text: text });
    }

    function openLink(link) {
        // strata-core only lets these through; check again all the same.
        if (/^(https?:\/\/|mailto:)/i.test(link))
            Qt.openUrlExternally(link);
    }

    // The pointer on the toast stops its timeout. Errors only mean the
    // toast already went (its `closed` event is on its way).
    function sendHold(): void {
        if (!sticky && !exiting)
            StrataState.call("notifications.hold", { id: toast.id, held: hovered }, () => {});
    }
    onHoveredChanged: sendHold()
    // A replacement can turn a sticky toast, which had nothing to hold,
    // into one that times out: under the pointer, hold it now. (One that
    // brings back a toast fading out is held in onExitingChanged.)
    onStickyChanged: if (hovered)
        sendHold()

    implicitHeight: body.implicitHeight + 2 * pad
    radius: Theme.radiusCard
    // Critical in the error colour, agents in the attention colour, the
    // rest quiet.
    border.color: selected ? Theme.accent : (critical ? Theme.error : (agent ? Theme.attention : Theme.glassBorder))

    // Slides in from the right while fading in; fades out on the way out.
    opacity: inDrawer ? 1 : 0
    transform: Translate {
        id: slide

        x: card.inDrawer ? 0 : Theme.spaceXxl
    }

    Component.onCompleted: if (shown && !inDrawer)
        enter.start()
    onShownChanged: {
        if (shown && !exiting && opacity === 0)
            enter.start();
    }
    onExitingChanged: {
        if (exiting) {
            enter.stop();
            // Never drawn: nothing to fade.
            if (!shown && opacity === 0)
                gone();
            else
                exit.start();
        } else {
            exit.stop();
            if (shown)
                enter.start();
            if (hovered)
                sendHold();
        }
    }

    ParallelAnimation {
        id: enter

        NumberAnimation {
            target: card
            property: "opacity"
            to: 1
            duration: Theme.motionNormal
            easing.type: Theme.motionEasing
        }
        NumberAnimation {
            target: slide
            property: "x"
            to: 0
            duration: Theme.motionMove(Theme.motionNormal)
            easing.type: Theme.motionEasing
        }
    }

    SequentialAnimation {
        id: exit

        NumberAnimation {
            target: card
            property: "opacity"
            to: 0
            duration: Theme.motionNormal
            easing.type: Theme.motionEasing
        }
        ScriptAction {
            script: card.gone()
        }
    }

    // The age label only matters for toasts that time out, which seldom
    // live past a minute; held ones can.
    Timer {
        interval: 30000
        repeat: true
        running: card.shown && !card.sticky
        onTriggered: card.now = Date.now()
    }

    HoverHandler {
        id: hover
    }

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onClicked: mouse => {
            if (mouse.button === Qt.LeftButton && card.inDrawer)
                card.activated();
            else if (mouse.button === Qt.LeftButton && card.hasDefault)
                card.invoke("default");
            else
                card.dismiss();
        }
    }

    Item {
        id: body

        x: card.pad
        y: card.pad
        width: card.width - 2 * card.pad
        implicitHeight: Math.max(icon.height, content.implicitHeight)

        ToastIcon {
            id: icon

            width: card.iconSize
            height: card.iconSize
            toast: card.toast
            tint: card.tint
            // Agents (the agent mark) and critical toasts ("!") show their
            // mark, not an image.
            glyph: card.critical ? "!" : ""
            tinted: card.critical || card.agent
        }

        Column {
            id: content

            anchors {
                left: icon.right
                leftMargin: Theme.spaceM
                right: parent.right
            }
            spacing: Theme.hairline

            Item {
                width: parent.width
                height: summary.implicitHeight

                Text {
                    id: summary

                    width: parent.width - meta.width - Theme.spaceS
                    text: card.toast.summary ?? ""
                    textFormat: Text.PlainText
                    maximumLineCount: 1
                    elide: Text.ElideRight
                    color: Theme.foreground
                    font: Theme.withFont(Theme.body, { weight: Font.DemiBold })
                }

                // The age; × for sticky toasts and under the pointer. In
                // the drawer, both.
                Row {
                    id: meta

                    readonly property bool closing: card.sticky || card.hovered || card.inDrawer

                    anchors {
                        right: parent.right
                        verticalCenter: summary.verticalCenter
                    }
                    spacing: Theme.spaceS

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: card.inDrawer || !meta.closing
                        text: card.age
                        textFormat: Text.PlainText
                        color: Theme.text3
                        font: card.inDrawer ? Theme.hint : Theme.label
                    }

                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        visible: meta.closing
                        text: "×"
                        textFormat: Text.PlainText
                        color: closeArea.containsMouse ? Theme.foreground : Theme.text3
                        font: Theme.body

                        MouseArea {
                            id: closeArea

                            anchors.fill: parent
                            anchors.margins: -Theme.spaceXs
                            hoverEnabled: true
                            onClicked: card.dismiss()
                        }
                    }
                }
            }

            // A request's text, as the agent wrote it: plain text, wrapped
            // and never elided (strata-core only offers Allow for text that
            // fits here whole), in a block of its own.
            Rectangle {
                width: parent.width
                visible: card.request && (card.toast.body ?? "").length > 0
                height: requestText.implicitHeight + 2 * Theme.spaceS
                radius: Theme.radiusChip
                color: Theme.background

                Text {
                    id: requestText

                    x: Theme.spaceS
                    y: Theme.spaceS
                    width: parent.width - 2 * Theme.spaceS
                    text: card.toast.body ?? ""
                    textFormat: Text.PlainText
                    wrapMode: Text.WrapAnywhere
                    maximumLineCount: 12
                    elide: Text.ElideRight
                    color: Theme.foreground
                    font: Theme.hint
                }
            }

            Text {
                id: bodyText

                width: parent.width
                visible: !card.request && card.bodyMarkup.length > 0
                text: card.bodyMarkup
                // Never RichText: see the header.
                textFormat: Text.StyledText
                wrapMode: Text.NoWrap
                maximumLineCount: 1
                elide: Text.ElideRight
                color: Theme.text2
                linkColor: Theme.accent
                font: Theme.body
                onLinkActivated: link => card.openLink(link)

                HoverHandler {
                    cursorShape: parent.hoveredLink.length > 0 ? Qt.PointingHandCursor : Qt.ArrowCursor
                }
            }

            // The hint, or where the link under the pointer goes: a link's
            // text can say one address and lead to another. Elided on the
            // right, so the scheme and host always show.
            Text {
                readonly property string link: bodyText.hoveredLink

                width: parent.width
                visible: text.length > 0
                topPadding: Theme.hairline
                text: link.length > 0 ? "→ " + link : card.hint
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: link.length > 0 ? Theme.text2 : Theme.text3
                font: Theme.hint
            }

            Flow {
                width: parent.width
                visible: (card.hovered || card.replying || card.request || (card.inDrawer && card.selected)) &&(card.buttons.length > 0 || (card.toast.reply && !card.replying))
                spacing: Theme.spaceS
                topPadding: Theme.spaceS

                Repeater {
                    model: card.buttons

                    ToastButton {
                        required property var modelData

                        label: modelData.label || modelData.key
                        primary: card.request && modelData.key.startsWith("allow:")
                        // Never Allow for text the block above had to cut
                        // short (wide characters wrap sooner than core
                        // counts): only what was seen whole is allowed.
                        visible: !(card.request && modelData.key.startsWith("allow:") && requestText.truncated)
                        onClicked: card.invoke(modelData.key)
                    }
                }

                ToastButton {
                    visible: !!card.toast.reply && !card.replying
                    label: card.toast.reply?.label || "Reply"
                    onClicked: {
                        card.startReply();
                        replyInput.forceActiveFocus();
                    }
                }
            }

            Item {
                width: parent.width
                height: replyBox.height + Theme.spaceS
                visible: card.replying

                Rectangle {
                    id: replyBox

                    y: Theme.spaceS
                    width: parent.width
                    height: replyInput.implicitHeight + Theme.spaceM
                    radius: Theme.radiusChip
                    color: Theme.background
                    border.width: Theme.hairline
                    border.color: Theme.accent

                    TextInput {
                        id: replyInput

                        anchors.fill: parent
                        anchors.margins: Theme.spaceM / 2
                        color: Theme.foreground
                        font: Theme.body
                        clip: true
                        focus: card.replying
                        onVisibleChanged: if (visible)
                            forceActiveFocus()
                        Keys.onReturnPressed: card.sendReply()
                        Keys.onEnterPressed: card.sendReply()
                        Keys.onEscapePressed: {
                            text = "";
                            card.endReply();
                        }

                        Text {
                            anchors.fill: parent
                            visible: replyInput.text.length === 0
                            text: card.toast.reply?.placeholder || "Reply"
                            textFormat: Text.PlainText
                            color: Theme.text3
                            font: replyInput.font
                        }
                    }
                }
            }
        }
    }
}
