// Remote access's setup dialog (#260, docs/proposals/phone-approvals.md):
// the Discord bot's token and the settings that are not secret.
//
// Opened through RemoteAccess.setup(): a session's Remote chip while remote
// access is not set up (that session is switched on once it is saved), or
// "Remote access: reconfigure" in the palette. The token goes to
// strata-core (agent.remote.configure), which keeps it in the login
// keyring; the field is never filled back in. Left empty on a reconfigure,
// the stored token stays.
//
// After Save the dialog stays up and shows what the bridge found (the
// agentRemote part's status): the bot, the server and who it answers, or
// what is wrong, with the install link while the bot is in no server.
//
// When the bot's server has others in it (another machine's strata bot,
// say), the bridge lists them (agentRemote's server and others) and the
// dialog shows them, whenever it opens, with "Go on with them in the
// server" (agent.remote.confirm). That confirms those members for that
// server only: anyone who joins later is listed again.
import Quickshell
import Quickshell.Wayland
import QtQuick
import ".."

PanelWindow {
    id: root

    property bool open: false
    // The session to switch on once saved, or "".
    property string agentId: ""
    property bool saving: false
    property bool saved: false
    property string error: ""
    // The settings as edited.
    property bool allowOversized: false
    property bool freeText: false
    property bool relay: false
    property bool relayAway: true
    property bool newOn: false

    readonly property var remote: StrataState.parts.agentRemote ?? null
    readonly property bool configured: !!remote && remote.configured === true
    // Who else the bridge found in the server, to confirm.
    readonly property var others: !!remote && remote.status === "error" && !!remote.server ? remote.others ?? [] : []
    property bool confirming: false

    screen: FocusedScreen.screen
    visible: open
    color: "transparent"
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-remote-setup"
    WlrLayershell.keyboardFocus: open ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    Connections {
        target: RemoteAccess

        function onSetupRequested(agentId) {
            root.show(agentId);
        }
    }

    function show(agent) {
        const s = remote ? remote.settings : null;
        agentId = agent;
        allowOversized = !!s && s.allowOversized === true;
        freeText = !!s && s.freeText === true;
        relay = !!s && s.relay === true;
        relayAway = !s || s.relayAway !== false;
        newOn = !!s && !!s.newLevel && s.newLevel !== "off";
        delay.text = String(s ? s.deskDelaySecs : 30);
        token.text = "";
        error = "";
        saving = false;
        saved = false;
        open = true;
        token.forceActiveFocus();
    }

    function close() {
        open = false;
        token.text = "";
    }

    function save() {
        if (saving)
            return;
        const secs = parseInt(delay.text, 10);
        if (isNaN(secs) || secs < 0 || secs > 600) {
            error = "The desk delay is 0 to 600 seconds.";
            return;
        }
        const params = {
            settings: {
                allowOversized: allowOversized,
                freeText: freeText,
                deskDelaySecs: secs,
                relay: relay,
                relayAway: relayAway,
                newLevel: !newOn ? "off" : relay ? "conversation" : "requests"
            }
        };
        if (token.text.trim() !== "")
            params.token = token.text.trim();
        saving = true;
        error = "";
        StrataState.call("agent.remote.configure", params, err => {
            saving = false;
            token.text = "";
            if (err) {
                error = err.message ?? String(err);
                return;
            }
            saved = true;
            if (agentId !== "")
                StrataState.call("agent.remote", {
                    id: agentId,
                    on: true
                }, onErr => {
                    if (onErr)
                        error = onErr.message ?? String(onErr);
                });
        });
    }

    function confirm() {
        if (confirming || others.length === 0)
            return;
        confirming = true;
        error = "";
        StrataState.call("agent.remote.confirm", {
            server: remote.server.id,
            members: others.map(o => o.id)
        }, err => {
            confirming = false;
            if (err)
                error = err.message ?? String(err);
            else
                saved = true;
        });
    }

    Rectangle {
        anchors.fill: parent
        color: Qt.alpha(Theme.background, 0.6)

        MouseArea {
            anchors.fill: parent
            onPressed: root.close()
        }
    }

    Rectangle {
        anchors.centerIn: parent
        width: Math.min(Theme.paletteWidth, parent.width - 2 * Theme.spaceL)
        height: body.implicitHeight + 2 * Theme.spaceL
        radius: Theme.radiusPanel
        color: Theme.surface
        border.width: Theme.hairline
        border.color: Theme.subtle

        MouseArea {
            anchors.fill: parent
        }

        Keys.onEscapePressed: root.close()

        Column {
            id: body

            x: Theme.spaceL
            y: Theme.spaceL
            width: parent.width - 2 * Theme.spaceL
            spacing: Theme.spaceM

            Text {
                width: parent.width
                textFormat: Text.PlainText
                text: root.configured ? "Remote access" : "Set up remote access"
                color: Theme.foreground
                font: Theme.title
            }

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "Answer this machine's agent requests from Discord on your phone. Discord can read everything the bot posts: commands, paths and session titles."
                color: Theme.text2
                font: Theme.body
            }

            Text {
                visible: !root.configured
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "1. Create a Discord server just for this, and turn on two-factor sign-in for your account. Your other machines' bots can share it.\n2. In the Discord Developer Portal, make an application. On its Bot tab, untick Public Bot and copy the token.\n3. Paste it here and save. strata then shows the link that adds the bot to your server."
                color: Theme.text3
                font: Theme.label
            }

            Column {
                width: parent.width
                spacing: Theme.spaceXs

                Text {
                    textFormat: Text.PlainText
                    text: "Bot token"
                    color: Theme.text2
                    font: Theme.label
                }

                Rectangle {
                    width: parent.width
                    height: Theme.controlHeight
                    radius: Theme.radiusRow
                    color: Theme.background
                    border.width: Theme.hairline
                    border.color: token.activeFocus ? Theme.accent : Theme.subtle

                    TextInput {
                        id: token

                        anchors.fill: parent
                        anchors.leftMargin: Theme.spaceS
                        anchors.rightMargin: Theme.spaceS
                        verticalAlignment: TextInput.AlignVCenter
                        echoMode: TextInput.Password
                        clip: true
                        color: Theme.foreground
                        font: Theme.mono
                        onAccepted: root.save()
                        KeyNavigation.tab: delay

                        Text {
                            visible: token.text === ""
                            anchors.verticalCenter: parent.verticalCenter
                            textFormat: Text.PlainText
                            text: root.configured ? "Leave empty to keep the stored token" : "Paste the bot's token"
                            color: Theme.text3
                            font: Theme.label
                        }
                    }
                }
            }

            Toggle {
                label: "Allow requests too long for the card"
                hint: "Offers \"Allow (see file)\": you may allow what you didn't open."
                on: root.allowOversized
                onToggled: root.allowOversized = !root.allowOversized
            }

            Toggle {
                label: "Type to agents from the phone"
                hint: "Messages you type in a channel, /prompt, \"Other…\" answers, Deny with a reason. The text reaches the agent as yours, marked \"from phone\"; start a message with // to keep it back. Needs Message Content Intent on, on the Developer Portal's Bot tab."
                on: root.freeText
                onToggled: root.freeText = !root.freeText
            }

            Toggle {
                label: "Relay conversations"
                hint: "Prompts and each turn's final reply go to Discord, for sessions set to Remote: conversation and intakes on the phone. Discord can read them."
                on: root.relay
                onToggled: root.relay = !root.relay
            }

            Toggle {
                visible: root.relay
                label: "Relay only while away"
                hint: "Only while the session is locked; the last reply follows when you leave."
                on: root.relayAway
                onToggled: root.relayAway = !root.relayAway
            }

            Toggle {
                label: "New sessions start on the phone"
                hint: root.relay ? "At Remote: conversation." : "At Remote: requests."
                on: root.newOn
                onToggled: root.newOn = !root.newOn
            }

            Row {
                width: parent.width
                spacing: Theme.spaceS

                Column {
                    width: parent.width - delayBox.width - parent.spacing

                    Text {
                        textFormat: Text.PlainText
                        text: "Wait before posting while you're at the desk"
                        color: Theme.foreground
                        font: Theme.body
                    }

                    Text {
                        width: parent.width
                        wrapMode: Text.Wrap
                        textFormat: Text.PlainText
                        text: "Seconds. Requests you answer here in time never leave the machine. While locked, they go at once."
                        color: Theme.text3
                        font: Theme.label
                    }
                }

                Rectangle {
                    id: delayBox

                    anchors.verticalCenter: parent.verticalCenter
                    width: 4 * Theme.controlHeight
                    height: Theme.controlHeight
                    radius: Theme.radiusRow
                    color: Theme.background
                    border.width: Theme.hairline
                    border.color: delay.activeFocus ? Theme.accent : Theme.subtle

                    TextInput {
                        id: delay

                        anchors.fill: parent
                        anchors.leftMargin: Theme.spaceS
                        anchors.rightMargin: Theme.spaceS
                        verticalAlignment: TextInput.AlignVCenter
                        horizontalAlignment: TextInput.AlignRight
                        // Checked on save: 0 to 600.
                        inputMethodHints: Qt.ImhDigitsOnly
                        color: Theme.foreground
                        font: Theme.mono
                        onAccepted: root.save()
                        KeyNavigation.tab: token
                    }
                }
            }

            // What the bridge found once saved, or what is wrong.
            Text {
                readonly property string status: root.remote ? root.remote.status : "off"

                visible: root.error !== "" || (root.saved && !!root.remote)
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.error !== "" ? "⚠ " + root.error : status === "connected" ? "✓ " + (root.remote.detail ?? "Connected") : status === "error" ? "⚠ " + (root.remote.detail ?? "The bridge reported an error") : status === "connecting" ? "Checking the token…" : "The bridge is not running (strata-remote.service)."
                color: root.error !== "" || status === "error" ? Theme.warn : status === "connected" ? Theme.ok : Theme.text3
                font: Theme.body
            }

            Text {
                visible: root.saved && !!root.remote && !!root.remote.link
                textFormat: Text.PlainText
                text: "Add the bot to your server ↗"
                color: Theme.accent
                font: Theme.body

                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: Qt.openUrlExternally(root.remote.link)
                }
            }

            // Who else is in the server: bots first, then people.
            Column {
                visible: root.others.length > 0
                width: parent.width
                spacing: Theme.spaceS

                Text {
                    visible: !root.saved
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: "⚠ " + (root.remote?.detail ?? "The server has others in it")
                    color: Theme.warn
                    font: Theme.body
                }

                Rectangle {
                    width: parent.width
                    height: othersList.implicitHeight
                    radius: Theme.radiusRow
                    color: "transparent"
                    border.width: Theme.hairline
                    border.color: Theme.subtle

                    Column {
                        id: othersList

                        width: parent.width

                        Repeater {
                            model: root.others

                            Item {
                                required property var modelData

                                width: othersList.width
                                height: otherRow.implicitHeight + 2 * Theme.spaceS

                                Row {
                                    id: otherRow

                                    x: Theme.spaceM
                                    anchors.verticalCenter: parent.verticalCenter
                                    spacing: Theme.spaceS

                                    Text {
                                        id: otherName

                                        textFormat: Text.PlainText
                                        text: modelData.name
                                        color: Theme.foreground
                                        font: Theme.body
                                    }

                                    Text {
                                        anchors.baseline: otherName.baseline
                                        textFormat: Text.PlainText
                                        text: (modelData.bot ? "bot" : "person") + (modelData.admin ? " · Administrator: reads every channel" : "") + (modelData.confirmed ? " · confirmed" : " · new")
                                        color: modelData.admin || !modelData.bot ? Theme.warn : Theme.text3
                                        font: Theme.label
                                    }
                                }
                            }
                        }
                    }
                }

                Text {
                    width: parent.width
                    wrapMode: Text.Wrap
                    textFormat: Text.PlainText
                    text: "Only you and this bot see its channels, but everyone here sees the server, and an Administrator reads every channel. Going on confirms these, in this server only: anyone who joins later is asked about again."
                    color: Theme.text3
                    font: Theme.label
                }
            }

            Row {
                anchors.right: parent.right
                spacing: Theme.spaceS

                Button {
                    label: root.saved ? "Close" : "Cancel"
                    onActivated: root.close()
                }

                Button {
                    visible: !root.saved || root.remote?.status === "error"
                    label: root.saving ? "Saving…" : root.configured ? "Save" : "Save and turn on"
                    primary: root.others.length === 0
                    onActivated: root.save()
                }

                Button {
                    visible: root.others.length > 0
                    label: root.confirming ? "Confirming…" : "Go on with them in the server"
                    primary: true
                    onActivated: root.confirm()
                }
            }
        }
    }

    component Toggle: Item {
        id: toggle

        property string label
        property string hint
        property bool on: false

        signal toggled

        width: parent.width
        height: Math.max(texts.implicitHeight, Theme.controlHeight)

        Column {
            id: texts

            anchors.verticalCenter: parent.verticalCenter
            width: parent.width - knob.width - Theme.spaceS

            Text {
                textFormat: Text.PlainText
                text: toggle.label
                color: Theme.foreground
                font: Theme.body
            }

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: toggle.hint
                color: Theme.text3
                font: Theme.label
            }
        }

        Rectangle {
            id: knob

            anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            width: 2 * height
            height: Theme.dotSize * 2
            radius: height / 2
            color: toggle.on ? Theme.accent : Theme.surfaceHigh

            Rectangle {
                x: toggle.on ? parent.width - width - 2 : 2
                anchors.verticalCenter: parent.verticalCenter
                width: parent.height - 4
                height: width
                radius: width / 2
                color: toggle.on ? Theme.background : Theme.text3
            }
        }

        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.PointingHandCursor
            onClicked: toggle.toggled()
        }
    }

    component Button: Rectangle {
        id: button

        property string label
        property bool primary: false

        signal activated

        width: buttonLabel.implicitWidth + 2 * Theme.spaceM
        height: buttonLabel.implicitHeight + 2 * Theme.spaceS
        radius: Theme.radiusRow
        color: primary ? Theme.accent : area.containsMouse ? Theme.surfaceHigh : "transparent"
        border.width: primary ? 0 : Theme.hairline
        border.color: Theme.subtle

        Text {
            id: buttonLabel

            anchors.centerIn: parent
            textFormat: Text.PlainText
            text: button.label
            color: button.primary ? Theme.background : Theme.foreground
            font: Theme.label
        }

        MouseArea {
            id: area

            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: button.activated()
        }
    }
}
