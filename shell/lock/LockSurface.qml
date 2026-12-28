// One screen's lock surface (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase2/lock.html): left-aligned on
// a palette gradient. The clock and date top-left, the password field with
// its hint line in the middle, and a footer with count pills on the left and
// battery and network on the right. With LockConfig.agenda on (#377), the
// next few events show at the top right (LockAgenda.qml). While a volume,
// mute or brightness key is pressed, the level pill shows between the field
// and the footer on the focused screen (LockPill.qml).
//
// The root must always instantiate (see shell.qml), so it holds no logic of
// its own (the veil and its watchdog are a plain Rectangle and Timer; the
// animations live in `content`), and the parts that import optional modules (QtQuick.Shapes,
// Networking, UPower) are Loaders: if one failed to load, the surface would
// still come up without it. After a crash loop (LockConfig.safeMode) they
// are left out altogether: a native crash is not a load failure, and takes
// the whole process with it. Each screen has its own surface but they
// share Auth, so typing lands in the same buffer whichever screen has
// keyboard focus.
//
// The surface itself cannot be animated (the compositor maps it at once),
// so its plain `background` is what shows first. Over that, the gradient and
// the content ease in (Theme.motionNormal): a fade, and a short rise of the
// clock and the password field. Before an authenticated unlock the content
// fades out (Theme.motionFast) while shell.qml waits to unlock. Keys work
// from the first frame: focus does not depend on opacity. In safe mode
// nothing animates. Otherwise nothing moves but the cursor: the hint line's
// space is always reserved, whatever it says.
//
// With LockConfig.desktopFade the surface is transparent, and during a fade
// Hyprland draws the desktop under it (session_lock_xray, set by
// nix/hm/lock.nix for this option). An opaque `veil` then stands in
// for the surface colour, and fades from and to the desktop. It is opaque
// unless an animation is actively taking it down, and a watchdog makes it
// opaque if the fade-in has not finished in time: a bug here must not leave
// the desktop showing behind a locked screen.
import Quickshell
import Quickshell.Wayland
import QtQuick

