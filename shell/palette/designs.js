.pragma library
// The palette's design list (tracked designs), as pure functions, so
// nix/tests/palette-designs.nix can check them without Quickshell. The
// designs come from strata-core's `agent.design.list`, newest opened
// first: each is a record owned by a hosted session, with its title (from
// the page, so untrusted: it is shown as plain text), its session's title
// and project, and whether its file is gone from the worktree.

// How long ago `at` (Unix ms) was, at `now`: "just now", "8 min", "2 h",
// "3 d" (as the clipboard history says it).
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

// The project with id `id` in `projects` (the `projects` part), or null.
function projectOf(projects, id) {
    return typeof id === "number" ? (projects ?? []).find(p => p.id === id) ?? null : null;
}

// A row's hint: whether its file is gone or it is shown, its session and
// project, and when it was last opened.
function hint(d, project, now) {
    const parts = [];
    if (d.missing)
        parts.push("file gone");
    else if (d.shown)
        parts.push("shown");
    parts.push(d.session || d.agent);
    if (project && project.name)
        parts.push(project.name);
    parts.push(age(d.lastOpenedAt, now));
    return parts.join(" · ");
}

// The palette entries for `designs`, in their order (newest opened
// first). Searched by title, session, project and path. Their keys are
// never recorded: an empty query keeps this order.
function entries(designs, projects, now) {
    return (designs ?? []).map(d => {
        const project = projectOf(projects, d.project);
        return {
            kind: d.missing ? "gone" : "design",
            key: "design-record:" + d.id,
            glyph: "◧",
            label: d.title || d.path,
            extra: [d.session, project ? project.name : "", d.path].filter(s => s).join(" "),
            hint: hint(d, project, now),
            designRecord: d,
            project: project
        };
    });
}

// Why a design cannot be opened, or "" if it can.
function refusal(d) {
    return d && d.missing ? d.path + " is gone from the worktree. Shift+Del forgets it." : "";
}

// The status line under an empty list.
function emptyText(state) {
    if (state.error)
        return "Designs need strata-core";
    if (state.loading)
        return "";
    return state.query ? "No matches" : "No designs yet. Agents make them in design mode.";
}
