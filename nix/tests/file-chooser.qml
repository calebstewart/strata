// The file chooser's logic (shell/palette/files.js); run by
// nix/tests/file-chooser.nix. The dialogs, listings and projects are
// synthetic.
import QtQuick
import QtTest
import "../palette/files.js" as Files

TestCase {
    name: "FileChooser"

    readonly property string home: "/home/me"

    function body(extra) {
        return Object.assign({
            method: "open",
            title: "Upload file",
            acceptLabel: "",
            multiple: false,
            directory: false,
            filters: [],
            currentFilter: null,
            choices: [],
            currentFolder: null,
            currentName: "",
            currentFile: null,
            files: [],
            home: home
        }, extra ?? {});
    }

    readonly property var listing: [
        { name: "proposals", dir: true, size: null, modified: 0, image: false },
        { name: "design.md", dir: false, size: 98304, modified: 0, image: false },
        { name: "shot.png", dir: false, size: 2048, modified: 0, image: true }
    ]

    readonly property var strata: ({ kind: "project", path: "/home/me/git/strata", name: "strata", swatch: "#89b4fa" })

    function keys(rows) {
        return rows.map(r => r.entry.header ? "# " + r.entry.label : r.entry.label);
    }

    function test_paths() {
        compare(Files.normalize("/a/./b/../c/"), "/a/c");
        compare(Files.normalize("/../x"), "/x");
        compare(Files.join("/a", "b/c"), "/a/b/c");
        compare(Files.parent("/a/b"), "/a");
        compare(Files.parent("/"), "/");
        verify(Files.within("/a/b", "/a"));
        verify(Files.within("/a", "/a"));
        verify(!Files.within("/ab", "/a"));
        compare(Files.resolve("~/x", "/tmp", home), "/home/me/x");
        compare(Files.resolve("x/y", "/tmp", home), "/tmp/x/y");
        compare(Files.resolve("/etc", "/tmp", home), "/etc");
        compare(Files.fileUrl("/a b/c#d?.png"), "file:///a%20b/c%23d%3F.png");
    }

    function test_a_typed_path_is_a_folder_and_a_search() {
        compare(Files.split("", "/p", home), { folder: "/p", search: "", typedPath: false });
        compare(Files.split("cho", "/p", home), { folder: "/p", search: "cho", typedPath: false });
        compare(Files.split("src/portal/ch", "/p", home), { folder: "/p/src/portal", search: "ch", typedPath: true });
        compare(Files.split("../", "/p/docs", home), { folder: "/p", search: "", typedPath: true });
        compare(Files.split("~/Down", "/p", home), { folder: "/home/me", search: "Down", typedPath: true });
        compare(Files.split("~", "/p", home), { folder: "/home/me", search: "", typedPath: true });
        compare(Files.split("/etc/ho", "/p", home), { folder: "/etc", search: "ho", typedPath: true });
    }

    function test_a_typed_folder_is_gone_into() {
        const open = body();
        const into = f => ({ folder: f, clearName: false });
        // Once the folder the `/` names is listed: that folder.
        compare(Files.typedFolder(open, "assets/", "/p", "/p/assets", [], false), into("/p/assets"));
        compare(Files.typedFolder(open, "src/lib/", "/p", "/p/src/lib", listing, false), into("/p/src/lib"));
        compare(Files.typedFolder(open, "../", "/p/docs", "/p", listing, false), into("/p"));
        compare(Files.typedFolder(open, "/", "/p", "/", listing, false), into("/"));
        compare(Files.typedFolder(open, "~/", "/p", "/home/me", listing, false), into("/home/me"));
        // Saving: the app's name comes back, as with Enter on its row.
        compare(Files.typedFolder(body({ method: "save", currentName: "report.txt" }), "assets/", "/p", "/p/assets", [], false), { folder: "/p/assets", clearName: true });
        compare(Files.typedFolder(body({ method: "saveFiles" }), "assets/", "/p", "/p/assets", [], false), { folder: "/p/assets", clearName: true });
        // Not listed yet, or listing another folder: wait.
        compare(Files.typedFolder(open, "assets/", "/p", "/p/assets", null, false), null);
        compare(Files.typedFolder(open, "assets/", "/p", "/p", listing, false), null);
        // Not a folder: the text stays.
        compare(Files.typedFolder(open, "design.md/", "/p", "/p/design.md", [], true), null);
        // No `/` at the end: a search, in the folder typed or this one.
        compare(Files.typedFolder(open, "assets", "/p", "/p", listing, false), null);
        compare(Files.typedFolder(open, "src/ch", "/p", "/p/src", listing, false), null);
        compare(Files.typedFolder(open, "~", "/p", "/home/me", listing, false), null);
        compare(Files.typedFolder(open, "", "/p", "/p", listing, false), null);
    }

    function test_backspace_goes_up_to_the_root_then_the_places() {
        // Past a project's root and Home, as far as / (#370).
        compare(Files.up("/home/me/git/strata/docs"), "/home/me/git/strata");
        compare(Files.up("/home/me/git/strata"), "/home/me/git");
        compare(Files.up("/home/me"), "/home");
        compare(Files.up("/home"), "/");
        // From /, the places.
        compare(Files.up("/"), null);
    }

    function test_a_path_typed_from_the_root_or_home() {
        // Read as a path, in the places too (#370).
        verify(Files.isPathText("/"));
        verify(Files.isPathText("/etc/ho"));
        verify(Files.isPathText("~/"));
        verify(Files.isPathText("~/x/y"));
        verify(!Files.isPathText("~"));
        verify(!Files.isPathText("strata"));
        verify(!Files.isPathText("src/"));
        verify(!Files.isPathText(""));
        // Typed in the places, a path leaves them; deleted, they are back.
        const places = { inPlaces: true, pathFromPlaces: false };
        compare(Files.placesFor(places, "str"), places);
        const typed = Files.placesFor(places, "/");
        compare(typed, { inPlaces: false, pathFromPlaces: true });
        compare(Files.placesFor(typed, "/etc/"), typed);
        compare(Files.placesFor(typed, "~/x"), typed);
        compare(Files.placesFor(typed, ""), places);
        compare(Files.placesFor(typed, "~"), places);
        // Typed in a folder, the places stay out of it.
        const folder = { inPlaces: false, pathFromPlaces: false };
        compare(Files.placesFor(folder, "/etc/"), folder);
        compare(Files.placesFor(folder, ""), folder);
        // Each typed / a folder deeper, whatever the folder it is typed in.
        compare(Files.split("/", "/home/me/git/strata", home).folder, "/");
        compare(Files.split("/e", "/home/me/git/strata", home), { folder: "/", search: "e", typedPath: true });
        compare(Files.split("/etc/", "/home/me/git/strata", home).folder, "/etc");
        compare(Files.split("/etc/nix/", "/home/me/git/strata", home).folder, "/etc/nix");
        compare(Files.split("~/x/", "/etc", home).folder, "/home/me/x");
        // The folder is listed under its path and searched; no recent
        // files of the project it was typed in, no project matches.
        const etc = [
            { name: "nix", dir: true, size: null, modified: 0, image: false },
            { name: "hosts", dir: false, size: 10, modified: 0, image: false }
        ];
        const recent = { chosen: [{ path: "/home/me/git/strata/a.png", name: "a.png", folder: "", modified: 0, image: true }], changed: [] };
        const hits = [{ path: "/home/me/git/strata/hosts.md", name: "hosts.md", folder: "", positions: [0] }];
        const listed = Files.rows({ body: body(), folder: "/home/me/git/strata", place: strata, start: "/home/me/git/strata", query: "/etc/", listing: etc, recent: recent, hits: hits });
        compare(keys(listed), ["# / etc /", "nix", "hosts"]);
        compare(listed[1].entry.goTo, "/etc/nix");
        compare(listed[2].entry.open, "/etc/hosts");
        const searched = Files.rows({ body: body(), folder: "/home/me/git/strata", place: strata, start: "/home/me/git/strata", query: "/etc/ho", listing: etc, recent: recent, ranked: [{ index: 1, positions: [0, 1] }] });
        compare(keys(searched), ["# / etc /", "hosts"]);
        compare(searched[1].entry.open, "/etc/hosts");
        const fromHome = Files.rows({ body: body(), folder: "/etc", place: null, query: "~/x/", listing: etc });
        compare(keys(fromHome), ["# ~ / x /", "nix", "hosts"]);
        compare(fromHome[1].entry.goTo, "/home/me/x/nix");
    }

    function test_where_it_starts() {
        const ctx = { worktree: "/wt/strata-299", project: "/home/me/git/strata" };
        // Opening: the worktree, the project, the app's folder, home.
        compare(Files.startFolder(body({ currentFolder: "/home/me/Downloads" }), ctx), "/wt/strata-299");
        compare(Files.startFolder(body({ currentFolder: "/home/me/Downloads" }), { worktree: "", project: "/home/me/git/strata" }), "/home/me/git/strata");
        compare(Files.startFolder(body({ currentFolder: "/home/me/Downloads" }), { worktree: "", project: "" }), "/home/me/Downloads");
        compare(Files.startFolder(body(), { worktree: "", project: "" }), "/home/me");
        // Saving: the file saved over, the app's folder, then the project.
        compare(Files.startFolder(body({ method: "save", currentFile: "/home/me/a/report.pdf", currentFolder: "/home/me/Downloads" }), ctx), "/home/me/a");
        compare(Files.startFolder(body({ method: "save", currentFolder: "/home/me/Downloads" }), ctx), "/home/me/Downloads");
        compare(Files.startFolder(body({ method: "saveFiles" }), ctx), "/wt/strata-299");
    }

    function test_places_and_crumbs() {
        const projects = [
            { id: 2, name: "stewos", path: "/home/me/git/stewos", color: 1, open: false },
            { id: 1, name: "strata", path: "/home/me/git/strata", color: 0, open: true, active: true },
            { id: 0, name: "Home", path: "/home/me", home: true }
        ];
        const agents = [{ id: "a", projectId: 1, worktree: "/wt/strata-299", branch: "issue-299" }, { id: "b", projectId: 2, worktree: null }];
        const list = Files.places(projects, agents, body({ currentFolder: "/srv/share" }), i => "c" + i);
        compare(list.map(p => p.name), ["strata", "strata · issue-299", "stewos", "Home", "Downloads", "share", "Root"]);
        compare(list[0].swatch, "c0");
        compare(list[0].hint, "active");
        compare(list[1].kind, "worktree");
        compare(list[5].hint, "the app's folder");
        // The root is a place (#370).
        compare(list[6].path, "/");
        compare(list[6].hint, "/");
        // The app's folder when it is one already is not listed twice.
        compare(Files.places(projects, [], body({ currentFolder: "/home/me/Downloads" }), null).length, 5);
        compare(Files.places(projects, [], body({ currentFolder: "/" }), null).length, 5);
        // The deepest place holding a folder; else /.
        compare(Files.placeFor("/home/me/git/strata/docs", list).name, "strata");
        compare(Files.placeFor("/home/me/notes", list).name, "Home");
        compare(Files.placeFor("/etc", list).path, "/");
        // Folders an app added to a project (#554): after the project's
        // worktrees, named for the project, with the app's verified name.
        const apps = [{ app: "art.calebstew.Agents", appName: "Agents", project: 1, path: "/wt/strata-build", label: "build" }, { app: "x", appName: "X", project: 9, path: "/nowhere", label: "" }];
        const withApps = Files.places(projects, agents, body({}), null, apps);
        compare(withApps.map(p => p.name).slice(0, 3), ["strata", "strata · issue-299", "strata · build"]);
        compare(withApps[2].kind, "app");
        compare(withApps[2].hint, "Agents");
        verify(!withApps.some(p => p.path === "/nowhere"));
        compare(Files.placeFor("/etc", []).path, "/");
        compare(Files.crumb("/etc", Files.placeFor("/etc", list), home), "/ etc /");
        compare(Files.crumb("/", Files.placeFor("/", list), home), "/");
        compare(Files.crumb("/home/me/git/strata/docs", strata, home), "strata / docs /");
        compare(Files.crumb("/home/me/git/strata", strata, home), "strata /");
        compare(Files.crumb("/home/me/Music", strata, home), "~ / Music /");
        compare(Files.crumb("/etc/x", strata, home), "/ etc / x /");
        compare(Files.crumb("/", strata, home), "/");
    }

    function test_opening_lists_recent_then_the_folder() {
        const recent = {
            chosen: [{ path: "/home/me/git/strata/a.png", name: "a.png", folder: "", modified: 0, image: true }],
            changed: [{ path: "/home/me/git/strata/docs/b.md", name: "b.md", folder: "docs", modified: 0 }]
        };
        const rows = Files.rows({ body: body(), folder: "/home/me/git/strata", place: strata, start: "/home/me/git/strata", query: "", listing: listing, recent: recent, now: 0 });
        compare(keys(rows), ["# Recent in strata", "a.png", "b.md", "# strata /", "proposals", "design.md", "shot.png"]);
        compare(rows[1].entry.open, "/home/me/git/strata/a.png");
        verify(rows[2].entry.hint.startsWith("docs/ · changed"));
        compare(rows[4].entry.goTo, "/home/me/git/strata/proposals");
        compare(rows[4].entry.kind, "folder");
        compare(rows[5].entry.kind, "md");
        compare(rows[5].entry.hint.split(" · ")[0], "96 KB");
        compare(Files.preselected(rows), 1);
        verify(Files.hasImages(rows));
        // Not in a subfolder, and not once typing.
        const sub = Files.rows({ body: body(), folder: "/home/me/git/strata/docs", place: strata, start: "/home/me/git/strata", query: "", listing: listing, recent: recent });
        compare(sub[0].entry.label, "strata / docs /");
        const typed = Files.rows({ body: body(), folder: "/home/me/git/strata", place: strata, start: "/home/me/git/strata", query: "de", listing: listing, recent: recent, ranked: [{ index: 1, positions: [0, 1] }] });
        compare(keys(typed), ["# strata /", "design.md"]);
        compare(typed[1].positions, [0, 1]);
    }

    function test_project_hits_follow_the_folder_without_repeats() {
        const hits = [
            { path: "/home/me/git/strata/design.md", name: "design.md", folder: "", positions: [0] },
            { path: "/home/me/git/strata/shell/x/chooser.js", name: "chooser.js", folder: "shell/x", positions: [0, 1] }
        ];
        const rows = Files.rows({ body: body(), folder: "/home/me/git/strata", place: strata, query: "ch", listing: listing, ranked: [], hits: hits });
        compare(keys(rows), ["# in strata", "chooser.js"]);
        compare(rows[1].entry.hint, "shell/x/");
        // One character: no project hits.
        const one = Files.rows({ body: body(), folder: "/home/me/git/strata", place: strata, query: "c", listing: listing, ranked: [], hits: hits });
        compare(one.length, 0);
    }

    function test_ticking_and_answering_several() {
        const ticked = { "/home/me/git/strata/shot.png": true };
        const rows = Files.rows({ body: body({ multiple: true }), folder: "/home/me/git/strata", place: strata, query: "", listing: listing, ticked: ticked });
        const shot = rows.find(r => r.entry.label === "shot.png").entry;
        verify(shot.ticked);
        compare(Files.tickedPaths(ticked), ["/home/me/git/strata/shot.png"]);
        compare(Files.answerOpen(4, ["/a", "/b"], { doc: "true" }, 1), { id: 4, response: 0, results: { paths: ["/a", "/b"], choices: { doc: "true" }, filter: 1 } });
        compare(Files.answerOpen(4, ["/a"], {}, null), { id: 4, response: 0, results: { paths: ["/a"] } });
        compare(Files.cancel(4), { id: 4, response: 1 });
    }

    function test_a_folder_chooser() {
        const folders = [listing[0]];
        const rows = Files.rows({ body: body({ directory: true }), folder: "/home/me/git", place: null, query: "", listing: folders });
        compare(rows[0].entry.label, "Open ~ / git /");
        compare(rows[0].entry.choose, "/home/me/git");
        compare(rows[2].entry.goTo, "/home/me/git/proposals");
        compare(rows[2].entry.choose, "/home/me/git/proposals");
        compare(Files.chip(body({ directory: true }), false), "FOLDER");
        verify(Files.footer({ body: body({ directory: true }), selected: rows[2].entry }).indexOf("Shift+Enter choose it") >= 0);
    }

    function test_saving_one_file() {
        const b = body({ method: "save", title: "Save file" });
        const fresh = { "/home/me/Downloads/invoice.pdf": { exists: false, dir: false } };
        const rows = Files.rows({ body: b, folder: "/home/me/Downloads", place: null, query: "invoice.pdf", listing: listing, stats: fresh });
        compare(rows[0].entry.label, "Save as invoice.pdf");
        compare(rows[0].entry.saveTo, "/home/me/Downloads/invoice.pdf");
        verify(!rows[0].entry.confirm);
        compare(rows[2].entry.goTo, "/home/me/Downloads/proposals");
        compare(rows[3].entry.nameFrom, "design.md");
        // Not looked at yet: nothing to save until it is.
        const unseen = Files.rows({ body: b, folder: "/home/me/Downloads", place: null, query: "invoice.pdf", listing: listing });
        verify(unseen[0].entry.checking);
        compare(unseen[0].entry.saveTo, "");
        // A name that exists: a second Enter, unless it is the app's file.
        const there = { "/home/me/Downloads/design.md": { exists: true, dir: false, size: 98304 } };
        const over = Files.rows({ body: b, folder: "/home/me/Downloads", place: null, query: "design.md", listing: listing, stats: there });
        compare(over[0].entry.label, "Replace design.md");
        compare(over[0].entry.hint, "exists · 96 KB");
        verify(over[0].entry.confirm);
        const same = Files.rows({ body: Object.assign({}, b, { currentFile: "/home/me/Downloads/design.md" }), folder: "/home/me/Downloads", place: null, query: "design.md", listing: listing, stats: there });
        verify(!same[0].entry.confirm);
        // A file the listing does not show (the filter, a dot file) still
        // asks: the stat, not the listing, says it is there.
        const hidden = Files.rows({ body: b, folder: "/home/me/Downloads", place: null, query: ".env", listing: listing, stats: { "/home/me/Downloads/.env": { exists: true, dir: false } } });
        verify(hidden[0].entry.confirm);
        // Unknown (the stat failed): taken as there.
        const unknown = Files.rows({ body: b, folder: "/home/me/Downloads", place: null, query: "x.pdf", listing: listing, stats: { "/home/me/Downloads/x.pdf": { exists: true, dir: false, unknown: true } } });
        verify(unknown[0].entry.confirm);
        compare(unknown[0].entry.hint, "may exist");
        // A folder by that name: Enter goes into it, never a save of it.
        const dir = Files.rows({ body: b, folder: "/home/me/Downloads", place: null, query: "proposals", listing: listing, stats: { "/home/me/Downloads/proposals": { exists: true, dir: true } } });
        compare(dir[0].entry.label, "Go into proposals/");
        compare(dir[0].entry.goTo, "/home/me/Downloads/proposals");
        verify(dir[0].entry.clearName);
        verify(dir[0].entry.saveTo === undefined);
        // A typed folder, then the name; no name at all.
        const sub = Files.rows({ body: b, folder: "/home/me", place: null, query: "Downloads/x.pdf", listing: listing, stats: { "/home/me/Downloads/x.pdf": { exists: false, dir: false } } });
        compare(sub[0].entry.saveTo, "/home/me/Downloads/x.pdf");
        const none = Files.rows({ body: b, folder: "/home/me", place: null, query: "", listing: listing });
        compare(none[0].entry.saveTo, "");
        verify(!none[0].entry.checking);
        compare(Files.answerSave(2, "/home/me/x.pdf", {}, 0), { id: 2, response: 0, results: { path: "/home/me/x.pdf", filter: 0 } });
        compare(Files.chip(b, false), "SAVE");
        compare(Files.acceptWord(b), "save");
        verify(Files.footer({ body: b, selected: rows[2].entry }).indexOf("Shift+Enter save in it") >= 0);
    }

    function test_what_a_save_looks_at() {
        const b = body({ method: "save" });
        compare(Files.saveTargets(b, "a.pdf", "/d"), ["/d/a.pdf"]);
        compare(Files.saveTargets(b, "sub/a.pdf", "/d"), ["/d/sub/a.pdf"]);
        compare(Files.saveTargets(b, "", "/d"), []);
        compare(Files.saveTargets(b, "sub/", "/d"), []);
        compare(Files.saveTargets(body({ method: "saveFiles", files: ["x", "y"] }), "", "/d"), ["/d/x", "/d/y"]);
        compare(Files.saveTargets(body(), "a", "/d"), []);
    }

    function test_saving_several_files() {
        const b = body({ method: "saveFiles", files: ["design.md", ".hidden", "new.pdf"] });
        const stats = {
            "/home/me/Downloads/design.md": { exists: true, dir: false, size: 98304 },
            "/home/me/Downloads/.hidden": { exists: true, dir: false, size: 10 },
            "/home/me/Downloads/new.pdf": { exists: false, dir: false }
        };
        const rows = Files.rows({ body: b, folder: "/home/me/Downloads", place: null, query: "", listing: listing, stats: stats });
        compare(keys(rows), ["Save 3 files in ~ / Downloads /", "# the files", "design.md", ".hidden", "new.pdf", "# ~ / Downloads /", "proposals"]);
        compare(rows[0].entry.saveFolder, "/home/me/Downloads");
        verify(rows[0].entry.confirm);
        // The dot file the listing hides counts too.
        compare(rows[0].entry.hint, "2 exist");
        compare(rows[2].entry.hint, "replaces 96 KB");
        compare(rows[3].entry.hint, "replaces 10 B");
        verify(rows[2].entry.inert);
        compare(rows[4].entry.hint, "new");
        compare(Files.preselected(rows), 0);
        // Not looked at yet; a folder in the way.
        const unseen = Files.rows({ body: b, folder: "/home/me/Downloads", place: null, query: "", listing: listing });
        verify(unseen[0].entry.checking);
        compare(unseen[0].entry.saveFolder, "");
        const blocked = Files.rows({ body: b, folder: "/home/me/Downloads", place: null, query: "", listing: listing, stats: Object.assign({}, stats, { "/home/me/Downloads/new.pdf": { exists: true, dir: true } }) });
        compare(blocked[0].entry.label, "Cannot save here: new.pdf is a folder");
        compare(blocked[0].entry.saveFolder, "");
        compare(Files.answerSaveFiles(3, "/home/me/Downloads", {}), { id: 3, response: 0, results: { folder: "/home/me/Downloads" } });
    }

    function test_a_folder_chooser_that_takes_several() {
        const folders = [listing[0], { name: "src", dir: true, size: null, modified: 0, image: false }];
        const ticked = { "/home/me/git/src": true };
        const rows = Files.rows({ body: body({ directory: true, multiple: true }), folder: "/home/me/git", place: null, query: "", listing: folders, ticked: ticked });
        compare(rows[0].entry.tick, "/home/me/git");
        compare(rows[2].entry.tick, "/home/me/git/proposals");
        verify(!rows[2].entry.ticked);
        verify(rows[3].entry.ticked);
        compare(Files.footer({ body: body({ directory: true, multiple: true }), ticked: 1, selected: rows[2].entry }), "Tab tick  -  Enter go in  -  Shift+Enter choose 1  -  Backspace up  -  Ctrl+G places  -  Ctrl+H hidden  -  Esc cancel");
        // One folder only: nothing to tick.
        const one = Files.rows({ body: body({ directory: true }), folder: "/home/me/git", place: null, query: "", listing: folders });
        verify(one[2].entry.tick === undefined);
    }

    function test_places_rows() {
        const list = [strata, { kind: "folder", path: "/home/me", name: "Home", glyph: "⌂", hint: "~" }];
        const rows = Files.rows({ body: body(), inPlaces: true, placeList: list });
        compare(keys(rows), ["strata", "Home"]);
        compare(rows[0].entry.place.path, "/home/me/git/strata");
        const ranked = Files.rows({ body: body(), inPlaces: true, placeList: list, placeRanked: [{ index: 1, positions: [0] }] });
        compare(keys(ranked), ["Home"]);
        compare(Files.chip(body(), true), "PLACES");
    }

    function test_the_strip() {
        const b = body({
            filters: [{ name: "Images", patterns: ["*.png"] }, { name: "All", patterns: ["*"] }],
            choices: [
                { id: "doc", label: "Send as document", options: [], initial: "false" },
                { id: "enc", label: "Encoding", options: [{ id: "utf8", label: "UTF-8" }, { id: "latin1", label: "Latin-1" }], initial: "utf8" }
            ]
        });
        const chips = Files.strip(b, 0, {});
        compare(chips.map(c => c.label), ["Images", "All", "☐ Send as document", "Encoding: UTF-8"]);
        compare(chips.map(c => c.on), [true, false, false, true]);
        compare(chips[2].hint, "Alt+1");
        let v = Files.stepChoice(b, {}, 0);
        compare(v, { doc: "true" });
        v = Files.stepChoice(b, v, 1);
        compare(v, { doc: "true", enc: "latin1" });
        v = Files.stepChoice(b, v, 1);
        compare(v.enc, "utf8");
        compare(Files.stepChoice(b, v, 5), v);
        compare(Files.nextFilter(b, 0), 1);
        compare(Files.nextFilter(b, 1), 0);
        compare(Files.nextFilter(b, null), 0);
        compare(Files.nextFilter(body(), null), null);
        // No filters for a folder chooser.
        compare(Files.strip(Object.assign({}, b, { directory: true }), 0, {}).length, 2);
    }

    function test_the_preview() {
        const img = Files.entryFor(listing[2], "/p", 0, null);
        compare(Files.preview(img).image, "file:///p/shot.png");
        compare(Files.preview(img).lines, ["shot.png", "PNG · 2 KB"]);
        const big = Object.assign({}, img, { size: 64 * 1024 * 1024 });
        compare(Files.preview(big).image, "");
        compare(Files.preview(big).lines[2], "too large to preview");
        // Text is never read: what it is only.
        const md = Files.entryFor(listing[1], "/p", 0, null);
        compare(Files.preview(md).image, "");
        compare(Files.preview(md).lines, ["design.md", "MD · 96 KB"]);
    }

    function test_words_and_sizes() {
        compare(Files.acceptWord(body({ acceptLabel: "Upload" })), "upload");
        compare(Files.acceptWord(body()), "open");
        compare(Files.acceptWord(body({ directory: true })), "choose");
        compare(Files.heading("Chromium", body()), "Chromium · Upload file");
        compare(Files.heading("", body({ title: "" })), "An app");
        compare(Files.sizeText(512), "512 B");
        compare(Files.sizeText(2048), "2 KB");
        compare(Files.sizeText(1536), "1.5 KB");
        compare(Files.sizeText(3 * 1024 * 1024), "3 MB");
        compare(Files.kindOf("a.tar.gz", false), "gz");
        compare(Files.kindOf("Makefile", false), "file");
        compare(Files.kindOf(".bashrc", false), "file");
        compare(Files.kindOf("x", true), "folder");
        const now = new Date(2026, 11, 23, 15, 0).getTime();
        compare(Files.whenText(new Date(2026, 11, 22, 9, 0).getTime(), now, null), "yesterday");
        compare(Files.whenText(new Date(2026, 11, 3, 9, 0).getTime(), now, null), "3 Dec");
        compare(Files.whenText(new Date(2025, 0, 3, 9, 0).getTime(), now, null), "3 Jan 2025");
        compare(Files.whenText(new Date(2026, 11, 23, 9, 5).getTime(), now, ms => "clock"), "clock");
        compare(Files.pending([{ id: 1, kind: "access" }, { id: 2, kind: "fileChooser" }, { id: 3, kind: "appChooser" }], {}).id, 2);
        compare(Files.pending([{ id: 2, kind: "fileChooser" }, { id: 3, kind: "appChooser" }], { "2": true }).id, 3);
    }

    function test_footer() {
        const f = Files.footer({ body: body({ multiple: true, acceptLabel: "Upload", filters: [{ name: "a", patterns: [] }, { name: "b", patterns: [] }] }), ticked: 2, selected: { open: "/x" } });
        compare(f, "Tab tick  -  Enter upload 2  -  Backspace up  -  Ctrl+G places  -  Ctrl+F filter  -  Ctrl+H hidden  -  Esc cancel");
        compare(Files.footer({ body: body(), inPlaces: true, back: "strata / docs /" }), "↑↓ choose  -  Enter go there  -  Esc back to strata / docs /");
    }
}
