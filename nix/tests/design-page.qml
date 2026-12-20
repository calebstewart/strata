// A design's browser (shell/design/DesignPage.qml) against pages that try
// to get local data out; run by nix/tests/design-page.nix, offscreen.
//
// - A design reads no local file: not one outside the worktree (by fetch,
//   XHR or a frame), not even its own siblings. So with remote loads off it
//   has nothing but itself to send by WebSocket or WebRTC, which ignore
//   that setting.
// - Nothing it stores survives Allow (`remote`), which makes a new view
//   and profile.
// - Two designs share no storage and no BroadcastChannel.
//
// - A page written to the guidance gets the theme as --strata-* variables
//   (#162): its document takes the theme's values, a mockup of its own
//   keeps its own colours, and a name nobody set falls back.
//
// Each comes with a control (a plain view with file access, two views on
// one profile with the design's settings, a reload in the same view) that shows the probe would see
// the leak if it were there.
import QtQuick
import QtTest
import QtWebEngine
import "../design"

Item {
    id: top

    width: 600
    height: 400

    // Replaced by design-page.nix: the design directory, inside the
    // worktree <root>/wt, with <root>/secret.txt beside it.
    readonly property string dir: "@DESIGN_DIR@"

    DesignPage {
        id: one

        width: 300
        height: 200
    }

    DesignPage {
        id: two

        x: 300
        width: 300
        height: 200
    }

    // Controls: a view with file access, and two views on one profile.
    WebEngineView {
        id: open

        y: 200
        width: 200
        height: 200
        settings.localContentCanAccessFileUrls: true
    }

    WebEngineProfile {
        id: common

        offTheRecord: true
    }

    WebEngineView {
        id: sharedA

        x: 200
        y: 200
        width: 200
        height: 200
        profile: common
        settings.localContentCanAccessFileUrls: false
    }

    WebEngineView {
        id: sharedB

        x: 400
        y: 200
        width: 200
        height: 200
        profile: common
        settings.localContentCanAccessFileUrls: false
    }

    TestCase {
        name: "DesignPage"
        when: windowShown

        // The page's window.results once it set `done`.
        function results(view) {
            let out;
            tryVerify(() => {
                out = undefined;
                view.runJavaScript("window.results && window.results.done ? JSON.stringify(window.results) : ''", r => out = r);
                wait(100);
                return typeof out === "string" && out !== "";
            }, 15000, "the page finished");
            return JSON.parse(out);
        }

        function load(view, url) {
            view.url = url;
            tryVerify(() => !view.loading && view.loadProgress === 100, 15000, "loaded " + url);
        }

        function show(page, name) {
            page.show(top.dir + "/" + name);
            tryVerify(() => page.view && !page.view.loading && page.view.loadProgress === 100 && page.localPath(page.view.url.toString()) === top.dir + "/" + name, 15000, "showed " + name);
        }

        function test_1_no_local_files() {
            // Control: with file access the probe reads it all.
            load(open, one.fileUrl(top.dir + "/probe.html"));
            const control = results(open);
            compare(control.fetch, "top-secret", "the control reads the secret");
            verify(control.siblingScript && control.siblingStyle && control.siblingImage === 9, "the control loads siblings: " + JSON.stringify(control));

            verify(!one.view.settings.localContentCanAccessFileUrls);
            verify(!one.view.settings.localContentCanAccessRemoteUrls);
            show(one, "probe.html");
            const r = results(one.view);
            compare(r.inlineImage, 7, "data: images load");
            compare(r.fetch, "error", "fetch of a file outside the worktree");
            compare(r.xhr, "error", "XHR of a file outside the worktree");
            verify(r.frame !== "top-secret", "a frame on a file outside the worktree: " + r.frame);
            verify(!r.siblingScript && !r.siblingStyle && r.siblingImage === 0, "siblings stay out: " + JSON.stringify(r));

            // Allowed remote loads give no file access either.
            one.remote = true;
            show(one, "probe.html");
            const remote = results(one.view);
            compare(remote.fetch, "error");
            compare(remote.xhr, "error");
            verify(remote.frame !== "top-secret");
        }

        function test_2_allow_forgets() {
            const page = two;
            page.remote = false;
            show(page, "store.html");
            compare(results(page.view).stored, null, "a fresh design stores nothing");
            // Control: a reload in the same view and profile keeps it.
            show(page, "store.html");
            const kept = results(page.view);
            verify(kept.stored !== null, "a reload keeps localStorage");

            const before = page.view;
            page.remote = true;
            show(page, "store.html");
            compare(results(page.view).stored, null, "nothing stored before Allow is there after it");
            verify(page.view !== before, "Allow makes a new view");
            verify(page.view.settings.localContentCanAccessRemoteUrls);
            verify(!page.view.settings.localContentCanAccessFileUrls);
            verify(page.view.profile.offTheRecord);
        }

        function test_3_designs_share_nothing() {
            // Control: two views on one profile share both.
            load(sharedA, one.fileUrl(top.dir + "/store.html"));
            load(sharedB, one.fileUrl(top.dir + "/store.html"));
            const second = results(sharedB);
            results(sharedA);
            wait(300);
            verify(second.stored !== null, "the control shares localStorage");
            verify(results(sharedA).heard.indexOf(second.mine) >= 0, "the control shares a BroadcastChannel");

            one.remote = false;
            two.remote = false;
            show(one, "store.html");
            show(two, "store.html");
            const b = results(two.view);
            const a = results(one.view);
            wait(300);
            compare(b.stored, null, "one design's localStorage is not another's");
            compare(results(one.view).heard.length, 0, "no BroadcastChannel between designs");
            compare(results(two.view).heard.length, 0, "no BroadcastChannel between designs");
            verify(one.view.profile !== two.view.profile);
            verify(a.mine !== b.mine);
        }

        function test_5_theme_variables() {
            // The theme is given as the view is made, as DesignView does.
            const themed = designPage.createObject(top, {
                y: 200,
                width: 150,
                height: 100,
                themeVars: {
                    "--strata-background": "#102030",
                    "--strata-text": "#a0b0c0",
                    "--strata-surface": "#203040",
                    "--strata-border": "#304050",
                    "--strata-font-sans": '"Inter", system-ui, sans-serif',
                    "--strata-font-mono": '"JetBrains Mono", monospace',
                    "--strata-font-size": "15px",
                    "--strata-radius-card": "12px"
                }
            });
            show(themed, "theme.html");
            const r = results(themed.view);
            verify(!r.error, "the page: " + r.error);
            compare(r.background, "rgb(16, 32, 48)", "the page's background is the theme's");
            compare(r.text, "rgb(160, 176, 192)");
            compare(r.surface, "rgb(32, 48, 64)");
            compare(r.radius, "12px");
            compare(r.size, "15px");
            verify(r.family.indexOf("Inter") >= 0, "the theme's font: " + r.family);
            compare(r.mono, '"JetBrains Mono", monospace');
            compare(r.mock, "rgb(17, 34, 51)", "a mockup keeps its own colours");
            compare(r.unknown, "rgb(1, 2, 3)", "a variable nobody set falls back");

            // Without a theme the page takes its fallbacks.
            const bare = designPage.createObject(top, {
                y: 200,
                width: 150,
                height: 100
            });
            show(bare, "theme.html");
            compare(results(bare.view).background, "rgb(255, 255, 255)", "no theme, the fallback");
            themed.destroy();
            bare.destroy();
        }

        // Several designs come and go, one allowed on the way, as in a
        // session. design-page.nix then checks that none of it reached the
        // disk under HOME or the XDG directories.
        function test_4_designs_come_and_go() {
            const pages = [];
            for (let i = 0; i < 4; i++) {
                const page = designPage.createObject(top, {
                    y: 200,
                    width: 150,
                    height: 100
                });
                verify(page, "made a design");
                pages.push(page);
                show(page, "store.html");
                compare(results(page.view).stored, null, "design " + i + " starts empty");
                verify(page.view.profile.offTheRecord);
            }
            const before = pages[0].view.profile;
            pages[0].remote = true;
            show(pages[0], "store.html");
            verify(pages[0].view.profile !== before, "Allow makes a new profile");
            compare(results(pages[0].view).stored, null);
            for (const page of pages)
                page.destroy();
            wait(500);
        }
    }

    Component {
        id: designPage

        DesignPage {}
    }
}
