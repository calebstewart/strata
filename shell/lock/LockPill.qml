// One lock surface's volume and brightness pill (#276): strata-shell's pill
// (osd/OsdPill.qml), drawn from LockOsd's values, on this surface only when
// it is the screen LockOsd picked. It rises and fades as it does on the
// desktop, and fades out where it was when the next one shows elsewhere.
//
// LockSurface loads this file through a Loader, so if it ever failed to load
// the surface would still come up, without the pill. It takes no input.
import QtQuick
import "osd"

Item {
    id: root

    // From LockSurface: shell.qml's LockOsd, and this surface's screen.
    property var osd: null
    property string screenName: ""

    readonly property bool shown: osd !== null && osd.shown && screenName !== "" && osd.screenName === screenName

    implicitWidth: pill.implicitWidth
    implicitHeight: pill.implicitHeight
    visible: pill.opacity > 0

    OsdPill {
        id: pill

        kind: root.osd?.kind ?? "volume"
        percent: root.osd?.percent ?? -1
        muted: root.osd?.muted ?? false

        width: implicitWidth
        height: implicitHeight
        // Rises a few pixels as it fades in.
        y: root.shown ? 0 : Theme.spaceS
        opacity: root.shown ? 1 : 0

        Behavior on opacity {
            NumberAnimation {
                duration: root.shown ? Theme.motionFast : Theme.motionNormal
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
