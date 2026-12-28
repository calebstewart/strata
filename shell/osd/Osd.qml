// The volume and brightness pill (#251): a brief level indicator on the
// focused screen after a volume, mute, mic-mute or brightness key. The same
// pill says when the battery is plugged in, unplugged, or done charging
// (#244, PowerState), watched from UPower rather than asked for, and when
// focus mode starts or ends (#248, FocusState), watched from strata-core's
// `notifications` part, and when night light turns on or off (#252,
// NightLightState), watched from its `nightLight` part, and when strata
// switches to power saver at low battery and back (#412, PowerSaverState),
// watched from its `power` part, and when a monitor is plugged in or
// unplugged and the keyboard layout switches (#439, DisplayState and
// LayoutState), watched from its `display` and `keyboard` parts, and when
// strata paused the players because their output went away (#567,
// UnplugState), watched from its `media` part.
// Shift+Volume sets strata's own sound
// level (#425) and shows it as the "sounds" pill, a bell, with the level the
// key's `strata sound` command reported.
//
// The key binds ask for it (nix/hm/keymap.nix): each runs its wpctl or
// brightnessctl command, then `quickshell ipc call osd volume` (or `mic`), or
// `osd brightness <percent>` with the level brightnessctl reported. So it
// shows exactly when a key is pressed, not when the overlay's slider moves or
// an app changes the volume, and it works for brightness, which sends no
// change events. A host's own bind can make the same call.
//
// Volume and the mic are read here, live from PipeWire's default sink and
// source (tracked always, so the first show is already right, and the bar
// follows if wpctl's change lands after the call). Brightness is passed in:
// the device brightnessctl changed may not be the first in sysfs.
//
// The surface floats over windows, bottom centre, and never takes the
// keyboard or the pointer. It is not shown while the overlay is open. The
// lock screen's session-lock surfaces cover it, so there the lock process
// draws the same pill itself (shell/lock/LockOsd.qml, #276).
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Services.Pipewire
import QtQuick
import ".."
import "../notifications"

