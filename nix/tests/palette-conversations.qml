// The palette's conversation search (shell/palette/conversations.js); run
// by nix/tests/palette-conversations.nix. The hits are synthetic, shaped as
// strata-core's agent.history.search sends them.
import QtQuick
import QtTest
import "../palette/conversations.js" as Conversations

TestCase {
    name: "PaletteConversations"

    readonly property real now: 1000000000000

    function session(n, extra) {
        return Object.assign({ kind: "session", agent: "claude-code:s" + n, idea: null, project: 1, projectName: "strata", title: "Session " + n, matched: "transcript", excerpt: "", marks: [], at: now - 7200000, state: "open" }, extra ?? {});
    }

    readonly property var hits: [
        session(1, { title: "Lock screen fade" }),
        { kind: "idea", agent: null, idea: 7, project: 1, projectName: "strata", title: "Notification fade timing", matched: "conversation", excerpt: "", marks: [], at: now - 9 * 86400000, state: "parked" },
        session(2, { state: "closed", matched: "title", project: 2, projectName: "dotfiles", at: now - 30000 }),
        session(3, { state: "gone", matched: "recent" })
    ]

    // In the order they came in; ideas and sessions never share a key.
    function test_rows_keep_the_order_they_came_in() {
        const list = Conversations.entries(hits, "fade", false, now);
        compare(list.map(e => e.key), ["history:claude-code:s1", "history-idea:7", "history:claude-code:s2", "history:claude-code:s3"]);
        compare(list.map(e => e.kind), ["open", "idea", "closed", "gone"]);
        compare(list[1].glyph, "◆");
        compare(list[0].glyph, undefined);
        compare(list[0].historyHit, hits[0]);
        compare(Conversations.entries(null, "", false, now), []);
    }

    // The hint: the project only across every project, where it matched
    // (nothing for a recent one), and how long ago.
    function test_hints_follow_the_scope() {
        const here = Conversations.entries(hits, "fade", false, now).map(e => e.hint);
        compare(here, ["transcript · 2 h", "conversation · 9 d", "title · just now", "2 h"]);
        const all = Conversations.entries(hits, "fade", true, now).map(e => e.hint);
        compare(all[2], "dotfiles · title · just now");
    }

    // The query's words in the title, whole, case-insensitive.
    function test_title_words_are_highlighted() {
        compare(Conversations.titlePositions("Lock screen Fade", "fade"), [12, 13, 14, 15]);
        compare(Conversations.titlePositions("Lock screen fade", "LOCK, fade"), [0, 1, 2, 3, 12, 13, 14, 15]);
        compare(Conversations.titlePositions("Lock", ""), []);
        // Indexes into Array.from(title), as `highlighted` counts them.
        const t = "😀 fade";
        compare(Conversations.titlePositions(t, "fade").map(i => Array.from(t)[i]).join(""), "fade");
    }

    // Marks are UTF-16 ranges; the text is escaped around them.
    function test_the_excerpt_marks_its_matches_and_escapes_the_rest() {
        const html = Conversations.excerptHtml({ excerpt: "a <b> 😀 fade & out", marks: [[9, 4], [99, 2], [0, 0]] }, "#89b4fa");
        compare(html, "a &lt;b&gt; 😀 <font color=\"#89b4fa\"><b>fade</b></font> &amp; out");
        compare(Conversations.excerptHtml(null, "#fff"), "");
    }

    // Focused project first; from home (or nothing focused), every project.
    function test_scope_and_tab() {
        const scope = Conversations.startScope({ id: 1, name: "strata", home: false });
        compare(scope, { project: 1, name: "strata" });
        compare(Conversations.startScope({ id: 0, name: "home", home: true }), null);
        compare(Conversations.startScope(null), null);
        compare(Conversations.scopeLabel(scope, false), "strata");
        compare(Conversations.scopeLabel(scope, true), "all");
        compare(Conversations.scopeLabel(null, false), "all");
        compare(Conversations.tabHint(scope, false), "Tab all projects");
        compare(Conversations.tabHint(scope, true), "Tab strata");
        compare(Conversations.tabHint(null, false), "");
        compare(Conversations.params("fade", scope, false), { query: "fade", limit: 50, project: 1 });
        compare(Conversations.params("fade", scope, true), { query: "fade", limit: 50 });
        compare(Conversations.params("", null, false), { query: "", limit: 50 });
    }

    // A discarded session cannot be opened; the rest can.
    function test_refusals_and_empty_text() {
        compare(Conversations.refusal(hits[3]), "Discarded: nothing to reopen.");
        compare(Conversations.refusal(hits[0]), "");
        compare(Conversations.refusal(hits[1]), "");
        const scope = { project: 1, name: "strata" };
        compare(Conversations.emptyText({ error: true }), "Searching conversations needs strata-core");
        compare(Conversations.emptyText({ loading: true, query: "x" }), "");
        compare(Conversations.emptyText({ query: "x", scope: scope, all: false }), "No session in strata said that. Tab searches all projects.");
        compare(Conversations.emptyText({ query: "x", scope: scope, all: true }), "No session said that");
        compare(Conversations.emptyText({ query: "" }), "No sessions yet");
    }
}
