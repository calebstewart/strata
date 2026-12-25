// The desktop widgets on one screen (#403): a layer surface on the bottom
// layer, over the host's wallpaper and under every window, that draws no
// background of its own and never takes the keyboard. It shows while the
// workspace this screen shows has no windows (the scratch terminal does
// not count), Home or a project; not while a special workspace (comms,
// research) is open over it or the lock screen covers it. The widgets are
// built once and kept; hidden, they are paused (DesktopWidgets), so nothing
// of theirs works, and showing them is only a fade.
//
// A window opening maps over the widgets, so they go at once. When the
// last window closes they wait Theme.motionGrace before fading in, so
// closing one window and opening the next does not flash them; switching
// to an empty workspace, or a special workspace or the lock screen leaving
// one emptied a while ago, shows them at once. The surface exists only
// while they show or wait: a mapped one, even clear, is a blurred
// (glass) layer the compositor draws in every frame, and a buffer the size
// of the screen. Hyprland does not animate it in (hm/hyprland.nix): the
// fade here is the only one.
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
    // When this screen's workspace last became empty: a desktop wanted
    // again long after that (a special workspace or the lock screen gone
    // from over it) skips the grace too, as no window is about to open.
    property double emptiedAt: 0
    // Waiting out the grace with the surface already made.
    property bool early: false

    // Decided once the event loop is back, after every change one event
    // caused: a switch to an empty workspace changes both `workspace` and
    // `wanted`, in no fixed order, and must not wait the grace.
    function decide() {
        if (!wanted) {
            grace.stop();
            early = false;
            showing = false;
        } else if (showing) {
            grace.stop();
        } else if (Date.now() - switchedAt <= Theme.motionFast || Date.now() - emptiedAt > Theme.motionGrace) {
            showing = true;
        } else {
            grace.restart();
            // The surface is made while the grace runs (after it starts:
            // making it holds the event loop for a frame or two).
            early = true;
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
    onEmptiedChanged: if (emptied)
        emptiedAt = Date.now()
    onWantedChanged: Qt.callLater(decide)
    onShowingChanged: fadeIn(showing)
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
        id: sysmonWatch
    }

    Timer {
        id: grace

        interval: Theme.motionGrace
        onTriggered: {
            root.showing = root.wanted;
            root.early = false;
        }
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
    // Mapped from the start of the grace, so the surface is made (a round
    // trip with the compositor, a frame or two) while it waits, not after;
    // until it shows it draws nothing and takes no pointer.
    visible: names.length > 0 && (showing || early)
    mask: Region {
        item: root.showing ? content : null
    }

    // Built once, while the desktop is on, and kept: hidden, the widgets
    // are paused (DesktopWidgets), so showing them again is only a fade.
    Loader {
        id: content

        anchors {
            fill: parent
            margins: Theme.spaceXxl
        }
        active: root.names.length > 0
        visible: root.showing
        opacity: 0

        sourceComponent: DesktopWidgets {
            names: root.names
            media: root.media
            project: root.project
            // Not `sysmon: sysmon`: inside DesktopWidgets that names its own
            // property, so the card had no watch.
            sysmon: sysmonWatch
            paused: !root.showing
        }
    }

    // Fades in on show; gone at once on hide, as the window maps over it.
    NumberAnimation {
        id: fade

        target: content
        property: "opacity"
        from: 0
        to: 1
        duration: Theme.motionNormal
        easing.type: Theme.motionEasing
    }

    function fadeIn(on) {
        fade.stop();
        content.opacity = 0;
        if (on)
            fade.start();
    }
}
