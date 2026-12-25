// The Agents box: one line per agent from the `agents` state part
// (docs/protocol.md), those waiting for you first. A line is a state dot and
// `title · detail`, cut short so it never runs past the box. Clicking a line
// opens the agent's project and, for a hosted agent, its session in the
// project's agent window. With `projectId` set (an empty project's desktop,
// #403), only that project's agents.
import QtQuick
import ".."
import "../agents"

Box {
    id: root

    function waiting(a) {
        return a.state === "needs_permission" || a.state === "waiting_input" || (a.live?.held?.length ?? 0) > 0;
    }

    function dotColour(state) {
        switch (state) {
        case "needs_permission":
        case "waiting_input":
            return Theme.attention;
        case "running":
            return Theme.accent;
        case "done":
            return Theme.ok;
        case "failed":
            return Theme.error;
        default:
            return Theme.muted;
        }
    }

    // A project's id, or null for every project's agents.
    property var projectId: null

    title: "Agents"
    emptyText: "No agents"
    // Waiting first, then the daemon's order (oldest first). Projects'
    // intake conversations are not listed (docs/agents.md, "Project intake").
    rows: {
        const agents = (StrataState.parts.agents ?? []).filter(a => a.intake !== true && (root.projectId === null || a.projectId === root.projectId));
        return agents.filter(a => waiting(a)).concat(agents.filter(a => !waiting(a)));
    }

    delegate: Item {
        id: line

        required property var modelData

        width: root.listWidth
        height: root.rowHeight

        Rectangle {
            id: dot

            anchors.verticalCenter: parent.verticalCenter
            width: Theme.dotSize
            height: width
            radius: Theme.radiusPill
            color: root.waiting(line.modelData) ? Theme.attention : root.dotColour(line.modelData.state)
        }

        Text {
            anchors {
                left: dot.right
                leftMargin: Theme.spaceS
                right: parent.right
                verticalCenter: parent.verticalCenter
            }
            textFormat: Text.PlainText
            elide: Text.ElideRight
            maximumLineCount: 1
            color: Theme.foreground
            font: Theme.hint
            text: (line.modelData.title || line.modelData.name || line.modelData.projectName || "agent") + " · " + (line.modelData.detail || String(line.modelData.state ?? "unknown").replace("_", " "))
        }

        MouseArea {
            anchors.fill: parent
            enabled: line.modelData.project !== null && line.modelData.project !== undefined
            cursorShape: Qt.PointingHandCursor
            onClicked: {
                const a = line.modelData;
                // A hosted agent's session lives in its project's agent
                // window, which opens the project on the way.
                if (a.hosted === true && typeof a.projectId === "number")
                    AgentWindows.open(a.projectId, a.id);
                else
                    StrataState.call("project.open", { project: String(a.project) });
            }
        }
    }
}
