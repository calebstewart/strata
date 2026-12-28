// The 3px colour-only status line along the top of one screen.
//
// One track, read left to right as colour only:
//   - projectColor: where you are, one slot per open project in its own
//     colour (Theme.projectColor), the one this screen shows bright, the
//     rest dimmed to projectDimOpacity (with two monitors, each line lights
//     its own monitor's project);
//   - notify: unread notifications;
//   - attention (pulsing): an agent is blocked on you (needs permission or
//     input), or an app's badge is urgent and its pulse approved (#561);
//   - subtle: battery, its width the charge left; warn below 20%, error
//     below 10%, ok while charging (see Battery.qml);
//   - error, steady, at the far end: a camera or mic is in use or the
//     screen is shared (#288), dimmed to projectDimOpacity while all that
//     is captured is a muted mic. The peek says what and who.
// The fixed segments are flush right and never cover a project slot:
// project slots share the width that is left, with a statusLineGap between
// every pair. A segment that is absent takes no space; every input is
// optional, so a missing `notifications` or `agents` part is never an error.
//
// A project's slot brightens under the pointer and a click on it switches to
// that project. Resting the pointer on the line for Theme.motionDwell shows
// its labels under it (StatusPeek), where a click on a label does the same
// and the slot and its label are one target. The peek
// stays while the pointer is on the line or on the peek, and goes once it has
// been off both for Theme.motionFast: the open peek takes the pointer over
// the line, so moving onto it leaves this window, and the two hover changes
// need not arrive together. Not while the Alt overlay is up: that shows the
// labels itself.
import Quickshell
import QtQuick

PanelWindow {
    id: root

    required property ShellScreen modelData
    // Set by shell.qml: the Alt overlay is open (on any screen).
    property bool overlayOpen: false

    screen: modelData

    // The pointer has rested on the line: the peek is up.
    property bool peeking: false
    readonly property bool pointerHere: hover.hovered || peek.hovered

    HoverHandler {
        id: hover
    }

    Timer {
        interval: Theme.motionDwell
        running: hover.hovered && !root.peeking && !root.overlayOpen
        onTriggered: root.peeking = true
    }

    Timer {
        interval: Theme.motionFast
        running: root.peeking && !root.pointerHere
        onTriggered: root.peeking = false
    }

    onOverlayOpenChanged: if (overlayOpen)
        peeking = false

    readonly property StatusPeek peek: StatusPeek {
        screen: root.modelData
        open: root.peeking && !root.overlayOpen
    }

    anchors {
        top: true
        left: true
        right: true
    }

    implicitHeight: Theme.statusLineHeight
    exclusiveZone: Theme.statusLineHeight
    color: Theme.surface

    // Which segments exist: shared with the overlay's tab strip.
    readonly property var projects: StatusSegments.projects
    readonly property bool unread: StatusSegments.unread
    readonly property bool needsYou: StatusSegments.needsYou

    readonly property bool hasBattery: Battery.present
    readonly property bool capturing: StatusSegments.capturing

    // Where every segment sits; see StatusLayout.qml. Anything that should
    // line up with the line (the overlay's tabs, #31) can build its own
    // StatusLayout from the same inputs, or read this one's x and width.
    readonly property StatusLayout layout: StatusLayout {
        totalWidth: root.width
        gap: Theme.statusLineGap
        projectCount: root.projects.length
        showUnread: root.unread
        showAgent: root.needsYou
        showBattery: root.hasBattery
        showCapture: root.capturing
    }

    Repeater {
        model: root.projects

        Rectangle {
            required property var modelData
            required property int index

            height: parent.height
            width: root.layout.projectWidth
            x: root.layout.projectX(index)
            // Under the pointer here, or in the open peek, which takes the
            // pointer from this window.
            readonly property bool hot: area.containsMouse || root.peek.hotProject === String(modelData.id)

            color: hot ? Theme.hovered(StatusSegments.projectColor(modelData)) : StatusSegments.projectColor(modelData)
            opacity: StatusSegments.shownOn(modelData, root.modelData.name) || hot ? 1 : Theme.projectDimOpacity

            Behavior on color {
                ColorAnimation {
                    duration: Theme.motionFast
                    easing.type: Theme.motionEasing
                }
            }

            // Clicking the line switches project, as its label in the peek
            // does, without waiting for the peek.
            MouseArea {
                id: area

                anchors.fill: parent
                hoverEnabled: true
                onClicked: StrataState.call("project.open", {
                    project: String(modelData.id)
                })
            }

            Behavior on opacity {
                NumberAnimation {
                    duration: Theme.motionFast
                    easing.type: Theme.motionEasing
                }
            }
        }
    }

    Rectangle {
        visible: root.unread
        x: root.layout.unreadX
        width: root.layout.unreadWidth
        height: parent.height
        color: Theme.notify
    }

    Rectangle {
        id: attention

        visible: root.needsYou
        x: root.layout.agentX
        width: root.layout.agentWidth
        height: parent.height
        color: Theme.attention

        SequentialAnimation on opacity {
            running: attention.visible && !Theme.reducedMotion
            loops: Animation.Infinite

            NumberAnimation {
                to: 0.25
                duration: Theme.motionPulse
                easing.type: Easing.InOutSine
            }
            NumberAnimation {
                to: 1.0
                duration: Theme.motionPulse
                easing.type: Easing.InOutSine
            }
        }
    }

    // Faint track plus the charge level, so the empty part reads as empty.
    Item {
        visible: root.hasBattery
        x: root.layout.batteryX
        width: root.layout.batteryWidth
        height: parent.height

        Rectangle {
            anchors.fill: parent
            color: Theme.muted
            opacity: 0.4
        }

        Rectangle {
            anchors.right: parent.right
            height: parent.height
            width: parent.width * Battery.charge
            color: Battery.color(Theme.subtle)
        }
    }

    // Capture in use: steady, never pulsing (that is an agent needing you).
    Rectangle {
        visible: root.capturing
        x: root.layout.captureX
        width: root.layout.captureWidth
        height: parent.height
        color: Theme.error
        opacity: StatusSegments.captureQuiet ? Theme.projectDimOpacity : 1
    }
}
