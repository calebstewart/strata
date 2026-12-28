// The overlay shade on one screen. Only the screen the overlay opened on
// (`host.screen`, the focused one) shows it.
//
// A glass shade drops from the status line and slides back up on release;
// the work below it stays visible. It is as tall as its content, at most 60%
// of the screen; past that, the boxes show what fits and say how many more
// there are. Its top is the status line grown into tabs (TabStrip), lying
// exactly over the line. Below: the clock and date, with the day's events
// under them once a calendar is set up (Agenda, #261), the system tiles, the
// Agents and Notifications boxes, and below them, while a removable drive
// is plugged in (#435), the "Drives" box, and while an app runs in the
// background (#297), the "In the background" box, each across the shade.
//
// Unpinned, the layer surface never takes keyboard focus, so Alt chords keep
// reaching the focused window. Pinned (a tile's list is open), it takes the
// keyboard (OnDemand) and a Hyprland focus grab, so Escape reaches it and a
// click anywhere outside the shade clears the grab; either, or losing the
// keyboard any other way, closes it. It takes the pointer over the shade
// alone: the input region is the shade, not the room left below it for its
// shadow, and it is empty while the shade slides up.
import Quickshell
import Quickshell.Hyprland
import Quickshell.Wayland
import QtQuick
import ".."
import "../bluetooth"

