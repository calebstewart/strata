// The design's page, agent-written and untrusted: the checks before every
// load, and the line shown instead of the page when something is wrong.
// The browser itself, and what the page may do, is DesignPage.
//
// - Loading. Before every load the file and the worktree are resolved again
//   (DesignConfig.realpath), and only a file that still resolves to an
//   .html file inside the worktree is loaded, by its resolved path.
//   strata-core checked the path when the design was opened, but the agent
//   may since have swapped the file for a symlink out of the worktree. (One
//   swapped in between the check and the load is shown, but the page still
//   reads no other file: DesignPage.)
// - Reloading. When the file changes on disk, when strata-core bumps `rev`
//   and when remote loads are allowed (in a new view and profile), keeping
//   the scroll position. Never moves focus.
// - A renderer that dies shows a line with Reload, never a blank page.
//
// Theme (#162). The page gets the agent UI's colours, fonts and radii as
// --strata-* custom properties (DesignTheme's `vars`; DesignPage
// puts them on :root). The names are in docs/agents.md ("Design mode") and
// the agent's guidance (sidecar/strata_sidecar/design.py).
//
// `exploring` is the header's Annotate | Explore (#129): in Annotate the
// annotator takes the clicks, in Explore they reach the page.
//
// Notes (#129). A click or a drag in Annotate mode opens a NoteCard at the
// anchor (a click on the page's background, html or body itself, opens
// none: it closes the card, unless that would lose words; see
// dismissDraft); saving it adds the note (`design.note.add`, the anchor's fields
// cut to their bounds). A click on a note's pin opens its card again, to
// edit it (the note is added again with the new text and the old one
// removed: strata-core has no edit) or remove it (`design.note.remove`).
// The annotator draws the notes and finds them again after every load;
// the ones it cannot place are `unplacedNotes`, which the footer lists.
// Only the user's own clicks and keys open, save or remove a note: the
// page can do neither (DesignPage).
//
// Later additions (#132):
// - Crops. A new note's card has "Attach crop"; the choice holds for the
//   window (`cropNotes`). Saving with it on grabs the view (not the card
//   over it) around the anchor, `cropPad` px each side, cut to what is in
//   view, and sends it with the note (`shot`). An anchor out of view can't
//   be cropped, and the box says so. Editing a saved note takes no new
//   crop.
// - Answers. A change the user makes to a question's controls in the page
//   is its answer (`design.answer.set`); no values removes it. Answers
//   have no pin and no card: × in the agent window removes one.
// - Revisions. `showChanges` (the header's Changes) outlines the blocks
//   the page marks with the current revision; `changeCount` says how many
//   it has.
import QtQuick
import Quickshell.Io

