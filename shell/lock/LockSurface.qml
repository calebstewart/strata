// One screen's lock surface: clock, password field, status line, and the
// counts-only footer.
//
// The root must always instantiate (see shell.qml), so it holds no logic of
// its own. Each screen has its own surface but they share Auth, so typing
// lands in the same buffer whichever screen has keyboard focus.
import Quickshell
import Quickshell.Wayland
import QtQuick

WlSessionLockSurface {
    id: surface

    // Not `required`: a missing required property would make this surface
    // fail to instantiate, which is the one failure shell.qml avoids.
    property Auth auth

    color: Theme.background

    Item {
        id: content

        anchors.fill: parent
        focus: true
        // The counts are fetched only while a lock surface exists.
        Component.onCompleted: Counts.surfaces += 1
        Component.onDestruction: Counts.surfaces -= 1
        Keys.onPressed: event => {
            surface.auth.handleKey(event);
            event.accepted = true;
        }

        SystemClock {
            id: clock

            precision: SystemClock.Minutes
        }

        Column {
            anchors.centerIn: parent
            spacing: Theme.spaceL

            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                text: Qt.formatTime(clock.date, Theme.clockFormat)
                color: Theme.foreground
                font: Theme.display
            }

            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                text: Qt.formatDate(clock.date, Theme.dateFormat)
                color: Theme.text2
                font: Theme.withFont(Theme.title, { weight: Font.Normal })
            }

            Item {
                width: 1
                height: Theme.spaceXl
            }

            // The password field: a dot per character typed, nothing else.
            Rectangle {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 10 * Theme.spaceXxl
                height: Theme.controlHeight
                color: Theme.surface
                border.width: Theme.hairline
                border.color: surface.auth.messageIsError ? Theme.error : (surface.auth.checking ? Theme.accent : Theme.surfaceHigh)

                Text {
                    anchors.centerIn: parent
                    width: parent.width - 2 * Theme.spaceM
                    horizontalAlignment: Text.AlignHCenter
                    elide: Text.ElideLeft
                    text: {
                        if (surface.auth.checking)
                            return "Checking…";
                        if (surface.auth.buffer.length > 0)
                            return "•".repeat(surface.auth.buffer.length);
                        return LockConfig.fingerprint && !surface.auth.fingerprintBlocked ? "Password or fingerprint" : "Password";
                    }
                    color: surface.auth.buffer.length > 0 || surface.auth.checking ? Theme.foreground : Theme.text3
                    font: Theme.withFont(Theme.title, { weight: Font.Normal })
                }
            }

            // Why the fingerprint is not being read. Its own line, so an
            // error ("Wrong password") does not hide it.
            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                visible: surface.auth.fingerprintBlocked
                text: "Password required to unlock the keyring"
                color: Theme.text3
                font: Theme.body
            }

            Text {
                anchors.horizontalCenter: parent.horizontalCenter
                width: 15 * Theme.spaceXxl
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: surface.auth.message
                color: surface.auth.messageIsError ? Theme.error : Theme.text3
                font: Theme.body
            }
        }

        // Counts only, never content, and nothing at all until something
        // provides them (Counts.qml).
        Row {
            anchors.bottom: parent.bottom
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottomMargin: Theme.spaceXl
            spacing: Theme.spaceXl
            visible: Counts.available

            Text {
                visible: Counts.agentsRunning > 0
                text: Counts.agentsRunning + (Counts.agentsRunning === 1 ? " agent running" : " agents running")
                color: Theme.text3
                font: Theme.body
            }

            Text {
                visible: Counts.agentsWaiting > 0
                text: Counts.agentsWaiting + (Counts.agentsWaiting === 1 ? " agent waiting" : " agents waiting")
                color: Theme.attention
                font: Theme.body
            }

            Text {
                visible: Counts.unreadNotifications > 0
                text: Counts.unreadNotifications + (Counts.unreadNotifications === 1 ? " unread notification" : " unread notifications")
                color: Theme.notify
                font: Theme.body
            }
        }
    }
}
