// The desktop widgets on one screen (#403): a layer surface on the bottom
// layer, over the host's wallpaper and under every window, that draws no
// background of its own and never takes the keyboard. It shows while the
// workspace this screen shows has no windows (the scratch terminal does
// not count), Home or a project; not while a special workspace (comms,
// research) is open over it or the lock screen covers it. The widgets are in a Loader, so
// nothing of theirs runs while it is hidden.
//
// A window opening maps over the widgets, so they go at once. When the
// last window closes they wait Theme.motionGrace before fading in, so
// closing one window and opening the next does not flash them; switching
// to an empty workspace shows them at once.
import Quickshell
import Quickshell.Hyprland
import Quickshell.Wayland
import QtQuick
import ".."
import "desktop.js" as Desktop

PanelWindow {
    id: root

    required property ShellScreen modelData
    // MediaInfo (the overlay's), or null.
    property var media: null
    property var names: ShellConfig.desktopWidgets
    // DesktopShown, told whether this monitor shows the weather card; or
    // null.
    property var reporter: null

    screen: modelData

    readonly property var monitor: Hyprland.monitorFor(modelData)
    readonly property var workspace: monitor?.activeWorkspace ?? null
    readonly property string workspaceName: workspace?.name ?? ""
    readonly property var addresses: (workspace?.toplevels?.values ?? []).map(t => t.address)
    readonly property bool emptied: workspace !== null && Desktop.empty(addresses, StrataState.parts.scratch ?? null)
    readonly property bool locked: StrataState.parts.notifications?.locked === true
    // The special workspace (comms, research) shown over this monitor, or
    // "": from Hyprland's activespecial events, which name the monitor, so a
    // special workspace left open on a monitor without focus still counts.
    property string special: String(monitor?.lastIpcObject?.specialWorkspace?.name ?? "")
    readonly property bool covered: special !== ""
    readonly property bool wanted: names.length > 0 && emptied && !locked && !covered

    // The project this screen shows (from the hyprland part), or null for
    // Home and anything that is no project's.
    readonly property var project: {
        const entry = (StrataState.hyprland?.monitors ?? []).find(m => m.name === modelData.name);
        const p = StrataState.projects.find(q => q.id === entry?.project);
        return p && p.home !== true ? p : null;
    }

    property bool showing: false
    // When this screen last changed workspace, to skip the grace then.
    property double switchedAt: 0

    // Decided once the event loop is back, after every change one event
    // caused: a switch to an empty workspace changes both `workspace` and
    // `wanted`, in no fixed order, and must not wait the grace.
    function decide() {
        if (!wanted) {
            grace.stop();
            showing = false;
        } else if (showing) {
            grace.stop();
        } else if (Date.now() - switchedAt <= Theme.motionFast) {
            showing = true;
        } else {
            grace.restart();
        }
    }

    // The monitor last reported, kept for when the screen goes and
    // modelData with it.
    property string reportedAs: ""
    // Whether the weather card is on screen here: the widgets show and
    // their layout placed it.
    readonly property bool weatherShown: showing && (content.item?.weatherShown ?? false)
    function report() {
        if (!reporter || !modelData)
            return;
        reportedAs = modelData.name;
        reporter.set(reportedAs, weatherShown);
    }

    onWeatherShownChanged: report()
    Component.onDestruction: if (reporter && reportedAs !== "")
        reporter.set(reportedAs, false)

    onWorkspaceNameChanged: switchedAt = Date.now()
    onWantedChanged: Qt.callLater(decide)
    Component.onCompleted: {
        showing = wanted;
        report();
    }

    Connections {
        target: Hyprland

        function onRawEvent(event) {
            if (event.name === "activespecial")
                root.special = Desktop.special(event.parse(2), root.modelData.name, root.special);
        }
    }

    // The system card's samples, held here so a watch outlives the card
    // that asked for it.
    SysmonWatch {
        id: sysmon
    }

    Timer {
        id: grace

        interval: Theme.motionGrace
        onTriggered: root.showing = root.wanted
    }

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    // Under the status line, which reserves its own zone.
    exclusionMode: ExclusionMode.Normal
    exclusiveZone: 0
    WlrLayershell.layer: WlrLayer.Bottom
    WlrLayershell.namespace: "strata-desktop"
    WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
    color: "transparent"
    visible: showing

    Loader {
        id: content

        anchors {
            fill: parent
            margins: Theme.spaceXxl
        }
        active: root.showing
        opacity: root.showing ? 1 : 0

        Behavior on opacity {
            NumberAnimation {
                duration: Theme.motionNormal
                easing.type: Theme.motionEasing
            }
        }

        sourceComponent: DesktopWidgets {
            names: root.names
            media: root.media
            project: root.project
            sysmon: sysmon
        }
    }
}
