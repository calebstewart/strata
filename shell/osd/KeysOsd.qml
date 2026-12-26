// The keys just pressed (#495): while a recording or a share asked for them
// with the picker's Keys chip, each of strata's binds pressed shows for a
// moment in the bottom-left corner of what is recorded or shared, so the
// video says which shortcut did it.
//
// strata-core's `keys` part says where (`place`: a screen, a project, or a
// region of a screen) and carries each chord as it runs (`seq` counts
// them, so a repeat is seen); it is empty while the session is locked, and
// nothing is shown for a window, whose capture has no pill in it
// (crates/strata-core/src/keys.rs). Only binds with Super, Alt or Ctrl send
// one (nix/hm/hyprland.nix), never plain typing. KeysState merges repeats
// and times each chord out.
//
// The surface floats over windows and never takes the keyboard or the
// pointer, as the volume pill's (Osd.qml), in the same glass namespace.
import Quickshell
import Quickshell.Wayland
import QtQuick
import ".."

Scope {
    id: root

    readonly property var part: StrataState.connected ? (StrataState.parts.keys ?? null) : null
    readonly property var place: part?.place ?? null
    // A region's box on its screen, or null for the whole screen.
    readonly property var region: place && typeof place.width === "number" ? place : null
    readonly property string screenName: {
        if (!place)
            return "";
        if (typeof place.screen === "string")
            return place.screen;
        if (place.project !== undefined) {
            const p = (StrataState.projects ?? []).find(p => p.id === place.project);
            return p?.monitor ?? "";
        }
        return "";
    }
    readonly property var screen: screenName === "" ? null : Quickshell.screens.find(s => s.name === screenName) ?? null

    KeysState {
        id: state
    }

    // Each new chord, as `seq` counts them.
    property int seenSeq: -1
    onPartChanged: {
        const seq = part?.seq ?? 0;
        if (!place || !part?.chord) {
            state.clear();
        } else if (seq !== seenSeq && seenSeq >= 0) {
            state.press(part.chord.combo, part.chord.name, Date.now());
            expiry.wake();
        }
        seenSeq = seq;
    }

    // Wakes for the next row to go, set afresh each time: the soonest may
    // be sooner than the last wait.
    Timer {
        id: expiry

        function wake() {
            const left = state.nextExpiry(Date.now());
            if (left < 0) {
                stop();
                return;
            }
            interval = Math.max(1, left);
            restart();
        }

        onTriggered: {
            state.expire(Date.now());
            wake();
        }
    }

    PanelWindow {
        id: window

        // The pill's corner: inside the region, or the screen's.
        readonly property real inset: Theme.spaceXl

        screen: root.screen
        visible: root.screen !== null && root.place !== null && state.rows.count > 0

        anchors.left: true
        anchors.bottom: true
        margins.left: (root.region ? root.region.x : 0) + inset - column.room
        margins.bottom: (root.region && root.screen ? root.screen.height - root.region.y - root.region.height : 0) + inset - column.room

        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.namespace: "strata-osd"
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.None
        exclusionMode: ExclusionMode.Ignore

        color: "transparent"
        implicitWidth: column.implicitWidth + 2 * column.room
        implicitHeight: column.implicitHeight + 2 * column.room

        // Clicks go through to the windows underneath.
        mask: Region {}

        // The newest at the bottom, nearest the corner; the older above.
        Column {
            id: column

            // Room for the shadow all round, as the volume pill leaves.
            readonly property real room: Theme.shadowRadius + Theme.shadowOffsetY

            x: room
            y: room
            spacing: Theme.spaceS

            Repeater {
                model: state.rows

                KeyChord {
                    required property int index
                    required combo
                    required name
                    required count

                    // Every row but the newest dims.
                    older: index < state.rows.count - 1
                }
            }
        }
    }
}
