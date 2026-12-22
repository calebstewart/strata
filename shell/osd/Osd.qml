// The volume and brightness pill (#251): a brief level indicator on the
// focused screen after a volume, mute, mic-mute or brightness key.
//
// The key binds ask for it (nix/hm/keymap.nix): each runs its wpctl or
// brightnessctl command, then `quickshell ipc call osd show <kind>`. So it
// shows exactly when a key is pressed, not when the overlay's slider moves or
// an app changes the volume, and it works for brightness, which sends no
// change events. A host's own bind can make the same call.
//
// The levels are read here, not passed in: volume and the mic live from
// PipeWire's default sink and source (tracked always, so the first show is
// already right, and the bar follows if wpctl's change lands after the call),
// brightness from sysfs once per call, after brightnessctl has written it.
//
// The surface floats over windows, bottom centre, and never takes the
// keyboard or the pointer. It is not shown on the lock screen, whose
// session-lock surfaces cover it (#276), nor while the overlay is open.
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Services.Pipewire
import QtQuick
import ".."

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

    // Brightness in percent, -1 until read.
    property int brightnessPercent: -1
    // The screen the pill is (or was last) shown on.
    property var screen: null

    OsdState {
        id: state

        suppressed: root.suppressed
        onShowing: root.screen = FocusedScreen.screen
    }

    IpcHandler {
        target: "osd"

        // kind: "volume", "brightness" or "mic".
        // Brightness shows once its level is read, so it never flashes "--"
        // first, and not at all without a backlight.
        function show(kind: string): void {
            if (kind === "brightness")
                backlight.read();
            else
                state.show(kind);
        }
    }

    Process {
        id: backlight

        // A read already running is stale by the time it ends: read again.
        property bool again: false

        function read() {
            if (running)
                again = true;
            else
                running = true;
        }

        command: ["sh", "-c", "for d in /sys/class/backlight/*; do [ -r \"$d/brightness\" ] && echo \"$(cat \"$d/brightness\") $(cat \"$d/max_brightness\")\" && exit 0; done; exit 1"]
        stdout: StdioCollector {
            onStreamFinished: {
                const [cur, max] = text.trim().split(" ").map(Number);
                if (!(max > 0))
                    return;
                root.brightnessPercent = Math.round(100 * cur / max);
                state.show("brightness");
            }
        }
        onExited: {
            if (again) {
                again = false;
                running = true;
            }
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
            percent: state.kind === "brightness" ? root.brightnessPercent : root.nodeReady ? Math.round(root.node.audio.volume * 100) : -1
            muted: root.nodeReady && root.node.audio.muted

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
                    duration: Theme.motionFast
                    easing.type: Theme.motionEasing
                }
            }
        }
    }
}
