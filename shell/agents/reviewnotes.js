// Review notes on the lines of a diff (#239): the logic DiffReview.qml uses
// to move its line cursor, pin a note to the lines under it, and place the
// unsent notes (the `reviewNotes` part) on the diff as it is now.
//
// `rows` are the selected file's rows as DiffReview builds them: hunk
// headers ({kind: "hunk"}), lines ({kind: "context" | "added" | "removed",
// old, new, text}), `\ No newline` notes ({kind: "note"}) and info rows.
.pragma library

// A note keeps at most this many characters of a line (strata-core's
// MAX_LINE_CHARS).
var LINE_CHARS = 200;

function isLine(row) {
    return !!row && (row.kind === "context" || row.kind === "added" || row.kind === "removed");
}

// The first line row at or after `from` (dir 1), or at or before it (-1);
// -1 if none.
function lineAt(rows, from, dir) {
    for (let i = from; i >= 0 && i < rows.length; i += dir) {
        if (isLine(rows[i]))
            return i;
    }
    return -1;
}

// Where the cursor goes from `at` one line in `dir`. Stretching a range
// (`extending`) stops at a hunk header: a note's lines are in one hunk.
// Returns `at` when it cannot move.
function step(rows, at, dir, extending) {
    for (let i = at + dir; i >= 0 && i < rows.length; i += dir) {
        const row = rows[i];
        if (extending && row.kind === "hunk")
            return at;
        if (isLine(row))
            return i;
    }
    return at;
}

// A line's text as a note keeps it.
function cut(text) {
    const s = String(text ?? "");
    return s.length <= LINE_CHARS ? s : Array.from(s).slice(0, LINE_CHARS).join("");
}

// review.note.add's `lines` for rows `lo` to `hi`: the line rows among
// them, as {kind, old, new, text}.
function linesOf(rows, lo, hi) {
    const out = [];
    for (let i = lo; i <= hi; i++) {
        const r = rows[i];
        if (!isLine(r))
            continue;
        const line = {
            kind: r.kind,
            text: String(r.text ?? "")
        };
        if (r.old !== undefined && r.old !== null)
            line.old = r.old;
        if (r.new !== undefined && r.new !== null)
            line.new = r.new;
        out.push(line);
    }
    return out;
}

// Where each of `notes` (the file's) is on `rows`: the run of lines whose
// kinds and text are the note's, nearest its first line's number.
// Returns {ends: {row: [note…]}, covered: {row: [id…]}, at: {id: [lo,
// hi]}, unplaced: [note…]}: the notes ending at each row (their cards go
// under it), the notes over each row, each placed note's rows, and the
// notes no longer in the diff.
function place(rows, notes) {
    const lines = [];
    for (let i = 0; i < rows.length; i++) {
        if (isLine(rows[i]))
            lines.push(i);
    }
    const out = {
        ends: {},
        covered: {},
        at: {},
        unplaced: []
    };
    for (const n of notes) {
        const want = n.lines ?? [];
        if (want.length === 0) {
            out.unplaced.push(n);
            continue;
        }
        const first = want[0];
        const side = first.new !== undefined && first.new !== null ? "new" : "old";
        let best = -1;
        let bestDistance = Infinity;
        for (let s = 0; s + want.length <= lines.length; s++) {
            let ok = true;
            for (let k = 0; k < want.length && ok; k++) {
                const r = rows[lines[s + k]];
                ok = r.kind === want[k].kind && (r.text === want[k].text || cut(r.text) === want[k].text);
            }
            if (!ok)
                continue;
            const number = rows[lines[s]][side];
            const distance = number === undefined || number === null ? 1e15 : Math.abs(number - first[side]);
            if (distance < bestDistance) {
                best = s;
                bestDistance = distance;
                if (distance === 0)
                    break;
            }
        }
        if (best < 0) {
            out.unplaced.push(n);
            continue;
        }
        // Lines past those the note kept text for still belong to it.
        const last = Math.min(lines.length - 1, best + want.length - 1 + (n.more ?? 0));
        const lo = lines[best];
        const hi = lines[last];
        out.at[n.id] = [lo, hi];
        (out.ends[hi] = out.ends[hi] ?? []).push(n);
        for (let k = best; k <= last; k++)
            (out.covered[lines[k]] = out.covered[lines[k]] ?? []).push(n.id);
    }
    return out;
}

// The number of the note `id` among `notes` (1-based, as the notes bar and
// the block count them); 0 if not there.
function number(notes, id) {
    for (let i = 0; i < notes.length; i++) {
        if (notes[i].id === id)
            return i + 1;
    }
    return 0;
}
