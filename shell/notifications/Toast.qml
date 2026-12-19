// One toast. `toast` is a `notifications.toast` event's params.
//
// Left click: the notification's default action if it has one, otherwise
// dismiss. Right click or the close mark: dismiss. Other actions are
// buttons. Bodies are plain text (strata-core does not advertise markup).
import QtQuick
import ".."

Rectangle {
    id: card

    required property var toast
    property bool replying: false

    signal startReply
    signal endReply
    // Drop this toast locally: the user dismissed it, or the daemon no
    // longer knows it (its `closed` event was lost).
    signal stale

    readonly property real pad: 10 * Theme.scale
    readonly property var actions: toast.actions ?? []
    readonly property bool hasDefault: actions.some(a => a.key === "default")
    readonly property var buttons: actions.filter(a => a.key !== "default")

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

    implicitHeight: content.implicitHeight + 2 * pad
    color: Theme.surface
    border.width: 1
    // Critical in the error colour, agents in the attention colour, the
    // rest quiet.
    border.color: toast.urgency === "critical" ? Theme.error : (toast.source === "agent" ? Theme.attention : Theme.surfaceHigh)

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.LeftButton | Qt.RightButton
        onClicked: mouse => {
            if (mouse.button === Qt.LeftButton && card.hasDefault)
                card.invoke("default");
            else
                card.dismiss();
        }
    }

    Column {
        id: content

        x: card.pad
        y: card.pad
        width: card.width - 2 * card.pad
        spacing: 4 * Theme.scale

        Item {
            width: parent.width
            height: appName.implicitHeight

            Text {
                id: appName

                width: parent.width - close.width - 8 * Theme.scale
                text: card.toast.app ?? ""
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Theme.muted
                font.pixelSize: 12 * Theme.scale
            }

            Text {
                id: close

                anchors.right: parent.right
                text: "×"
                color: closeArea.containsMouse ? Theme.foreground : Theme.muted
                font.pixelSize: 14 * Theme.scale

                MouseArea {
                    id: closeArea

                    anchors.fill: parent
                    anchors.margins: -4 * Theme.scale
                    hoverEnabled: true
                    onClicked: card.dismiss()
                }
            }
        }

        Text {
            width: parent.width
            text: card.toast.summary ?? ""
            textFormat: Text.PlainText
            elide: Text.ElideRight
            color: Theme.foreground
            font.pixelSize: 14 * Theme.scale
            font.weight: Font.DemiBold
        }

        Text {
            width: parent.width
            visible: text.length > 0
            text: card.toast.body ?? ""
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            maximumLineCount: 4
            elide: Text.ElideRight
            color: Theme.subtle
            font.pixelSize: 13 * Theme.scale
        }

        Flow {
            width: parent.width
            visible: card.buttons.length > 0 || (card.toast.reply && !card.replying)
            spacing: 6 * Theme.scale
            topPadding: 4 * Theme.scale

            Repeater {
                model: card.buttons

                ToastButton {
                    required property var modelData

                    label: modelData.label || modelData.key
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

        Rectangle {
            width: parent.width
            height: replyInput.implicitHeight + 12 * Theme.scale
            visible: card.replying
            color: Theme.background
            border.width: 1
            border.color: Theme.accent

            TextInput {
                id: replyInput

                anchors.fill: parent
                anchors.margins: 6 * Theme.scale
                color: Theme.foreground
                font.pixelSize: 13 * Theme.scale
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
                    color: Theme.muted
                    font: replyInput.font
                }
            }
        }
    }
}
