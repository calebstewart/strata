// One design's browser: a WebEngineView with its own off-the-record
// profile, on agent-written, untrusted content. DesignView checks the file
// and calls show(); this keeps the page in its box.
//
// - No local files. `localContentCanAccessFileUrls` is off, always: the
//   page cannot fetch, XHR or embed any file, not even one beside it, so a
//   design is one self-contained .html file (inline CSS and scripts, data:
//   images). Only the view loads the design itself.
// - Remote loads are off (`localContentCanAccessRemoteUrls`) until
//   `remote`. WebSocket and WebRTC are not URL loads and are not held back
//   by that; with no local file to read, the page has only itself to send.
// - Nothing shared. Every view has its own off-the-record profile: no
//   storage on disk, and no localStorage, IndexedDB, cache or
//   BroadcastChannel shared with another design. When `remote` changes the
//   view and its profile are thrown away and made again, so nothing the
//   page stored with remote loads off is there once they are on.
// - Confinement. The main frame stays on the design (its own anchors are
//   fine), frames never load a file: URL, the page opens no windows and
//   gets no permissions.
//
// QtQuick and QtWebEngine only, so nix/tests/design-page.qml can run it
// under qmltestrunner.
//
// The annotator and the note cards (#129) go in the view below, so they
// are made again with it: an ApplicationWorld user script with a
// WebChannel bound to that world only (`webChannelWorld`), so the page's
// own scripts never see `qt`.
import QtQuick
import QtWebEngine

Item {
    id: page

    // Remote loads are allowed for this design.
    property bool remote: false
    property color backgroundColor: "transparent"

    // The file shown (resolved, checked by DesignView), "" for none.
    readonly property alias pagePath: shown.pagePath
    // The current view; a new one each time `remote` changes.
    readonly property WebEngineView view: loader.item

    // The design failed to load, or its renderer stopped.
    signal loadFailed(string error)
    signal rendererStopped(string how)

    // Shows `path`, an absolute, resolved path: reloads it, keeping the
    // scroll position, if it is shown already.
    function show(path) {
        if (view && path === shown.pagePath && localPath(view.url.toString()) === path) {
            shown.keepScroll = view.scrollPosition;
            shown.restoreScroll = true;
            view.triggerWebAction(WebEngineView.ReloadAndBypassCache);
            return;
        }
        // A new view (after `remote` changed) keeps the old one's scroll
        // position for the same file.
        if (path !== shown.pagePath)
            shown.restoreScroll = false;
        shown.pagePath = path;
        if (view)
            view.url = fileUrl(path);
    }

    function clear() {
        shown.restoreScroll = false;
        shown.pagePath = "";
        if (view)
            view.url = "about:blank";
    }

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

    // What the page may load in a frame: the main frame only the design;
    // other frames no file: URL (about:srcdoc, data: and blob: frames are
    // fine; remote ones are the settings' to allow or block).
    function allowed(url, mainFrame) {
        if (url === "about:blank")
            return true;
        if (mainFrame)
            return shown.pagePath !== "" && localPath(url) === shown.pagePath;
        return !url.startsWith("file:");
    }

    // A new view and profile: nothing of the old page's survives. It stays
    // blank until show(), once DesignView has checked the file again.
    onRemoteChanged: {
        if (view && shown.pagePath !== "") {
            shown.keepScroll = view.scrollPosition;
            shown.restoreScroll = true;
        }
        loader.active = false;
        loader.active = true;
    }

    QtObject {
        id: shown

        property string pagePath: ""
        // The scroll position to restore once the reloaded page is in.
        property point keepScroll: Qt.point(0, 0)
        property bool restoreScroll: false
    }

    Loader {
        id: loader

        anchors.fill: parent
        sourceComponent: viewComponent
    }

    Component {
        id: viewComponent

        WebEngineView {
            id: web

            backgroundColor: page.backgroundColor
            // Its own, thrown away with the view: never the default
            // profile, which every view in the process would share.
            profile: WebEngineProfile {
                offTheRecord: true
            }

            settings.localContentCanAccessRemoteUrls: page.remote
            settings.localContentCanAccessFileUrls: false
            settings.javascriptCanOpenWindows: false
            settings.focusOnNavigationEnabled: false
            settings.errorPageEnabled: false

            onNavigationRequested: request => {
                if (!page.allowed(request.url.toString(), request.isMainFrame))
                    request.reject();
            }

            // Camera, microphone, location, notifications, clipboard, ...:
            // none.
            onPermissionRequested: permission => permission.deny()

            // New windows (target=_blank, window.open) are never accepted,
            // so none opens; downloads likewise.

            onLoadingChanged: info => {
                if (shown.pagePath === "" || page.localPath(info.url.toString()) !== shown.pagePath)
                    return;
                if (info.status === WebEngineView.LoadSucceededStatus) {
                    if (shown.restoreScroll)
                        web.runJavaScript("window.scrollTo(" + Number(shown.keepScroll.x) + ", " + Number(shown.keepScroll.y) + ")", WebEngineScript.ApplicationWorld);
                    shown.restoreScroll = false;
                } else if (info.status === WebEngineView.LoadFailedStatus) {
                    page.loadFailed(info.errorString);
                }
            }

            onRenderProcessTerminated: (status, exitCode) => {
                if (status === WebEngineView.NormalTerminationStatus)
                    return;
                page.rendererStopped(status === WebEngineView.CrashedTerminationStatus ? "crashed" : status === WebEngineView.KilledTerminationStatus ? "was killed" : "stopped (exit code " + exitCode + ")");
            }
        }
    }
}