WlSessionLockSurface {
    id: surface

    // Not `required`: a missing required property would make this surface
    // fail to instantiate, which is the one failure shell.qml avoids.
    property Auth auth
    // From shell.qml: authenticated, and about to unlock or just unlocked
    // (it stays true until the surface is gone). The content fades out;
    // nothing takes input. Going false means the unlock was called off.
    property bool leaving: false
    // From shell.qml: this surface belongs to a fresh lock taken from the
    // desktop, so the veil starts transparent. Read at creation; going false
    // before the fade-in is done covers the desktop at once.
    property bool fromDesktop: false
    // From shell.qml: the volume and brightness pill's state (LockOsd), or
    // null in safe mode or if it failed to load.
    property var osd: null
    // From shell.qml: bumped each time the machine resumes. The clock then
    // reads the wall time again (see `clock`).
    property int wakes: 0

    readonly property bool seeThrough: LockConfig.desktopFade && !LockConfig.safeMode

    color: seeThrough ? "transparent" : Theme.background

    // Only with seeThrough. Follows the content's `backdrop` during the
    // fade-in and the fade-out, and is 1 the rest of the time. Each fade has
    // a watchdog, a plain Timer independent of the animations: one that
    // outlasts its fade by far (an unlock that never came) covers the
    // desktop again.
    Rectangle {
        id: veil

        anchors.fill: parent
        visible: surface.seeThrough
        color: Theme.background
        opacity: {
            if (surface.leaving)
                return exitWatchdog.expired || !content.toDesktop ? 1 : content.backdrop;
            return watchdog.settled ? 1 : content.backdrop;
        }

        Timer {
            id: watchdog

            property bool settled: false

            interval: Theme.motionNormal + 100
            running: true
            onTriggered: settled = true
        }

        // shell.qml unlocks well inside this; by then the surface is gone.
        Timer {
            id: exitWatchdog

            property bool expired: false

            interval: Theme.motionNormal + 500
            running: surface.leaving
            onRunningChanged: {
                if (running)
                    expired = false;
            }
            onTriggered: expired = true
        }
    }

    Loader {
        anchors.fill: parent
        // With the veil, the gradient goes with it; without, it fades in
        // over the surface's own colour.
        opacity: surface.seeThrough ? veil.opacity : content.entered
        source: LockConfig.safeMode ? "" : "Background.qml"
    }

    Item {
        id: content

        // Auth keeps messageIsError after typing clears the message; the
        // error colour goes with the message.
        readonly property bool showingError: surface.auth.messageIsError && surface.auth.message.length > 0

        // The fade-in, 0 to 1: the content's opacity and rise, and (without
        // the veil) the gradient's opacity.
        property real entered: LockConfig.safeMode ? 1 : 0
        // The fade-out, 0 to 1.
        property real gone: 0
        // The veil's opacity while it is animated (see `veil`): 0 shows the
        // desktop, 1 covers it.
        property real backdrop: 1
        // Set as the fade-out starts, with the veil: the veil fades to the
        // desktop. Cleared if the unlock is called off.
        property bool toDesktop: false

        function leave(): void {
            if (LockConfig.safeMode)
                return;
            toDesktop = surface.seeThrough;
            fadeIn.stop();
            fadeBack.stop();
            fadeOut.start();
        }

        // The unlock was called off: cover the desktop again at once, and
        // bring the content back.
        function stay(): void {
            fadeOut.stop();
            toDesktop = false;
            backdrop = 1;
            if (!LockConfig.safeMode)
                fadeBack.start();
        }

        // The fade-in from the desktop was cut short (a suspend is coming):
        // cover the desktop at once, and let the content finish quickly.
        function cover(): void {
            // During the unlock's fade-out the veil is the fade-out's.
            if (backdrop >= 1 || surface.leaving)
                return;
            fadeIn.stop();
            backdrop = 1;
            if (!surface.leaving && !LockConfig.safeMode)
                fadeBack.start();
        }

        anchors.fill: parent
        anchors.leftMargin: parent.width * 0.08
        anchors.rightMargin: parent.width * 0.08
        anchors.topMargin: parent.height * 0.07
        anchors.bottomMargin: parent.height * 0.07
        opacity: entered * (1 - gone)
        focus: true
        Component.onCompleted: {
            // The counts are fetched only while a lock surface exists.
            Counts.surfaces += 1;
            if (LockConfig.safeMode)
                return;
            // A screen connected during the fade-out: nothing to show.
            if (surface.leaving) {
                entered = 1;
                gone = 1;
                return;
            }
            if (surface.seeThrough && surface.fromDesktop)
                backdrop = 0;
            fadeIn.start();
        }
        Component.onDestruction: Counts.surfaces -= 1
        Keys.onPressed: event => {
            surface.auth.handleKey(event);
            event.accepted = true;
        }

        ParallelAnimation {
            id: fadeIn

            NumberAnimation {
                target: content
                property: "entered"
                to: 1
                duration: Theme.motionNormal
                easing.type: Theme.motionEasing
            }

            NumberAnimation {
                target: content
                property: "backdrop"
                to: 1
                duration: Theme.motionNormal
                easing.type: Theme.motionEasing
            }
        }

        // The content goes first; with the veil, the background follows
        // over the longer motionNormal, so the desktop is back before the
        // unlock. shell.qml's UnlockSequence waits for both.
        ParallelAnimation {
            id: fadeOut

            NumberAnimation {
                target: content
                property: "gone"
                to: 1
                duration: Theme.motionFast
                easing.type: Easing.InCubic
            }

            NumberAnimation {
                target: content
                property: "backdrop"
                to: surface.seeThrough ? 0 : 1
                duration: Theme.motionNormal
                easing.type: Theme.motionEasing
            }
        }

        ParallelAnimation {
            id: fadeBack

            NumberAnimation {
                target: content
                property: "gone"
                to: 0
                duration: Theme.motionFast
                easing.type: Theme.motionEasing
            }

            NumberAnimation {
                target: content
                property: "entered"
                to: 1
                duration: Theme.motionFast
                easing.type: Theme.motionEasing
            }
        }

        Connections {
            target: surface

            function onLeavingChanged(): void {
                if (surface.leaving)
                    content.leave();
                else
                    content.stay();
            }

            function onFromDesktopChanged(): void {
                if (!surface.fromDesktop)
                    content.cover();
            }
        }

        // Its minute timer is a QTimer, which counts monotonic time and so
        // stands still through a suspend: on resume it can still be up to a
        // minute from firing, and the time shown is the one the lid was shut
        // at (#396). Turning it off and on makes SystemClock read the wall
        // time now and arm the timer from there.
        SystemClock {
            id: clock

            precision: SystemClock.Minutes
        }

        Connections {
            target: surface

            function onWakesChanged(): void {
                clock.enabled = false;
                clock.enabled = true;
            }
        }

        Column {
            id: time

            anchors.top: parent.top
            anchors.left: parent.left
            spacing: Theme.spaceXs
            transform: Translate {
                y: (1 - Theme.moved(content.entered)) * Theme.spaceM
            }

            Text {
                text: Qt.formatTime(clock.date, Theme.clockFormat)
                color: Theme.foreground
                font: Theme.lockClock
            }

            Text {
                text: Qt.formatDate(clock.date, Theme.dateFormat)
                color: Theme.text2
                font: Theme.withFont(Theme.title, { weight: Font.Normal })
            }
        }

        // The agenda (#377), top right across from the clock, rising in
        // with it. Off by default; a Loader, so a failure leaves the surface
        // without it, and left out in safe mode.
        Loader {
            anchors.top: parent.top
            anchors.right: parent.right
            width: Math.round(parent.width * 0.34)
            transform: Translate {
                y: (1 - Theme.moved(content.entered)) * Theme.spaceM
            }
            source: LockConfig.agenda !== "off" && !LockConfig.safeMode ? "LockAgenda.qml" : ""
            onLoaded: {
                item.now = Qt.binding(() => clock.date);
                item.wakes = Qt.binding(() => surface.wakes);
            }
        }

        // Centred in the space between the date and the footer.
        Column {
            id: authentication

            readonly property real above: time.y + time.height
            readonly property real below: footer.y

            x: 0
            y: Math.round(above + (below - above - height) / 2)
            width: parent.width * 0.46
            spacing: Theme.spaceS
            // A transform, not `y`, so the centring above is unaffected.
            transform: Translate {
                y: (1 - Theme.moved(content.entered)) * Theme.spaceM
            }

            // The password field: a dot per character typed, and the cursor.
            Rectangle {
                width: parent.width
                height: Theme.controlHeight
                radius: Theme.radiusCard
                color: Qt.alpha(Theme.surfaceHigh, Theme.glassOpacity)
                border.width: Theme.hairline
                border.color: content.showingError ? Theme.error : (surface.auth.checking ? Theme.accent : Theme.glassBorder)

                Item {
                    anchors.fill: parent
                    anchors.leftMargin: Theme.spaceL
                    anchors.rightMargin: Theme.spaceL
                    clip: true

                    // Pinned left until the dots fill the field, then right,
                    // so the newest dots and the cursor stay in view.
                    Row {
                        x: Math.min(0, parent.width - width)
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.spaceS

                        Repeater {
                            model: surface.auth.buffer.length

                            Rectangle {
                                anchors.verticalCenter: parent.verticalCenter
                                width: Theme.dotSize
                                height: Theme.dotSize
                                radius: Theme.radiusPill
                                color: Theme.foreground
                            }
                        }

                        Rectangle {
                            anchors.verticalCenter: parent.verticalCenter
                            width: 2 * Theme.hairline
                            height: Theme.spaceL
                            color: Theme.accent
                            // Hidden, not removed, while checking: nothing moves.
                            opacity: !surface.auth.checking && blink.shown ? 1 : 0
                        }
                    }
                }
            }

            // One line, its height reserved even when empty. Lower case
            // throughout, PAM's own messages included, as in the mockup.
            Text {
                width: content.width
                height: hintMetrics.height
                verticalAlignment: Text.AlignVCenter
                elide: Text.ElideRight
                maximumLineCount: 1
                text: {
                    const auth = surface.auth;
                    if (auth.checking)
                        return "checking…";
                    // Why the fingerprint is not being read stays on screen
                    // beside an error, so a finger tried after a typo is
                    // explained.
                    const keyring = "password required to unlock the keyring";
                    if (auth.message.length > 0)
                        return auth.fingerprintBlocked ? auth.message + " · " + keyring : auth.message;
                    if (auth.fingerprintBlocked)
                        return keyring;
                    return auth.fingerprintAllowed ? "touch the fingerprint reader, or type your password" : "type your password";
                }
                color: content.showingError ? Theme.error : Theme.text3
                font: hintMetrics.font

                FontMetrics {
                    id: hintMetrics

                    font: Theme.withFont(Theme.hint, { capitalization: Font.AllLowercase })
                }
            }
        }

        // The cursor blinks at the platform's rate (a hard on and off, not a
        // fade), and shows solid again at each key, as a text field's does.
        Timer {
            id: blink

            property bool shown: true

            function hold(): void {
                shown = true;
                if (running)
                    restart();
            }

            interval: Qt.styleHints.cursorFlashTime / 2
            repeat: true
            running: Qt.styleHints.cursorFlashTime > 0
            onTriggered: shown = !shown
        }

        Connections {
            target: surface.auth

            function onBufferChanged(): void {
                blink.hold();
            }
        }

        // The volume and brightness pill (#276), centred across the screen
        // and midway between the password hint and the footer, clear of
        // both. A Loader, so a failure leaves the surface without it. In
        // `content`, so it fades with the rest on unlock.
        Loader {
            x: Math.round((content.width - width) / 2)
            y: Math.round((authentication.y + authentication.height + footer.y - height) / 2)
            source: surface.osd !== null ? "LockPill.qml" : ""
            onLoaded: {
                item.osd = Qt.binding(() => surface.osd);
                item.screenName = Qt.binding(() => surface.screen?.name ?? "");
            }
        }

        Item {
            id: footer

            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            // Fixed, so the field above stays put as pills come and go.
            height: Theme.spaceXxl

            // Counts only, never content, and nothing at all until
            // something provides them (Counts.qml).
            Row {
                id: pills

                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                spacing: Theme.spaceS
                visible: Counts.available

                CountPill {
                    count: Counts.agentsRunning
                    label: count === 1 ? "agent running" : "agents running"
                    dot: Theme.accent
                }

                CountPill {
                    count: Counts.agentsWaiting
                    label: "waiting"
                    dot: Theme.attention
                }

                CountPill {
                    count: Counts.urgentApps
                    label: count === 1 ? "app needs you" : "apps need you"
                    dot: Theme.attention
                }

                CountPill {
                    count: Counts.unreadNotifications
                    label: count === 1 ? "notification" : "notifications"
                    dot: Theme.notify
                }
            }

            Loader {
                id: status

                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                source: LockConfig.systemStatus && !LockConfig.safeMode ? "SystemStatus.qml" : ""
            }
        }
    }
}