Scope {
    id: root

    // The overlay is open: its tiles show the level instead.
    property bool suppressed: false

    readonly property var sink: Pipewire.defaultAudioSink
    readonly property var source: Pipewire.defaultAudioSource

    PwObjectTracker {
        objects: [root.sink, root.source].filter(n => n)
    }

    readonly property var node: state.kind === "mic" ? source : state.kind === "volume" ? sink : null
    readonly property bool nodeReady: node !== null && node.ready && node.audio !== null

    // Brightness in percent, as the brightness key reported it.
    property int brightnessPercent: -1
    // strata's sound level in percent and its mute, as the Shift+Volume
    // key's `strata sound` command reported them.
    property int soundsPercent: -1
    property bool soundsMuted: false
    // The screen the pill is (or was last) shown on.
    property var screen: null

    // The charging pill (#244): plugged in, unplugged, charged.
    PowerState {
        id: powerState

        battery: ({
                present: Battery.present,
                percent: Battery.percent,
                full: Battery.full,
                charging: Battery.charging,
                chargingNow: Battery.chargingNow,
                known: Battery.known,
                pluggedIn: Battery.pluggedIn
            })
        power: StrataState.connected ? (StrataState.parts.power ?? null) : null
        onChanged: state.show("power")
    }

    // The focus pill (#248): focus mode on or off for a project.
    FocusState {
        id: focusState

        notes: StrataState.connected ? (StrataState.parts.notifications ?? null) : null
        current: StrataState.hyprland?.activeProject ?? null
        names: {
            const out = {};
            for (const p of StrataState.projects ?? [])
                out[String(p.id)] = p.name ?? "";
            return out;
        }
        chipProject: NotificationCentre.chipFocusProject
        chipAt: NotificationCentre.chipFocusAt
        onChanged: state.show("focus")
        onChipSeen: NotificationCentre.chipFocusProject = ""
    }

    // The night light pill (#252): on or off, by hand or by the schedule.
    NightLightState {
        id: nightState

        part: StrataState.connected ? (StrataState.parts.nightLight ?? null) : null
        onChanged: state.show("night")
    }

    // The power saver pill (#412): power saver at low battery, and the
    // profile back.
    PowerSaverState {
        id: saverState

        part: StrataState.connected ? (StrataState.parts.power ?? null) : null
        onChanged: state.show("saver")
    }

    // The display pill (#439): a monitor plugged in or unplugged.
    DisplayState {
        id: displayState

        part: StrataState.connected ? (StrataState.parts.display ?? null) : null
        onChanged: state.show("display")
    }

    // The keyboard layout pill (#439): the layout switched.
    LayoutState {
        id: layoutState

        part: StrataState.connected ? (StrataState.parts.keyboard ?? null) : null
        onChanged: state.show("layout")
    }

    // The unplug pill (#567): players paused as their output went away.
    UnplugState {
        id: unplugState

        part: StrataState.connected ? (StrataState.parts.media ?? null) : null
        onChanged: state.show("unplug")
    }

    OsdState {
        id: state

        suppressed: root.suppressed
        onShowing: root.screen = FocusedScreen.screen
    }

    IpcHandler {
        target: "osd"

        // After a wpctl command on the default sink (volume) or source
        // (mic). Nothing shows without the device: the key did nothing.
        //
        // One function per kind, and none named `show`: `quickshell ipc`
        // reads `show` as its own subcommand, so `call osd show volume`
        // fails before it reaches the shell.
        function volume(): void {
            if (root.sink !== null)
                state.show("volume");
        }
        function mic(): void {
            if (root.source !== null)
                state.show("mic");
        }

        // The backlight's new level, from the brightnessctl command that set
        // it (`brightnessctl -m`), so it is the device that changed even on a
        // machine with more than one backlight.
        function brightness(percent: int): void {
            if (percent < 0)
                return;
            root.brightnessPercent = percent;
            state.show("brightness");
        }

        // strata's own sound level and mute (#425), from the `strata
        // sound` command the key ran.
        function sounds(percent: int, muted: bool): void {
            if (percent < 0)
                return;
            root.soundsPercent = percent;
            root.soundsMuted = muted;
            state.show("sounds");
        }
    }

    PanelWindow {
        id: window

        screen: root.screen
        // Kept while the pill fades out.
        visible: root.screen !== null && (state.shown || pill.opacity > 0)

        anchors.bottom: true
        // The pill's bottom edge sits 12% up the screen; the surface is
        // larger by `shadowRoom` all round so the shadow is not clipped.
        margins.bottom: (root.screen ? root.screen.height * 0.12 : 0) - pill.shadowRoom

        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "strata-osd"
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
        exclusionMode: ExclusionMode.Ignore

        color: "transparent"
        implicitWidth: pill.implicitWidth + 2 * pill.shadowRoom
        implicitHeight: pill.implicitHeight + 2 * pill.shadowRoom

        // Clicks go through to the windows underneath.
        mask: Region {}

        OsdPill {
            id: pill

            kind: state.kind || "volume"
            // -1 (unknown) until PipeWire has the device's state: the mic
            // then reads "Mic --" rather than guess.
            percent: state.kind === "power" ? powerState.percent : state.kind === "brightness" ? root.brightnessPercent : state.kind === "sounds" ? root.soundsPercent : root.nodeReady ? Math.round(root.node.audio.volume * 100) : -1
            muted: state.kind === "sounds" ? root.soundsMuted : root.nodeReady && root.node.audio.muted
            powerWord: powerState.word
            plugged: powerState.plugged
            focusWord: focusState.word
            focusDetail: focusState.detail
            focusOn: focusState.active
            nightWord: nightState.word
            nightDetail: nightState.detail
            nightOn: nightState.on
            saverWord: saverState.word
            saverDetail: saverState.detail
            saverGlyph: saverState.glyph
            displayWord: displayState.word
            displayDetail: displayState.detail
            displayPlugged: displayState.plugged
            layoutWord: layoutState.word
            layoutDetail: layoutState.detail
            unplugWord: unplugState.word
            unplugDetail: unplugState.detail

            x: pill.shadowRoom
            width: implicitWidth
            height: implicitHeight
            // Rises a few pixels as it fades in.
            y: pill.shadowRoom + (state.shown ? 0 : Theme.spaceS)
            opacity: state.shown ? 1 : 0

            Behavior on opacity {
                NumberAnimation {
                    duration: state.shown ? Theme.motionFast : Theme.motionNormal
                }
            }
            Behavior on y {
                NumberAnimation {
                    duration: Theme.motionMove(Theme.motionFast)
                    easing.type: Theme.motionEasing
                }
            }
        }
    }
}
