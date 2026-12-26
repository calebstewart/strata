// The status line, grown into tabs: the top of the overlay shade.
//
// Every segment sits exactly where the status line draws it (the same
// StatusSegments and the same StatusLayout inputs, across the same screen
// width), keeps its 3px colour, and gains a neutral label under it. The
// active project's tab is 5px and fully opaque, with its full name and window
// counts; the others are cut short. Hovering the strip shows every name in
// full (as far as its segment reaches) with its counts, as does `showAll`
// (the status line's hover peek, StatusPeek). The counts end with the time
// the project has had focus today (#247), from strata-core's `projectTime`
// part. Colour stays on the line: no solid blocks.
//
// `reveal` (0..1) is the shade's: the line is there from the start (it lies
// over the status line), the labels and the thicker active tab come in with
// the shade.
import QtQuick
import ".."
import "../capture.js" as Capture
import "../power.js" as Power

Item {
    id: root

    property real reveal: 1
    readonly property bool hovered: hover.hovered
    // Every name in full, as when hovered (the status line's peek).
    property bool showAll: false
    readonly property bool allNames: hovered || showAll
    // The id of the project the pointer is on (its column, line or label),
    // "" when none. The status line brightens that project's segment too
    // while the peek covers it.
    property string hotProject: ""
    // A project whose line is under the pointer where this strip cannot take
    // it itself (the peek clips the line from input): lit like a hovered one.
    property string linePointer: ""

    // A cut-short project name.
    readonly property real shortWidth: 3 * Theme.spaceXxl
    readonly property real labelTop: Theme.statusLineHeight + Theme.spaceS

    readonly property StatusLayout layout: StatusLayout {
        totalWidth: root.width
        gap: Theme.statusLineGap
        projectCount: StatusSegments.projects.length
        showUnread: StatusSegments.unread
        showAgent: StatusSegments.needsYou
        showBattery: Battery.present
        showCapture: StatusSegments.capturing
    }

    // strata-core's `projectTime` part: today's focused seconds by project
    // id; null without strata-core.
    property var projectTime: StrataState.connected ? (StrataState.parts.projectTime ?? null) : null

    // Focused time as "1h 05m", or "40m" under an hour; "" under a minute.
    function focused(seconds) {
        const minutes = Math.floor((seconds || 0) / 60);
        if (minutes < 1)
            return "";
        const h = Math.floor(minutes / 60);
        const m = minutes % 60;
        return h > 0 ? h + "h " + (m < 10 ? "0" : "") + m + "m" : m + "m";
    }

    function counts(p) {
        const parts = [];
        if (p.terminals > 0)
            parts.push(p.terminals + " term");
        if (p.windows > 0)
            parts.push(p.windows + " win");
        const today = focused(root.projectTime?.seconds?.[String(p.id)]);
        if (today !== "")
            parts.push(today);
        return parts.length > 0 ? parts.join(" · ") : "idle";
    }

    // strata-core's `power` part, for the profile and the charge limit in
    // the battery's label (#244); null without strata-core.
    property var power: StrataState.connected ? (StrataState.parts.power ?? null) : null

    // The battery's label (power.js): its charge, time, the charge limit
    // and a profile other than balanced.
    function batteryLabel() {
        const d = Battery.device;
        return Power.peekLabel({
            percent: Battery.percent,
            full: Battery.full,
            charging: Battery.charging,
            chargingNow: Battery.chargingNow,
            pluggedIn: Battery.pluggedIn,
            timeToFull: d.timeToFull ?? 0,
            timeToEmpty: d.timeToEmpty ?? 0
        }, root.power);
    }

    // Room under the labels, the same as above them (labelTop), so they sit
    // in the strip rather than on the edge where the shade begins. Inter's
    // space above capitals and below the baseline are about equal, so equal
    // padding reads as centred.
    readonly property real labelBottom: Theme.spaceS

    implicitHeight: labelTop + label.implicitHeight + labelBottom

    // Measures a label line, for implicitHeight.
    Text {
        id: label

        visible: false
        font: Theme.body
        text: "x"
    }

    HoverHandler {
        id: hover
    }

    // Projects.
    Repeater {
        model: StatusSegments.projects

        Item {
            id: tab

            required property var modelData
            required property int index
            readonly property bool active: modelData.active
            // The pointer is on this column, line or label: both brighten.
            readonly property bool hot: area.containsMouse || root.linePointer === String(modelData.id)

            onHotChanged: {
                const id = String(modelData.id);
                if (hot)
                    root.hotProject = id;
                else if (root.hotProject === id)
                    root.hotProject = "";
            }

            readonly property bool full: active || root.allNames
            // Room for the label inside the segment.
            readonly property real room: Math.max(0, width - 2 * Theme.spaceM)
            readonly property real cap: full ? room : Math.min(room, root.shortWidth)

            x: root.layout.projectX(index)
            width: root.layout.projectWidth
            height: root.height

            Rectangle {
                width: parent.width
                height: tab.active ? Theme.statusLineHeight + Theme.moved(root.reveal) * (Theme.statusTabHeight - Theme.statusLineHeight) : Theme.statusLineHeight
                bottomLeftRadius: tab.active ? Theme.moved(root.reveal) * Theme.radiusChip : 0
                bottomRightRadius: bottomLeftRadius
                color: tab.hot ? Theme.hovered(StatusSegments.projectColor(tab.modelData)) : StatusSegments.projectColor(tab.modelData)
                opacity: tab.active || tab.hot ? 1 : Theme.projectDimOpacity

                Behavior on color {
                    ColorAnimation {
                        duration: Theme.motionFast
                        easing.type: Theme.motionEasing
                    }
                }

                Behavior on opacity {
                    NumberAnimation {
                        duration: Theme.motionFast
                        easing.type: Theme.motionEasing
                    }
                }
            }

            Text {
                id: name

                x: Theme.spaceM
                y: root.labelTop
                width: Math.min(implicitWidth, tab.cap)
                opacity: root.reveal
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: tab.active || tab.hot ? Theme.foreground : root.allNames ? Theme.text2 : Theme.text3

                Behavior on color {
                    ColorAnimation {
                        duration: Theme.motionFast
                        easing.type: Theme.motionEasing
                    }
                }
                font: tab.active ? Theme.withFont(Theme.body, { weight: Font.Medium }) : Theme.body
                text: tab.modelData.name ?? ""
            }

            Text {
                anchors {
                    left: name.right
                    leftMargin: Theme.spaceXs
                    baseline: name.baseline
                }
                width: Math.max(0, tab.cap - name.width - Theme.spaceXs)
                visible: tab.full && width >= Theme.spaceXl
                opacity: root.reveal
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Theme.text3
                font: Theme.hint
                text: root.counts(tab.modelData)
            }

            // The whole column, line included, is one target; the pointer
            // stays an arrow.
            MouseArea {
                id: area

                anchors.fill: parent
                hoverEnabled: true
                onClicked: StrataState.call("project.open", { project: String(tab.modelData.id) })
            }
        }
    }

    // Unread notifications.
    Item {
        visible: StatusSegments.unread
        x: root.layout.unreadX
        width: root.layout.unreadWidth
        height: root.height

        Rectangle {
            width: parent.width
            height: Theme.statusLineHeight
            color: Theme.notify
        }

        FixedLabel {
            visible: root.captureCovers !== "unread"
            color: Theme.text2
            text: StatusSegments.unreadCount + " unread"
        }
    }

    // Agents waiting for the user. The name is cut short before "needs you"
    // is.
    Item {
        id: agentTab

        readonly property var waiting: StatusSegments.waitingAgents

        visible: StatusSegments.needsYou
        x: root.layout.agentX
        width: root.layout.agentWidth
        height: root.height

        Rectangle {
            width: parent.width
            height: Theme.statusLineHeight
            color: Theme.attention
            opacity: 0.8
        }

        Text {
            id: needs

            visible: false
            font: Theme.body
            text: agentTab.waiting.length === 1 ? " needs you" : ""
        }

        FixedLabel {
            id: agentName

            visible: root.captureCovers !== "agent"
            color: Theme.attention
            width: Math.min(implicitWidth, agentTab.width - 2 * Theme.spaceM - needs.implicitWidth)
            text: agentTab.waiting.length === 1 ? (agentTab.waiting[0].title || agentTab.waiting[0].name || "an agent") : agentTab.waiting.length + " agents need you"
        }

        FixedLabel {
            visible: agentName.visible
            anchors.left: agentName.right
            width: Math.min(implicitWidth, agentTab.width - Theme.spaceM - agentName.x - agentName.width)
            color: Theme.attention
            text: needs.text
        }
    }

    // Battery: the same track and charge as the line, and the charge and time
    // left in words, in the warning colour when low.
    Item {
        visible: Battery.present
        x: root.layout.batteryX
        width: root.layout.batteryWidth
        height: root.height

        Rectangle {
            width: parent.width
            height: Theme.statusLineHeight
            color: Theme.muted
            opacity: 0.4
        }

        Rectangle {
            anchors.right: parent.right
            width: parent.width * Battery.charge
            height: Theme.statusLineHeight
            color: Battery.color(Theme.subtle)
        }

        FixedLabel {
            visible: root.captureCovers !== "battery"
            color: Battery.critical ? Theme.error : Battery.low ? Theme.warn : Theme.text2
            text: Battery.present ? root.batteryLabel() : ""
        }
    }

    // The fixed segment just left of the capture segment, whose slot the
    // capture label may take when its own is too narrow: "battery",
    // "agent", "unread", or "" for none.
    readonly property string captureNeighbour: Battery.present ? "battery" : StatusSegments.needsYou ? "agent" : StatusSegments.unread ? "unread" : ""
    // The neighbour whose label the capture label covers right now (it
    // hides), or "".
    readonly property string captureCovers: StatusSegments.capturing && captureText.implicitWidth > layout.captureWidth - 2 * Theme.spaceM ? captureNeighbour : ""

    // Capture in use: the same red line, and what and who in words
    // (`Microphone: Discord`), in red. Who matters most, so a label too
    // long for its slot grows left over its neighbour's slot (whose label
    // then hides) rather than lose the second app's name.
    Item {
        id: captureTab

        // Where the label may start, from this segment's left edge.
        readonly property real labelLeft: Theme.spaceM - (root.captureCovers === "" ? 0 : x - (root.captureCovers === "battery" ? root.layout.batteryX : root.captureCovers === "agent" ? root.layout.agentX : root.layout.unreadX))
        // strata's own recording (#434) counts up while the strip shows.
        readonly property bool recording: Capture.recording(StatusSegments.captureUses) !== null
        property real now: Date.now()

        visible: StatusSegments.capturing
        x: root.layout.captureX
        width: root.layout.captureWidth
        height: root.height

        Rectangle {
            width: parent.width
            height: Theme.statusLineHeight
            color: Theme.error
            opacity: StatusSegments.captureQuiet ? Theme.projectDimOpacity : 1
        }

        FixedLabel {
            id: captureText

            objectName: "captureLabel"
            // Left-aligned like the others while it fits; else its right end
            // stays at the slot's and it reaches left as far as it needs.
            width: Math.min(implicitWidth, captureTab.width - Theme.spaceM - captureTab.labelLeft)
            x: Math.max(captureTab.labelLeft, Math.min(Theme.spaceM, captureTab.width - Theme.spaceM - width))
            color: Theme.error
            text: Capture.label(StatusSegments.captureUses, captureTab.now)
        }

        Timer {
            running: captureTab.recording && root.reveal > 0
            repeat: true
            triggeredOnStart: true
            interval: 1000
            onTriggered: captureTab.now = Date.now()
        }
    }

    component FixedLabel: Text {
        x: Theme.spaceM
        y: root.labelTop
        width: Math.min(implicitWidth, parent.width - 2 * Theme.spaceM)
        opacity: root.reveal
        textFormat: Text.PlainText
        elide: Text.ElideRight
        font: Theme.body
    }
}
