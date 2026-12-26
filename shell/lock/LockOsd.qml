// The volume and brightness pill on the lock screen (#276): what it shows,
// and when. strata-shell's own pill (shell/osd/Osd.qml) is a layer surface,
// which the session-lock surfaces cover, so while locked the lock process
// draws the same pill (osd/OsdPill.qml, copied in by nix/lock.nix) inside
// each lock surface (LockPill.qml), on the focused monitor.
//
// The key binds call this instance's `osd` target alongside strata-shell's
// (nix/hm/keymap.nix), with the same functions. Calls do nothing unless the
// session is locked. The target only shows a level: it can lock nothing and
// unlock nothing.
//
// Volume and the mic are read live from PipeWire, as in Osd.qml, and only
// while locked; brightness is passed in by the brightness key. The focused
// monitor is Hyprland's. shell.qml loads this file through a Loader and
// leaves it out in safe mode, like the footer status: if PipeWire or the
// Hyprland module failed to load, the lock would still come up, without the
// pill. An Item, not a Scope, for the Loader.
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland
import Quickshell.Services.Pipewire
import QtQuick
import "osd"

Item {
    id: root

    // From shell.qml: the session is locked.
    property bool locked: false

    readonly property var sink: Pipewire.defaultAudioSink
    readonly property var source: Pipewire.defaultAudioSource

    PwObjectTracker {
        objects: root.locked ? [root.sink, root.source].filter(n => n) : []
    }

    readonly property var node: state.kind === "mic" ? source : state.kind === "volume" ? sink : null
    readonly property bool nodeReady: node !== null && node.ready && node.audio !== null

    // Brightness in percent, as the brightness key reported it, and
    // strata's sound level (#425) and mute, as the Shift+Volume key's
    // `strata sound` command reported them: the lock process has no
    // strata-core connection of its own.
    property int brightnessPercent: -1
    property int soundsPercent: -1
    property bool soundsMuted: false

    // What LockPill draws: the pill's kind, level and mute, whether it is
    // up, and the name of the screen it is (or was last) shown on.
    readonly property string kind: state.kind || "volume"
    readonly property bool shown: state.shown
    // -1 (unknown) until PipeWire has the device's state.
    readonly property int percent: state.kind === "brightness" ? brightnessPercent : state.kind === "sounds" ? soundsPercent : nodeReady ? Math.round(node.audio.volume * 100) : -1
    readonly property bool muted: state.kind === "sounds" ? soundsMuted : nodeReady && node.audio.muted
    property string screenName: ""

    OsdState {
        id: state

        // Unlocked: strata-shell's own pill shows the level.
        suppressed: !root.locked
        // Read once per showing, as FocusedScreen.qml does for strata-shell.
        onShowing: root.screenName = Hyprland.focusedMonitor?.name ?? Quickshell.screens[0]?.name ?? ""
    }

    IpcHandler {
        target: "osd"

        // As in Osd.qml: one function per kind, none named `show`.
        function volume(): void {
            if (root.locked && root.sink !== null)
                state.show("volume");
        }
        function mic(): void {
            if (root.locked && root.source !== null)
                state.show("mic");
        }
        function brightness(percent: int): void {
            if (!root.locked || percent < 0)
                return;
            root.brightnessPercent = percent;
            state.show("brightness");
        }
        function sounds(percent: int, muted: bool): void {
            if (!root.locked || percent < 0)
                return;
            root.soundsPercent = percent;
            root.soundsMuted = muted;
            state.show("sounds");
        }
    }
}
