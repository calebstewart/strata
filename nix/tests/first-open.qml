// "<project> opens with…"'s rows (shell/palette/firstopen.js); run by
// nix/tests/first-open.nix. The projects and apps are synthetic.
import QtQuick
import QtTest
import "../palette/firstopen.js" as FirstOpen

TestCase {
    name: "FirstOpen"

    readonly property var apps: [
        { id: "firefox", name: "Firefox", genericName: "Web Browser", comment: "", keywords: ["web"], icon: "firefox", noDisplay: false },
        { id: "code", name: "Code", genericName: "Text Editor", comment: "", keywords: [], icon: "code", noDisplay: false },
        { id: "helper", name: "Helper", genericName: "", comment: "", keywords: [], icon: "", noDisplay: true },
        { id: "used-hidden", name: "Used hidden", genericName: "", comment: "", keywords: [], icon: "", noDisplay: true }
    ]
    readonly property var defaults: ["agents"]

    function keys(rows) {
        return rows.map(r => r.entry.key);
    }

    function test_fixed_rows_then_visible_apps() {
        const all = FirstOpen.entries({ id: 1, firstOpen: null }, apps, defaults, false);
        compare(keys(all.map(e => ({ entry: e }))), ["default", "agents", "terminal", "nothing", "app:firefox", "app:code"]);
        compare(all[0].label, "Default: Agent window");
        compare(all[4].opener, { app: "firefox" });
        compare(all[4].iconName, "firefox");
    }

    function test_ctrl_h_lists_hidden_apps_and_used_ones_stay() {
        const shown = FirstOpen.entries({ id: 1, firstOpen: null }, apps, defaults, true);
        compare(shown.filter(e => !e.fixed).map(e => e.key), ["app:firefox", "app:code", "app:helper", "app:used-hidden"]);
        compare(shown.find(e => e.key === "app:helper").hint, "hidden");
        // A project's own app is listed hidden or gone.
        const own = FirstOpen.entries({ id: 1, firstOpen: [{ app: "used-hidden" }, { app: "gone" }] }, apps, defaults, false);
        compare(own.filter(e => !e.fixed).map(e => e.key), ["app:firefox", "app:code", "app:used-hidden", "app:gone"]);
        compare(own[own.length - 1].label, "gone");
        compare(own[own.length - 1].hint, "not installed");
    }

    function test_no_query_keeps_fixed_rows_first_and_apps_by_frecency() {
        const all = FirstOpen.entries({ id: 1, firstOpen: null }, apps, defaults, false);
        // palette.rank with no query: frecency, Code over Firefox.
        const ranked = [{ index: 5, score: 3 }, { index: 1, score: 0 }, { index: 4, score: 1 }, { index: 0, score: 0 }];
        const rows = FirstOpen.rows(all, ranked, "", []);
        compare(keys(rows), ["default", "agents", "terminal", "nothing", "header:apps", "app:code", "app:firefox"]);
        // With a query: the ranking alone.
        const found = FirstOpen.rows(all, [{ index: 4, score: 5, positions: [0] }], "fire", []);
        compare(keys(found), ["app:firefox"]);
        // Unranked (strata-core down): a plain filter.
        compare(keys(FirstOpen.rows(all, null, "term", [])), ["terminal"]);
    }

    function test_tab_ticks_in_order_and_never_default_or_nothing() {
        let ticked = FirstOpen.toggle([], "agents");
        ticked = FirstOpen.toggle(ticked, { app: "firefox" });
        compare(ticked, ["agents", { app: "firefox" }]);
        compare(FirstOpen.toggle(ticked, "default"), ticked);
        compare(FirstOpen.toggle(ticked, "nothing"), ticked);
        compare(FirstOpen.toggle(ticked, "agents"), [{ app: "firefox" }]);
        const all = FirstOpen.entries({ id: 1, firstOpen: null }, apps, defaults, false);
        const rows = FirstOpen.rows(all, null, "", ticked);
        compare(rows.filter(r => r.entry.ticked).map(r => r.entry.key), ["agents", "app:firefox"]);
    }

    function test_enter_saves_the_row_or_the_ticked() {
        compare(FirstOpen.params(3, "terminal", []), { project: 3, firstOpen: ["terminal"] });
        compare(FirstOpen.params(3, { app: "code" }, []), { project: 3, firstOpen: [{ app: "code" }] });
        compare(FirstOpen.params(3, "default", []), { project: 3, firstOpen: null });
        compare(FirstOpen.params(3, "nothing", []), { project: 3, firstOpen: [] });
        // Ticked: those, whatever row Enter is on.
        compare(FirstOpen.params(3, "nothing", ["agents", "terminal"]), { project: 3, firstOpen: ["agents", "terminal"] });
    }

    function test_the_current_setting_is_where_it_starts() {
        const all = FirstOpen.entries({ id: 1, firstOpen: null }, apps, defaults, false);
        const rows = FirstOpen.rows(all, null, "", []);
        compare(rows[FirstOpen.preselected(rows, { firstOpen: null })].entry.key, "default");
        compare(rows[FirstOpen.preselected(rows, { firstOpen: [] })].entry.key, "nothing");
        compare(rows[FirstOpen.preselected(rows, { firstOpen: [{ app: "code" }] })].entry.key, "app:code");
        // A combination is ticked, so Enter keeps it.
        compare(FirstOpen.initialTicked({ firstOpen: ["agents", "terminal"] }), ["agents", "terminal"]);
        compare(FirstOpen.initialTicked({ firstOpen: ["terminal"] }), []);
        compare(FirstOpen.initialTicked({ firstOpen: null }), []);
    }

    function test_what_it_says() {
        const byId = { firefox: { name: "Firefox" } };
        compare(FirstOpen.nowText({ firstOpen: null }, defaults, byId), "Now: default (Agent window)");
        compare(FirstOpen.nowText({ firstOpen: ["terminal", { app: "firefox" }] }, defaults, byId), "Now: Terminal, Firefox");
        compare(FirstOpen.nowText({ firstOpen: [] }, defaults, byId), "Now: nothing");
        verify(FirstOpen.keysText([], false).startsWith("Enter open with this"));
        verify(FirstOpen.keysText(["agents", "terminal"], true).startsWith("Enter save 2 ticked"));
        verify(FirstOpen.keysText([], true).indexOf("Ctrl+H hide hidden apps") >= 0);
        compare(FirstOpen.savedText("notes", null, defaults, byId), "notes opens with the default (Agent window)");
        compare(FirstOpen.describe([{ command: ["make", "dev"] }], byId), "make dev");
    }
}
