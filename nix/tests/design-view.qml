// A design's view (shell/design/DesignView.qml) and its note card under
// qmltestrunner, offscreen; run by nix/tests/design-page.nix, which gives
// it stand-ins for Quickshell.Io (its Process "resolves" the paths it is
// given as they are), StrataState and DesignConfig.
//
// - A click on the page's background (html or body itself) dismisses: it
//   closes a card with nothing in it to lose (a new note with no words, a
//   saved note as it was), keeps one that has, with the footer's "Save or
//   cancel" line, and with no card open does nothing.
// - Attach crop (#132): with it ticked a new note goes with a PNG of its
//   anchor (`shot`); unticked, with none; the card's box flips it.
import QtQuick
import QtTest
import "../design"

Item {
    id: top

    width: 800
    height: 600

    // Replaced by design-page.nix: the design directory, in <worktree>/.strata/design.
    readonly property string dir: "@DESIGN_DIR@"
    readonly property string worktree: dir.slice(0, dir.length - "/.strata/design".length)

    property var notes: []

    DesignView {
        id: view

        anchors.fill: parent
        agentId: "a1"
        design: ({
                file: top.dir + "/background.html",
                worktree: top.worktree,
                path: ".strata/design/background.html",
                rev: 1,
                remote: false,
                notes: top.notes
            })
    }

    TestCase {
        name: "DesignView"
        when: windowShown

        readonly property string keep: "Save or cancel the note you are writing first."

        // The view's DesignPage.
        function page() {
            const find = item => {
                for (const c of item.children) {
                    if (typeof c.checkedAnchor === "function")
                        return c;
                    const found = find(c);
                    if (found)
                        return found;
                }
                return null;
            };
            return find(view);
        }

        function web() {
            return page().view;
        }

        function type(text) {
            for (const c of text)
                keyClick(c);
        }

        // A click on the background, on html (below body) or body.
        function background(where) {
            mouseClick(web(), 700, where === "html" ? 340 : 200);
            wait(300);
        }

        // A click on the box: a new card.
        function pickBox() {
            mouseClick(web(), 60, 60);
            tryVerify(() => view.draft !== null && view.draft.id === 0, 3000, "the box opened a card");
            wait(100);
        }

        function initTestCase() {
            tryVerify(() => page() && web() && !web().loading && web().loadProgress === 100 && page().pagePath === top.dir + "/background.html", 15000, "showed background.html");
            tryVerify(() => page().placed, 5000, "the annotator is in");
        }

        function test_1_no_card() {
            view.noteStatus = "";
            background("html");
            background("body");
            compare(view.draft, null, "no card opened");
            compare(view.noteStatus, "", "and nothing said");
        }

        function test_2_empty_card_closes() {
            for (const where of ["html", "body"]) {
                pickBox();
                background(where);
                compare(view.draft, null, "a click on " + where + " closed the empty card");
                compare(view.noteStatus, "");
            }
            // Whitespace alone is nothing to lose either.
            pickBox();
            type("  ");
            background("body");
            compare(view.draft, null, "a card with only spaces closed");
        }

        function test_3_words_kept() {
            pickBox();
            type("hello");
            background("html");
            verify(view.draft !== null, "a card with words stays open");
            compare(view.draft.id, 0);
            compare(view.noteStatus, keep);
            // Still the same card, words and all: more typing goes on.
            type("!");
            background("body");
            verify(view.draft !== null, "still open");
            keyClick(Qt.Key_Escape);
            compare(view.draft, null, "Esc cancels it");
            compare(view.noteStatus, "", "and the hint goes with it");
        }

        function test_4_saved_note() {
            view.noteStatus = "";
            top.notes = [
                {
                    id: 7,
                    kind: "element",
                    note: "saved words",
                    selector: "#box",
                    tag: "div",
                    excerpt: "Box text",
                    box: [40, 40, 122, 42]
                }
            ];
            // As it was: closes.
            view.openNote(7);
            verify(view.draft !== null && view.draft.id === 7, "the saved note's card");
            wait(100);
            background("body");
            compare(view.draft, null, "an unchanged saved note's card closed");
            compare(view.noteStatus, "");

            // Changed: stays.
            view.openNote(7);
            wait(100);
            type(" more");
            background("html");
            verify(view.draft !== null && view.draft.id === 7, "a changed saved note's card stays open");
            compare(view.noteStatus, keep);
            keyClick(Qt.Key_Escape);
            compare(view.draft, null);
            compare(view.noteStatus, "");
            top.notes = [];
        }

        // The note card's Attach crop row.
        function cropRow() {
            const find = item => {
                for (const c of item.children) {
                    if (c.objectName === "attachCrop")
                        return c;
                    const found = find(c);
                    if (found)
                        return found;
                }
                return null;
            };
            return find(view);
        }

        // The last design.note.add's params, once there is one more.
        function addedAfter(n) {
            tryVerify(() => StrataState.calls.filter(c => c.method === "design.note.add").length > n, 5000, "a note was added");
            const adds = StrataState.calls.filter(c => c.method === "design.note.add");
            return adds[adds.length - 1].params;
        }

        function test_5_attach_crop() {
            view.noteStatus = "";
            const adds = () => StrataState.calls.filter(c => c.method === "design.note.add").length;

            // Off: no shot.
            view.cropNotes = false;
            pickBox();
            verify(cropRow().visible, "a new note's card has Attach crop");
            type("plain");
            let n = adds();
            keyClick(Qt.Key_Return, Qt.ControlModifier);
            let params = addedAfter(n);
            compare(params.note.note, "plain");
            verify(params.shot === undefined, "no shot");
            keyClick(Qt.Key_Escape);
            compare(view.draft, null);

            // Ticked from the card: a PNG of the anchor goes with it.
            pickBox();
            const row = cropRow();
            mouseClick(row, 4, row.height / 2);
            verify(view.cropNotes, "the box ticks it");
            type("cropped");
            n = adds();
            keyClick(Qt.Key_Return, Qt.ControlModifier);
            params = addedAfter(n);
            compare(params.note.note, "cropped");
            verify(typeof params.shot === "string" && params.shot.startsWith("iVBORw0KGgo"), "a PNG: " + String(params.shot).slice(0, 20));
            keyClick(Qt.Key_Escape);
            // It holds for the next card.
            pickBox();
            verify(view.cropNotes);
            keyClick(Qt.Key_Escape);
            view.cropNotes = false;
        }
    }
}
