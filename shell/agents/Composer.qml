// The agent window's reply box (https://github.com/calebstewart/strata/blob/716b2b4/docs/mockups/phase3/agent-window-refined.png):
// the window's width, growing with its text up to about eight lines, then
// scrolling; a send button inside it at the bottom right, a stop button
// while the agent works; the keys on one quiet line under it, with the
// status or error in that line's right end; and the slash-command popup
// above it.
//
// Markdown is highlighted as it is typed: markers dimmed, bold bold, code
// tinted, a leading /command in its own colour, and a fenced block's code
// (```rust) coloured by its language as a sent one is (`highlighter`, see
// "Fenced code's colours"). The editor itself is plain
// text (what is sent is exactly what was typed); its glyphs are transparent
// and a read-only copy under it shows them coloured. Both are TextEdits with
// the same font, width and wrapping, and the copy only changes colours,
// never the font, so every character sits where the editor's caret and
// selection put it. Bold is drawn as a second copy, offset by a fraction of
// a pixel, with only the bold characters visible: a real bold face is wider
// and would move the text after it. While an input method composes, the
// editor shows its own text and the copy hides, so the preedit is seen as
// typed.
//
// Shift+Tab asks for the next permission mode (`cycleMode`), as in Claude
// Code; the window decides which.
//
// The popup: typing / at the start opens it, filtered by what follows;
// Up/Down choose, Tab or Enter complete, Esc dismisses. The window supplies
// the list (agent.commands), fetched afresh whenever a /command is begun.
//
// File mentions (#250): an @ at the start or after a space opens the same
// popup on the worktree's files (`files`, agent.files, fetched afresh
// whenever an @mention is begun), matched fuzzily by what follows it up to
// the caret: file names that start with it first, then names, then paths
// that contain it, then paths that have its characters in order. Tab or
// Enter puts the path in place of what was typed, as text (`@path `, or
// `@"a path" ` when it has a space).
//
// Session references: the same popup lists this project's other sessions
// (`sessions`, the window's: open ones, then ended ones once something is
// typed) above the files, at most four, matched by title and branch. Tab
// or Enter on one puts `@session:<branch> ` in place of what was typed, as
// text too: strata-core finds such references when the prompt is sent and
// tells the agent which session each is (agents/session_refs.rs). Only the
// `session:` prefix makes a reference; a bare `@name` stays a file mention
// even when a branch has that name. A reference to a session in the list
// is drawn in the accent, one to none has a wavy underline, and the hint
// line names it while the caret is in it.
//
// Design and review notes (#130, #239): while the session's design has
// unsent notes, or lines of its diff do, they show in a bar (NotesBar) that
// the box joins from below. Enter sends them with the text, or alone from
// an empty box (`sendsEmpty`, the window's call); Ctrl+Backspace in an
// empty box clears them all (`clearNotes`).
//
// Queued replies: what was sent while the agent was mid-turn and has not
// reached the conversation yet shows above all that (QueuedPrompts), each
// with × to withdraw it (`cancelQueued`) and Edit (`editQueued`) until the
// agent takes it. Up in an empty box edits the newest; Ctrl+Up goes into
// the list. The edit's draft, and its save and keep, are the window's
// (`queuedEdit`, `queuedDraft`, `saveQueued`, `keepQueued`), and moved in
// the queue (`moveQueued`, #389).
//
// Attachments (#235): what goes with the next prompt shows as chips
// (AttachmentChips) between the queued replies and the box, each with × to
// remove it (`removeAttachment`). Ctrl+V asks the window first
// (`pasteWanted`), which attaches the clipboard's image if it has one and
// otherwise pastes its text (`pasteText`). Dropped files are the window's.
// An image over the cap (#267) offers Scale down and Send as path on its
// chip (`fitAttachment`); Ctrl+Shift+S scales down every one waiting
// (`scaleWanted`).
import QtQuick
import ".."
import "syntax.js" as Syntax

