// Open with…'s rows (shell/palette/chooser.js); run by
// nix/tests/app-chooser.nix. The dialogs and apps are synthetic.
import QtQuick
import QtTest
import "../palette/chooser.js" as Chooser

TestCase {
    name: "AppChooser"

    readonly property var apps: [
        { id: "firefox", name: "Firefox", genericName: "Web Browser", comment: "", keywords: ["web"], icon: "firefox", noDisplay: false },
        { id: "gimp", name: "GIMP", genericName: "Image Editor", comment: "", keywords: [], icon: "gimp", noDisplay: false },
        { id: "org.gnome.Papers", name: "Papers", genericName: "Document Viewer", comment: "", keywords: ["pdf"], icon: "papers", noDisplay: false },
        { id: "okular-handler", name: "Okular (handler)", genericName: "", comment: "", keywords: [], icon: "", noDisplay: true },
        { id: "hidden", name: "Hidden", genericName: "", comment: "", keywords: [], icon: "", noDisplay: true }
    ]

    readonly property var body: ({
        choices: ["firefox", "org.gnome.Papers", "okular-handler", "not-installed"],
        lastChoice: "org.gnome.Papers",
        contentType: "application/pdf",
        typeLabel: "PDF document",
        filename: "report.pdf",
        uri: "file:///home/me/report.pdf"
    })

    function keys(rows) {
        return rows.map(r => r.entry.key);
    }

    function test_entries_suggested_first_last_choice_first() {
        const all = Chooser.entries(body, apps);
        // Hidden handlers and unknown ids are still offered when
        // suggested; hidden apps otherwise are not.
        compare(all.map(e => e.key), ["org.gnome.Papers", "firefox", "okular-handler", "not-installed", "gimp"]);
        compare(all.map(e => e.suggested), [true, true, true, true, false]);
        compare(all[3].label, "not-installed");
        compare(all[0].chooseApp, "org.gnome.Papers");
        compare(all[0].iconName, "papers");
        verify(all[0].extra.indexOf("pdf") >= 0);
    }

    function test_a_last_choice_not_offered_or_installed_is_dropped() {
        const all = Chooser.entries({ choices: ["firefox"], lastChoice: "gone" }, apps);
        compare(all.map(e => e.key), ["firefox", "gimp", "org.gnome.Papers"]);
        // Installed but not offered: still first.
        const again = Chooser.entries({ choices: ["firefox"], lastChoice: "gimp" }, apps);
        compare(again.map(e => e.key), ["gimp", "firefox", "org.gnome.Papers"]);
        verify(again[0].suggested);
    }

    function test_no_query_groups_suggested_then_others_by_frecency() {
        const all = Chooser.entries({ choices: ["firefox"] }, apps);
        // As palette.rank answers an empty query: frecency, here Papers
        // over GIMP.
        const ranked = [{ index: 2, score: 4 }, { index: 0, score: 1 }, { index: 1, score: 0 }];
        const rows = Chooser.rows(all, ranked, "");
        compare(keys(rows), ["header:suggested", "firefox", "header:other", "org.gnome.Papers", "gimp"]);
        compare(Chooser.preselected(rows), 1);
        verify(!rows[1].entry.hint);
    }

    function test_no_suggestions_lists_other_apps_alone() {
        const all = Chooser.entries({ choices: [] }, apps);
        const rows = Chooser.rows(all, all.map((e, i) => ({ index: i, score: 0 })), "");
        compare(keys(rows), ["header:other", "firefox", "gimp", "org.gnome.Papers"]);
        compare(Chooser.preselected(rows), 1);
    }

    function test_a_query_ranks_everything_suggested_first_at_a_tie() {
        const all = Chooser.entries({ choices: ["gimp"] }, apps);
        // all: gimp (suggested), firefox, Papers.
        const ranked = [
            { index: 1, score: 5, positions: [0] },
            { index: 2, score: 5, positions: [1] },
            { index: 0, score: 5, positions: [2] }
        ];
        const rows = Chooser.rows(all, ranked, "i");
        compare(keys(rows), ["gimp", "firefox", "org.gnome.Papers"]);
        compare(rows[0].entry.hint, "suggested");
        compare(rows[1].entry.hint, "other app");
        compare(rows[0].positions, [2]);
        // A better match comes first whichever group it is in.
        const better = Chooser.rows(all, [{ index: 1, score: 9, positions: [] }, { index: 0, score: 5, positions: [] }], "f");
        compare(keys(better), ["firefox", "gimp"]);
        // The entries themselves are not changed.
        verify(all[0].hint === undefined);
    }

    function test_without_ranking_it_filters_by_label() {
        const all = Chooser.entries(body, apps);
        compare(keys(Chooser.rows(all, null, "pap")), ["org.gnome.Papers"]);
        compare(keys(Chooser.rows(all, null, "")).length, all.length + 2);
    }

    function test_what_is_opened_and_kept() {
        compare(Chooser.prompt(body), "Open report.pdf with…");
        compare(Chooser.prompt({ uri: "file:///home/me/My%20Notes.md" }), "Open My Notes.md with…");
        compare(Chooser.prompt({ uri: "zoommtg://zoom.us/join?confno=1" }), "Open zoommtg://zoom.us/join?confno=1 with…");
        compare(Chooser.prompt({}), "Open with…");
        compare(Chooser.alwaysLabel(body), "Always use this for every PDF document");
        compare(Chooser.alwaysLabel({ contentType: "text/x-odd" }), "Always use this for every text/x-odd");
        compare(Chooser.alwaysLabel({}), "");
    }

    function test_the_answer_names_the_app() {
        const e = Chooser.entries(body, apps)[1];
        compare(Chooser.answer(7, e, true), { id: 7, response: 0, results: { choice: "firefox", always: true } });
        compare(Chooser.answer(7, e, undefined).results.always, false);
    }

    function test_the_oldest_unanswered_chooser_is_pending() {
        const part = [
            { id: 1, kind: "access" },
            { id: 2, kind: "appChooser" },
            { id: 3, kind: "appChooser" }
        ];
        compare(Chooser.pending(part, {}).id, 2);
        compare(Chooser.pending(part, { "2": true }).id, 3);
        compare(Chooser.pending(part, { "2": true, "3": true }), null);
        compare(Chooser.pending(undefined, {}), null);
    }
}
