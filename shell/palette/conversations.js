.pragma library
// The palette's conversation search (#253), as pure functions, so
// nix/tests/palette-conversations.nix can check them without Quickshell.
// The hits come from strata-core's `agent.history.search`, best first (or,
// for an empty query, most recently active first): sessions and parked
// ideas, each with its title, an excerpt and where the query's words are
// in it (`marks`, [start, length] in UTF-16 units), and its state (`open`,
// `closed`, `gone`, `parked`). Titles and excerpts are agents' and the
// user's words: shown as plain text, escaped where rich text is drawn.

// How long ago `at` (Unix ms) was, at `now`, as the design list says it.
function age(at, now) {
    const secs = Math.max(0, Math.floor((now - at) / 1000));
    if (secs < 60)
        return "just now";
    if (secs < 3600)
        return Math.floor(secs / 60) + " min";
    if (secs < 86400)
        return Math.floor(secs / 3600) + " h";
    return Math.floor(secs / 86400) + " d";
}

// The scope a search starts in: the focused project's (`focused`, a
// project of the `projects` part, or null), else every project. Home has
// no sessions of its own.
function startScope(focused) {
    return focused && !focused.home && typeof focused.id === "number" ? {
        project: focused.id,
        name: focused.name || String(focused.id)
    } : null;
}

// The scope label: the project's name, or "all".
function scopeLabel(scope, all) {
    return all || !scope ? "all" : scope.name;
}

// What Tab switches to, or "" when there is nothing to switch to.
function tabHint(scope, all) {
    if (!scope)
        return "";
    return all ? "Tab " + scope.name : "Tab all projects";
}

// The search's parameters.
function params(query, scope, all) {
    const p = { query: query, limit: 50 };
    if (scope && !all)
        p.project = scope.project;
    return p;
}

// What `matched` is called in a hint.
function where(matched) {
    return matched === "recent" ? "" : matched;
}

// A row's hint: its project (searching every project), where it matched
// and how long ago it was active.
function hint(hit, all, now) {
    const parts = [];
    if (all && hit.projectName)
        parts.push(hit.projectName);
    const w = where(hit.matched);
    if (w)
        parts.push(w);
    parts.push(age(hit.at, now));
    return parts.join(" · ");
}

// The query's words, lower case, split about as strata-core splits them
// (letters and digits): at white space and ASCII punctuation.
function words(query) {
    return (query || "").toLowerCase().split(/[\s!-\/:-@\[-`{-~]+/).filter(w => w);
}

// Where the query's words start in `title`, as character indexes (what
// the palette's `highlighted` takes): each word's occurrences, whole.
function titlePositions(title, query) {
    const chars = Array.from(title || "");
    const lower = chars.map(c => c.toLowerCase());
    const out = new Set();
    for (const w of words(query)) {
        const wc = Array.from(w);
        for (let i = 0; i + wc.length <= lower.length; i++) {
            let ok = true;
            for (let j = 0; j < wc.length && ok; j++)
                ok = lower[i + j] === wc[j];
            if (ok)
                for (let j = 0; j < wc.length; j++)
                    out.add(i + j);
        }
    }
    return Array.from(out).sort((a, b) => a - b);
}

// The row's eyebrow.
function kindOf(hit) {
    return hit.kind === "idea" ? "idea" : (hit.state || "gone");
}

// The palette entries for `hits`, in their order. Their keys are never
// recorded: the daemon's order stands.
function entries(hits, query, all, now) {
    return (hits || []).map(h => ({
        kind: kindOf(h),
        key: h.kind === "idea" ? "history-idea:" + h.idea : "history:" + h.agent,
        glyph: h.kind === "idea" ? "◆" : undefined,
        label: h.title || "(untitled)",
        hint: hint(h, all, now),
        historyHit: h,
        positions: titlePositions(h.title, query)
    }));
}

// The excerpt as rich text: escaped, the marked words in `accent`.
function excerptHtml(hit, accent) {
    const text = hit && hit.excerpt ? hit.excerpt : "";
    const esc = s => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
    const marks = (hit && hit.marks ? hit.marks : []).filter(m => Array.isArray(m) && m.length === 2 && m[1] > 0).sort((a, b) => a[0] - b[0]);
    let out = "";
    let at = 0;
    for (const [start, len] of marks) {
        if (start < at || start + len > text.length)
            continue;
        out += esc(text.slice(at, start));
        out += "<font color=\"" + accent + "\"><b>" + esc(text.slice(start, start + len)) + "</b></font>";
        at = start + len;
    }
    return out + esc(text.slice(at));
}

// Why a hit cannot be opened, or "" if it can.
function refusal(hit) {
    if (!hit)
        return "";
    if (hit.kind === "session" && hit.state === "gone")
        return "Discarded: nothing to reopen.";
    return "";
}

// The status line under an empty list.
function emptyText(state) {
    if (state.error)
        return "Searching conversations needs strata-core";
    if (state.loading)
        return "";
    if (state.query)
        return state.all || !state.scope ? "No session said that" : "No session in " + state.scope.name + " said that. Tab searches all projects.";
    return "No sessions yet";
}
