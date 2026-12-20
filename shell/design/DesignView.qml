// The design's page: a WebEngineView on the design's file, which is
// agent-written, untrusted content.
//
// - Loading. Before every load the file and the worktree are resolved again
//   (DesignConfig.realpath), and only a file that still resolves to an
//   .html file inside the worktree is loaded, by its resolved path.
//   strata-core checked the path when the design was opened, but the agent
//   may since have swapped the file for a symlink out of the worktree.
// - Reloading. When the file changes on disk, when strata-core bumps `rev`
//   and when remote loads are allowed, keeping the scroll position. Never
//   moves focus.
// - Confinement. The page cannot navigate away from the design, frames
//   load files only from inside the worktree, it opens no windows and gets
//   no permissions. Remote loads are off until `design.remote.allow`; then
//   they are on and the page loses access to other local files.
// - A renderer that dies shows a line with Reload, never a blank page.
//
// The annotator and the note cards (#129) go here: an ApplicationWorld
// user script with a WebChannel bound to that world only
// (`webChannelWorld`), so the page's own scripts never see `qt`. `exploring`
// is the header's Annotate | Explore: in Annotate the annotator takes the
// clicks, in Explore they reach the page.
import QtQuick
import QtWebEngine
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

    // The resolved file, which the view shows ("" when refused), and the
    // resolved worktree. Compared with the local path of a URL (localPath),
    // never with its spelling, which Chromium may escape differently.
    property string pagePath: ""
    property string treePath: ""
    // Why the design is not shown, or why its renderer stopped ("" when all
    // is well). Either covers the view with a line and Reload.
    property string problem: ""
    property string crash: ""
    // The scroll position to restore once the reloaded page is in.
    property point keepScroll: Qt.point(0, 0)
    property bool restoreScroll: false
    // Another check was asked for while one ran.
    property bool recheck: false

    onFileChanged: settle.restart()
    onWorktreeChanged: settle.restart()
    onRevChanged: settle.restart()
    onRemoteChanged: settle.restart()
    Component.onCompleted: reload()

    function fileUrl(path) {
        return "file://" + path.split("/").map(encodeURIComponent).join("/");
    }

    // The file a file: URL names, decoded, without its query or fragment;
    // null for any other URL, or one whose path still has a `.` or `..`
    // segment once decoded.
    function localPath(url) {
        if (!url.startsWith("file://"))
            return null;
        let path = url.slice("file://".length);
        const end = path.search(/[?#]/);
        if (end >= 0)
            path = path.slice(0, end);
        try {
            path = decodeURIComponent(path);
        } catch (e) {
            return null;
        }
        if (!path.startsWith("/") || /\/\.\.?(\/|$)/.test(path))
            return null;
        return path;
    }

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
            restoreScroll = false;
            pagePath = "";
            view.url = "about:blank";
            return;
        }
        problem = "";
        crash = "";
        treePath = tree;
        const url = fileUrl(path);
        if (path === pagePath && localPath(view.url.toString()) === path) {
            keepScroll = view.scrollPosition;
            restoreScroll = true;
            console.info("strata-design:", agentId, "reloading", url);
            view.triggerWebAction(WebEngineView.ReloadAndBypassCache);
        } else {
            restoreScroll = false;
            pagePath = path;
            console.info("strata-design:", agentId, "loading", url);
            view.url = url;
        }
    }

    // What the page may load in a frame. The main frame stays on the
    // design; its own anchors are fine.
    function allowed(url, mainFrame) {
        if (url === "about:blank")
            return true;
        if (mainFrame)
            return pagePath !== "" && localPath(url) === pagePath;
        if (url.startsWith("file:"))
            return treePath !== "" && (localPath(url) ?? "").startsWith(treePath === "/" ? "/" : treePath + "/");
        // about:srcdoc, data: and blob: frames; remote frames are the
        // settings' to allow or block.
        return true;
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

    WebEngineView {
        id: view

        anchors.fill: parent
        backgroundColor: Theme.background

        settings.localContentCanAccessRemoteUrls: root.remote
        settings.localContentCanAccessFileUrls: !root.remote
        settings.javascriptCanOpenWindows: false
        settings.focusOnNavigationEnabled: false
        settings.errorPageEnabled: false

        onNavigationRequested: request => {
            if (!root.allowed(request.url.toString(), request.isMainFrame))
                request.reject();
        }

        // Camera, microphone, location, notifications, clipboard, ...: none.
        onPermissionRequested: permission => permission.deny()

        // New windows (target=_blank, window.open) are never accepted, so
        // none opens; downloads likewise.

        onLoadingChanged: info => {
            if (root.pagePath === "" || root.localPath(info.url.toString()) !== root.pagePath)
                return;
            if (info.status === WebEngineView.LoadSucceededStatus) {
                if (root.restoreScroll)
                    view.runJavaScript("window.scrollTo(" + Number(root.keepScroll.x) + ", " + Number(root.keepScroll.y) + ")", WebEngineScript.ApplicationWorld);
                root.restoreScroll = false;
            } else if (info.status === WebEngineView.LoadFailedStatus) {
                root.problem = "Cannot load " + (root.design?.path ?? "the design") + ": " + info.errorString;
            }
        }

        onRenderProcessTerminated: (status, exitCode) => {
            if (status === WebEngineView.NormalTerminationStatus)
                return;
            const how = status === WebEngineView.CrashedTerminationStatus ? "crashed" : status === WebEngineView.KilledTerminationStatus ? "was killed" : "stopped (exit code " + exitCode + ")";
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
