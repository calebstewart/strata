// Capture in use (#288): the words for the `capture` part's uses, for the
// status line's peek and the overlay's tab strip (the red segment's label),
// and for the overlay's mic tile and share row.
//
// A use is {kind: "screen" | "camera" | "mic", app, class, project, device,
// muted, target} (docs/protocol.md). `app` may be null: nothing named it.
.pragma library

// Most revealing first.
var ORDER = ["screen", "camera", "mic"];
// A kind alone in the label, and one among others.
var LONG = {
    screen: "Screen",
    camera: "Camera",
    mic: "Microphone"
};
var SHORT = {
    screen: "Screen",
    camera: "Camera",
    mic: "Mic"
};

function uses(part) {
    return (part && part.uses) || [];
}

// The names of the apps in `list`, each once, in order; unnamed left out.
function apps(list) {
    const names = [];
    for (const u of list) {
        if (u.app && names.indexOf(u.app) < 0)
            names.push(u.app);
    }
    return names;
}

// The mark is dimmed: all that is captured is a mic, muted.
function quiet(list) {
    return list.length > 0 && list.every(u => u.kind === "mic" && u.muted);
}

// What the red segment says: `Microphone: Discord`, `Camera, mic: Discord`,
// `Screen: Firefox · Mic: Discord`, `Microphone (muted): Discord`,
// `Screen shared`. Kinds held by the same apps share one part.
function label(list) {
    const kinds = ORDER.filter(k => list.some(u => u.kind === k));
    const words = kinds.length === 1 ? LONG : SHORT;
    const groups = [];
    for (const k of kinds) {
        const mine = list.filter(u => u.kind === k);
        const names = apps(mine);
        const muted = k === "mic" && mine.every(u => u.muted);
        const word = words[k] + (muted ? " (muted)" : "");
        const same = names.length > 0 ? groups.find(g => g.names.join("\n") === names.join("\n")) : undefined;
        if (same)
            same.words.push(word);
        else
            groups.push({
                kinds: [k],
                words: [word],
                names: names
            });
    }
    return groups.map(g => {
        const what = g.words.map((w, i) => i === 0 ? w : w.charAt(0).toLowerCase() + w.slice(1)).join(", ");
        if (g.names.length > 0)
            return what + ": " + g.names.join(", ");
        return what + (g.kinds[0] === "screen" ? " shared" : " in use");
    }).join(" · ");
}

// The apps reading a mic, for the mic tile's detail: "Discord, OBS"; ""
// for none (or none named).
function micApps(list) {
    return apps(list.filter(u => u.kind === "mic")).join(", ");
}

// What a share's target is, for people, with the project it is (to show
// its colour), from the `projects` part: {text, project}.
function target(t, projects) {
    if (!t)
        return {
            text: "",
            project: null
        };
    const project = typeof t.project === "number" ? (projects || []).find(p => p.id === t.project) || null : null;
    if (t.window !== undefined)
        return {
            text: t.window || t.class || "a window",
            project: project
        };
    if (t.screen !== undefined)
        return {
            text: t.screen,
            project: null
        };
    if (t.region !== undefined)
        return {
            text: "a region of " + t.region,
            project: null
        };
    return {
        text: project ? project.name : "",
        project: project
    };
}

// The overlay's share row: one line per screen share or camera in use,
// {kind ("Screen" or "Camera"), app, detail, project}. The mic has its
// own tile.
function rows(list, projects) {
    return list.filter(u => u.kind === "screen" || u.kind === "camera").sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind)).map(u => {
        const t = u.kind === "screen" ? target(u.target, projects) : {
            text: u.device || "",
            project: null
        };
        return {
            kind: SHORT[u.kind],
            app: u.app || "An app",
            detail: t.text,
            project: t.project
        };
    });
}
