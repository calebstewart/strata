// The design's page, agent-written and untrusted: the checks before every
// load, and the line shown instead of the page when something is wrong.
// The browser itself, and what the page may do, is DesignPage.
//
// - Loading. Before every load the file and the worktree are resolved again
//   (DesignConfig.realpath), and only a file that still resolves to an
//   .html file inside the worktree is loaded, by its resolved path.
//   strata-core checked the path when the design was opened, but the agent
//   may since have swapped the file for a symlink out of the worktree. (One
//   swapped in between the check and the load is shown, but the page still
//   reads no other file: DesignPage.)
// - Reloading. When the file changes on disk, when strata-core bumps `rev`
//   and when remote loads are allowed (in a new view and profile), keeping
//   the scroll position. Never moves focus.
// - A renderer that dies shows a line with Reload, never a blank page.
//
// `exploring` is the header's Annotate | Explore (#129): in Annotate the
// annotator takes the clicks, in Explore they reach the page.
import QtQuick
import Quickshell.Io

Item {
    id: root

    required property string agentId
    // The agent's entry in the `designs` part.
    required property var design
    property bool exploring: false

    readonly property string file: design?.file ?? ""
    readonly property string worktree: design?.worktree ?? ""
    readonly property int rev: design?.rev ?? 0
    readonly property bool remote: design?.remote ?? false

    // Why the design is not shown, or why its renderer stopped ("" when all
    // is well). Either covers the view with a line and Reload.
    property string problem: ""
    property string crash: ""
    // Another check was asked for while one ran.
    property bool recheck: false

    onFileChanged: settle.restart()
    onWorktreeChanged: settle.restart()
    onRevChanged: settle.restart()
    onRemoteChanged: settle.restart()
    Component.onCompleted: reload()

    // Checks the file again, then loads or reloads it.
    function reload() {
        settle.stop();
        if (file === "" || worktree === "")
            return;
        if (check.running) {
            recheck = true;
            return;
        }
        check.command = [DesignConfig.realpath, "-e", "--", worktree, file];
        check.running = true;
    }

    // `realpath -e` printed the worktree, then the file, each resolved, and
    // left out what does not exist.
    function checked(output) {
        const lines = output.split("\n").filter(line => line !== "");
        const tree = lines[0] ?? "";
        const path = lines[1] ?? "";
        if (lines.length !== 2 || tree === "" || !path.startsWith(tree === "/" ? "/" : tree + "/") || !path.toLowerCase().endsWith(".html")) {
            problem = "Cannot show " + (design?.path ?? "the design") + ": it is not an .html file inside the worktree (any more).";
            console.warn("strata-design:", agentId, "refused", file, "resolved as", JSON.stringify(lines));
            page.clear();
            return;
        }
        problem = "";
        crash = "";
        console.info("strata-design:", agentId, "showing", path, remote ? "(remote loads allowed)" : "");
        page.show(path);
    }

    // A write is often several events (truncate, write, rename), and the
    // agent opening the file again (a new `rev`) follows its write: one
    // reload for the lot.
    Timer {
        id: settle

        interval: 150
        onTriggered: root.reload()
    }

    Process {
        id: check

        stdout: StdioCollector {
            onStreamFinished: {
                root.checked(text);
                if (root.recheck) {
                    root.recheck = false;
                    Qt.callLater(root.reload);
                }
            }
        }
    }

    // Watches the file (and its directory, so a write through a rename is
    // seen too) without reading it.
    FileView {
        path: root.file
        watchChanges: true
        preload: false
        printErrors: false
        onFileChanged: settle.restart()
    }

    DesignPage {
        id: page

        anchors.fill: parent
        backgroundColor: Theme.background
        remote: root.remote

        onLoadFailed: error => root.problem = "Cannot load " + (root.design?.path ?? "the design") + ": " + error
        onRendererStopped: how => {
            root.crash = "The page's renderer " + how + ".";
            console.warn("strata-design:", root.agentId, root.crash);
        }
    }

    // Covers a refused file, a failed load or a dead renderer.
    Rectangle {
        anchors.fill: parent
        visible: root.problem !== "" || root.crash !== ""
        color: Theme.background

        Row {
            anchors.centerIn: parent
            width: Math.min(implicitWidth, parent.width - 2 * Theme.spaceL)
            spacing: Theme.spaceM

            Text {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, parent.parent.width - 2 * Theme.spaceL - reloadButton.width - Theme.spaceM)
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.crash !== "" ? root.crash : root.problem
                color: Theme.text2
                font: Theme.body
            }

            DesignButton {
                id: reloadButton

                anchors.verticalCenter: parent.verticalCenter
                label: "Reload"
                onClicked: root.reload()
            }
        }
    }
}
