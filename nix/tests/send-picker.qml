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
}
