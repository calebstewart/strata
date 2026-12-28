// The palette's rows for apps' commands, and its app views (shell/palette/commands.js); run by
// nix/tests/palette-commands.nix. The `commands` part is synthetic, shaped as
// strata-core sends it (crates/strata-core/src/commands).
import QtQuick
import QtTest
import "../palette/commands.js" as Commands

TestCase {
    name: "PaletteCommands"

    function command(app, appName, id, label, extra) {
        return Object.assign({ key: app + "/" + id, app: app, appName: appName, id: id, label: label, keywords: "", hint: "", glyph: "", glyphPath: "", icon: "", enabled: true, opens: false, nix: false }, extra ?? {});
    }

    readonly property var run: command("org.a.A", "Ay", "run", "Back up now", { keywords: "backup copy", hint: "Ctrl+B", glyph: "check", glyphPath: "M0 0L1 1", icon: "drive-harddisk" })
    readonly property var view: command("org.a.A", "Ay", "view", "Open view", { opens: true })
    readonly property var off: command("org.b.B", "Bee", "z", "Z", { enabled: false })
    readonly property var part: ({ server: "owned", commands: [run, view, off] })

    function test_rows() {
        const rows = Commands.rows(part, null, null);
        compare(rows.map(r => r.key), ["org.a.A/run", "org.a.A/view", "org.b.B/z"]);
        compare(rows[0].kind, "command");
        compare(rows[0].label, "Ay: Back up now");
        compare(rows[1].label, "Ay: Open view…");
        compare(rows[0].extra, "backup copy");
        compare(rows[0].hint, "Ctrl+B");
        compare(rows[0].glyphName, "check");
        compare(rows[0].glyphPath, "M0 0L1 1");
        // `glyph` is one character the row prints as text: never a name.
        compare(rows[0].glyph, undefined);
        compare(rows[0].command, run);
        compare(rows[2].glyphName, "");
        compare(Commands.rows(null, null, null), []);
        compare(Commands.rows(undefined, null, null), []);
        compare(Commands.rows({ server: "owned" }, null, null), []);
    }

    function test_icons() {
        const themeIcon = n => n === "drive-harddisk" ? "file:///d.png" : "";
        const appIcon = a => a === "org.b.B" ? "file:///b.png" : "";
        // The command's own icon wins.
        compare(Commands.rows(part, themeIcon, appIcon)[0].icon, "file:///d.png");
        // One the theme lacks falls back to the app's, as does none at all.
        const missing = command("org.b.B", "Bee", "m", "M", { icon: "nope" });
        compare(Commands.rows({ commands: [missing] }, themeIcon, appIcon)[0].icon, "file:///b.png");
        compare(Commands.rows(part, themeIcon, appIcon)[2].icon, "file:///b.png");
        // No app icon either: the row shows a glyph or a letter.
        compare(Commands.rows(part, themeIcon, appIcon)[1].icon, "");
        compare(Commands.rows(part, null, null)[0].icon, "");
    }

    function test_disabled() {
        const rows = Commands.rows(part, null, null);
        compare(rows.map(r => r.disabled), [false, false, true]);
        compare(rows.map(r => Commands.available(r)), [true, true, false]);
    }

    function test_plain_text() {
        const odd = command("org.a.A", "A&B", "x", "<b>x</b> & <img src=y>");
        compare(Commands.rows({ commands: [odd] }, null, null)[0].label, "A&B: <b>x</b> & <img src=y>");
        // An empty app name is the app id.
        compare(Commands.rows({ commands: [command("org.a.A", "", "x", "X")] }, null, null)[0].label, "org.a.A: X");
        compare(Commands.markup("<a&", [], "#fff"), "&lt;a&amp;");
        compare(Commands.markup("<a&", [0, 2], "#fff"), "<font color=\"#fff\"><b>&lt;</b></font>a<font color=\"#fff\"><b>&amp;</b></font>");
        compare(Commands.markup(undefined, [], "#fff"), "");
    }

    // --- app views (#527) ---

    function item(id, label, extra) {
        return Object.assign({ id: id, label: label, meta: "", tag: "", keywords: "", section: "", glyph: "", glyphPath: "", icon: "", current: false, enabled: true, opens: false, confirm: false }, extra ?? {});
    }

    function mkview(id, items, extra) {
        return Object.assign({ id: id, app: "org.a.A", appName: "Ay", title: "", placeholder: "", empty: "", busy: false, filter: "strata", gone: false, items: items }, extra ?? {});
    }

    function vpart(views, waiting) {
        return { server: "owned", commands: [], views: views, waiting: waiting ?? null };
    }

    // A session that has adopted `ids` (labels are "L<id>").
    function shown(ids) {
        let st = Commands.start(view, []);
        const vs = ids.map(i => mkview(i, []));
        for (let n = 0; n < ids.length; n++) {
            const r = Commands.sync(st, vpart(vs.slice(0, n + 1)));
            st = r.state;
            if (n + 1 < ids.length)
                st = Commands.picked(st, item("x", "L" + ids[n + 1]), Commands.viewIds(vpart(vs.slice(0, n + 1))));
        }
        return st;
    }

    function test_view_entries() {
        const it = item("g1", "Gen", { meta: "3 days", tag: "boot", keywords: "old", opens: true, current: true, enabled: false, confirm: true, glyph: "check", glyphPath: "M0 0", icon: "drive" });
        const e = Commands.viewEntries(mkview("v1", [it, item("g2", "Two")]), n => n === "drive" ? "file:///d.png" : "")[0];
        compare(e.kind, "boot");
        compare(e.key, "g1");
        compare(e.label, "Gen…");
        compare(e.hint, "3 days");
        compare(e.extra, "old 3 days");
        compare(e.ticked, true);
        compare(e.disabled, true);
        compare(e.confirm, true);
        compare(e.confirmHint, "Enter again");
        compare(e.glyphName, "check");
        compare(e.glyphPath, "M0 0");
        compare(e.icon, "file:///d.png");
        compare(e.appItem, it);
        const f = Commands.viewEntries(mkview("v1", [it, item("g2", "Two")]), null)[1];
        compare(f.label, "Two");
        compare(f.extra, "");
        compare(f.kind, "");
        compare(f.disabled, false);
        compare(f.icon, "");
        compare(Commands.viewEntries(null, null), []);
    }

    function test_never_strata_power() {
        const es = Commands.viewEntries(mkview("v1", [item("p", "P", { glyph: "power", confirm: true })]), null);
        compare(es[0].glyphName, "");
        compare(es[0].power, undefined);
        compare(es[0].glyph, undefined);
        compare(es[0].command, undefined);
    }

    function test_rank_items() {
        const es = Commands.viewEntries(mkview("v1", [item("a", "A", { tag: "boot", meta: "m" })]), null);
        compare(Commands.rankItems(es), [{ kind: "item", key: "a", label: "A", extra: "m" }]);
    }

    function test_sections() {
        const es = Commands.viewEntries(mkview("v1", [item("a", "A", { section: "This week" }), item("b", "B", { section: "This week" }), item("c", "C", { section: "Older" }), item("d", "D"), item("e", "E", { section: "Older" })]), null);
        const rows = Commands.viewRows(es, null, "");
        compare(rows.map(r => r.entry.key), ["section:0:This week", "a", "b", "section:2:Older", "c", "d", "section:4:Older", "e"]);
        compare(rows[0].entry.header, true);
        compare(rows[0].entry.label, "This week");
        compare(Commands.firstRow(rows), 1);
        compare(Commands.firstRow(Commands.viewRows(Commands.viewEntries(mkview("v1", [item("a", "A")]), null), null, " ")), 0);
        compare(Commands.firstRow([]), 0);
    }

    function test_ranked_rows() {
        const es = Commands.viewEntries(mkview("v1", [item("a", "Alpha", { section: "S" }), item("b", "Beta", { section: "T" })]), null);
        const rows = Commands.viewRows(es, [{ index: 1, score: 9, positions: [0] }, { index: 0, score: 5 }], "a");
        compare(rows.map(r => r.entry.key), ["b", "a"]);
        compare(rows[0].positions, [0]);
        compare(rows[1].positions, []);
        compare(Commands.viewRows(es, null, "ALP").map(r => r.entry.key), ["a"]);
    }

    function test_waiting() {
        const st = Commands.start(view, []);
        compare(st.waiting, true);
        compare(st.ids, []);
        compare(st.app, "org.a.A");
        compare(st.appName, "Ay");
        const p0 = vpart([]);
        compare(Commands.notice(st, p0), { text: "Waiting for Ay…", alert: false });
        compare(Commands.crumbText(st, p0), "› Open view");
        compare(Commands.bar(st, p0), { app: "org.a.A", appName: "Ay", busy: true });
        compare(Commands.placeholder(st, p0), "");
        compare(Commands.canChoose(st, p0, { disabled: false }), "waiting");
        const v1 = mkview("v1", [item("a", "A")], { title: "Pick" });
        const r = Commands.sync(st, vpart([v1]));
        compare(r.entered, true);
        compare(r.state.ids, ["v1"]);
        compare(r.state.waiting, false);
        compare(r.state.labels, ["Open view"]);
        compare(Commands.top(r.state, vpart([v1])), v1);
        compare(Commands.crumbText(r.state, vpart([v1])), "› Pick");
        compare(Commands.canChoose(r.state, vpart([v1]), { disabled: false }), "");
        compare(Commands.canChoose(r.state, vpart([v1]), { disabled: true }), "disabled");
    }

    function test_known_view_not_adopted() {
        const v1 = mkview("v1", []);
        const st = Commands.start(view, ["v1"]);
        const r = Commands.sync(st, vpart([v1], { app: "org.a.A", appName: "Ay", label: "x" }));
        compare(r.entered, false);
        compare(r.state.waiting, true);
        compare(r.state.ids, []);
    }

    function test_other_app_not_adopted() {
        const st = Commands.start(view, []);
        const r = Commands.sync(st, vpart([mkview("v1", [], { app: "org.evil.E" })]));
        compare(r.entered, false);
        compare(r.state.waiting, true);
    }

    function test_did_not_answer() {
        const st = Commands.start(view, []);
        const e = Commands.expired(st);
        compare(e.failed, true);
        compare(e.waiting, false);
        compare(Commands.notice(e, vpart([])), { text: "Ay did not answer", alert: true });
        compare(Commands.expired(e), e);
        const w = { app: "org.a.A", appName: "Ay", label: "x" };
        const a = Commands.sync(st, vpart([], w));
        compare(a.state.seen, true);
        compare(a.state.waiting, true);
        const b = Commands.sync(a.state, vpart([], null));
        compare(b.state.failed, true);
        compare(b.state.waiting, false);
        // Never seen the part wait: still waiting.
        compare(Commands.sync(st, vpart([], null)).state.waiting, true);
    }

    function test_child_wait() {
        const v1 = mkview("v1", [item("m", "More", { opens: true })], { title: "Roll back" });
        const v2 = mkview("v2", [], { title: "Gen 42" });
        let st = Commands.sync(Commands.start(view, []), vpart([v1])).state;
        st = Commands.picked(st, item("m", "More"), ["v1"]);
        compare(st.waiting, true);
        compare(Commands.crumbs(st, vpart([v1])), ["Roll back", "More"]);
        const r = Commands.sync(st, vpart([v1, v2]));
        compare(r.state.ids, ["v1", "v2"]);
        compare(Commands.crumbs(r.state, vpart([v1, v2])), ["Roll back", "Gen 42"]);
        // A failed child wait shows the parent again.
        const f = Commands.expired(st);
        compare(Commands.top(f, vpart([v1])), v1);
        compare(Commands.notice(f, vpart([v1])).text, "Ay did not answer");
    }

    function test_gone() {
        const v1 = mkview("v1", [item("a", "A")], { gone: true });
        const st = Commands.sync(Commands.start(view, []), vpart([v1])).state;
        compare(Commands.viewEntries(v1, null).map(e => e.disabled), [true]);
        compare(Commands.canChoose(st, vpart([v1]), { disabled: true }), "gone");
        compare(Commands.notice(st, vpart([v1])), { text: "Ay closed", alert: true });
    }

    function test_confirm() {
        const e = Commands.viewEntries(mkview("v1", [item("a", "A", { confirm: true })]), null)[0];
        compare(e.confirm, true);
        compare(e.confirmHint, "Enter again");
        compare(e.power, undefined);
    }

    function test_esc_chain() {
        const vs = [mkview("v1", []), mkview("v2", [])];
        const two = shown(["v1", "v2"]);
        compare(two.ids, ["v1", "v2"]);
        let r = Commands.back(two, vpart(vs));
        compare(r.call, { method: "commands.back", params: { view: "v2" } });
        compare(r.state.ids, ["v1"]);
        compare(r.state.dropped.includes("v2"), true);
        compare(r.toSearch, false);
        r = Commands.back(r.state, vpart(vs));
        compare(r.call, { method: "commands.back", params: { view: "v1" } });
        compare(r.toSearch, true);
        // Waiting at depth 0.
        r = Commands.back(Commands.start(view, []), vpart([]));
        compare(r.call, { method: "commands.dismiss", params: {} });
        compare(r.toSearch, true);
        // Waiting at depth 1: cancelled locally.
        const one = Commands.picked(shown(["v1"]), item("m", "More"), ["v1"]);
        r = Commands.back(one, vpart(vs.slice(0, 1)));
        compare(r.call, null);
        compare(r.state.waiting, false);
        compare(r.state.ids, ["v1"]);
        compare(r.toSearch, false);
        // Failed at depth 0.
        r = Commands.back(Commands.expired(Commands.start(view, [])), vpart([]));
        compare(r.call, { method: "commands.dismiss", params: {} });
        compare(r.toSearch, true);
    }

    function test_unwanted_view_backed() {
        const vs = [mkview("v1", []), mkview("v2", [])];
        const st = shown(["v1"]);
        const a = Commands.sync(st, vpart(vs));
        compare(a.back, "v2");
        compare(a.state.dropped, ["v2"]);
        compare(Commands.sync(a.state, vpart(vs)).back, "");
    }

    function test_app_closed_views() {
        const vs = [mkview("v1", []), mkview("v2", [])];
        const two = shown(["v1", "v2"]);
        let r = Commands.sync(two, vpart(vs.slice(0, 1)));
        compare(r.state.ids, ["v1"]);
        compare(r.state.labels.length, 1);
        compare(r.ended, false);
        r = Commands.sync(two, vpart([]));
        compare(r.ended, true);
    }

    function test_restarted() {
        const v1 = mkview("v1", []);
        const st = shown(["v1"]);
        compare(Commands.restarted(st, vpart([])), true);
        compare(Commands.restarted(st, vpart([v1])), false);
        const w = Commands.start(view, []);
        compare(Commands.restarted(w, vpart([])), true);
        compare(Commands.restarted(w, vpart([], { app: "org.a.A", appName: "Ay", label: "x" })), false);
        compare(Commands.restarted(w, vpart([v1])), false);
    }

    function test_placeholder_and_empty() {
        const v1 = mkview("v1", []);
        const st = shown(["v1"]);
        compare(Commands.placeholder(st, vpart([v1])), "Search Ay…");
        compare(Commands.placeholder(st, vpart([mkview("v1", [], { placeholder: "Find a build" })])), "Find a build");
        compare(Commands.emptyText(st, vpart([v1]), "", false), "Nothing here");
        compare(Commands.emptyText(st, vpart([mkview("v1", [], { empty: "No builds" })]), "", false), "No builds");
        compare(Commands.emptyText(st, vpart([v1]), "x", false), "No matches");
        compare(Commands.emptyText(st, vpart([v1]), "x", true), "");
        compare(Commands.emptyText(Commands.start(view, []), vpart([]), "", false), "");
    }

    function test_view_plain_text() {
        const odd = "<b>x</b> & <img src=y>";
        const v1 = mkview("v1", [item("a", odd, { tag: odd, meta: odd })], { title: odd, appName: "A&B", placeholder: odd });
        const st = Commands.sync(Commands.start(Object.assign({}, view, { appName: "A&B" }), []), vpart([v1])).state;
        const p = vpart([v1]);
        compare(Commands.viewEntries(v1, null)[0].label, odd);
        compare(Commands.viewEntries(v1, null)[0].kind, odd);
        compare(Commands.crumbText(st, p), "› " + odd);
        compare(Commands.bar(st, p).appName, "A&B");
        compare(Commands.placeholder(st, p), odd);
        compare(Commands.notice(Commands.expired(Commands.picked(st, item("x", "X"), [])), p).text, "A&B did not answer");
        compare(Commands.markup(odd, [], "#fff"), "&lt;b&gt;x&lt;/b&gt; &amp; &lt;img src=y&gt;");
    }

    // --- app filtering (#528) ---

    function appview(extra) {
        return mkview("v1", [item("a", "A")], Object.assign({ filter: "app", pending: false, late: false }, extra ?? {}));
    }

    function sessionOf(v) {
        return Commands.sync(Commands.start(view, []), vpart([v])).state;
    }

    function test_app_filter_query_call() {
        const v = appview();
        compare(Commands.queryCall(sessionOf(v), vpart([v]), "ab"), { method: "commands.query", params: { view: "v1", text: "ab" } });
        const sv = mkview("v1", []);
        compare(Commands.queryCall(sessionOf(sv), vpart([sv]), "ab"), null);
        compare(Commands.queryCall(Commands.start(view, []), vpart([]), "ab"), null);
        const gone = appview({ gone: true });
        compare(Commands.queryCall(sessionOf(gone), vpart([gone]), "ab"), null);
        const waiting = Commands.picked(sessionOf(v), item("x", "X"), ["v1"]);
        compare(Commands.queryCall(waiting, vpart([v]), "ab"), null);
        compare(Commands.queryCall(null, vpart([v]), "ab"), null);
    }

    function test_app_filter_rows() {
        const es = Commands.viewEntries(mkview("v1", [item("a", "Alpha", { section: "S" }), item("b", "Beta", { section: "S" }), item("c", "Gamma", { section: "T" })]), null);
        const rows = Commands.viewRows(es, null, "zzz", "app");
        compare(rows.map(r => r.entry.header === true ? "#" + r.entry.label : r.entry.key), ["#S", "a", "b", "#T", "c"]);
        compare(rows.map(r => r.positions), [[], [], [], [], []]);
        const ranked = Commands.viewRows(es, [{ index: 1, positions: [0] }], "a", "app");
        compare(ranked.map(r => r.entry.header === true ? "#" + r.entry.label : r.entry.key), ["#S", "a", "b", "#T", "c"]);
        // A strata view with the same query is still ranked.
        compare(Commands.viewRows(es, [{ index: 1, positions: [0] }], "a", "strata").map(r => r.entry.key), ["b"]);
    }

    function test_app_filter_busy_and_late() {
        const v = appview({ pending: true });
        const st = sessionOf(v);
        compare(Commands.bar(st, vpart([v])), { app: "org.a.A", appName: "Ay", busy: true });
        const calm = appview();
        compare(Commands.bar(sessionOf(calm), vpart([calm])).busy, false);
        const late = appview({ pending: true, late: true });
        compare(Commands.notice(sessionOf(late), vpart([late])), { text: "Ay did not answer", alert: true });
        compare(Commands.notice(sessionOf(calm), vpart([calm])).text, "");
        const gone = appview({ late: true, gone: true });
        compare(Commands.notice(sessionOf(gone), vpart([gone])), { text: "Ay closed", alert: true });
    }

    function test_app_filter_enter_waits() {
        const v = appview({ pending: true });
        compare(Commands.canChoose(sessionOf(v), vpart([v]), { disabled: false }), "pending");
        const calm = appview();
        compare(Commands.canChoose(sessionOf(calm), vpart([calm]), { disabled: false }), "");
        compare(Commands.canChoose(sessionOf(calm), vpart([calm]), { disabled: true }), "disabled");
        // A key typed, the part not told yet: the rows are of the old text.
        compare(Commands.canChoose(sessionOf(calm), vpart([calm]), { disabled: false }, true), "pending");
        compare(Commands.canChoose(sessionOf(calm), vpart([calm]), { disabled: false }, false), "");
        // A view strata filters has no such wait.
        const own = appview({ filter: "strata" });
        compare(Commands.canChoose(sessionOf(own), vpart([own]), { disabled: false }, true), "");
    }

    function test_app_filter_empty() {
        const v = appview({ pending: true });
        compare(Commands.emptyText(sessionOf(v), vpart([v]), "zz", false), "");
        const calm = appview();
        compare(Commands.emptyText(sessionOf(calm), vpart([calm]), "zz", false), "No matches");
        compare(Commands.emptyText(sessionOf(calm), vpart([calm]), "", false), "Nothing here");
        const own = appview({ empty: "No packages" });
        compare(Commands.emptyText(sessionOf(own), vpart([own]), "zz", false), "No packages");
        compare(Commands.emptyText(sessionOf(own), vpart([own]), "", false), "No packages");
    }

    function test_typed_to() {
        const v = appview();
        compare(Commands.typedTo(sessionOf(v), vpart([v])), "What you type goes to Ay");
        const sv = mkview("v1", []);
        compare(Commands.typedTo(sessionOf(sv), vpart([sv])), "");
        compare(Commands.typedTo(Commands.picked(sessionOf(v), item("x", "X"), ["v1"]), vpart([v])), "");
        compare(Commands.typedTo(Commands.start(view, []), vpart([])), "");
        const odd = appview({ appName: "A&B" });
        compare(Commands.typedTo(sessionOf(odd), vpart([odd])), "What you type goes to A&B");
        const gone = appview({ gone: true });
        compare(Commands.typedTo(sessionOf(gone), vpart([gone])), "What you type goes to Ay");
    }

    // --- item actions (#529) ---

    function acts() {
        return [{ id: "delete", label: "Delete" }, { id: "copy", label: "Copy path" }];
    }

    // The entries of a view whose item "a" has two actions, "b" has none.
    function actionEntries(extra, viewExtra) {
        return Commands.viewEntries(mkview("v1", [item("a", "A", Object.assign({ actions: acts() }, extra ?? {})), item("b", "B", { actions: [] })], viewExtra), null);
    }

    function test_action_lines() {
        const es = actionEntries();
        compare(Commands.actionLines(es[0]), [{ id: "", label: "Enter: default" }, { id: "delete", label: "Delete" }, { id: "copy", label: "Copy path" }]);
        compare(Commands.actionLines(es[1]), []);
        compare(Commands.actionLines(null), []);
        compare(Commands.actionLines({ header: true }), []);
        compare(Commands.actionLines({ appItem: { actions: "x" } }), []);
        compare(Commands.actionLines({ appItem: {} }), []);
    }

    function test_action_lines_plain_text() {
        const e = Commands.viewEntries(mkview("v1", [item("a", "A", { actions: [{ id: "x", label: "<b>x</b> & y" }] })]), null)[0];
        compare(Commands.actionLines(e)[1].label, "<b>x</b> & y");
    }

    function test_can_list_actions() {
        const v = mkview("v1", [item("a", "A", { actions: acts() }), item("b", "B"), item("c", "C", { actions: acts(), enabled: false })]);
        const es = Commands.viewEntries(v, null);
        const st = sessionOf(v);
        const p = vpart([v]);
        compare(Commands.canListActions(st, p, es[0], false), "");
        compare(Commands.canListActions(st, p, es[1], false), "none");
        compare(Commands.canListActions(st, p, es[2], false), "disabled");
        compare(Commands.canListActions(Commands.picked(st, item("x", "X"), ["v1"]), p, es[0], false), "waiting");
        const gone = mkview("v1", v.items, { gone: true });
        compare(Commands.canListActions(sessionOf(gone), vpart([gone]), Commands.viewEntries(gone, null)[0], false), "gone");
        const pend = mkview("v1", v.items, { filter: "app", pending: true, late: false });
        compare(Commands.canListActions(sessionOf(pend), vpart([pend]), es[0], false), "pending");
        const idle = mkview("v1", v.items, { filter: "app", pending: false, late: false });
        compare(Commands.canListActions(sessionOf(idle), vpart([idle]), es[0], true), "pending");
        compare(Commands.canListActions(sessionOf(idle), vpart([idle]), es[0], false), "");
    }

    function test_open_and_move_actions() {
        const es = actionEntries();
        const v = mkview("v1", []);
        const l = Commands.openActions(sessionOf(v), vpart([v]), es[0], 2);
        compare(l, { view: "v1", item: "a", row: 2, index: 0 });
        compare(Commands.moveAction(l, es[0], 1).index, 1);
        compare(Commands.moveAction(l, es[0], 5).index, 2);
        compare(Commands.moveAction(Commands.moveAction(l, es[0], 2), es[0], -9).index, 0);
        compare(l.index, 0);
    }

    function test_action_call() {
        const es = actionEntries();
        const l = { view: "v1", item: "a", row: 0, index: 0 };
        compare(Commands.actionCall(l, es[0]), null);
        compare(Commands.actionCall(Object.assign({}, l, { index: 2 }), es[0]), { method: "commands.choose", params: { view: "v1", item: "a", action: "copy" } });
        compare(Commands.actionCall(Object.assign({}, l, { index: 3 }), es[0]), null);
        compare(Commands.actionCall(Object.assign({}, l, { index: 1 }), es[1]), null);
    }

    function test_keep_actions() {
        const mk = (n, order) => {
            const a = item("a", "A", { actions: acts().slice(0, n) });
            return order === "swap" ? [item("b", "B"), a] : [a, item("b", "B")];
        };
        const rowsOf = items => Commands.viewRows(Commands.viewEntries(mkview("v1", items), null), null, "", "strata");
        const l = { view: "v1", item: "a", row: 0, index: 2 };
        const v1 = mkview("v1", []);
        // reordered: kept, the row follows the item
        compare(Commands.keepActions(l, v1, rowsOf(mk(2, "swap"))), { view: "v1", item: "a", row: 1, index: 2 });
        // actions cut from 2 to 1: three lines become two, the index is clamped
        compare(Commands.keepActions(l, v1, rowsOf(mk(1))).index, 1);
        // emptied, gone, another view on top
        compare(Commands.keepActions(l, v1, rowsOf(mk(0))), null);
        compare(Commands.keepActions(l, v1, rowsOf([item("b", "B")])), null);
        compare(Commands.keepActions(l, mkview("v2", []), rowsOf(mk(2))), null);
        compare(Commands.keepActions(l, null, rowsOf(mk(2))), null);
        compare(Commands.keepActions(null, v1, rowsOf(mk(2))), null);
        // headers are skipped when matching: the section's header has key "section:..."
        const sec = [item("a", "A", { actions: acts(), section: "S" }), item("b", "B", { section: "S" })];
        compare(Commands.keepActions(l, v1, rowsOf(sec)).row, 1);
        const hdr = [item("a", "A", { section: "S" })];
        const hrows = rowsOf(hdr);
        hrows[0].entry.key = "a";
        compare(Commands.keepActions(l, v1, hrows), null);
    }

    function test_view_entries_selected_hint() {
        const hint = (extra, viewExtra) => Commands.viewEntries(mkview("v1", [item("a", "A", extra)], viewExtra), null)[0].selectedHint;
        compare(hint({ actions: acts(), meta: "3 days" }), "3 days  -  Tab actions");
        compare(hint({ actions: acts() }), "Tab actions");
        compare(hint({ actions: [] }), "");
        compare(hint({}), "");
        compare(hint({ actions: acts(), enabled: false }), "");
        compare(hint({ actions: acts() }, { gone: true }), "");
        const es = actionEntries({ keywords: "kw" });
        compare(Commands.rankItems(es)[0], { kind: "item", key: "a", label: "A", extra: "kw" });
    }

    function test_pure() {
        const vs = [mkview("v1", []), mkview("v2", [])];
        const p = vpart(vs);
        const st = shown(["v1"]);
        const before = JSON.stringify([st, p]);
        Commands.sync(st, p);
        Commands.back(st, p);
        Commands.picked(st, item("x", "X"), ["v1"]);
        Commands.expired(Commands.picked(st, item("x", "X"), []));
        Commands.sync(Commands.start(view, []), p);
        const av = appview({ pending: true });
        const ap = vpart([av]);
        const ast = sessionOf(av);
        const abefore = JSON.stringify([ast, ap]);
        Commands.queryCall(ast, ap, "x");
        Commands.filtersInApp(ast, ap);
        Commands.typedTo(ast, ap);
        Commands.canChoose(ast, ap, { disabled: false });
        Commands.notice(ast, ap);
        Commands.emptyText(ast, ap, "x", false);
        const es = Commands.viewEntries(av, null);
        const ebefore = JSON.stringify(es);
        Commands.viewRows(es, null, "x", "app");
        compare(JSON.stringify(es), ebefore);
        const ae = actionEntries()[0];
        const al = { view: "v1", item: "a", row: 0, index: 1 };
        const albefore = JSON.stringify([ae, al]);
        Commands.actionLines(ae);
        Commands.canListActions(ast, ap, ae, false);
        Commands.openActions(ast, ap, ae, 0);
        Commands.moveAction(al, ae, 1);
        Commands.keepActions(al, av, Commands.viewRows([ae], null, "", "strata"));
        Commands.actionCall(al, ae);
        compare(JSON.stringify([ae, al]), albefore);
        compare(JSON.stringify([ast, ap]), abefore);
        compare(JSON.stringify([st, p]), before);
    }
}