Item {
    id: root

    required property string agentId
    // The agent's entry in the `designs` part.
    required property var design
    property bool exploring: false

    readonly property string file: design?.file ?? ""
    readonly property string worktree: design?.worktree ?? ""
    readonly property int rev: design?.rev ?? 0
    readonly property real openedAt: design?.lastOpenedAt ?? 0
    readonly property bool remote: design?.remote ?? false
    property bool showChanges: false
    readonly property alias changeCount: page.changeCount
    // "Attach crop" on new notes, for as long as the window lasts.
    property bool cropNotes: false
    // Around the anchor in a crop, in the page's px.
    readonly property real cropPad: 16

    // Why the design is not shown, or why its renderer stopped ("" when all
    // is well). Either covers the view with a line and Reload.
    property string problem: ""
    property string crash: ""
    // Another check was asked for while one ran.
    property bool recheck: false

    // What the page is given of the theme (DesignTheme).
    DesignTheme {
        id: theme
    }

    // The design's unsent notes, oldest first: their numbers are their
    // places here, as in the agent window's notes bar and the prompt.
    readonly property var notes: design?.notes ?? []
    // The note being written or edited: {anchor, id} (`id` 0 for a new
    // one, else the saved note's), or null.
    property var draft: null
    // The notes the annotator could not place on the page as it is now.
    readonly property var unplacedNotes: page.placed ? notes.filter(n => page.unplaced.indexOf(String(n.id)) >= 0) : []
    // A line for the footer about the notes ("" for none).
    property string noteStatus: ""

    onNotesChanged: {
        // An edited note sent (or removed) meanwhile: nothing to edit.
        if (draft && draft.id !== 0 && !notes.some(n => n.id === draft.id))
            closeDraft();
    }

    onFileChanged: settle.restart()
    onWorktreeChanged: settle.restart()
    onRevChanged: settle.restart()
    // Opened again at the same revision: shown again.
    onOpenedAtChanged: settle.restart()
    onRemoteChanged: settle.restart()
    Component.onCompleted: reload()

    readonly property string keepDraft: "Save or cancel the note you are writing first."

    // Opens the card on `anchor` (a new note, id 0) or a saved note, unless
    // another card has words in it.
    function openDraft(anchor, id, text) {
        if (draft && card.text.trim() !== "" && !(draft.id !== 0 && draft.id === id)) {
            noteStatus = keepDraft;
            card.focusText();
            return;
        }
        noteStatus = "";
        card.error = "";
        card.busy = false;
        draft = {
            anchor,
            id
        };
        card.text = text;
        Qt.callLater(card.focusText);
    }

    function closeDraft() {
        // The hint about this card goes with it (a failed removal's line
        // stays).
        if (noteStatus === keepDraft)
            noteStatus = "";
        draft = null;
        card.text = "";
        card.error = "";
        card.busy = false;
    }

    // A click on the page's background: closes the card if nothing in it
    // would be lost (a new note with no words, a saved note as it was);
    // else keeps it, as openDraft does, so a stray click never loses
    // typing. With no card open it does nothing.
    function dismissDraft() {
        if (!draft)
            return;
        const unchanged = draft.id === 0 ? card.text.trim() === "" : card.text === draft.anchor.note;
        if (!unchanged) {
            noteStatus = keepDraft;
            card.focusText();
            return;
        }
        noteStatus = "";
        closeDraft();
    }

    // The card for saved note `id` (a pin, or the footer's unplaced list).
    // An answer has none: it is in the page's controls.
    function openNote(id) {
        const note = notes.find(n => n.id === id);
        if (note && note.kind !== "answer")
            openDraft(note, note.id, note.note);
    }

    // The rect to crop for the card's anchor, where it is in the view now
    // with `cropPad` around it; null when none of it is in view.
    function cropRect() {
        const at = card.at;
        if (!at || !page.view)
            return null;
        const pad = cropPad * page.view.zoomFactor;
        const x0 = Math.max(0, at.x - pad);
        const y0 = Math.max(0, at.y - pad);
        const x1 = Math.min(page.width, at.x + at.width + pad);
        const y1 = Math.min(page.height, at.y + at.height + pad);
        return x1 - x0 >= 1 && y1 - y0 >= 1 ? Qt.rect(x0, y0, x1 - x0, y1 - y0) : null;
    }

    // The user's answer to a question in the page.
    function setAnswer(a) {
        StrataState.call("design.answer.set", {
            agent: agentId,
            question: a.question,
            label: a.label,
            values: a.values
        }, err => {
            noteStatus = err ? "Could not keep the answer: " + (err.message ?? "failed") : "";
        });
    }

    function saveDraft(text) {
        const d = draft;
        if (!d)
            return;
        if (d.id !== 0 && text === d.anchor.note) {
            closeDraft();
            return;
        }
        card.busy = true;
        card.error = "";
        const rect = d.id === 0 && cropNotes ? cropRect() : null;
        if (rect) {
            page.crop(rect, shot => {
                if (draft !== d)
                    return;
                if (shot === "") {
                    card.busy = false;
                    card.error = "Could not crop the page; untick Attach crop to save without one.";
                    return;
                }
                addNote(d, text, shot);
            });
            return;
        }
        addNote(d, text, "");
    }

    // design.note.add for the draft `d`, with a crop (`shot`) or none.
    function addNote(d, text, shot) {
        const params = {
            agent: agentId,
            note: page.noteInput(d.anchor, text)
        };
        if (shot !== "")
            params.shot = shot;
        StrataState.call("design.note.add", params, err => {
            if (draft !== d)
                return;
            card.busy = false;
            if (err) {
                card.error = err.message ?? "Could not save the note.";
                return;
            }
            if (d.id !== 0)
                removeNote(d.id);
            closeDraft();
        });
    }

    function removeNote(id) {
        StrataState.call("design.note.remove", {
            agent: agentId,
            id
        }, err => {
            noteStatus = err ? "Could not remove note: " + (err.message ?? "failed") : "";
        });
    }

    // Checks the file again, then loads or reloads it.
    function reload() {
        settle.stop();
        if (file === "" || worktree === "")
            return;
        if (check.running) {
            recheck = true;
            return;
        }
        check.command = [DesignConfig.realpath, "-e", "--", worktree, file];
        check.running = true;
    }

    // `realpath -e` printed the worktree, then the file, each resolved, and
    // left out what does not exist.
    function checked(output) {
        const lines = output.split("\n").filter(line => line !== "");
        const tree = lines[0] ?? "";
        const path = lines[1] ?? "";
        if (lines.length !== 2 || tree === "" || !path.startsWith(tree === "/" ? "/" : tree + "/") || !path.toLowerCase().endsWith(".html")) {
            problem = "Cannot show " + (design?.path ?? "the design") + ": it is not an .html file inside the worktree (any more).";
            console.warn("strata-design:", agentId, "refused", file, "resolved as", JSON.stringify(lines));
            page.clear();
            return;
        }
        problem = "";
        crash = "";
        console.info("strata-design:", agentId, "showing", path, remote ? "(remote loads allowed)" : "");
        page.show(path);
    }

    // A write is often several events (truncate, write, rename), and the
    // agent opening the file again (a new `rev`) follows its write: one
    // reload for the lot.
    Timer {
        id: settle

        interval: 150
        onTriggered: root.reload()
    }

    Process {
        id: check

        stdout: StdioCollector {
            onStreamFinished: {
                root.checked(text);
                if (root.recheck) {
                    root.recheck = false;
                    Qt.callLater(root.reload);
                }
            }
        }
    }

    // Watches the file (and its directory, so a write through a rename is
    // seen too) without reading it.
    FileView {
        path: root.file
        watchChanges: true
        preload: false
        printErrors: false
        onFileChanged: settle.restart()
    }

    DesignPage {
        id: page

        anchors.fill: parent
        backgroundColor: Theme.background
        themeVars: theme.vars
        remote: root.remote
        exploring: root.exploring
        rev: root.rev
        showChanges: root.showChanges
        markColor: Theme.attention
        markInk: Theme.background
        // Each note with its number, and the one being written.
        notes: root.notes.map((n, i) => Object.assign({}, n, {
                id: String(n.id),
                n: i + 1
            })).concat(root.draft && root.draft.id === 0 ? [Object.assign(page.noteInput(root.draft.anchor, ""), {
                    id: "draft",
                    n: 0
                })] : [])

        onPicked: anchor => root.openDraft(anchor, 0, "")
        onDismissed: root.dismissDraft()
        onPinClicked: id => root.openNote(Number(id))
        onAnswered: a => root.setAnswer(a)

        onLoadFailed: error => root.problem = "Cannot load " + (root.design?.path ?? "the design") + ": " + error
        onRendererStopped: how => {
            root.crash = "The page's renderer " + how + ".";
            console.warn("strata-design:", root.agentId, root.crash);
        }
    }

    NoteCard {
        id: card

        // Where its anchor is in the view now, if the page shows it.
        readonly property var at: root.draft ? page.placement[root.draft.id === 0 ? "draft" : String(root.draft.id)] ?? null : null
        readonly property real room: root.height - Theme.spaceM

        visible: root.draft !== null
        anchor: root.draft?.anchor ?? null
        number: root.draft && root.draft.id !== 0 ? root.notes.findIndex(n => n.id === root.draft.id) + 1 : 0
        cropOn: root.cropNotes
        cropAvailable: root.draft !== null && root.cropRect() !== null
        width: Math.min(implicitWidth, root.width - 2 * Theme.spaceM)
        x: Math.max(Theme.spaceM, Math.min((at ? at.x : (root.width - width) / 2), root.width - width - Theme.spaceM))
        // Under the anchor, else over it; at the top when it is not shown.
        y: !at ? Theme.spaceM : at.y + at.height + Theme.spaceS + height <= room ? Math.max(Theme.spaceM, at.y + at.height + Theme.spaceS) : Math.max(Theme.spaceM, at.y - height - Theme.spaceS)

        onSave: text => root.saveDraft(text)
        onCropToggled: on => root.cropNotes = on
        onCancel: root.closeDraft()
        onRemove: {
            root.removeNote(root.draft.id);
            root.closeDraft();
        }
    }

    // Covers a refused file, a failed load or a dead renderer.
    Rectangle {
        anchors.fill: parent
        visible: root.problem !== "" || root.crash !== ""
        color: Theme.background

        Row {
            anchors.centerIn: parent
            width: Math.min(implicitWidth, parent.width - 2 * Theme.spaceL)
            spacing: Theme.spaceM

            Text {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, parent.parent.width - 2 * Theme.spaceL - reloadButton.width - Theme.spaceM)
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.crash !== "" ? root.crash : root.problem
                color: Theme.text2
                font: Theme.body
            }

            DesignButton {
                id: reloadButton

                anchors.verticalCenter: parent.verticalCenter
                label: "Reload"
                onClicked: root.reload()
            }
        }
    }
}
