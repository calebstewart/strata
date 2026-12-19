// Network, volume and brightness for the overlay's tiles, as plain values
// (the battery is the shared Battery singleton).
//
// Quickshell's own services cover network (the NetworkManager backend) and
// volume (PipeWire). Brightness has no Quickshell service, so it
// reads the kernel's backlight in sysfs, which needs no extra package and no
// permission: /sys/class/backlight/*/brightness is world-readable. Sysfs sends
// no change events, so it is only polled while the overlay is visible.
import Quickshell
import Quickshell.Io
import Quickshell.Networking
import Quickshell.Services.Pipewire
import QtQuick

Scope {
    id: root

    // Brightness is polled, and the sink tracked, only while the overlay is up.
    property bool active: false

    // Network: the first connected device, preferring its Wi-Fi network name.
    readonly property var netDevices: Networking.devices?.values ?? []
    readonly property var netDevice: netDevices.find(d => d.connected) ?? null
    readonly property string networkName: {
        if (!netDevice)
            return "offline";
        if (netDevice.type === DeviceType.Wifi) {
            const net = (netDevice.networks?.values ?? []).find(n => n.connected);
            return net ? net.name : "Wi-Fi";
        }
        return "Wired";
    }
    readonly property string networkDetail: !netDevice ? "network" : netDevice.type === DeviceType.Wifi ? "wifi" : "ethernet"

    // Volume of the default sink; -1 when PipeWire is not running.
    readonly property var sink: Pipewire.defaultAudioSink
    // Tracked only while the overlay is up: an untracked node has no audio
    // properties, so the tile reads "--" for the first moments after show.
    PwObjectTracker {
        objects: root.active && root.sink ? [root.sink] : []
    }
    readonly property bool hasVolume: sink !== null && sink.audio !== null
    readonly property int volumePercent: hasVolume ? Math.round(sink.audio.volume * 100) : -1
    readonly property bool muted: hasVolume && sink.audio.muted

    // Brightness in percent; -1 with no backlight (an external monitor only).
    property int brightnessPercent: -1

    Process {
        id: backlight

        command: ["sh", "-c", "for d in /sys/class/backlight/*; do [ -r \"$d/brightness\" ] && echo \"$(cat \"$d/brightness\") $(cat \"$d/max_brightness\")\" && exit 0; done; exit 1"]
        stdout: StdioCollector {
            onStreamFinished: {
                const [cur, max] = text.trim().split(" ").map(Number);
                root.brightnessPercent = max > 0 ? Math.round(100 * cur / max) : -1;
            }
        }
    }

    Timer {
        interval: 1000
        repeat: true
        running: root.active
        triggeredOnStart: true
        onTriggered: {
            if (!backlight.running)
                backlight.running = true;
        }
    }
}
