// Click-outside for the scratch terminal (#258).
//
// The scratch is an ordinary Alacritty window that Hyprland floats over the
// workspace (nix/hm/scratch.nix); strata-core shows and hides it
// (crates/strata-core/src/project/scratch.rs) and publishes the `scratch`
// part: whether one is shown and its box, in layout coordinates.
//
// While one is shown this transparent panel covers its screen, above the
// windows, with the scratch's box cut out of its input region: clicks on
// the scratch reach it, clicks anywhere else land here and hide it, like a
// click outside the palette. It never takes the keyboard, so every key
// still goes to the terminal. (A layer surface cannot sit between one
// window and the windows behind it, hence a layer above them all with a
// hole in it.)
//
// On the Top layer, not Overlay: the palette, the inbox, the notification
// drawer and the toasts are Overlay surfaces and stay above it, so their
// clicks reach them. Each of those that takes the keyboard hides the
// scratch as it opens (`stay_focused` would hold the keyboard otherwise).
import Quickshell
import Quickshell.Wayland
import QtQuick
import ".."

PanelWindow {
    id: root

    readonly property var part: StrataState.parts.scratch ?? null
    readonly property bool shown: StrataState.connected && part?.shown === true && part.box !== undefined
    readonly property var box: shown ? part.box : null

    // The screen holding the box's centre (layout coordinates, as
    // Quickshell's screens have them).
    readonly property var boxScreen: {
        if (!box)
            return null;
        const cx = box.x + box.width / 2;
        const cy = box.y + box.height / 2;
        return Quickshell.screens.find(s => cx >= s.x && cx < s.x + s.width && cy >= s.y && cy < s.y + s.height) ?? null;
    }

    screen: boxScreen ?? Quickshell.screens[0] ?? null
    visible: shown && boxScreen !== null
    color: "transparent"
    exclusionMode: ExclusionMode.Ignore
    WlrLayershell.layer: WlrLayer.Top
    WlrLayershell.namespace: "strata-scratch-catch"
    WlrLayershell.keyboardFocus: WlrKeyboardFocus.None

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    // The whole surface, minus the scratch's box.
    mask: Region {
        width: root.width
        height: root.height

        Region {
            intersection: Intersection.Subtract
            x: root.box && root.boxScreen ? root.box.x - root.boxScreen.x : 0
            y: root.box && root.boxScreen ? root.box.y - root.boxScreen.y : 0
            width: root.box ? root.box.width : 0
            height: root.box ? root.box.height : 0
        }
    }

    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.AllButtons
        onPressed: StrataState.call("scratch.hide", {})
    }
}
