// The 3px colour-only status line along the top of one screen.
//
// One track, read left to right as colour only:
//   - projectColor: where you are, one slot per open project in its own
//     colour (Theme.projectColor), the focused one bright, the rest dimmed
//     to projectDimOpacity;
//   - notify: unread notifications;
//   - attention (pulsing): an agent is blocked on you (needs permission or
//     input);
//   - subtle: battery, its width the charge left; warn below 20%, error
//     below 10%, ok while charging (see Battery.qml).
// The three fixed segments are flush right and never cover a project slot:
// project slots share the width that is left, with a statusLineGap between
// every pair. A segment that is absent takes no space; every input is
// optional, so a missing `notifications` or `agents` part is never an error.
import Quickshell
import QtQuick

PanelWindow {
    id: root

    required property ShellScreen modelData

    screen: modelData

    anchors {
        top: true
        left: true
        right: true
    }

    implicitHeight: Theme.statusLineHeight
    exclusiveZone: Theme.statusLineHeight
    color: Theme.surface

    // Open projects (and the focused one), in colour order: an open project
    // keeps its colour index until it is closed, so its slot stays put. A
    // focused project that is not open has no colour (`color` is null): it
    // goes last, in a neutral colour, so it never repeats an open one's.
    readonly property var projects: {
        const key = p => typeof p.color === "number" ? p.color : Number.MAX_SAFE_INTEGER;
        return (StrataState.projects ?? []).filter(p => p.open || p.active).sort((a, b) => key(a) - key(b));
    }

    readonly property bool unread: (StrataState.parts.notifications?.unread ?? 0) > 0
    readonly property bool needsYou: {
        const agents = StrataState.parts.agents ?? [];
        return agents.some(a => a.state === "needs_permission" || a.state === "waiting_input");
    }

    readonly property bool hasBattery: Battery.present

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
    }

    Repeater {
        model: root.projects

        Rectangle {
            required property var modelData
            required property int index

            height: parent.height
            width: root.layout.projectWidth
            x: root.layout.projectX(index)
            color: typeof modelData.color === "number" ? Theme.projectColor(modelData.color) : Theme.subtle
            opacity: modelData.active ? 1 : Theme.projectDimOpacity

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
            running: attention.visible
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
}
