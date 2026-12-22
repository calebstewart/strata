// The palette's design list rows (shell/palette/designs.js); run by
// nix/tests/palette-designs.nix. The designs are synthetic, shaped as
// strata-core's agent.design.list sends them.
import QtQuick
import QtTest
import "../palette/designs.js" as Designs

TestCase {
    name: "PaletteDesigns"

    readonly property real now: 1000000000000

    function design(id, extra) {
        return Object.assign({ id: id, agent: "claude-code:s" + id, session: "Session " + id, project: 1, title: "Design " + id, path: ".strata/design/d" + id + ".html", file: "/w/.strata/design/d" + id + ".html", rev: 1, createdAt: now - 3600000, lastOpenedAt: now - 120000, shown: false, missing: false }, extra ?? {});
    }

    readonly property var projects: [{ id: 1, name: "strata", color: 2 }, { id: 2, name: "stewos", color: 4 }]

    readonly property var designs: [
        design(12, { shown: true }),
        design(9, { project: 2, lastOpenedAt: now - 3 * 3600000 }),
        design(4, { missing: true, title: "", lastOpenedAt: now - 86400000 }),
        design(3, { project: null, session: "", lastOpenedAt: now - 30000 })
    ]

    // Newest opened first, as sent; keys never collide with other entries.
    function test_rows_keep_the_order_they_came_in() {
        const list = Designs.entries(designs, projects, now);
        compare(list.map(e => e.key), ["design-record:12", "design-record:9", "design-record:4", "design-record:3"]);
        compare(list.map(e => e.kind), ["design", "design", "gone", "design"]);
        compare(list[0].designRecord, designs[0]);
        compare(list[1].project.name, "stewos");
        compare(list[3].project, null);
        compare(Designs.entries(null, projects, now), []);
    }

    // The title, else the path; the hint says what is shown or gone, whose
    // it is and when it was opened.
    function test_labels_and_hints() {
        const list = Designs.entries(designs, projects, now);
        compare(list[0].label, "Design 12");
        compare(list[2].label, ".strata/design/d4.html");
        compare(list[0].hint, "shown · Session 12 · strata · 2 min");
        compare(list[1].hint, "Session 9 · stewos · 3 h");
        compare(list[2].hint, "file gone · Session 4 · strata · 1 d");
        compare(list[3].hint, "claude-code:s3 · just now");
        // Searched by session, project and path too.
        compare(list[1].extra, "Session 9 stewos .strata/design/d9.html");
    }

    function test_a_missing_file_is_refused() {
        compare(Designs.refusal(designs[0]), "");
        compare(Designs.refusal(designs[2]), ".strata/design/d4.html is gone from the worktree. Shift+Del forgets it.");
        compare(Designs.refusal(null), "");
    }

    function test_empty_text() {
        compare(Designs.emptyText({ error: true }), "Designs need strata-core");
        compare(Designs.emptyText({ loading: true }), "");
        compare(Designs.emptyText({ query: "x" }), "No matches");
        compare(Designs.emptyText({}), "No designs yet. Agents make them in design mode.");
    }
}
