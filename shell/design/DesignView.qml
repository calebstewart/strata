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
// --strata-* custom properties (`themeVars`, from Theme only; DesignPage
// puts them on :root). The names are in docs/agents.md ("Design mode") and
// the agent's guidance (sidecar/strata_sidecar/design.py).
//
// `exploring` is the header's Annotate | Explore (#129): in Annotate the
// annotator takes the clicks, in Explore they reach the page.
//
// Notes (#129). A click or a drag in Annotate mode opens a NoteCard at the
// anchor; saving it adds the note (`design.note.add`, the anchor's fields
// cut to their bounds). A click on a note's pin opens its card again, to
// edit it (the note is added again with the new text and the old one
// removed: strata-core has no edit) or remove it (`design.note.remove`).
// The annotator draws the notes and finds them again after every load;
// the ones it cannot place are `unplacedNotes`, which the footer lists.
// Only the user's own clicks and keys open, save or remove a note: the
// page can do neither (DesignPage).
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
    readonly property bool remote: design?.remote ?? false

    // Why the design is not shown, or why its renderer stopped ("" when all
    // is well). Either covers the view with a line and Reload.
    property string problem: ""
    property string crash: ""
    // Another check was asked for while one ran.
    property bool recheck: false

    // A CSS font-family list: the family quoted, then a generic fallback.
    function family(name, generic) {
        return '"' + String(name).replace(/[\\"]/g, "") + '", ' + generic;
    }

    // What the page is given of the theme: --strata-* names to CSS values,
    // from Theme alone.
    readonly property var themeVars: ({
            "--strata-background": String(Theme.background),
            "--strata-surface": String(Theme.surface),
            "--strata-surface-high": String(Theme.surfaceHigh),
            "--strata-text": String(Theme.foreground),
            "--strata-text-2": String(Theme.text2),
            "--strata-text-3": String(Theme.text3),
            "--strata-border": String(Theme.muted),
            "--strata-accent": String(Theme.accent),
            "--strata-ok": String(Theme.ok),
            "--strata-warning": String(Theme.warn),
            "--strata-error": String(Theme.error),
            "--strata-font-sans": family(Theme.sans, "system-ui, sans-serif"),
            "--strata-font-mono": family(Theme.mono, "ui-monospace, monospace"),
            "--strata-font-size": Theme.body.pixelSize + "px",
            "--strata-radius-chip": Theme.radiusChip + "px",
            "--strata-radius-row": Theme.radiusRow + "px",
            "--strata-radius-card": Theme.radiusCard + "px",
            "--strata-radius-panel": Theme.radiusPanel + "px"
        })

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
    onRemoteChanged: settle.restart()
    Component.onCompleted: reload()

    // Opens the card on `anchor` (a new note, id 0) or a saved note, unless
    // another card has words in it.
    function openDraft(anchor, id, text) {
        if (draft && card.text.trim() !== "" && !(draft.id !== 0 && draft.id === id)) {
            noteStatus = "Save or cancel the note you are writing first.";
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
        draft = null;
        card.text = "";
        card.error = "";
        card.busy = false;
    }

    // The card for saved note `id` (a pin, or the footer's unplaced list).
    function openNote(id) {
        const note = notes.find(n => n.id === id);
        if (note)
            openDraft(note, note.id, note.note);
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
        StrataState.call("design.note.add", {
            agent: agentId,
            note: page.noteInput(d.anchor, text)
        }, err => {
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
        themeVars: root.themeVars
        remote: root.remote
        exploring: root.exploring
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
        onPinClicked: id => root.openNote(Number(id))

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
        width: Math.min(implicitWidth, root.width - 2 * Theme.spaceM)
        x: Math.max(Theme.spaceM, Math.min((at ? at.x : (root.width - width) / 2), root.width - width - Theme.spaceM))
        // Under the anchor, else over it; at the top when it is not shown.
        y: !at ? Theme.spaceM : at.y + at.height + Theme.spaceS + height <= room ? Math.max(Theme.spaceM, at.y + at.height + Theme.spaceS) : Math.max(Theme.spaceM, at.y - height - Theme.spaceS)

        onSave: text => root.saveDraft(text)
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
