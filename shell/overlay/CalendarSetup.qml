// The calendars' setup dialog (#261): the calendars shown under the
// overlay's clock, added by their secret iCal address and removed.
//
// Opened through CalendarAccess.setup() (the palette). An address goes to
// strata-core (calendar.add), which reads the feed once, so a wrong one is
// refused at once, and keeps the address in the login keyring. The field
// is cleared after every try and never filled back in; the list shows
// each calendar by its name only.
import Quickshell
import Quickshell.Wayland
import QtQuick
import ".."

PanelWindow {
    id: root

    property bool open: false
    property bool adding: false
    property string error: ""
    // The calendar being removed, so its button says so.
    property string removing: ""

    readonly property var calendar: StrataState.connected ? (StrataState.parts.calendar ?? null) : null
    readonly property var calendars: calendar?.calendars ?? []

    screen: FocusedScreen.screen
    visible: open
    color: "transparent"
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-calendar-setup"
    WlrLayershell.keyboardFocus: open ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    Connections {
        target: CalendarAccess

        function onSetupRequested() {
            root.show();
        }
    }

    function show() {
        address.text = "";
        error = "";
        adding = false;
        removing = "";
        open = true;
        address.forceActiveFocus();
    }

    function close() {
        open = false;
        address.text = "";
    }

    function add() {
        const url = address.text.trim();
        if (adding || url === "")
            return;
        adding = true;
        error = "";
        StrataState.call("calendar.add", { url: url }, err => {
            adding = false;
            address.text = "";
            if (err)
                error = err.message ?? String(err);
        });
    }

    function remove(id) {
        removing = id;
        error = "";
        StrataState.call("calendar.remove", { id: id }, err => {
            removing = "";
            if (err)
                error = err.message ?? String(err);
        });
    }

    // "updated 3 min ago", or what went wrong.
    function detail(c) {
        if (c.error)
            return c.error;
        if (typeof c.fetched !== "number")
            return calendar?.keyringLocked ? "waiting for the keyring" : "not read yet";
        const mins = Math.floor((Date.now() - c.fetched) / 60000);
        if (mins < 1)
            return "updated just now";
        if (mins < 60)
            return "updated " + mins + " min ago";
        return "updated " + Math.floor(mins / 60) + " h ago";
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
                text: "Calendars"
                color: Theme.foreground
                font: Theme.title
            }

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "Today's and tomorrow's events under the clock. strata keeps each address in your login keyring; anyone with it can read that calendar."
                color: Theme.text2
                font: Theme.body
            }

            Text {
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "In Google Calendar: Settings, then your calendar, then Integrate calendar. Copy \"Secret address in iCal format\". Any other https calendar feed (.ics) works too."
                color: Theme.text3
                font: Theme.label
            }

            // The calendars, by name.
            Column {
                visible: root.calendars.length > 0
                width: parent.width
                spacing: Theme.spaceXs

                Repeater {
                    model: root.calendars

                    Rectangle {
                        id: entry

                        required property var modelData

                        width: parent.width
                        height: Theme.rowHeight
                        radius: Theme.radiusRow
                        color: Theme.surfaceHigh

                        Rectangle {
                            id: dot

                            x: Theme.spaceM
                            anchors.verticalCenter: parent.verticalCenter
                            width: Theme.dotSize
                            height: width
                            radius: width / 2
                            color: Theme.projectColor(entry.modelData.color ?? 0)
                        }

                        Text {
                            id: name

                            anchors.left: dot.right
                            anchors.leftMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            width: Math.min(implicitWidth, parent.width / 3)
                            textFormat: Text.PlainText
                            elide: Text.ElideRight
                            text: entry.modelData.name
                            color: Theme.foreground
                            font: Theme.body
                        }

                        Text {
                            anchors.left: name.right
                            anchors.leftMargin: Theme.spaceS
                            anchors.right: removeButton.left
                            anchors.rightMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            textFormat: Text.PlainText
                            elide: Text.ElideRight
                            text: root.detail(entry.modelData)
                            color: entry.modelData.error ? Theme.warn : Theme.text3
                            font: Theme.hint
                        }

                        Button {
                            id: removeButton

                            anchors.right: parent.right
                            anchors.rightMargin: Theme.spaceS
                            anchors.verticalCenter: parent.verticalCenter
                            label: root.removing === entry.modelData.id ? "Removing…" : "Remove"
                            onActivated: root.remove(entry.modelData.id)
                        }
                    }
                }
            }

            Column {
                width: parent.width
                spacing: Theme.spaceXs

                Text {
                    textFormat: Text.PlainText
                    text: "Add a calendar"
                    color: Theme.text2
                    font: Theme.label
                }

                Row {
                    width: parent.width
                    spacing: Theme.spaceS

                    Rectangle {
                        width: parent.width - addButton.width - parent.spacing
                        height: Theme.controlHeight
                        radius: Theme.radiusRow
                        color: Theme.background
                        border.width: Theme.hairline
                        border.color: address.activeFocus ? Theme.accent : Theme.subtle

                        TextInput {
                            id: address

                            anchors.fill: parent
                            anchors.leftMargin: Theme.spaceS
                            anchors.rightMargin: Theme.spaceS
                            verticalAlignment: TextInput.AlignVCenter
                            // A password: not shown over a shoulder.
                            echoMode: TextInput.Password
                            clip: true
                            color: Theme.foreground
                            font: Theme.mono
                            onAccepted: root.add()

                            Text {
                                visible: address.text === ""
                                anchors.verticalCenter: parent.verticalCenter
                                textFormat: Text.PlainText
                                text: "Paste the secret address in iCal format"
                                color: Theme.text3
                                font: Theme.label
                            }
                        }
                    }

                    Button {
                        id: addButton

                        anchors.verticalCenter: parent.verticalCenter
                        label: root.adding ? "Reading…" : "Add"
                        primary: true
                        onActivated: root.add()
                    }
                }
            }

            Text {
                visible: root.error !== "" || !StrataState.connected
                width: parent.width
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "⚠ " + (root.error !== "" ? root.error : "strata-core is not running.")
                color: Theme.warn
                font: Theme.body
            }

            Row {
                anchors.right: parent.right
                spacing: Theme.spaceS

                Button {
                    label: "Close"
                    onActivated: root.close()
                }
            }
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