FocusScope {
    id: root

    property alias text: edit.text
    property string placeholder: ""
    // Nothing can be typed (a session handed off, a send in flight).
    property bool readOnly: false
    // The agent is working: the button stops the turn.
    property bool busy: false
    // The reply answers a question (the box is tinted for it).
    property bool asking: false
    // The send action's name in the hints: send, answer, start.
    property string sendLabel: "send"
    // The status or error, in the hint line.
    property string status: ""
    property bool statusIsError: false
    // [{name, description, hint, kind}], and whose they are: "" for this
    // session's own, or the session they were borrowed from.
    property var commands: []
    property string commandsFrom: ""
    // The worktree's files, relative to it (agent.files), and whether there
    // were more than were listed.
    property var files: []
    property bool filesTruncated: false
    // This project's other sessions, for references: [{agent, title,
    // branch, state, review, since, recent}], `state` an agent's state or
    // "ended"; open ones first, most recently active first. An ended one
    // is offered only when `recent`, but any names a reference.
    property var sessions: []
    // The agent's suggested next reply (untrusted plain text, cleaned by
    // strata-core), shown dimmed in the empty box: Tab or Right takes it into
    // the box (it is not sent); typing anything hides it.
    property string suggestion: ""
    // The design's unsent notes, and its file (relative to the worktree).
    property var notes: []
    property string notesPath: ""
    // The session's unsent review notes, and its branch.
    property var reviewNotes: []
    property string reviewBranch: ""
    readonly property bool hasNotes: notes.length > 0 || reviewNotes.length > 0
    // Replies waiting for the agent (QueuedPrompts' `prompts`).
    property var queued: []
    // The queued reply being edited, {uuid, text} (its draft), or null;
    // and whether its save is on its way.
    property var queuedEdit: null
    property bool queuedSaving: false
    // What goes with the next prompt (AttachmentChips' `attachments`).
    property var attachments: []
    // Enter sends from an empty box (there are notes to send).
    property bool sendsEmpty: false
    // More keys for the hint line, after its own: [{key, label}].
    property var moreKeys: []
    // Ctrl+Enter is the window's (`ctrlSubmit`: the project tab's Start;
    // with Shift, `background`: its start in the background) rather than a
    // send.
    property bool ctrlSubmits: false

    signal submit
    signal ctrlSubmit(bool background)
    signal stop
    signal cycle(int delta)
    // Shift+Tab: the next permission mode (Default → Accept edits → Plan).
    signal cycleMode
    // A /command is being typed: time to refresh `commands`.
    signal commandsWanted
    // An @mention is being typed: time to refresh `files`.
    signal filesWanted
    // The suggestion was taken into the box.
    signal suggestionTaken
    // × on a design note (its id), and clear on its group.
    signal removeNote(int id)
    signal clearDesignNotes
    // × on a review note (its id), and clear on its group.
    signal removeReviewNote(int id)
    signal clearReviewNotes
    // Ctrl+Backspace in an empty box: every note, of both kinds.
    signal clearNotes
    // × on a queued reply: its uuid.
    signal cancelQueued(string uuid)
    // Edit on one; Enter in its editor (the new text); Esc there, or Send
    // on a held one; its editor's text changed.
    signal editQueued(string uuid)
    signal saveQueued(string uuid, string text)
    signal keepQueued(string uuid)
    signal queuedDraft(string text)
    // Alt+Up/Down or a drag on one: its new place, oldest 0 (#389).
    signal moveQueued(string uuid, int to)
    // `picking`: a list beside the box (the + new tab's closed sessions)
    // takes Up/Down (`pick`, -1 or 1) and Delete (`pickDelete`) while the
    // box is empty.
    property bool picking: false
    signal pick(int delta)
    signal pickDelete

    // × on an attachment chip: its id.
    signal removeAttachment(string id)
    // Ctrl+V: the window attaches an image, or calls `pasteText`.
    signal pasteWanted
    // An oversized image's choice on its chip: "scaled" or "path".
    signal fitAttachment(string id, string how)
    // Ctrl+Shift+S: scale down every oversized image.
    signal scaleWanted

    // Where the caret is, for `pasteText`.
    function caret() {
        return edit.cursorPosition;
    }

    // Pastes the clipboard's text as Ctrl+V would: at the caret, or at `at`
    // (where it was when Ctrl+V was pressed) if it has moved since.
    function pasteText(at) {
        if (root.readOnly)
            return;
        if (at !== undefined && at >= 0 && at <= edit.length && at !== edit.cursorPosition)
            edit.cursorPosition = at;
        edit.paste();
    }

    function focusInput() {
        root.forceActiveFocus();
    }

    implicitHeight: box.y + box.height + Theme.spaceXs + hints.height + Theme.spaceM

    FontMetrics {
        id: metrics

        font: Theme.body
    }

    // ---- Highlighting ----

    function escapeHtml(s) {
        return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
    }

    // `text` as runs of [text, style]: plain, dim (markers), command, code,
    // codeMark (a code span's backticks), bold, sessionRef and sessionBad,
    // and a fenced block's code as fence (no role) or fence:<role>. The
    // fenced blocks themselves go to `hl.fences`.
    function runs(text) {
        const out = [];
        const push = (s, style) => {
            if (s.length === 0)
                return;
            const last = out[out.length - 1];
            if (last && last[1] === style)
                last[0] += s;
            else
                out.push([s, style]);
        };
        // A code span, then bold (** or __), then emphasis (*): only its
        // markers are dimmed.
        const inline = /(`+)([^`]+?)\1|(\*\*|__)(?=\S)(.+?)\3|\*(?=[^\s*])([^*]+?)\*|@session:([A-Za-z0-9._\/+-]+)/g;
        const scan = (line, base) => {
            inline.lastIndex = 0;
            let at = 0;
            let m;
            while ((m = inline.exec(line)) !== null) {
                if (m[6] !== undefined) {
                    // Only at the start, or after a space or (, as typed
                    // for the popup; a trailing full stop is the
                    // sentence's.
                    const branch = m[6].replace(/\.+$/, "");
                    if (commandLike || branch === "" || (m.index > 0 && !/[\s(]/.test(line[m.index - 1]))) {
                        push(line.slice(at, m.index + 1), base);
                        at = m.index + 1;
                        inline.lastIndex = at;
                        continue;
                    }
                    push(line.slice(at, m.index), base);
                    const ref = "@session:" + branch;
                    push(ref, sessionNamed(branch) ? "sessionRef" : "sessionBad");
                    at = m.index + ref.length;
                    inline.lastIndex = at;
                    continue;
                }
                push(line.slice(at, m.index), base);
                if (m[1] !== undefined) {
                    push(m[1], "codeMark");
                    push(m[2], "code");
                    push(m[1], "codeMark");
                } else if (m[3] !== undefined) {
                    push(m[3], "dim");
                    push(m[4], "bold");
                    push(m[3], "dim");
                } else {
                    push("*", "dim");
                    push(m[5], base);
                    push("*", "dim");
                }
                at = inline.lastIndex;
            }
            push(line.slice(at), base);
        };
        // A slash command's arguments and a shell command are not words to
        // the agent: no reference in them is one (agents/session_refs.rs).
        const commandLike = /^\s*[\/!]/.test(text);
        const lines = text.split("\n");
        // The open fence: its language and its lines so far.
        let fence = null;
        const fences = [];
        // A fenced block's code, coloured by its spans when it has them
        // (`fenceSpans`), else plain code.
        const flush = () => {
            if (fence === null)
                return;
            const code = fence.lines.join("\n");
            const spans = fenceSpans(fences.length, fence.lang, code);
            fences.push({
                lang: fence.lang,
                text: code
            });
            if (fence.lines.length === 0)
                return;
            push("\n", "plain");
            let at = 0;
            for (const [len, role] of spans ?? [[code.length, ""]]) {
                const style = role === "" ? "fence" : "fence:" + role;
                code.slice(at, at + len).split("\n").forEach((piece, k) => {
                    if (k > 0)
                        push("\n", "plain");
                    push(piece, style);
                });
                at += len;
            }
        };
        for (let i = 0; i < lines.length; i++) {
            let line = lines[i];
            if (/^\s*```/.test(line)) {
                // A closing fence ends the block: its code first.
                flush();
                if (i > 0)
                    push("\n", "plain");
                push(line, "dim");
                fence = fence === null ? {
                    lang: /^\s*`+\s*([^\s`]*)/.exec(line)[1],
                    lines: []
                } : null;
                continue;
            }
            if (fence !== null) {
                fence.lines.push(line);
                continue;
            }
            if (i > 0)
                push("\n", "plain");
            let base = "plain";
            let m;
            if (i === 0 && (m = /^\/\S*/.exec(line))) {
                push(m[0], "command");
                line = line.slice(m[0].length);
            } else if ((m = /^#{1,6}\s/.exec(line))) {
                push(m[0], "dim");
                line = line.slice(m[0].length);
                base = "bold";
            } else if ((m = /^\s*(?:[-*+]|\d+[.)]|>)\s/.exec(line))) {
                push(m[0], "dim");
                line = line.slice(m[0].length);
            }
            scan(line, base);
        }
        // A fence left open runs to the end, as it is being typed.
        flush();
        hl.fences = fences;
        return out;
    }

    // ---- Fenced code's colours ----
    //
    // A fenced block's code is coloured by its language with strata-core's
    // highlighter (`highlighter`, the window's code.highlight call), the
    // roles a sent prompt's code block will have, in syntax.js's colours. It
    // is asked a moment after typing stops, one call at a time, so a key
    // never waits for it. Until it answers, a block keeps the colours it had
    // where its code did not change (its common start and end with the code
    // last coloured), and the rest is plain code. Only colours change, never
    // the font or a style (no italic comments here): the editor's glyphs
    // must stay where the copy draws them.

    // (blocks, callback(err, {spans})): asks strata-core; null for none.
    property var highlighter: null
    // Bumped when spans arrive, to colour again.
    property int hlRev: 0
    // Not notifying: the fenced blocks of the text (`runs`), the spans by
    // language and code (null: none to be had), the order they came in (to
    // keep a few), the last spans each block had, and a call in flight.
    readonly property var hl: ({
            fences: [],
            cache: ({}),
            order: [],
            last: [],
            busy: false
        })
    readonly property int hlCacheMax: 16
    // Past the highlighter's own bounds (highlight::MAX_BYTES and
    // markdown::MAX_HIGHLIGHT, in bytes): never asked, plain code.
    readonly property int hlBlockMax: 16 * 1024
    readonly property int hlTotalMax: 32 * 1024

    function hlKey(lang, code) {
        return lang + "\n" + code;
    }

    // Spans covering [from, to) of `spans`' text.
    function sliceSpans(spans, from, to) {
        const out = [];
        let at = 0;
        for (const [len, role] of spans) {
            const a = Math.max(at, from);
            const b = Math.min(at + len, to);
            if (b > a)
                out.push([b - a, role]);
            at += len;
        }
        return out;
    }

    // The spans for block `index`'s `code`: the highlighter's, else the
    // block's last ones where its start and end did not change; null to
    // draw it plain.
    function fenceSpans(index, lang, code) {
        if (lang === "" || code === "")
            return null;
        const key = hlKey(lang, code);
        if (Object.prototype.hasOwnProperty.call(hl.cache, key)) {
            const spans = hl.cache[key];
            if (spans !== null)
                hl.last[index] = {
                    lang: lang,
                    code: code,
                    spans: spans
                };
            return spans;
        }
        const last = hl.last[index];
        if (!last || last.lang !== lang)
            return null;
        const old = last.code;
        let p = 0;
        const most = Math.min(old.length, code.length);
        while (p < most && old[p] === code[p])
            p++;
        let q = 0;
        while (q < most - p && old[old.length - 1 - q] === code[code.length - 1 - q])
            q++;
        const out = sliceSpans(last.spans, 0, p);
        if (code.length - p - q > 0)
            out.push([code.length - p - q, ""]);
        return out.concat(sliceSpans(last.spans, old.length - q, old.length));
    }

    // `spans` are runs [[len, role], ...] covering `code` exactly.
    function fits(spans, code) {
        if (!Array.isArray(spans))
            return false;
        let total = 0;
        for (const span of spans) {
            if (!Array.isArray(span) || span.length !== 2 || !Number.isInteger(span[0]) || span[0] < 0 || typeof span[1] !== "string")
                return false;
            total += span[0];
        }
        return total === code.length;
    }

    // Blocks with a language whose spans are not known yet, within bounds.
    function hlMissing() {
        const out = [];
        let total = 0;
        for (const f of hl.fences) {
            if (f.lang === "" || f.text === "" || f.lang.length > 24)
                continue;
            if (Object.prototype.hasOwnProperty.call(hl.cache, hlKey(f.lang, f.text)))
                continue;
            // UTF-8 can be three bytes a UTF-16 unit.
            const bytes = f.text.length * 3;
            if (bytes > hlBlockMax || total + bytes > hlTotalMax || out.length === 16)
                continue;
            total += bytes;
            out.push({
                lang: f.lang,
                text: f.text
            });
        }
        return out;
    }

    function hlAsk() {
        if (!highlighter || hl.busy)
            return;
        const want = hlMissing();
        if (want.length === 0)
            return;
        hl.busy = true;
        highlighter(want, (err, result) => {
            hl.busy = false;
            // Not connected, or refused: asked again on the next change.
            if (err)
                return;
            const spans = result && Array.isArray(result.spans) ? result.spans : null;
            want.forEach((w, i) => {
                const key = hlKey(w.lang, w.text);
                if (!Object.prototype.hasOwnProperty.call(hl.cache, key))
                    hl.order.push(key);
                // None for it (an unknown language), or spans that do not
                // fit the code: plain, and not asked again for this code.
                hl.cache[key] = spans && fits(spans[i], w.text) ? spans[i] : null;
            });
            // Keep a few, oldest out first, but never the code shown now:
            // asked for again, it would push out another, without end.
            const shown = {};
            for (const f of hl.fences)
                shown[hlKey(f.lang, f.text)] = true;
            for (let k = 0; hl.order.length > hlCacheMax && k < hl.order.length; ) {
                if (shown[hl.order[k]])
                    k++;
                else
                    delete hl.cache[hl.order.splice(k, 1)[0]];
            }
            hlRev++;
            // Typed on meanwhile.
            if (hlMissing().length > 0)
                hlTimer.restart();
        });
    }

    Timer {
        id: hlTimer

        interval: 120
        onTriggered: root.hlAsk()
    }

    onHighlightedChanged: {
        if (highlighter && hlMissing().length > 0)
            hlTimer.restart();
    }

    readonly property var roleColours: Syntax.colours(Theme)

    readonly property var colours: ({
            plain: String(Theme.foreground),
            bold: String(Theme.foreground),
            dim: String(Theme.text3),
            command: String(Theme.attention),
            code: String(Theme.notify),
            codeMark: String(Theme.text3),
            // Fenced code without a role, as a sent code block draws it.
            fence: String(Theme.text2),
            sessionRef: String(Theme.accent),
            sessionBad: String(Theme.foreground)
        })

    // The session in `sessions` on `branch`, or null.
    function sessionNamed(branch) {
        return sessions.find(s => s.branch === branch) ?? null;
    }

    // The runs as rich text: coloured (`bold` false), or with only the bold
    // characters visible. Spaces and line breaks are kept as typed, so the
    // text wraps where the editor's does.
    function html(list, bold) {
        let out = "<span style=\"white-space:pre-wrap\">";
        for (const [s, style] of list) {
            const fenced = style.startsWith("fence");
            const code = fenced || style === "code" || style === "codeMark" || style === "sessionRef";
            const role = style.startsWith("fence:") ? roleColours[style.slice(6)] : null;
            const colour = bold ? (style === "bold" ? colours.bold : "transparent") : role ? String(role) : colours[style] ?? colours.fence;
            const background = !bold && code ? ";background-color:" + String(Theme.surfaceHigh) : "";
            // Underlined in place: it takes no room, so nothing moves.
            const wavy = !bold && style === "sessionBad" ? ";text-decoration:underline;text-underline-style:wave;text-decoration-color:" + String(Theme.warn) : "";
            out += "<span style=\"color:" + colour + background + wavy + "\">" + escapeHtml(s).replace(/\n/g, "<br>") + "</span>";
        }
        return out + "</span>";
    }

    // The editor's and the copies' font: body, without kerning, ligatures
    // or contextual alternates, which shape a character by its neighbours.
    // The copies colour runs of text separately, and shaping stops at each
    // run's end, so with them a marker beside a word would sit a pixel or
    // two away from where the editor put it.
    readonly property font editFont: Theme.withFont(Theme.body, {
        kerning: false,
        features: {
            kern: 0,
            liga: 0,
            clig: 0,
            calt: 0
        }
    })

    readonly property var highlighted: hlRev >= 0 ? runs(edit.text) : []
    readonly property bool hasBold: highlighted.some(r => r[1] === "bold")
    // The copy is shown unless an input method is composing.
    readonly property bool shaded: !edit.inputMethodComposing

    // ---- Suggestion ----

    // Shown whenever the box is empty: typing hides it, erasing what was
    // typed brings it back. Whoever sets `suggestion` clears it once it is
    // spent (the window does on send).
    readonly property bool suggesting: suggestion !== "" && edit.text === "" && !readOnly && !edit.inputMethodComposing

    function takeSuggestion() {
        if (!suggesting)
            return false;
        edit.text = suggestion;
        edit.cursorPosition = edit.length;
        suggestionTaken();
        return true;
    }

    // ---- Slash commands ----

    // The leading /token while the caret is in it, without the slash; null
    // otherwise.
    readonly property var typedCommand: {
        const m = /^\/(\S*)/.exec(edit.text);
        if (!m || edit.cursorPosition > m[0].length || edit.readOnly)
            return null;
        return m[1];
    }
    // The @mention the caret is in or just after, outside a /token: where
    // it starts (its @) and ends, and what was typed of it before the caret;
    // null otherwise.
    readonly property var typedMention: {
        if (typedCommand !== null || edit.readOnly)
            return null;
        const at = edit.cursorPosition;
        // An opening quote, as a quoted path starts, is not part of it.
        const m = /(^|\s)@"?([^\s@"]*)$/.exec(edit.text.slice(0, at));
        if (!m)
            return null;
        const after = /^\S*/.exec(edit.text.slice(at))[0];
        return {
            start: m.index + m[1].length,
            end: at + after.length,
            query: m[2]
        };
    }
    readonly property bool fileMode: typedMention !== null
    // The branch of the `@session:` reference the caret is in or just
    // after, when no session in `sessions` has it; "" otherwise (and while
    // the popup is open).
    readonly property string unresolvedRef: {
        if (popupOpen || edit.readOnly || /^\s*[\/!]/.test(edit.text))
            return "";
        const at = edit.cursorPosition;
        const m = /(^|[\s(])@session:([A-Za-z0-9._\/+-]*)$/.exec(edit.text.slice(0, at));
        if (!m)
            return "";
        const after = /^[A-Za-z0-9._\/+-]*/.exec(edit.text.slice(at))[0];
        const branch = (m[2] + after).replace(/\.+$/, "");
        return branch !== "" && !sessionNamed(branch) ? branch : "";
    }
    // What Esc dismisses the popup for: the token and what was typed of it.
    readonly property string popupKey: fileMode ? "@" + typedMention.start + ":" + typedMention.query : typedCommand !== null ? "/" + typedCommand : ""
    // Esc closed the popup for this token; typing past it opens it again.
    property string dismissedAt: ""
    // Open while a /token is typed and something matches it, or, on a bare
    // /, to say there is no list yet; or while an @mention is typed and a
    // file matches it.
    readonly property bool popupOpen: popupKey !== "" && dismissedAt !== popupKey && edit.activeFocus && (matches.length > 0 || typedCommand === "")
    // The most files offered at once.
    readonly property int maxFileMatches: 50

    // Files matching `query`, best first: file names that start with it,
    // file names that contain it, paths that contain it, then paths with
    // its characters in order; shorter paths first within each.
    function fileMatches(query) {
        const q = query.toLowerCase();
        if (q === "")
            return files.slice(0, maxFileMatches);
        const ranked = [];
        for (const path of files) {
            const p = path.toLowerCase();
            const name = p.slice(p.lastIndexOf("/") + 1);
            let rank = -1;
            if (name.startsWith(q))
                rank = 0;
            else if (name.indexOf(q) >= 0)
                rank = 1;
            else if (p.indexOf(q) >= 0)
                rank = 2;
            else {
                let i = 0;
                for (let j = 0; j < p.length && i < q.length; j++) {
                    if (p[j] === q[i])
                        i++;
                }
                if (i === q.length)
                    rank = 3;
            }
            if (rank >= 0)
                ranked.push([rank, path]);
        }
        ranked.sort((a, b) => a[0] - b[0] || a[1].length - b[1].length || (a[1] < b[1] ? -1 : a[1] > b[1] ? 1 : 0));
        return ranked.slice(0, maxFileMatches).map(r => r[1]);
    }

    // The most sessions offered at once, above the files.
    readonly property int maxSessionMatches: 4

    // Sessions matching `query`, best first, open ones before ended ones:
    // a branch or a word of the title that starts with it, then a title or
    // branch that contains it; with `all` (`@session:` typed out), then a
    // branch with its characters in order too. They are listed before the
    // files, so a looser match would push out the file asked for. Ended
    // ones only once something is typed, or with `all`.
    function sessionMatches(query, all) {
        const q = query.toLowerCase();
        const ranked = [];
        for (let i = 0; i < sessions.length; i++) {
            const s = sessions[i];
            const ended = s.state === "ended";
            if (ended && s.recent !== true)
                continue;
            // Only a branch a reference can name whole.
            if (!/^[A-Za-z0-9._\/+-]*[A-Za-z0-9_\/+-]$/.test(String(s.branch ?? "")))
                continue;
            if (q === "") {
                if (!ended || all)
                    ranked.push([ended ? 1 : 0, 0, i, s]);
                continue;
            }
            const branch = String(s.branch ?? "").toLowerCase();
            const title = String(s.title ?? "").toLowerCase();
            let rank = -1;
            if (branch.startsWith(q) || title.split(/[^a-z0-9]+/).some(w => w.startsWith(q)))
                rank = 0;
            else if (branch.indexOf(q) >= 0 || title.indexOf(q) >= 0)
                rank = 1;
            else if (all) {
                let k = 0;
                for (let j = 0; j < branch.length && k < q.length; j++) {
                    if (branch[j] === q[k])
                        k++;
                }
                if (k === q.length)
                    rank = 2;
            }
            if (rank >= 0)
                ranked.push([ended ? 1 : 0, rank, i, s]);
        }
        ranked.sort((a, b) => a[0] - b[0] || a[1] - b[1] || a[2] - b[2]);
        return ranked.slice(0, maxSessionMatches).map(r => r[3]);
    }
    // How many of `matches` are sessions (they come first).
    readonly property int sessionCount: fileMode ? matches.filter(m => typeof m !== "string").length : 0

    // Matching commands: names that start with what was typed, then names
    // that contain it. For an @mention, matching sessions, then matching
    // files (their paths).
    readonly property var matches: {
        if (fileMode) {
            // `@session:` typed out asks for sessions alone.
            const q = typedMention.query;
            if (q.startsWith("session:"))
                return sessionMatches(q.slice("session:".length), true);
            return sessionMatches(q).concat(fileMatches(q));
        }
        if (typedCommand === null)
            return [];
        const q = typedCommand.toLowerCase();
        const starts = [];
        const contains = [];
        for (const c of commands) {
            const name = c.name.toLowerCase();
            if (name.startsWith(q))
                starts.push(c);
            else if (q !== "" && name.indexOf(q) >= 0)
                contains.push(c);
        }
        return starts.concat(contains);
    }
    property int chosen: 0

    // A /token was started: the list is fetched afresh.
    property bool wanted: false
    onTypedCommandChanged: {
        if (typedCommand === null) {
            dismissedAt = "";
            wanted = false;
        } else if (!wanted) {
            wanted = true;
            commandsWanted();
        }
    }
    // An @mention was started: the files are listed afresh.
    property bool filesAsked: false
    onFileModeChanged: {
        if (!fileMode) {
            filesAsked = false;
        } else if (!filesAsked) {
            filesAsked = true;
            filesWanted();
        }
    }
    onPopupKeyChanged: {
        if (popupKey === "")
            dismissedAt = "";
    }
    onPopupOpenChanged: chosen = 0
    onMatchesChanged: chosen = Math.min(chosen, Math.max(0, matches.length - 1))

    function complete() {
        const c = matches[chosen];
        if (!c)
            return;
        if (fileMode) {
            // One edit (Ctrl+Z takes it back whole), and a space after it;
            // a path with a space in it is quoted, as Claude Code writes
            // it, so it reads as one path.
            const mention = typedMention;
            const spaced = edit.text.slice(mention.end).startsWith(" ");
            const path = typeof c !== "string" ? "session:" + c.branch : /\s/.test(c) ? "\"" + c + "\"" : c;
            const head = "@" + path + (spaced ? "" : " ");
            edit.remove(mention.start, mention.end);
            edit.insert(mention.start, head);
            edit.cursorPosition = mention.start + head.length + (spaced ? 1 : 0);
            return;
        }
        const m = /^\/\S*/.exec(edit.text);
        const rest = edit.text.slice(m[0].length);
        const head = "/" + c.name + (rest.startsWith(" ") ? "" : " ");
        edit.text = head + rest;
        edit.cursorPosition = head.length + (rest.startsWith(" ") ? 1 : 0);
    }

    // A session's state as its row says it, and how long it has been so.
    function sessionStateLine(s) {
        const word = ({
                running: "working",
                needs_permission: "needs you",
                waiting_input: "needs you",
                done: s.review ? "done · review" : "done",
                failed: "failed",
                idle: "idle",
                ended: "ended"
            })[s.state] ?? "";
        if (typeof s.since !== "number" || s.since <= 0)
            return word;
        const m = Math.floor(Math.max(0, Date.now() - s.since) / 60000);
        const age = m < 1 ? "now" : m < 60 ? m + " m" : m < 60 * 24 ? Math.floor(m / 60) + " h" : Math.floor(m / (60 * 24)) + " d";
        return word === "" ? age : word + " · " + age;
    }

    // A session's dot, as its tab colours it.
    function stateColour(state) {
        return ({
                running: Theme.accent,
                needs_permission: Theme.attention,
                waiting_input: Theme.attention,
                done: Theme.ok,
                failed: Theme.error
            })[state] ?? Theme.text3;
    }

    function kindLabel(kind) {
        return ({
                builtin: "built-in",
                skill: "skill",
                plugin: "plugin"
            })[kind] ?? "";
    }

    // ---- The box ----

    Rectangle {
        anchors.top: parent.top
        width: parent.width
        height: Theme.hairline
        color: Theme.surfaceHigh
    }

    QueuedPrompts {
        id: queuedPrompts

        visible: root.queued.length > 0
        x: box.x
        y: Theme.spaceM
        width: box.width
        height: visible ? implicitHeight : 0
        prompts: root.queued
        draftOf: root.queuedEdit
        saving: root.queuedSaving
        onCancel: uuid => root.cancelQueued(uuid)
        onEdit: uuid => root.editQueued(uuid)
        onSave: (uuid, text) => root.saveQueued(uuid, text)
        onKeep: uuid => root.keepQueued(uuid)
        onDraft: text => root.queuedDraft(text)
        onMoveTo: (uuid, to) => root.moveQueued(uuid, to)
        onLeave: edit.forceActiveFocus()
    }

    AttachmentChips {
        id: attachmentChips

        visible: root.attachments.length > 0
        x: box.x
        y: queuedPrompts.visible ? queuedPrompts.y + queuedPrompts.height + Theme.spaceS : Theme.spaceM
        width: box.width
        attachments: root.attachments
        editable: true
        // Nothing comes off while a send is on its way.
        locked: root.readOnly
        onRemove: id => root.removeAttachment(id)
        onFit: (id, how) => root.fitAttachment(id, how)
    }

    // Where the notes bar, or else the box, starts.
    readonly property real belowAbove: attachmentChips.visible ? attachmentChips.y + attachmentChips.height + Theme.spaceS : queuedPrompts.visible ? queuedPrompts.y + queuedPrompts.height + Theme.spaceS : Theme.spaceM

    // The design's notes, which the box joins: its top border is drawn
    // over the bar's bottom one.
    NotesBar {
        id: notesBar

        visible: root.hasNotes
        x: box.x
        y: root.belowAbove
        width: box.width
        height: visible ? implicitHeight : 0
        notes: root.notes
        path: root.notesPath
        reviewNotes: root.reviewNotes
        branch: root.reviewBranch
        clearKey: edit.text === "" && !root.readOnly
        onRemove: id => root.removeNote(id)
        onClear: root.clearDesignNotes()
        onRemoveReview: id => root.removeReviewNote(id)
        onClearReview: root.clearReviewNotes()
    }

    // The bar the box joins, if any.
    readonly property Item joined: notesBar.visible ? notesBar : null

    Rectangle {
        id: box

        x: Theme.spaceL + Theme.spaceXs
        y: root.joined ? root.joined.y + root.joined.height - Theme.hairline : root.belowAbove
        width: parent.width - 2 * x
        height: Math.max(button.height + 2 * Theme.spaceS, Math.min(edit.contentHeight, metrics.lineSpacing * 8) + 2 * Theme.spaceM)
        radius: Theme.radiusRow
        topLeftRadius: root.joined ? 0 : radius
        topRightRadius: root.joined ? 0 : radius
        color: "transparent"
        border.width: Theme.hairline
        border.color: edit.activeFocus ? (root.asking ? Theme.attention : Theme.accent) : Theme.surfaceHigh

        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.IBeamCursor
            onClicked: root.focusInput()
        }

        Flickable {
            id: scroll

            anchors.left: parent.left
            anchors.leftMargin: Theme.spaceM
            anchors.right: button.left
            anchors.rightMargin: Theme.spaceS
            anchors.top: parent.top
            anchors.topMargin: Theme.spaceM
            anchors.bottom: parent.bottom
            anchors.bottomMargin: Theme.spaceM
            contentHeight: edit.contentHeight
            boundsBehavior: Flickable.StopAtBounds
            clip: true

            // The coloured copy, then the bold characters again, a fraction
            // of a pixel to the right.
            TextEdit {
                visible: root.shaded
                width: edit.width
                readOnly: true
                activeFocusOnPress: false
                selectByMouse: false
                wrapMode: edit.wrapMode
                textFormat: TextEdit.RichText
                font: edit.font
                text: root.html(root.highlighted, false)
            }

            TextEdit {
                visible: root.shaded && root.hasBold
                x: Theme.hairline * 0.6
                width: edit.width
                readOnly: true
                activeFocusOnPress: false
                selectByMouse: false
                wrapMode: edit.wrapMode
                textFormat: TextEdit.RichText
                font: edit.font
                text: root.hasBold ? root.html(root.highlighted, true) : ""
            }

            TextEdit {
                id: edit

                width: scroll.width
                // Has the keyboard whenever the window does.
                focus: true
                readOnly: root.readOnly
                wrapMode: TextEdit.Wrap
                textFormat: TextEdit.PlainText
                color: root.shaded ? "transparent" : Theme.foreground
                selectionColor: Theme.accent
                selectedTextColor: Theme.background
                selectByMouse: true
                font: root.editFont

                // The text is transparent, and the default caret takes its
                // colour.
                cursorDelegate: Rectangle {
                    id: caret

                    width: Theme.hairline * 2
                    color: Theme.foreground
                    visible: edit.activeFocus && !edit.readOnly

                    SequentialAnimation on opacity {
                        id: blink

                        running: caret.visible
                        loops: Animation.Infinite
                        PropertyAction {
                            value: 1
                        }
                        PauseAnimation {
                            duration: Theme.motionPulse
                        }
                        PropertyAction {
                            value: 0
                        }
                        PauseAnimation {
                            duration: Theme.motionPulse
                        }
                    }

                    Connections {
                        target: edit

                        function onCursorPositionChanged() {
                            if (caret.visible)
                                blink.restart();
                        }
                    }
                }

                onCursorRectangleChanged: {
                    if (cursorRectangle.y < scroll.contentY)
                        scroll.contentY = cursorRectangle.y;
                    else if (cursorRectangle.y + cursorRectangle.height > scroll.contentY + scroll.height)
                        scroll.contentY = cursorRectangle.y + cursorRectangle.height - scroll.height;
                }

                Keys.onPressed: event => {
                    const ctrl = event.modifiers & Qt.ControlModifier;
                    const shift = event.modifiers & Qt.ShiftModifier;
                    const enter = event.key === Qt.Key_Return || event.key === Qt.Key_Enter;
                    const plain = !(event.modifiers & (Qt.ControlModifier | Qt.ShiftModifier | Qt.AltModifier | Qt.MetaModifier));
                    if (plain && (event.key === Qt.Key_Tab || event.key === Qt.Key_Right) && root.takeSuggestion()) {
                        // Taken into the box, not sent.
                    } else if (root.popupOpen && !ctrl && root.matches.length > 0 && (event.key === Qt.Key_Up || event.key === Qt.Key_Down)) {
                        const n = root.matches.length;
                        root.chosen = (root.chosen + (event.key === Qt.Key_Up ? n - 1 : 1)) % n;
                    } else if (root.popupOpen && !ctrl && root.matches.length > 0 && (event.key === Qt.Key_Tab || (enter && !shift))) {
                        root.complete();
                    } else if (root.popupOpen && event.key === Qt.Key_Escape) {
                        root.dismissedAt = root.popupKey;
                    } else if (plain && event.key === Qt.Key_Up && edit.text === "" && !root.picking && root.queued.length > 0) {
                        // As in Claude Code: the newest queued reply.
                        root.editQueued(root.queued[root.queued.length - 1].uuid);
                    } else if (ctrl && !shift && event.key === Qt.Key_Up && root.queued.length > 0) {
                        queuedPrompts.focusNewest();
                    } else if (root.picking && edit.text === "" && !ctrl && (event.key === Qt.Key_Up || event.key === Qt.Key_Down)) {
                        root.pick(event.key === Qt.Key_Up ? -1 : 1);
                    } else if (root.picking && edit.text === "" && event.key === Qt.Key_Delete) {
                        root.pickDelete();
                    } else if (enter && ctrl && root.ctrlSubmits) {
                        root.ctrlSubmit(!!shift);
                    } else if (enter && !shift) {
                        root.submit();
                    } else if (ctrl && !shift && event.key === Qt.Key_V && !root.readOnly) {
                        root.pasteWanted();
                    } else if (ctrl && shift && event.key === Qt.Key_S && !root.readOnly) {
                        root.scaleWanted();
                    } else if (ctrl && event.key === Qt.Key_Backspace && edit.text === "" && root.hasNotes) {
                        root.clearNotes();
                    } else if (ctrl && event.key === Qt.Key_U && !edit.readOnly) {
                        // Clears the whole draft, as Ctrl+U clears a
                        // terminal's line; an edit, so Ctrl+Z brings it back.
                        edit.remove(0, edit.length);
                    } else if (event.key === Qt.Key_Escape) {
                        root.stop();
                    } else if (!ctrl && shift && event.key === Qt.Key_Backtab) {
                        root.cycleMode();
                    } else if (ctrl && event.key === Qt.Key_Tab) {
                        root.cycle(1);
                    } else if (ctrl && event.key === Qt.Key_Backtab) {
                        root.cycle(-1);
                    } else {
                        return;
                    }
                    event.accepted = true;
                }

                // The suggestion, after the caret.
                Text {
                    visible: root.suggesting
                    x: Theme.hairline * 3
                    width: parent.width - x
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: root.suggestion
                    color: Theme.text2
                    font: Theme.body
                }

                Text {
                    visible: !edit.text && !edit.inputMethodComposing && !root.suggesting
                    width: parent.width
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: root.placeholder
                    color: Theme.text3
                    font: Theme.body
                }
            }
        }

        // Send, or stop while the agent works.
        Rectangle {
            id: button

            readonly property bool stopping: root.busy && !root.readOnly
            readonly property bool active: stopping || (!root.readOnly && (edit.text.trim() !== "" || root.sendsEmpty))

            anchors.right: parent.right
            anchors.rightMargin: Theme.spaceS
            anchors.bottom: parent.bottom
            anchors.bottomMargin: Theme.spaceS
            width: Theme.spaceXl + Theme.spaceXs
            height: width
            radius: Theme.radiusRow
            color: stopping ? Theme.surfaceHigh : active ? (root.asking ? Theme.attention : Theme.accent) : Theme.surfaceHigh
            opacity: active ? 1 : 0.6

            // An up arrow: send.
            Text {
                visible: !button.stopping
                anchors.centerIn: parent
                textFormat: Text.PlainText
                text: "↑"
                color: button.active ? Theme.background : Theme.text3
                font: Theme.withFont(Theme.body, {
                    weight: Font.Bold
                })
            }

            // A square: stop.
            Rectangle {
                visible: button.stopping
                anchors.centerIn: parent
                width: Theme.spaceS + Theme.spaceXs / 2
                height: width
                radius: Theme.hairline * 2
                color: Theme.foreground
            }

            MouseArea {
                anchors.fill: parent
                enabled: button.active
                cursorShape: Qt.PointingHandCursor
                onClicked: {
                    if (button.stopping)
                        root.stop();
                    else
                        root.submit();
                    root.focusInput();
                }
            }
        }
    }

    // ---- The hint line ----

    Item {
        id: hints

        anchors.top: box.bottom
        anchors.topMargin: Theme.spaceXs
        x: box.x + Theme.spaceXs
        width: box.width - 2 * Theme.spaceXs
        height: statusText.implicitHeight

        readonly property var keys: {
            if (root.readOnly && !root.busy)
                return [];
            const out = [
                {
                    key: "Enter",
                    label: root.sendLabel
                },
                {
                    key: "Shift+Enter",
                    label: "new line"
                },
                {
                    key: "/",
                    label: "commands"
                },
                {
                    key: "@",
                    label: root.sessions.length > 0 ? "files, sessions" : "files"
                },
                {
                    key: "Shift+Tab",
                    label: "mode"
                }
            ];
            if (root.suggesting)
                out.unshift({
                    key: "Tab",
                    label: "take suggestion"
                });
            if (root.busy)
                out.push({
                    key: "Esc",
                    label: "stop turn"
                });
            if (root.queued.length > 0 && !root.queuedEdit && edit.text === "" && !root.picking)
                out.unshift({
                    key: "↑",
                    label: "edit queued"
                });
            return out.concat(root.moreKeys);
        }

        Row {
            id: keyRow

            spacing: Theme.spaceL
            visible: width + Theme.spaceL + statusText.implicitWidth <= hints.width || (root.status === "" && root.unresolvedRef === "")

            Repeater {
                model: hints.keys

                Row {
                    required property var modelData

                    spacing: Theme.spaceXs

                    Text {
                        textFormat: Text.PlainText
                        text: parent.modelData.key
                        color: Theme.text2
                        font: Theme.hint
                    }

                    Text {
                        textFormat: Text.PlainText
                        text: parent.modelData.label
                        color: Theme.text3
                        font: Theme.hint
                    }
                }
            }
        }

        Text {
            id: statusText

            anchors.right: parent.right
            width: Math.min(implicitWidth, parent.width - (keyRow.visible ? keyRow.width + Theme.spaceL : 0))
            elide: Text.ElideRight
            horizontalAlignment: Text.AlignRight
            textFormat: Text.PlainText
            text: root.status !== "" ? root.status : root.unresolvedRef !== "" ? "no session on “" + root.unresolvedRef + "” in this project" : "markdown"
            color: root.status !== "" ? (root.statusIsError ? Theme.error : Theme.text3) : root.unresolvedRef !== "" ? Theme.warn : Theme.text3
            font: Theme.hint
        }
    }

    // ---- The slash-command (and file) popup ----

    Rectangle {
        id: popup

        readonly property int shown: Math.min(root.matches.length, 6)
        // Sessions and files both listed: each group under its name.
        readonly property bool grouped: root.sessionCount > 0
        readonly property int groups: !grouped ? 0 : root.sessionCount < root.matches.length ? 2 : 1
        readonly property real groupHeight: groupMetrics.height + Theme.spaceXs

        visible: root.popupOpen
        z: 2
        anchors.bottom: root.joined ? root.joined.top : queuedPrompts.visible ? queuedPrompts.top : box.top
        anchors.bottomMargin: Theme.spaceS
        x: box.x
        width: box.width
        height: list.height + footer.height + 3 * Theme.spaceXs
        radius: Theme.radiusCard
        color: Theme.surface
        border.width: Theme.hairline
        border.color: Theme.surfaceHigh

        TextMetrics {
            id: groupMetrics

            font: Theme.eyebrow
            text: "Sessions"
        }

        ListView {
            id: list

            x: Theme.spaceXs
            y: Theme.spaceXs
            width: parent.width - 2 * x
            height: root.matches.length > 0 ? popup.shown * Theme.rowHeight + popup.groups * popup.groupHeight : empty.implicitHeight + 2 * Theme.spaceS
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: root.matches
            currentIndex: root.chosen
            onCurrentIndexChanged: positionViewAtIndex(currentIndex, ListView.Contain)

            delegate: Item {
                id: row

                required property var modelData
                required property int index
                // A session (an object) or a file (its path).
                readonly property bool session: typeof modelData !== "string"
                readonly property bool ended: session && modelData.state === "ended"
                // The first row of its group, under the group's name.
                readonly property bool heads: popup.grouped && (index === 0 || index === root.sessionCount)

                width: list.width
                height: Theme.rowHeight + (heads ? popup.groupHeight : 0)

                Text {
                    visible: row.heads
                    x: Theme.spaceM
                    y: Theme.spaceXs
                    textFormat: Text.PlainText
                    text: row.session ? "Sessions" : "Files"
                    color: Theme.text3
                    font: Theme.eyebrow
                }

                Rectangle {
                    id: rowBox

                    anchors.bottom: parent.bottom
                    width: parent.width
                    height: Theme.rowHeight
                    radius: Theme.radiusRow
                    color: row.index === root.chosen ? Theme.surfaceHigh : rowArea.containsMouse ? Qt.alpha(Theme.surfaceHigh, 0.5) : "transparent"

                    // A session's state, in its tab's colours; hollow once
                    // it ended.
                    Rectangle {
                        id: rowDot

                        visible: row.session
                        anchors.verticalCenter: parent.verticalCenter
                        x: Theme.spaceM
                        width: Theme.spaceS
                        height: width
                        radius: width / 2
                        color: row.ended ? "transparent" : row.session ? root.stateColour(row.modelData.state) : "transparent"
                        border.width: row.ended ? Theme.hairline : 0
                        border.color: Theme.text3
                    }

                    Text {
                        id: rowName

                        anchors.verticalCenter: parent.verticalCenter
                        x: row.session ? rowDot.x + rowDot.width + Theme.spaceS : Theme.spaceM
                        // A file's path takes the row, cut at its start; a
                        // session's title leaves room for its branch.
                        width: row.session ? Math.min(implicitWidth, (parent.width - x) * 0.5) : root.fileMode ? parent.width - 2 * x : Math.min(implicitWidth, parent.width * 0.3)
                        elide: root.fileMode && !row.session ? Text.ElideLeft : Text.ElideRight
                        textFormat: Text.PlainText
                        text: row.session ? row.modelData.title : root.fileMode ? row.modelData : "/" + row.modelData.name + (row.modelData.hint ? " " + row.modelData.hint : "")
                        color: row.ended ? Theme.text3 : root.fileMode ? Theme.foreground : Theme.attention
                        font: row.session ? Theme.body : Theme.withFont(Theme.body, {
                            family: Theme.mono
                        })
                    }

                    Text {
                        visible: !root.fileMode || row.session
                        anchors.verticalCenter: parent.verticalCenter
                        anchors.left: parent.left
                        anchors.leftMargin: row.session ? rowName.x + rowName.width + Theme.spaceM : Math.max(parent.width * 0.2, rowName.x + rowName.width + Theme.spaceL)
                        anchors.right: rowKind.left
                        anchors.rightMargin: Theme.spaceL
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: row.session ? row.modelData.branch : root.fileMode ? "" : row.modelData.description
                        color: row.session ? Theme.text3 : Theme.text2
                        font: row.session ? Theme.withFont(Theme.body, {
                            family: Theme.mono
                        }) : Theme.body
                    }

                    Text {
                        id: rowKind

                        anchors.verticalCenter: parent.verticalCenter
                        anchors.right: parent.right
                        anchors.rightMargin: Theme.spaceM
                        textFormat: Text.PlainText
                        text: row.session ? root.sessionStateLine(row.modelData) : root.fileMode ? "" : root.kindLabel(row.modelData.kind)
                        color: Theme.text3
                        font: Theme.hint
                    }

                    MouseArea {
                        id: rowArea

                        anchors.fill: parent
                        hoverEnabled: true
                        onClicked: {
                            root.chosen = row.index;
                            root.complete();
                            root.focusInput();
                        }
                    }
                }
            }

            Text {
                id: empty

                visible: root.matches.length === 0
                anchors.verticalCenter: parent.verticalCenter
                x: Theme.spaceM
                width: parent.width - 2 * x
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: "No commands yet: a session lists them once it has started."
                color: Theme.text3
                font: Theme.body
            }
        }

        Rectangle {
            anchors.bottom: footer.top
            x: list.x
            width: list.width
            height: Theme.hairline
            color: Theme.surfaceHigh
        }

        Text {
            id: footer

            anchors.bottom: parent.bottom
            anchors.bottomMargin: Theme.spaceXs
            x: list.x + Theme.spaceM
            width: list.width - 2 * Theme.spaceM
            topPadding: Theme.spaceS
            bottomPadding: Theme.spaceXs
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: root.fileMode ? "↑↓ choose · " + (root.sessionCount > 0 ? "Tab insert" : "Tab insert path") + " · Esc dismiss · " + (root.sessionCount > 0 ? "this project's sessions, " : "") + (root.filesTruncated ? "from the first " + root.files.length + " files in the worktree" : "from the worktree's " + root.files.length + " files") : root.commands.length === 0 ? "Esc dismiss" : "↑↓ choose · Tab complete · Esc dismiss · " + (root.commandsFrom === "" ? "from this session's command list" : "from " + root.commandsFrom + "'s command list")
            color: Theme.text3
            font: Theme.hint
        }
    }
}
