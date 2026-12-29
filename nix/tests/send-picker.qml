// The screenshot agent picker's rows (shell/palette/send.js); run by
// nix/tests/send-picker.nix. The agents and projects are synthetic.
import QtQuick
import QtTest
import "../palette/send.js" as Send

TestCase {
    name: "SendPicker"

    function agent(id, project, state, extra) {
        return Object.assign({ id: id, title: "Agent " + id, projectId: project, state: state, hosted: true, intake: false }, extra ?? {});
    }

    readonly property var projects: [
        { id: 1, name: "strata", open: true, active: false, lastOpenedAt: 300 },
        { id: 2, name: "stewos", open: true, active: true, lastOpenedAt: 100 },
        { id: 3, name: "website", open: false, active: false, lastOpenedAt: 900 },
        { id: 4, name: "notes", open: false, active: false, lastOpenedAt: 800 }
    ]

    readonly property var agents: [
        agent("a", 1, "running"),
        agent("b", 1, "needs_permission"),
        agent("c", 1, "idle", { hosted: false }),
        agent("d", 1, "idle", { intake: true }),
        agent("e", 2, "done"),
        agent("f", 3, "idle"),
        agent("g", null, "running")
    ]

    function keys(rows) {
        return rows.map(r => r.entry.key);
    }

    function test_grouped_focused_first_then_active_then_recent() {
        const rows = Send.rows(agents, projects, 1, {}, "");
        compare(keys(rows), [
            "header:1", "project:1", "b", "a",
            "header:2", "project:2", "e",
            "header:3", "project:3", "f"
        ]);
        compare(rows[0].entry.label, "strata · focused");
        compare(rows[2].entry.hint, "needs you");
        compare(rows[2].entry.sendTo, { agent: "b" });
        compare(rows[1].entry.sendTo, { project: 1 });
    }

    // Terminal agents, intake conversations and agents in no project are
    // not listed; a closed project with no hosted agents is not either.
    function test_only_hosted_agents_in_listed_projects() {
        const rows = Send.rows(agents, projects, null, {}, "");
        const listed = keys(rows);
        for (const k of ["c", "d", "g", "header:4"])
            verify(listed.indexOf(k) < 0, k);
        compare(listed[0], "header:2", "the active project first without a focused one");
    }

    function test_the_session_the_window_shows_is_preselected() {
        const shown = { "1": "a" };
        const rows = Send.rows(agents, projects, 1, shown, "");
        const at = Send.preselected(rows, 1, shown, "");
        compare(rows[at].entry.key, "a");
        compare(rows[at].entry.hint, "running · shown");
    }

    function test_the_window_row_when_the_window_shows_no_session() {
        for (const shown of [{}, { "1": "intake" }, { "1": "new" }]) {
            const rows = Send.rows(agents, projects, 1, shown, "");
            compare(rows[Send.preselected(rows, 1, shown, "")].entry.key, "project:1");
        }
    }

    function test_the_first_row_with_no_project_focused_or_a_query() {
        let rows = Send.rows(agents, projects, null, {}, "");
        compare(rows[Send.preselected(rows, null, {}, "")].entry.key, "project:2");
        rows = Send.rows(agents, projects, 1, { "1": "a" }, "agent f");
        compare(keys(rows), ["header:3", "f"]);
        compare(rows[Send.preselected(rows, 1, { "1": "a" }, "agent f")].entry.key, "f");
        compare(rows[1].positions, [0, 1, 2, 3, 4, 5, 6]);
    }

    function test_a_project_name_keeps_all_its_rows() {
        const rows = Send.rows(agents, projects, 1, {}, "STEW");
        compare(keys(rows), ["header:2", "project:2", "e"]);
        compare(rows[2].positions, []);
        compare(Send.rows(agents, projects, 1, {}, "nothing like it").length, 0);
        compare(Send.preselected([], 1, {}, ""), 0);
    }

    function test_keys_pass_over_headers_and_wrap() {
        const rows = Send.rows(agents, projects, 1, {}, "");
        // 0 header:1, 1 project:1, 2 b, 3 a, 4 header:2, 5 project:2, ...
        compare(Send.step(rows, 3, 1), 5);
        compare(Send.step(rows, 5, -1), 3);
        compare(Send.step(rows, 1, -1), 9, "wraps to the last row");
        compare(Send.step(rows, 9, 1), 1, "and back past the first header");
        const headers = [{ entry: { header: true } }];
        compare(Send.step(headers, 0, 1), 0);
    }

    // Apps' share targets (#574): from the `sendto` part, by type.

    readonly property var part: ({
            targets: [
                { key: "org.example.Chat/image", app: "org.example.Chat", appName: "Chat", id: "image", label: "Send to a chat", accepts: ["image/*"], opens: true, enabled: true, icon: "chat", glyph: "", glyphPath: "", hint: "" },
                { key: "org.example.Chat/note", app: "org.example.Chat", appName: "Chat", id: "note", label: "Note to self", accepts: ["image/png", "video/mp4"], enabled: false },
                { key: "org.example.Up/upload", app: "org.example.Up", appName: "Uploader", id: "upload", label: "Upload", accepts: ["image/png"], hint: "copies the link" },
                { key: "org.example.Vid/cut", app: "org.example.Vid", appName: "Cutter", id: "cut", label: "Cut it", accepts: ["video/*"] }
            ]
        })

    function test_targets_are_by_app_and_type() {
        const rows = Send.targets(part, ["image/png"], "", n => "theme:" + n, a => "app:" + a);
        compare(keys(rows), [
            "header:app:org.example.Chat", "target:org.example.Chat/image", "target:org.example.Chat/note",
            "header:app:org.example.Up", "target:org.example.Up/upload"
        ]);
        compare(rows[0].entry.label, "Chat");
        compare(rows[1].entry.label, "Send to a chat…", "one that opens says so");
        compare(rows[1].entry.icon, "theme:chat");
        compare(rows[1].entry.shareTo, { app: "org.example.Chat", target: "image", appName: "Chat", label: "Send to a chat", opens: true });
        verify(rows[2].entry.disabled);
        compare(rows[4].entry.icon, "app:org.example.Up");
        compare(rows[4].entry.hint, "copies the link");
        compare(keys(Send.targets(part, ["video/mp4"], "", null, null)), [
            "header:app:org.example.Chat", "target:org.example.Chat/note",
            "header:app:org.example.Vid", "target:org.example.Vid/cut"
        ]);
        compare(Send.targets(null, ["image/png"], "", null, null), []);
        compare(Send.targets(part, [], "", null, null), []);
    }

    function test_targets_filter_by_label_or_app_name() {
        compare(keys(Send.targets(part, ["image/png"], "note", null, null)), ["header:app:org.example.Chat", "target:org.example.Chat/note"]);
        compare(keys(Send.targets(part, ["image/png"], "uploa", null, null)), ["header:app:org.example.Up", "target:org.example.Up/upload"]);
        compare(Send.targets(part, ["image/png"], "send", null, null)[1].positions, [0, 1, 2, 3]);
        compare(keys(Send.targets(part, ["image/png"], "chat", null, null)).length, 3, "the app's name keeps its rows");
    }

    function test_types_match_as_strata_core_matches_them() {
        verify(Send.accepts(["image/*"], "IMAGE/PNG"));
        verify(Send.accepts(["text/plain"], "text/plain;charset=utf-8"));
        verify(!Send.accepts(["image/*"], "video/mp4"));
        verify(!Send.accepts(["image/*"], "image"));
        verify(!Send.takes({ accepts: ["image/*"] }, ["image/png", "image/png"]));
        verify(Send.takes({ accepts: ["image/*"], multiple: true }, ["image/png", "image/jpeg"]));
    }
}
