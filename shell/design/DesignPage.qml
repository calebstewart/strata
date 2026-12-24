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
// - Notes (#129). The annotator (annotator.js) runs in the page in
//   WebEngineScript.ApplicationWorld, an isolated world, from
//   DocumentCreation, before the page's own scripts; the WebChannel is
//   bound to that world only (`webChannelWorld`), so the page's scripts
//   never see `qt`. It reports the user's own clicks and drags in Annotate
//   mode (`picked`), clicks on the page's background, the html or body
//   element itself, which pick nothing (`dismissed`), and clicks on pins
//   (`pinClicked`), and draws `notes`
//   in a closed shadow root that scrolls with the page, re-anchored after
//   every load (`placement`). The page's console is never read for any of
//   it. Both are made again with the view.
// - Theme (#162). `themeVars` (--strata-* names and values, DesignView's
//   from Theme alone) go onto the page's :root by a script in the
//   isolated world at DocumentCreation, before the page's own styles, in
//   the main frame only: mockups in frames of their own are left alone.
//   The values are set as CSS declarations, never spliced into CSS text,
//   and the page has no way to give or change any. The theme is fixed
//   while the viewer runs, so every load carries it.
// - Questions and revisions (#132). The annotator lets the user's clicks
//   reach the controls of a question (`data-strata-question`) and reports
//   each change the user makes to one (`answered`); with `showChanges` it
//   outlines the blocks marked with revision `rev`, and says how many
//   there are (`changeCount`).
// - Crops (#132). crop() grabs the view and cuts out a rect of it, as a
//   PNG in base64, for a note's screenshot. It grabs the view alone, so
//   nothing drawn over it (the note card) is in the picture.
import QtQuick
import QtWebChannel
import QtWebEngine

