// The screen-share picker's rows (shell/palette/share.js); run by
// nix/tests/share-picker.nix. The offer and projects are synthetic.
import QtQuick
import QtTest
import "../palette/share.js" as Share

TestCase {
    name: "SharePicker"

    readonly property var projects: [
        { id: 1, name: "strata", color: 0 },
        { id: 2, name: "stewos", color: 1 }
    ]

    readonly property var monitors: [
        { name: "DP-3", description: "LG HDR 4K" }
    ]

    // As strata-core sends it: windows most recently focused first.
    readonly property var offer: ({
        id: 1,
        allowToken: false,
        requester: { class: "chromium" },
        screens: [
            { name: "DP-3", x: 0, y: 0, width: 2560, height: 1440 },
            { name: "eDP-1", x: 2560, y: 0, width: 1920, height: 1200 }
        ],
        projects: [
            { workspace: 7, name: "strata", project: 1 }
        ],
        windows: [
            { handle: 10, class: "chromium", title: "Meet", address: "0x1", project: 2, requester: true },
            { handle: 11, class: "Slack", title: "Slack", address: "0x2", project: null, requester: false },
            { handle: 12, class: "zed", title: "Palette.qml", address: "0x3", project: 1, requester: false },
            { handle: 13, class: "Alacritty", title: "cargo test", address: "0x4", project: 2, requester: false }
        ]
    })

    function keys(rows) {
        return rows.map(r => r.entry.key);
    }

    function test_grouped_screens_projects_windows_region() {
        const rows = Share.rows(offer, projects, monitors, "");
        compare(keys(rows), [
            "header:screens", "screen:DP-3", "screen:eDP-1",
            "header:projects", "project:7",
            // The asking app's project first (focused last), Other last.
            "header:2", "window:10", "window:13",
            "header:1", "window:12",
            "header:other", "window:11",
            "region"
        ]);
    }

    function test_labels_and_hints() {
        const rows = Share.rows(offer, projects, monitors, "");
        const by = key => rows.find(r => r.entry.key === key).entry;
        compare(by("screen:DP-3").label, "DP-3 · LG HDR 4K");
        compare(by("screen:eDP-1").label, "eDP-1");
        compare(by("screen:DP-3").hint, "2560×1440");
        compare(by("project:7").label, "strata");
        compare(by("project:7").hint, "1 window · follows the project");
        compare(by("window:10").hint, "asking");
        compare(by("header:2").label, "stewos");
        compare(by("header:other").label, "Other");
    }

    function test_what_is_chosen() {
        const rows = Share.rows(offer, projects, monitors, "");
        const share = key => rows.find(r => r.entry.key === key).entry.share;
        compare(share("screen:DP-3"), { screen: "DP-3" });
        compare(share("project:7"), { workspace: 7 });
        compare(share("window:12"), { window: 12 });
        compare(share("region"), { region: true });
    }

    function test_preselects_the_window_before_the_asking_app() {
        // Slack (in no project, listed last) was focused just before it.
        const rows = Share.rows(offer, projects, monitors, "");
        compare(rows[Share.preselected(rows, "")].entry.key, "window:11");
    }

    function test_preselects_by_focus_order_across_groups() {
        // The window used before the asking app is in another project
        // than the asking app's, listed after it, and an older window of
        // the asking app's project is listed first.
        const reordered = Object.assign({}, offer, {
            windows: [
                { handle: 10, class: "chromium", title: "Meet", project: 2, requester: true },
                { handle: 12, class: "zed", title: "Palette.qml", project: 1, requester: false },
                { handle: 13, class: "Alacritty", title: "cargo test", project: 2, requester: false }
            ]
        });
        const rows = Share.rows(reordered, projects, monitors, "");
        compare(rows[Share.preselected(rows, "")].entry.key, "window:12");
        // Likewise for a window in no project, listed under Other, last.
        const other = Object.assign({}, offer, {
            windows: [
                { handle: 10, class: "chromium", title: "Meet", project: 2, requester: true },
                { handle: 11, class: "Slack", title: "Slack", project: null, requester: false },
                { handle: 13, class: "Alacritty", title: "cargo test", project: 2, requester: false }
            ]
        });
        const rows2 = Share.rows(other, projects, monitors, "");
        compare(rows2[Share.preselected(rows2, "")].entry.key, "window:11");
    }

    function test_a_query_drops_headers_and_names_the_project() {
        const rows = Share.rows(offer, projects, monitors, "cargo");
        compare(keys(rows), ["window:13"]);
        compare(rows[0].entry.hint, "stewos");
        compare(rows[0].positions, [0, 1, 2, 3, 4]);
        compare(Share.preselected(rows, "cargo"), 0);
    }

    function test_a_project_name_keeps_its_windows() {
        const rows = Share.rows(offer, projects, monitors, "stewos");
        compare(keys(rows), ["window:10", "window:13"]);
    }

    function test_nothing_matches() {
        const rows = Share.rows(offer, projects, monitors, "zzz");
        compare(rows.length, 0);
        compare(Share.preselected(rows, "zzz"), 0);
    }

    function test_no_workspaces_no_projects_section() {
        const rows = Share.rows(Object.assign({}, offer, { projects: [] }), projects, monitors, "");
        verify(!keys(rows).includes("header:projects"));
    }

    function test_remember_label() {
        compare(Share.rememberLabel("Chromium"), "Let Chromium share this again without asking");
        compare(Share.rememberLabel(""), "Let this app share this again without asking");
    }

    function test_keys_chip() {
        verify(!Share.keysOffered({}));
        verify(!Share.keysOffered({ keys: null }));
        verify(Share.keysOffered({ keys: false }));
        compare(Share.keysLabel(true), "Keys shown");
        compare(Share.keysLabel(false), "Keys hidden");
        compare(Share.footerKeys(true, true), "Tab keys  -  Enter record  -  Esc cancel");
        compare(Share.footerKeys(true, false), "Enter record  -  Esc cancel");
        compare(Share.footerKeys(false, true), "Tab toggle  -  Ctrl+S keys  -  Enter share  -  Esc cancel");
        compare(Share.footerKeys(false, false), "Tab toggle  -  Enter share  -  Esc cancel");
    }
}
