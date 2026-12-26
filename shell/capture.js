// Capture in use (#288): the words for the `capture` part's uses, for the
// status line's peek and the overlay's tab strip (the red segment's label),
// and for the overlay's mic tile and share row.
//
// A use is {kind: "screen" | "camera" | "mic" | "location", app, class,
// project, device, muted, target, recording} (docs/protocol.md). A
// `location` use is GeoClue's (#431): "Location: Maps", or "Location in
// use" when nothing named the app. `app` may be null: nothing
// named it. `recording` is set (when it started, Unix ms) on strata's own
// screen recording (#434), which reads "Recording 0:42".
.pragma library

// Most revealing first.
var ORDER = ["screen", "camera", "mic", "location"];
// A kind alone in the label, and one among others.
var LONG = {
    screen: "Screen",
    camera: "Camera",
    mic: "Microphone",
    location: "Location"
};
var SHORT = {
    screen: "Screen",
    camera: "Camera",
    mic: "Mic",
    location: "Location"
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

// strata's own recording among `list`, or null.
function recording(list) {
    return list.find(u => u.kind === "screen" && typeof u.recording === "number") || null;
}

// How long since `started` (Unix ms) at `now`: "0:42", "1:02:03".
function elapsed(started, now) {
    const secs = Math.max(0, Math.floor((now - started) / 1000));
    const h = Math.floor(secs / 3600), m = Math.floor(secs / 60) % 60, s = secs % 60;
    const two = n => (n < 10 ? "0" : "") + n;
    return h > 0 ? h + ":" + two(m) + ":" + two(s) : m + ":" + two(s);
}

// What the red segment says: `Microphone: Discord`, `Camera, mic: Discord`,
// `Screen: Firefox · Mic: Discord`, `Microphone (muted): Discord`,
// `Screen shared`. Kinds held by the same apps share one part. strata's
// recording comes first, `Recording 0:42` (`Recording` without `now`).
function label(list, now) {
    const rec = recording(list);
    if (rec) {
        const word = typeof now === "number" ? "Recording " + elapsed(rec.recording, now) : "Recording";
        const rest = label(list.filter(u => u !== rec));
        return rest ? word + " · " + rest : word;
    }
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
// {kind ("Screen", "Camera" or "Recording"), app, detail, project,
// recording (strata's own: it can be stopped)}. The mic has its
// own tile.
function rows(list, projects) {
    return list.filter(u => u.kind === "screen" || u.kind === "camera").sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind)).map(u => {
        const t = u.kind === "screen" ? target(u.target, projects) : {
            text: u.device || "",
            project: null
        };
        const ours = typeof u.recording === "number";
        return {
            kind: ours ? "Recording" : SHORT[u.kind],
            app: ours ? "strata" : (u.app || "An app"),
            detail: t.text,
            project: t.project,
            // strata's own: the overlay offers Stop (recording.stop).
            recording: ours
        };
    });
}