Item {
    id: page

    // Remote loads are allowed for this design.
    property bool remote: false
    property color backgroundColor: "transparent"
    // Annotate (false: clicks and drags pick anchors) or Explore.
    property bool exploring: false
    // The notes to draw: each a note of the `designs` part (or the one
    // being written) with `id` a string and `n` its number (0 for the one
    // being written).
    property var notes: []
    // The highlights' and pins' colour.
    property color markColor: "#cba6f7"
    property color markInk: "#1e1e2e"
    // The theme for the page: {"--strata-name": "css value"}.
    property var themeVars: ({})
    // The design's revision, and whether to outline the blocks marked
    // with it.
    property int rev: 0
    property bool showChanges: false
    // How many blocks the page marks with `rev`.
    property int changeCount: 0

    // Where each note is in the view (item px), by id, once the annotator
    // placed them on the current page (`placed`); the ids it could not
    // place are in `unplaced`.
    property var placement: ({})
    property var unplaced: []
    property bool placed: false

    // The script that gives the page `themeVars`.
    readonly property string themeScript: "(() => {const vars = " + JSON.stringify(themeVars ?? {}) + ";" + "const sheet = new CSSStyleSheet(); sheet.insertRule(':root {}');" + "const style = sheet.cssRules[0].style;" + "for (const name of Object.keys(vars)) style.setProperty(name, String(vars[name]));" + "document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];})();"

    // The file shown (resolved, checked by DesignView), "" for none.
    readonly property alias pagePath: shown.pagePath
    // The current view; a new one each time `remote` changes.
    readonly property WebEngineView view: loader.item

    // The design failed to load, or its renderer stopped.
    signal loadFailed(string error)
    signal rendererStopped(string how)
    // The user clicked an element or dragged over text in Annotate mode:
    // the anchor (NoteInput's fields but `note`, uncut) and `rect`, where
    // it is in the view (item px).
    signal picked(var anchor)
    // The user clicked the page's background (html or body itself) in
    // Annotate mode: no anchor; the open card, if any, may close.
    signal dismissed
    // The user clicked a saved note's pin.
    signal pinClicked(string id)
    // The user changed a question's controls: its answer now,
    // {question, label, values} (design.answer.set's), cut to bounds.
    signal answered(var answer)

    // An answer from the annotator, checked and cut to design.answer.set's
    // bounds, or null.
    function checkedAnswer(json) {
        let a;
        try {
            a = JSON.parse(json);
        } catch (e) {
            return null;
        }
        const head = (s, n) => Array.from(String(s ?? "")).slice(0, n).join("");
        if (typeof a?.question !== "string" || a.question.trim() === "" || !Array.isArray(a.values))
            return null;
        return {
            question: head(a.question, 200),
            label: typeof a.label === "string" ? head(a.label, 200) : "",
            values: a.values.filter(v => typeof v === "string").slice(0, 50).map(v => head(v, 1000))
        };
    }

    // `rect` of the view (item px) as a PNG in base64, to `done` (""
    // when it cannot be had: nothing of it in view, or the grab failed).
    // The view is grabbed at its full resolution and the rect cut from
    // it.
    function crop(rect, done) {
        if (!view || !rect || !(rect.width > 0) || !(rect.height > 0)) {
            done("");
            return;
        }
        const x = Math.max(0, rect.x);
        const y = Math.max(0, rect.y);
        const r = Qt.rect(x, y, Math.min(rect.x + rect.width, view.width) - x, Math.min(rect.y + rect.height, view.height) - y);
        if (r.width < 1 || r.height < 1) {
            done("");
            return;
        }
        const ok = view.grabToImage(result => cropper.cut(result, r, done));
        if (!ok)
            done("");
    }

    // design.note.add's `note` for `anchor` and the user's `text`: the
    // anchor's fields cut to their bounds (docs/protocol.md), whatever the
    // page made them.
    function noteInput(anchor, text) {
        const head = (s, n) => Array.from(String(s ?? "")).slice(0, n).join("");
        const tail = (s, n) => {
            const chars = Array.from(String(s ?? ""));
            return chars.slice(Math.max(0, chars.length - n)).join("");
        };
        const number = v => {
            const n = Number(v);
            return Number.isFinite(n) ? Math.max(-1e7, Math.min(1e7, Math.round(n))) : 0;
        };
        const end = e => [head(e?.[0], 1024), Math.max(0, number(e?.[1]))];
        if (anchor.kind === "element") {
            const box = (Array.isArray(anchor.box) ? anchor.box : []).concat([0, 0, 0, 0]).slice(0, 4).map(number);
            const tag = String(anchor.tag ?? "").toLowerCase().replace(/[^a-z0-9-]/g, "").slice(0, 64);
            return {
                kind: "element",
                note: text,
                selector: head(anchor.selector, 1024),
                tag: tag !== "" ? tag : "element",
                excerpt: head(anchor.excerpt, 200),
                box: [box[0], box[1], Math.max(0, box[2]), Math.max(0, box[3])]
            };
        }
        return {
            kind: "text",
            note: text,
            quote: head(anchor.quote, 1000),
            prefix: tail(anchor.prefix, 40),
            suffix: head(anchor.suffix, 40),
            start: end(anchor.start),
            end: end(anchor.end)
        };
    }

    // A viewport rect from the annotator ([x, y, w, h], CSS px) in the
    // view, or null.
    function viewRect(r) {
        if (!Array.isArray(r) || r.length !== 4 || !r.every(v => typeof v === "number" && Number.isFinite(v)))
            return null;
        const zoom = view ? view.zoomFactor : 1;
        return Qt.rect(r[0] * zoom, r[1] * zoom, Math.max(0, r[2]) * zoom, Math.max(0, r[3]) * zoom);
    }

    // An anchor from the annotator, checked, or null.
    function checkedAnchor(json) {
        let a;
        try {
            a = JSON.parse(json);
        } catch (e) {
            return null;
        }
        const str = v => typeof v === "string";
        const end = e => Array.isArray(e) && e.length === 2 && str(e[0]) && typeof e[1] === "number" && e[1] >= 0;
        const rect = viewRect(a?.rect);
        if (!rect)
            return null;
        if (a.kind === "element" && str(a.selector) && a.selector !== "" && str(a.tag) && str(a.excerpt) && Array.isArray(a.box) && a.box.length === 4 && a.box.every(v => typeof v === "number"))
            return {
                kind: "element",
                selector: a.selector,
                tag: a.tag,
                excerpt: a.excerpt,
                box: a.box,
                rect
            };
        if (a.kind === "text" && str(a.quote) && a.quote.trim() !== "" && str(a.prefix) && str(a.suffix) && end(a.start) && end(a.end))
            return {
                kind: "text",
                quote: a.quote,
                prefix: a.prefix,
                suffix: a.suffix,
                start: a.start,
                end: a.end,
                rect
            };
        return null;
    }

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

    // Cuts a crop out of a grab of the view and encodes it. The grab's URL
    // loads in an Image (Canvas cannot load it), which the Canvas draws
    // from.
    Image {
        id: grabbed

        visible: false
        cache: false
        onStatusChanged: {
            if (status === Image.Ready)
                cropper.draw();
            else if (status === Image.Error)
                cropper.fail();
        }
    }

    Canvas {
        id: cropper

        property var job: null

        visible: false
        renderTarget: Canvas.Image
        renderStrategy: Canvas.Immediate

        function cut(result, r, done) {
            if (job)
                job.done("");
            // The result is kept until the Image has read it.
            job = {
                result,
                r,
                done
            };
            width = Math.ceil(r.width);
            height = Math.ceil(r.height);
            grabbed.source = "";
            grabbed.source = result.url;
        }

        function fail() {
            const j = job;
            job = null;
            grabbed.source = "";
            if (j)
                j.done("");
        }

        function draw() {
            const j = job;
            if (!j)
                return;
            job = null;
            let data = "";
            try {
                const ctx = getContext("2d");
                // The grab is at the screen's resolution: its pixels per
                // item px.
                const scale = grabbed.sourceSize.width > 0 && page.view ? grabbed.sourceSize.width / page.view.width : 1;
                ctx.clearRect(0, 0, width, height);
                ctx.drawImage(grabbed, j.r.x * scale, j.r.y * scale, j.r.width * scale, j.r.height * scale, 0, 0, width, height);
                data = toDataURL("image/png");
            } catch (e) {
                console.warn("strata-design: cannot crop the view:", e);
            }
            grabbed.source = "";
            const prefix = "data:image/png;base64,";
            j.done(data.startsWith(prefix) ? data.slice(prefix.length) : "");
        }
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

            // The channel to the annotator, in its world only.
            webChannel: channel
            webChannelWorld: WebEngineScript.ApplicationWorld
            userScripts.collection: [
                {
                    name: "qwebchannel",
                    worldId: WebEngineScript.ApplicationWorld,
                    injectionPoint: WebEngineScript.DocumentCreation,
                    sourceUrl: "qrc:/qtwebchannel/qwebchannel.js"
                },
                {
                    name: "strata-theme",
                    worldId: WebEngineScript.ApplicationWorld,
                    injectionPoint: WebEngineScript.DocumentCreation,
                    runsOnSubFrames: false,
                    sourceCode: page.themeScript
                },
                {
                    name: "strata-annotator",
                    worldId: WebEngineScript.ApplicationWorld,
                    injectionPoint: WebEngineScript.DocumentCreation,
                    sourceUrl: Qt.resolvedUrl("annotator.js")
                }
            ]

            WebChannel {
                id: channel

                registeredObjects: [bridge]
            }

            // What the annotator sees of QML, and its five calls. Only
            // the annotator can call them: the page has no `qt`.
            QtObject {
                id: bridge

                WebChannel.id: "strata"

                property bool exploring: page.exploring
                property string notes: JSON.stringify(page.notes ?? [])
                property string color: page.markColor.toString()
                property string ink: page.markInk.toString()
                property int rev: page.rev
                property bool changes: page.showChanges

                function answer(json) {
                    const a = page.checkedAnswer(json);
                    if (a)
                        page.answered(a);
                }

                function pick(json) {
                    const anchor = page.checkedAnchor(json);
                    if (anchor)
                        page.picked(anchor);
                }

                function dismiss() {
                    page.dismissed();
                }

                function pin(id) {
                    if (typeof id === "string" && page.notes.some(n => n.id === id && n.n > 0))
                        page.pinClicked(id);
                }

                function place(json) {
                    let p;
                    try {
                        p = JSON.parse(json);
                    } catch (e) {
                        return;
                    }
                    const rects = {};
                    for (const id of Object.keys(p?.rects ?? {})) {
                        const r = page.viewRect(p.rects[id]);
                        if (r)
                            rects[id] = r;
                    }
                    page.placement = rects;
                    page.unplaced = Array.isArray(p?.unplaced) ? p.unplaced.filter(id => typeof id === "string") : [];
                    page.changeCount = Number.isInteger(p?.changes) && p.changes >= 0 ? p.changes : 0;
                    page.placed = true;
                }
            }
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
                if (info.status === WebEngineView.LoadStartedStatus) {
                    page.placed = false;
                    page.placement = {};
                    page.unplaced = [];
                    page.changeCount = 0;
                } else if (info.status === WebEngineView.LoadSucceededStatus) {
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
