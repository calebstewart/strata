// Network, Bluetooth, volume, the mic, brightness and media for the overlay's
// system tiles (SystemTiles), as plain values (the battery is the shared
// Battery singleton).
//
// Quickshell's own services cover network (the NetworkManager backend),
// Bluetooth (BlueZ, in BluetoothInfo), volume and the mic (PipeWire), and
// media players (MPRIS, in MediaInfo). Brightness has
// no Quickshell service, so it reads the kernel's backlight in sysfs, which
// needs no extra package and no permission:
// /sys/class/backlight/*/brightness is world-readable. Sysfs sends no change
// events, so it is only polled while the overlay is visible. A Wi-Fi
// network's band is not in Quickshell's API either; it comes from nmcli,
// once per network while the overlay is up, and is left out if nmcli is
// missing.
//
// Brightness is written through logind, not brightnessctl: the backlight's
// sysfs file is root-owned, so brightnessctl needs a udev rule or a setuid
// helper, while logind's Session.SetBrightness lets the user's own active
// session write it with no setup and no extra package. It is called with
// busctl (part of systemd) on /org/freedesktop/login1/session/auto, which
// logind resolves to the caller's session. It fails quietly outside an
// active session (a TTY switch, an ssh login); the tile then goes back to
// the real value.
//
// The Wi-Fi radio is switched with nmcli too: Quickshell's own
// `Networking.wifiEnabled` setter takes the new value before NetworkManager
// has answered and keeps it if NetworkManager refuses, so the tile could not
// wait for the real state. nmcli waits for NetworkManager, and the tile shows
// "Turning on…" until NetworkManager reports the new state (or snaps back
// when it refuses, nmcli is missing, or nothing happens within
// `radioTimeout`). Joining a saved network goes through Quickshell
// (`Network.connect()`); one not saved yet through strata-core's
// `wifi.join`, whose password the palette asks for (#432).
import Quickshell
import Quickshell.Io
import Quickshell.Networking
import Quickshell.Services.Pipewire
import QtQuick
import ".."
import "backlight.js" as Backlight

