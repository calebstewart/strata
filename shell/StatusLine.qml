// The 3px colour-only status line along the top of one screen.
//
// One track, read left to right as colour only:
//   - project colours: where you are, one slot per open project in its own
//     colour (Theme.projectColor), the focused one bright, the rest dimmed;
//   - cyan: unread notifications;
//   - pulsing mauve (attention, base0E): an agent is blocked on you (needs
//     permission or input);
//   - subtle (warn/error when low): battery, its width the charge left.
// Every input is optional: a missing `notifications` or `agents` part just
// means that segment is absent, never an error.
import Quickshell
import Quickshell.Services.UPower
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

    // Width of each of the fixed-size status segments, as a share of the line.
    readonly property real segmentShare: 0.1

    // Open projects (and the focused one), in colour order: a project's
    // colour index never changes, so neither does its slot.
    readonly property var projects: (StrataState.projects ?? []).filter(p => p.open || p.active).sort((a, b) => (a.color ?? 0) - (b.color ?? 0))

    readonly property bool unread: (StrataState.parts.notifications?.unread ?? 0) > 0
    readonly property bool needsYou: {
        const agents = StrataState.parts.agents ?? [];
        return agents.some(a => a.state === "needs_permission" || a.state === "waiting_input");
    }

    readonly property var battery: UPower.displayDevice
    readonly property bool hasBattery: battery !== null && battery.ready && battery.isPresent
    readonly property real charge: hasBattery ? Math.max(0, Math.min(1, battery.percentage > 1 ? battery.percentage / 100 : battery.percentage)) : 0
    readonly property bool charging: hasBattery && (battery.state === UPowerDeviceState.Charging || battery.state === UPowerDeviceState.FullyCharged || battery.state === UPowerDeviceState.PendingCharge)

    // Position: one slot per open project in its own colour, the focused
    // one bright and the rest dimmed.
    Repeater {
        model: root.projects

        Rectangle {
            required property var modelData
            required property int index

            height: parent.height
            width: root.width / root.projects.length
            x: index * width
            color: Theme.projectColor(modelData.color ?? 0)
            opacity: modelData.active ? 1 : Theme.projectDimOpacity

            Behavior on opacity {
                NumberAnimation {
                    duration: Theme.motionFast
                    easing.type: Theme.motionEasing
                }
            }
        }
    }

    // Right-aligned group: [notify][attention][battery].
    Row {
        anchors.right: parent.right
        height: parent.height

        Rectangle {
            visible: root.unread
            width: root.width * root.segmentShare
            height: parent.height
            color: Theme.notify
        }

        Rectangle {
            id: attention

            visible: root.needsYou
            width: root.width * root.segmentShare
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
            width: root.width * root.segmentShare
            height: parent.height

            Rectangle {
                anchors.fill: parent
                color: Theme.muted
                opacity: 0.4
            }

            Rectangle {
                anchors.right: parent.right
                height: parent.height
                width: parent.width * root.charge
                color: root.charging ? Theme.ok : root.charge < 0.1 ? Theme.error : root.charge < 0.2 ? Theme.warn : Theme.subtle
            }
        }
    }
}