PanelWindow {
    id: root

    required property ShellScreen modelData
    required property var host

    readonly property bool here: host.screen === modelData
    readonly property bool open: host.shown && here
    readonly property real maxShadeHeight: Math.round(modelData.height * 0.6)
    // The `calendar` part, while strata-core is there.
    readonly property var calendar: StrataState.connected ? (StrataState.parts.calendar ?? null) : null
    readonly property bool hasAgenda: !!calendar && calendar.configured === true
    readonly property real topHeight: strip.height + Theme.spaceXl + Math.max(clock.height, tiles.height) + Theme.spaceL
    readonly property bool hasApps: appsBox.rows.length > 0
    readonly property real appsHeight: hasApps ? appsBox.implicitHeight + Theme.spaceM : 0
    readonly property bool hasDrives: drivesBox.rows.length > 0
    readonly property real drivesHeight: hasDrives ? drivesBox.implicitHeight + Theme.spaceM : 0
    readonly property bool hasBackground: backgroundBox.rows.length > 0
    readonly property real backgroundHeight: hasBackground ? backgroundBox.implicitHeight + Theme.spaceM : 0
    readonly property real boxesHeight: Math.max(agentsBox.implicitHeight, notesBox.implicitHeight) + appsHeight + drivesHeight + backgroundHeight
    readonly property real shadeHeight: Math.min(maxShadeHeight, Math.ceil(topHeight + boxesHeight + Theme.spaceXl))

    // 0 hidden .. 1 shown. The shade drops down as it opens and slides back
    // up as it closes, so the surface is hidden only once it has reached 0.
    property real reveal: open ? 1 : 0

    Behavior on reveal {
        NumberAnimation {
            duration: Theme.motionSlow
            easing.type: Theme.motionEasing
        }
    }

    screen: modelData
    visible: open || reveal > 0
    mask: open ? openMask : closedMask

    Region {
        id: openMask

        item: shade
    }

    Region {
        id: closedMask
    }

    anchors {
        top: true
        left: true
        right: true
    }
    implicitHeight: shadeHeight + shade.shadowRoom

    // Overlay sits above fullscreen windows and the status line; Ignore so no
    // space is reserved and the strip lies exactly over the line.
    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.keyboardFocus: pinned ? WlrKeyboardFocus.OnDemand : WlrKeyboardFocus.None
    WlrLayershell.namespace: "strata-overlay"
    exclusionMode: ExclusionMode.Ignore
    color: "transparent"

    readonly property bool pinned: open && host.pinned

    // Pinned: keyboard focus on the shade, and cleared by a click outside it
    // (on a window, the empty room below, or another screen), which Hyprland
    // reports here. Taking the keyboard this way moves no window focus, so it
    // does not trip the host's hide on a focus change.
    HyprlandFocusGrab {
        windows: [root]
        active: root.pinned
        onCleared: root.host.close()
    }

    // The keyboard while pinned: Escape closes, wherever focus is inside the
    // shade, and so does the window losing the keyboard once it has had it
    // (the window, not this item, so a tile taking focus does not count).
    Item {
        id: keys

        readonly property bool windowActive: Window.active
        property bool focusSeen: false

        onWindowActiveChanged: {
            if (windowActive)
                focusSeen = root.pinned;
            else if (root.pinned && focusSeen)
                root.host.close();
        }

        Shortcut {
            sequence: "Escape"
            enabled: root.pinned
            onActivated: root.host.close()
        }
    }

    // A list open when the shade closes is closed the next time it opens,
    // the agenda shows its list rather than an event's card (#376), and
    // the now-playing card starts on the first player again: once it
    // has slid away, so the shade does not change as it goes.
    onVisibleChanged: {
        if (!visible) {
            tiles.reset();
            agenda.reset();
        }
    }

    // The shade opening reads the calendars again if they are a few
    // minutes old (strata-core decides).
    onOpenChanged: {
        if (open && hasAgenda)
            StrataState.call("calendar.refresh", {});
        // And the drives' free space.
        if (open && hasDrives)
            StrataState.call("drives.refresh", {});
    }

    onPinnedChanged: {
        keys.focusSeen = pinned && keys.windowActive;
        if (pinned)
            keys.forceActiveFocus();
    }

    // The glass, its top corners above the screen edge so only the bottom
    // ones show. It slides out from under the strip: what lies above the
    // strip's bottom edge is clipped, so the body never shows through the
    // labels while it moves.
    Item {
        y: strip.height
        width: parent.width
        height: parent.height - y
        clip: true

        GlassPanel {
            id: shade

            x: -Theme.hairline
            y: -radius - strip.height - (1 - Theme.moved(root.reveal)) * (root.shadeHeight + shadowRoom)
            width: parent.width + 2 * Theme.hairline
            height: root.shadeHeight + radius

            Item {
                id: bodyArea

                anchors {
                    fill: parent
                    topMargin: shade.radius + strip.height + Theme.spaceXl
                    leftMargin: Theme.spaceXl + Theme.hairline
                    rightMargin: Theme.spaceXl + Theme.hairline
                    bottomMargin: Theme.spaceXl
                }

                // Clock and date. A fixed width while the agenda is under
                // it, so a long title cannot push the tiles aside.
                Column {
                    id: clock

                    width: root.hasAgenda ? Math.max(Theme.agendaWidth, implicitWidth) : implicitWidth
                    spacing: Theme.spaceXs

                    Text {
                        color: Theme.foreground
                        font: Theme.display
                        text: Qt.formatTime(root.host.now, Theme.clockFormat)
                    }
                    Text {
                        color: Theme.text2
                        font: Theme.withFont(Theme.title, { weight: Font.Normal })
                        text: Qt.formatDate(root.host.now, Theme.dateFormat)
                    }
                }

                // The day's events, in the room the tiles leave under the
                // clock: never more, so the shade is as tall as without.
                // A row opens its detail card in the same room, and a
                // meeting's Join chip opens it (#376).
                Agenda {
                    id: agenda

                    visible: root.hasAgenda
                    anchors {
                        top: clock.bottom
                        topMargin: Theme.spaceL
                        left: clock.left
                    }
                    width: clock.width
                    height: Math.max(0, tiles.height - clock.height - Theme.spaceL)
                    part: root.calendar
                    now: root.host.now
                    interactive: true
                    joinable: true
                    host: root.host
                }

                // The control block beside the clock: the sliders over the
                // toggle tiles the home chose (programs.strata.overlay), then
                // the now-playing card (SystemTiles).
                SystemTiles {
                    id: tiles

                    anchors {
                        left: clock.right
                        leftMargin: Theme.spaceXxl
                        right: parent.right
                        top: parent.top
                    }
                    system: root.host.system
                    host: root.host
                    // On screen, not only open: the card still animates
                    // while the shade slides away.
                    shown: root.visible
                    sliderNames: ShellConfig.overlaySliders
                    tileNames: ShellConfig.overlayTiles
                    spend: StrataState.parts.spend ?? null
                    limits: StrataState.parts.limits ?? null
                    capture: StrataState.parts.capture?.uses ?? []
                    projects: StrataState.projects
                    awake: StrataState.connected ? (StrataState.parts.awake ?? null) : null
                    timers: StrataState.connected ? (StrataState.parts.timers ?? null) : null
                    power: StrataState.connected ? (StrataState.parts.power ?? null) : null
                    vpn: StrataState.connected ? (StrataState.parts.vpn ?? null) : null
                    nightLight: StrataState.connected ? (StrataState.parts.nightLight ?? null) : null
                    nightLightOff: StrataState.connected && StrataState.parts.nightLight === undefined
                    location: StrataState.connected ? (StrataState.parts.location ?? null) : null
                    keyboard: StrataState.connected ? (StrataState.parts.keyboard ?? null) : null
                    sound: StrataState.connected ? (StrataState.parts.sound ?? null) : null
                    external: StrataState.connected ? (StrataState.parts.tiles ?? null) : null
                    iconPath: name => Quickshell.iconPath(name, true)
                    appTitle: id => (DesktopEntries.byId(id) ?? DesktopEntries.heuristicLookup(id))?.name ?? ""
                    battery: Battery
                    daemon: StrataState
                    canPair: StrataState.connected && StrataState.parts.bluetooth?.agent === "registered"
                    onPairWanted: BluetoothPairing.show()
                    now: root.host.now
                }

                Item {
                    id: boxes

                    anchors {
                        top: clock.height > tiles.height ? clock.bottom : tiles.bottom
                        topMargin: Theme.spaceL
                        left: parent.left
                        right: parent.right
                        bottom: parent.bottom
                    }

                    // All it needs when that fits. Past the shade's height,
                    // what the boxes above leave, but at least half the room;
                    // each box then says how many more it has.
                    readonly property real topNeeds: Math.max(agentsBox.implicitHeight, notesBox.implicitHeight)
                    // The app badges first (two lines at most, #561), the
                    // drives (a line or two), then the background apps in
                    // what is left.
                    readonly property real appsRoom: root.hasApps ? Math.min(appsBox.implicitHeight, Math.max((height - Theme.spaceM) / 3, height - Theme.spaceM - topNeeds)) : 0
                    readonly property real appsSpace: root.hasApps ? appsRoom + Theme.spaceM : 0
                    readonly property real drivesRoom: root.hasDrives ? Math.min(drivesBox.implicitHeight, Math.max((height - appsSpace - Theme.spaceM) / 3, height - appsSpace - Theme.spaceM - topNeeds)) : 0
                    readonly property real drivesSpace: root.hasDrives ? drivesRoom + Theme.spaceM : 0
                    readonly property real backgroundRoom: root.hasBackground ? Math.min(backgroundBox.implicitHeight, Math.max((height - appsSpace - drivesSpace - Theme.spaceM) / 2, height - appsSpace - drivesSpace - Theme.spaceM - topNeeds)) : 0

                    Row {
                        id: topBoxes

                        width: parent.width
                        height: parent.height - boxes.appsSpace - boxes.drivesSpace - (root.hasBackground ? boxes.backgroundRoom + Theme.spaceM : 0)
                        spacing: Theme.spaceM

                        AgentsSection {
                            id: agentsBox

                            width: (parent.width - parent.spacing) / 2
                            height: parent.height
                        }

                        NotificationsSection {
                            id: notesBox

                            width: (parent.width - parent.spacing) / 2
                            height: parent.height
                        }
                    }

                    AppsSection {
                        id: appsBox

                        visible: root.hasApps
                        y: topBoxes.height + Theme.spaceM
                        width: parent.width
                        height: boxes.appsRoom
                        host: root.host
                    }

                    DrivesSection {
                        id: drivesBox

                        visible: root.hasDrives
                        y: topBoxes.height + boxes.appsSpace + Theme.spaceM
                        width: parent.width
                        height: boxes.drivesRoom
                        host: root.host
                    }

                    BackgroundSection {
                        id: backgroundBox

                        visible: root.hasBackground
                        y: topBoxes.height + boxes.appsSpace + boxes.drivesSpace + Theme.spaceM
                        width: parent.width
                        height: boxes.backgroundRoom
                        host: root.host
                    }
                }
            }
        }
    }

    // The strip's own glass, there once the shade is.
    Rectangle {
        width: parent.width
        height: strip.height
        color: Theme.glass
        opacity: root.reveal
    }

    // The status line as tabs. It stays put over the line while the glass
    // moves; its labels come in with the shade.
    TabStrip {
        id: strip

        width: root.width
        reveal: root.reveal
    }
}