Scope {
    id: root

    // Brightness is polled, and the sink and source tracked, only while the
    // overlay is up.
    property bool active: false

    // Network. Without NetworkManager there are no devices, and the tile
    // reads "--".
    readonly property bool hasNetworkManager: Networking.backend === NetworkBackendType.NetworkManager
    readonly property var netDevices: Networking.devices?.values ?? []

    // Wi-Fi: the first Wi-Fi device, its radio, and the network it is on.
    readonly property var wifiDevice: netDevices.find(d => d.type === DeviceType.Wifi) ?? null
    readonly property bool hasWifi: wifiDevice !== null
    readonly property bool wifiEnabled: hasWifi && Networking.wifiEnabled
    readonly property var wifiNetworks: wifiDevice?.networks?.values ?? []
    readonly property var wifiNetwork: wifiNetworks.find(n => n.connected) ?? null
    readonly property bool wifiConnected: wifiNetwork !== null
    readonly property string wifiName: wifiNetwork?.name ?? ""
    // 0..1.
    readonly property real wifiSignal: wifiNetwork?.signalStrength ?? 0
    readonly property int wifiNearby: wifiNetworks.length
    // "2.4 GHz", "5 GHz" or "6 GHz"; empty until nmcli has answered.
    property string wifiBand: ""

    // Wired: the first connected Ethernet device, its interface name and
    // link speed in Mb/s (0 when unknown).
    readonly property var wiredDevice: netDevices.find(d => d.type === DeviceType.Wired && d.connected) ?? null
    readonly property bool wiredConnected: wiredDevice !== null
    readonly property string wiredInterface: wiredDevice?.name ?? ""
    readonly property int wiredSpeed: wiredDevice?.linkSpeed ?? 0

    onWifiNameChanged: refreshBand()
    onActiveChanged: {
        refreshBand();
        // A failed join is news only while the overlay is up.
        if (!active)
            wifiErrors = {};
    }

    function refreshBand() {
        wifiBand = "";
        if (active && wifiConnected && wifiDevice.name) {
            band.command = ["nmcli", "-t", "-f", "IN-USE,FREQ", "device", "wifi", "list", "ifname", wifiDevice.name, "--rescan", "no"];
            band.running = true;
        }
    }

    Process {
        id: band

        stdout: StdioCollector {
            onStreamFinished: {
                // "*:5180 MHz" marks the network in use.
                const line = text.split("\n").find(l => l.startsWith("*:"));
                const mhz = line ? parseInt(line.slice(2)) : NaN;
                root.wifiBand = !(mhz > 0) ? "" : mhz < 3000 ? "2.4 GHz" : mhz < 5925 ? "5 GHz" : "6 GHz";
            }
        }
    }

    // The radio state asked for and not yet reported: "on", "off", or ""
    // when settled.
    property string wifiPending: ""

    // Turn the Wi-Fi radio on or off. Ignored while a switch is pending.
    function setWifiEnabled(on) {
        if (!hasWifi || wifiPending !== "" || on === wifiEnabled)
            return;
        wifiPending = on ? "on" : "off";
        radio.command = ["nmcli", "radio", "wifi", wifiPending];
        radio.running = true;
        radioTimeout.restart();
    }

    function radioSettled() {
        wifiPending = "";
        radioTimeout.stop();
    }

    onWifiEnabledChanged: {
        if (wifiPending !== "" && wifiEnabled === (wifiPending === "on"))
            radioSettled();
    }

    Process {
        id: radio

        // Refused (by polkit, say): snap back now rather than at the timeout.
        onExited: code => {
            if (code !== 0)
                root.radioSettled();
        }
    }

    Timer {
        id: radioTimeout

        interval: 10000
        onTriggered: root.radioSettled()
    }

    // Look for networks while the Wi-Fi list is open (SystemTiles, and the
    // palette's "Join Wi-Fi network…"), so it is current. NetworkManager
    // rate-limits the scans. Every SystemInfo says what it wants to
    // WifiJoin, which holds the one Binding on the device.
    property bool wifiScanning: false
    readonly property string scanKey: "info-" + Math.random().toString(36).slice(2)

    onWifiScanningChanged: WifiJoin.want(scanKey, wifiScanning)
    Component.onDestruction: WifiJoin.want(scanKey, false)

    // What a network asks for, as a word: "open", "owe", "wep", "psk",
    // "sae" or "enterprise" (802.1x, which strata does not set up).
    function securityOf(n) {
        switch (n.security) {
        case WifiSecurityType.Open:
            return "open";
        case WifiSecurityType.Owe:
            return "owe";
        case WifiSecurityType.StaticWep:
            return "wep";
        case WifiSecurityType.Sae:
            return "sae";
        case WifiSecurityType.WpaEap:
        case WifiSecurityType.Wpa2Eap:
        case WifiSecurityType.Wpa3SuiteB192:
        case WifiSecurityType.DynamicWep:
        case WifiSecurityType.Leap:
            return "enterprise";
        default:
            return "psk";
        }
    }

    // strata-core's joins of networks not saved yet (#432): the one under
    // way, and why the last attempt on each failed.
    readonly property var coreWifi: StrataState.parts.wifi ?? null
    readonly property string coreJoining: coreWifi?.joining ?? ""
    readonly property var coreErrors: coreWifi?.errors ?? ({})

    // Every network the Wi-Fi device sees, for the tile's list, as plain
    // values: { name, signal (0..1), saved, connected, secure, security,
    // connecting, error }. Hidden networks (no name) are left out.
    readonly property var nearbyNetworks: wifiNetworks.filter(n => n.name).map(n => ({
                name: n.name,
                signal: n.signalStrength,
                saved: n.known,
                connected: n.connected,
                secure: n.security !== WifiSecurityType.Open && n.security !== WifiSecurityType.Owe,
                security: securityOf(n),
                connecting: !n.connected && (n.name === wifiJoining || n.name === coreJoining || n.state === ConnectionState.Connecting),
                error: wifiErrors[n.name] ?? coreErrors[n.name] ?? ""
            }))

    // The saved network being joined, by name, and why the last attempt on
    // a network failed, by name.
    property string wifiJoining: ""
    property var wifiErrors: ({})
    readonly property var joiningNetwork: wifiJoining === "" ? null : wifiNetworks.find(n => n.name === wifiJoining) ?? null
    // NetworkManager has reported the join under way, so its end without a
    // connection is a failure.
    property bool joinStarted: false

    // Join a saved network. An unsaved one would need a password, which the
    // overlay does not ask for.
    function joinWifi(name) {
        const n = wifiNetworks.find(x => x.name === name);
        if (!n || !n.known || n.connected || wifiJoining !== "")
            return;
        setWifiError(name, "");
        wifiJoining = name;
        joinStarted = false;
        joinTimeout.restart();
        n.connect();
    }

    // Join a network that is not saved (#432). An open one is joined at
    // once; one with a password goes through the palette, which asks for
    // it when NetworkManager does. An enterprise one is not set up here.
    function joinNew(name) {
        const n = nearbyNetworks.find(x => x.name === name);
        if (!n || n.saved || n.connected || n.security === "enterprise")
            return;
        if (n.security === "open" || n.security === "owe")
            StrataState.call("wifi.join", { ssid: name }, err => {
                if (err)
                    setWifiError(name, err.message);
            });
        else
            WifiJoin.show({ ssid: name });
    }

    // A hidden network: the palette asks for its name.
    function joinOther() {
        WifiJoin.show({ other: true });
    }

    function setWifiError(name, error) {
        const errors = Object.assign({}, wifiErrors);
        if (error)
            errors[name] = error;
        else
            delete errors[name];
        wifiErrors = errors;
    }

    function joinFailed(error) {
        if (wifiJoining === "")
            return;
        setWifiError(wifiJoining, error);
        joinEnded();
    }

    function joinEnded() {
        wifiJoining = "";
        joinStarted = false;
        joinTimeout.stop();
        joinLost.stop();
    }

    function failText(reason) {
        switch (reason) {
        case ConnectionFailReason.NoSecrets:
            return "no saved password";
        case ConnectionFailReason.WifiClientFailed:
            return "wrong password";
        case ConnectionFailReason.WifiAuthTimeout:
            return "no answer";
        case ConnectionFailReason.WifiNetworkLost:
            return "out of range";
        default:
            return "couldn't connect";
        }
    }

    Connections {
        target: root.joiningNetwork

        function onConnectedChanged() {
            if (root.joiningNetwork.connected)
                root.joinEnded();
        }
        function onStateChanged() {
            const state = root.joiningNetwork.state;
            if (state === ConnectionState.Connecting)
                root.joinStarted = true;
            else if (state === ConnectionState.Disconnected && root.joinStarted)
                joinLost.restart();
        }
        function onConnectionFailed(reason) {
            root.joinFailed(root.failText(reason));
        }
    }

    // A join that ended without a connection: wait a moment for the reason
    // (connectionFailed), then say it failed.
    Timer {
        id: joinLost

        interval: 500
        onTriggered: root.joinFailed("couldn't connect")
    }

    Timer {
        id: joinTimeout

        interval: 45000
        onTriggered: root.joinFailed("couldn't connect")
    }

    // The network vanished from the scan mid-join (or the radio went off).
    onJoiningNetworkChanged: {
        if (wifiJoining !== "" && joiningNetwork === null) {
            if (wifiEnabled)
                joinFailed("out of range");
            else
                joinEnded();
        }
    }

    // Bluetooth: the default adapter and its paired devices (BluetoothInfo).
    readonly property alias bluetooth: bluetoothInfo

    BluetoothInfo {
        id: bluetoothInfo

        active: root.active
    }

    // Media players, for the now-playing card (MediaInfo).
    readonly property alias media: mediaInfo

    MediaInfo {
        id: mediaInfo
    }

    // Whether PipeWire is up: without it volume and the mic read "--"; with
    // it and no input device the mic tile is absent.
    readonly property bool pipewireReady: Pipewire.ready

    // Volume of the default sink; -1 when PipeWire is not running.
    readonly property var sink: Pipewire.defaultAudioSink
    // The mic: the default source, the one the mic-mute key toggles
    // (@DEFAULT_AUDIO_SOURCE@).
    readonly property var source: Pipewire.defaultAudioSource
    // Set by the tiles while the output or input list is open: the listed
    // devices are tracked too, so their rows get the properties that say
    // how they are connected.
    property bool listingAudio: false
    // Tracked only while the overlay is up. An untracked node is not
    // `ready`: its level and properties are not there, so a tile reads "--"
    // for the first moments after show.
    PwObjectTracker {
        objects: !root.active ? [] : [root.sink, root.source].concat(root.listingAudio ? root.sinkNodes.concat(root.sourceNodes) : []).filter(n => n)
    }
    // There is an output, and its level once tracked; untracked, the tile
    // shows the output's name over "--".
    readonly property bool hasSink: sink !== null
    readonly property bool hasVolume: hasSink && sink.ready && sink.audio !== null
    readonly property int volumePercent: hasVolume ? Math.round(sink.audio.volume * 100) : -1
    readonly property bool muted: hasVolume && sink.audio.muted
    // The sink's name for people ("Speakers"), for the tile's detail.
    readonly property string sinkName: sink ? nodeName(sink) : ""

    // There is an input device (the mic tile shows), and its level once
    // tracked. `hasSource` needs no tracking, so the tile never pops in a
    // moment after the overlay does.
    readonly property bool hasSource: source !== null
    readonly property bool hasMic: hasSource && source.ready && source.audio !== null
    // A default input Quickshell has no audio for, tracked or not: a media
    // class it does not map (a virtual source, "Audio/Source/Virtual"). The
    // tile says so rather than wait for a level that never comes; the
    // mic-mute key still works through wpctl.
    readonly property bool micNoLevelControl: hasSource && source.audio === null
    readonly property int micPercent: hasMic ? Math.round(source.audio.volume * 100) : -1
    readonly property bool micMuted: hasMic && source.audio.muted
    readonly property string sourceName: source ? nodeName(source) : ""

    // Every audio output, for the volume tile's list, and every audio input,
    // for the mic's: { id, name, kind, bluetooth, webcam, isDefault }, by
    // name. Empty without PipeWire. Inputs are capture devices only, by the
    // node's type, which is there untracked (its properties are not): no
    // app streams, no duplex nodes and no monitors of outputs. Outputs leave
    // out media ducking's role sinks (#536, nix/media-roles.nix, by name for
    // the same reason): they play into the default sink, so picking one
    // would loop it into itself.
    readonly property var audioNodes: (Pipewire.nodes?.values ?? []).filter(n => n && n.audio && !n.isStream)
    readonly property var sinkNodes: audioNodes.filter(n => n.isSink && !(n.name ?? "").startsWith("strata.role."))
    readonly property var sourceNodes: audioNodes.filter(n => n.type === PwNodeType.AudioSource && !(n.name ?? "").endsWith(".monitor"))
    readonly property var sinks: devices(sinkNodes, sink)
    readonly property var sources: devices(sourceNodes, source)

    function devices(nodes, current) {
        return nodes.map(n => {
            const kind = nodeKind(n);
            return {
                id: n.id,
                name: nodeName(n),
                kind: kind,
                bluetooth: kind === "Bluetooth",
                webcam: (n.properties ?? {})["device.form-factor"] === "webcam",
                isDefault: current !== null && n.id === current.id
            };
        }).sort((a, b) => a.name.localeCompare(b.name));
    }

    function nodeName(n) {
        return n.description || n.nickname || n.name;
    }

    // A guess at how a device is connected ("Bluetooth", "HDMI", "USB",
    // "built-in", or empty) from the node's name and properties.
    function nodeKind(n) {
        const props = n.properties ?? {};
        const name = (n.name ?? "").toLowerCase();
        if (props["device.api"] === "bluez5" || name.startsWith("bluez"))
            return "Bluetooth";
        if (name.includes("hdmi") || name.includes("displayport"))
            return "HDMI";
        if (props["device.bus"] === "usb" || name.includes("usb"))
            return "USB";
        if (props["device.bus"] === "pci" || name.includes("pci"))
            return "built-in";
        return "";
    }

    // The volume tile's actions.
    function setVolume(level) {
        if (hasVolume)
            sink.audio.volume = Math.max(0, level);
    }

    function setMuted(muted) {
        if (hasVolume)
            sink.audio.muted = muted;
    }

    // Make the output with this node id the default; WirePlumber moves the
    // streams that follow the default.
    function setDefaultSink(id) {
        const n = sinkNodes.find(s => s.id === id);
        if (n)
            Pipewire.preferredDefaultAudioSink = n;
    }

    // The mic tile's actions, on the default source.
    function setMicLevel(level) {
        if (hasMic)
            source.audio.volume = Math.max(0, level);
    }

    function setMicMuted(muted) {
        if (hasMic)
            source.audio.muted = muted;
    }

    // Make the input with this node id the default. A Bluetooth headset's
    // input switches it to its call profile while something records, which
    // WirePlumber does by itself.
    function setDefaultSource(id) {
        const n = sourceNodes.find(s => s.id === id);
        if (n)
            Pipewire.preferredDefaultAudioSource = n;
    }

    // The backlight: its device name in sysfs ("intel_backlight"), empty
    // with none (an external monitor only), and its level in percent, -1
    // until read. Read once at startup, so a tile that is absent never shows
    // up a moment after the overlay does.
    property string backlightName: ""
    readonly property bool hasBacklight: backlightName !== ""
    property int brightnessPercent: -1
    // What the tile shows for it ("Built-in display · eDP-1", backlight.js).
    // Named from the sysfs name alone until the link is read; read when the
    // name changes (once, at startup), never on the poll. backlightName
    // stays the device the writes go to.
    property string backlightLabel: ""

    onBacklightNameChanged: {
        backlightLabel = Backlight.labelFor(backlightName, "", "");
        readBacklightInfo();
    }

    // Reads the link for the current name. A read already running for an
    // old name is left to finish: onExited starts this one after it.
    function readBacklightInfo() {
        if (backlightName === "" || backlightInfo.running)
            return;
        backlightInfo.name = backlightName;
        backlightInfo.command = ["sh", "-c", "d=/sys/class/backlight/$1; cat \"$d/type\" 2>/dev/null || echo; l=$(readlink -f \"$d/device\" 2>/dev/null); echo \"${l##*/}\"", "sh", backlightName];
        backlightInfo.running = true;
    }

    // Sets the backlight to level (0..1, never below 1% of the raw range).
    // The tile shows the new level at once; the writer limits the calls to
    // one in flight, the last request winning.
    function setBrightness(level) {
        if (!hasBacklight)
            return;
        brightnessPercent = Math.round(100 * writer.rawFor(level) / writer.max);
        writer.request(level);
    }

    // The sysfs reads that arrive after a write began are stale, so they are
    // dropped; `writes` tells a read it started before one.
    property int writes: 0

    BacklightWriter {
        id: writer

        device: root.backlightName
        onWrite: (device, raw) => {
            root.writes++;
            setBrightness.command = ["busctl", "--system", "call", "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session", "SetBrightness", "ssu", "backlight", device, String(raw)];
            setBrightness.running = true;
        }
    }

    Process {
        id: setBrightness

        // A failure (no session, not the active one) is not reported: the
        // read after it shows what the panel really is.
        stderr: StdioCollector {}
        stdout: StdioCollector {}
        onExited: {
            writer.finished();
            if (!writer.active)
                backlight.running = true;
        }
    }

    Process {
        id: backlight

        property int startedAt: 0

        command: ["sh", "-c", "for d in /sys/class/backlight/*; do [ -r \"$d/brightness\" ] && echo \"${d##*/} $(cat \"$d/brightness\") $(cat \"$d/max_brightness\")\" && exit 0; done; exit 1"]
        onStarted: startedAt = root.writes
        stdout: StdioCollector {
            onStreamFinished: {
                const [name, cur, max] = text.trim().split(" ");
                const ok = Number(max) > 0;
                root.backlightName = ok ? name : "";
                writer.max = ok ? Number(max) : 0;
                // Not while a drag's writes are going out: the panel is
                // behind the pointer, and the fill would jump back.
                if (writer.active || backlight.startedAt !== root.writes)
                    return;
                root.brightnessPercent = ok ? Math.round(100 * Number(cur) / Number(max)) : -1;
            }
        }
    }

    // The backlight's type and the device its `device` link points at, one
    // per line ("raw", "card1-eDP-1"); either can be empty.
    Process {
        id: backlightInfo

        // The name the command reads, set with it.
        property string name: ""

        // The name changed while this ran: its output is dropped, so read
        // again for the new one.
        onExited: {
            if (name !== root.backlightName)
                Qt.callLater(root.readBacklightInfo);
        }
        stdout: StdioCollector {
            onStreamFinished: {
                if (backlightInfo.name !== root.backlightName)
                    return;
                const [type, device] = text.split("\n").map(s => s.trim());
                root.backlightLabel = Backlight.labelFor(root.backlightName, type ?? "", device ?? "");
            }
        }
    }

    Component.onCompleted: backlight.running = true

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
