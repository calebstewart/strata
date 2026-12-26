// The slot badge (#442): on a screen whose project strata's layout shows
// fewer side windows than it has (`programs.strata.layout.sideVisible`),
// "+n" in the top right corner, the side windows waiting off-screen
// (docs/usage.md#the-badge).
// Mod+J and Mod+K bring them in (nix/hm/layout.lua).
//
// The slot is always the rightmost column, so the corner needs no window
// tracking. The surface takes no input at all (an empty mask): no click,
// no hover, no focus. So it cannot see the pointer itself: while it shows,
// it asks Hyprland where the cursor is (`j/cursorpos` on the request
// socket) a few times a second, and fades while the cursor is over it.
//
// The count is read from Hyprland's clients (`j/clients`): the tiled
// windows on the workspace this screen shows that wait wholly above or
// below it (slot.js). While comms or research (a special workspace) is
// shown over the project, that is the special workspace: the layout keeps
// its own column for each. Asked again on the events that change it, a
// moment after each, once the layout has placed the windows.
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland
import Quickshell.Wayland
import QtQuick
import ".."
import "slot.js" as Slot

PanelWindow {
    id: root

    required property ShellScreen modelData

    readonly property var monitor: Hyprland.monitorFor(modelData)
    // The special workspace (comms, research) shown over this monitor, or
    // "": from Hyprland's activespecial events, which name the monitor, so
    // one left open on a monitor without focus still counts.
    property string special: String(monitor?.lastIpcObject?.specialWorkspace?.name ?? "")
    readonly property string workspace: Slot.shown(special, monitor?.activeWorkspace?.name ?? "")
    // Whether the last clients answer had a fullscreen window on it.
    property bool clientsFullscreen: false
    // No badge over a fullscreen window. A special workspace's is read from
    // the clients only: the monitor's activeWorkspace is the project's.
    readonly property bool covered: clientsFullscreen || special === "" && (monitor?.activeWorkspace?.hasFullscreen ?? false)

    property int count: 0
    property bool pointerOver: false

    screen: modelData
    visible: count > 0 && !covered || pill.opacity > 0

    anchors {
        top: true
        right: true
    }
    // Under the status line, in from the corner; the surface is larger by
    // the shadow's room all round so it is not clipped.
    margins.top: Theme.statusLineHeight + Theme.spaceM - pill.shadowRoom
    margins.right: Theme.spaceM - pill.shadowRoom

    WlrLayershell.layer: WlrLayer.Overlay
    WlrLayershell.namespace: "strata-slot"
    WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
    exclusionMode: ExclusionMode.Ignore

    color: "transparent"
    implicitWidth: pill.implicitWidth + 2 * pill.shadowRoom
    implicitHeight: pill.implicitHeight + 2 * pill.shadowRoom

    mask: Region {}

    SlotPill {
        id: pill

        x: pill.shadowRoom
        y: pill.shadowRoom
        count: root.covered ? 0 : root.count
        faded: root.pointerOver
    }

    // The monitor in layout coordinates: Hyprland reports its size in
    // pixels.
    readonly property var area: monitor ? {
        "x": monitor.x,
        "y": monitor.y,
        "width": monitor.width / monitor.scale,
        "height": monitor.height / monitor.scale
    } : null

    // Where the badge is, in the same coordinates as the cursor.
    readonly property var badgeBox: area ? {
        "x": area.x + area.width - Theme.spaceM - pill.width,
        "y": area.y + Theme.statusLineHeight + Theme.spaceM,
        "width": pill.width,
        "height": pill.height
    } : null

    // After the layout has placed the windows the event is about.
    Timer {
        id: settle

        interval: Theme.motionFast
        onTriggered: {
            clients.connected = false;
            clients.text = "";
            clients.connected = true;
        }
    }

    Connections {
        target: Hyprland

        function onRawEvent(event) {
            switch (event.name) {
            case "openwindow":
            case "closewindow":
            case "movewindow":
            case "movewindowv2":
            case "changefloatingmode":
            case "fullscreen":
            case "workspace":
            case "workspacev2":
            case "focusedmon":
            case "activewindowv2":
                settle.restart();
                break;
            case "activespecial":
                // The workspace change restarts the settle.
                root.special = Slot.special(event.parse(2), root.modelData.name, root.special);
            }
        }
    }

    onWorkspaceChanged: settle.restart()
    Component.onCompleted: settle.restart()

    Socket {
        id: clients

        property string text: ""

        path: Hyprland.requestSocketPath
        onConnectedChanged: if (connected) {
            write("j/clients");
            flush();
        }
        parser: SplitParser {
            splitMarker: ""
            onRead: data => {
                clients.text += data;
                const list = Slot.parseClients(clients.text);
                if (list === null)
                    return;
                clients.connected = false;
                clients.text = "";
                root.count = Slot.hiddenCount(list, root.area, root.workspace);
                root.clientsFullscreen = Slot.fullscreen(list, root.workspace);
            }
        }
    }

    // The cursor, while the badge shows.
    Timer {
        interval: Theme.motionFast
        repeat: true
        running: root.count > 0 && !root.covered
        onRunningChanged: if (!running)
            root.pointerOver = false
        onTriggered: {
            cursor.connected = false;
            cursor.text = "";
            cursor.connected = true;
        }
    }

    Socket {
        id: cursor

        property string text: ""

        path: Hyprland.requestSocketPath
        onConnectedChanged: if (connected) {
            write("cursorpos");
            flush();
        }
        parser: SplitParser {
            splitMarker: ""
            onRead: data => {
                cursor.text += data;
                const at = Slot.parseCursor(cursor.text);
                if (at === null)
                    return;
                cursor.connected = false;
                cursor.text = "";
                root.pointerOver = Slot.over(at, root.badgeBox);
            }
        }
    }
}
