.pragma library
// The palette's agent sessions, system toggles (#238), project actions
// (#256) and the desktop apps with their actions (#514), as pure functions,
// so nix/tests/palette-entries.nix can check them without Quickshell.
// Palette.qml adds them to its entries and ranks them with the rest.

// Waiting for the user: a permission request, a question, or held work.
function waiting(a) {
    return a.state === "needs_permission" || a.state === "waiting_input" || (a.live?.held?.length ?? 0) > 0;
}

// An agent's state as a few words: "needs you", "running", "waiting input".
function stateText(a) {
    return waiting(a) ? "needs you" : String(a.state ?? "unknown").replace("_", " ");
}

// "Go to <session>" for every agent the overlay's Agents box lists (intake
// conversations have their own "Project intake in" entry), those waiting
// first, then the daemon's order. An agent in no project has nowhere to go
// and is left out. `goTo` says where: `{project, agent}` for a hosted agent
// (its tab in the project's agent window), `{project}` for one in a
// terminal (its project).
function sessions(agents) {
    const listed = (agents ?? []).filter(a => a.intake !== true && a.project !== null && a.project !== undefined);
    const out = [];
    for (const a of listed.filter(waiting).concat(listed.filter(a => !waiting(a)))) {
        const hosted = a.hosted === true && typeof a.projectId === "number";
        const name = a.title || a.name || a.projectName || "agent";
        out.push({
            kind: "agent",
            key: "go:" + a.id,
            label: "Go to " + name,
            extra: [a.name, a.projectName, a.detail, stateText(a), "session agent tab switch"].filter(s => s).join(" "),
            hint: [a.projectName, stateText(a)].filter(s => s).join(" · "),
            goTo: hosted ? { project: a.projectId, agent: a.id } : { project: a.project },
            agent: a
        });
    }
    return out;
}

// The overlay's toggles, each labelled by what choosing it does. One key per
// toggle, whichever way it goes, so frecency follows the toggle and the
// selection survives its label flipping. `s` holds what is known:
//
//   focus:     { project: id, name, on, untilHint } or null (no project
//              focused, or no strata-core); `untilHint` ("on until 15:30 ·
//              42 min left") while a timed focus mode runs
//   wifi:      { present, enabled, pending, join } (pending "on", "off"
//              or ""; `join`: strata-core is there to join a network)
//   bluetooth: { present, enabled, pending, blocked, agent } (`agent`, the
//              `bluetooth` part's: "registered" when strata can pair)
//   output:    { present, muted }
//   mic:       { present, muted }
//   vpn:       strata-core's `vpn` part, or null without strata-core
//
// A toggle with nothing to toggle (no adapter, no device, not tracked yet),
// already switching, or blocked (rfkill: BlueZ would refuse it) is left out. `toggle` is what Palette.qml runs.
// "Pair a Bluetooth device…" (#438) is here too: there while the adapter
// is on and strata-core's pairing agent is registered.
// "Join Wi-Fi network…" (#432) too: there while the radio is on and
// strata-core is there to join one.
// One "Connect VPN …" or "Disconnect VPN …" per saved VPN or WireGuard
// connection (#354), from the `vpn` part (see vpnToggles).
function toggles(s) {
    const out = [];
    const f = s.focus;
    if (f && typeof f.project === "number") {
        out.push({
            kind: "action",
            key: "toggle:focus",
            glyph: "◑",
            label: "Turn focus mode " + (f.on ? "off" : "on") + " for " + f.name,
            extra: "focus mode do not disturb dnd notifications quiet silence",
            hint: f.on ? (f.untilHint || "focus mode on") : "focus mode off",
            toggle: { what: "focus", project: f.project, on: !f.on }
        });
    }
    const radio = (key, what, title, r, extra) => {
        if (!r?.present || (r.pending ?? "") !== "" || r.blocked === true)
            return;
        out.push({
            kind: "action",
            key: key,
            glyph: r.enabled ? "○" : "●",
            label: "Turn " + title + " " + (r.enabled ? "off" : "on"),
            extra: extra,
            hint: title + " " + (r.enabled ? "on" : "off"),
            toggle: { what: what, on: !r.enabled }
        });
    };
    radio("toggle:wifi", "wifi", "Wi-Fi", s.wifi, "wifi wireless network radio wlan internet");
    const w = s.wifi;
    if (w?.present && w.enabled && (w.pending ?? "") === "" && w.join === true) {
        out.push({
            kind: "action",
            key: "wifi-join",
            glyph: "+",
            label: "Join Wi-Fi network…",
            extra: "wifi wireless network join connect new ssid password hidden wlan internet",
            hint: "networks nearby",
            wifiList: true
        });
    }
    radio("toggle:bluetooth", "bluetooth", "Bluetooth", s.bluetooth, "bluetooth bt radio adapter");
    const bt = s.bluetooth;
    if (bt?.present && bt.enabled && (bt.pending ?? "") === "" && bt.agent === "registered") {
        out.push({
            kind: "action",
            key: "bluetooth-pair",
            glyph: "+",
            label: "Pair a Bluetooth device…",
            extra: "bluetooth bt pair new device add scan headset headphones earbuds keyboard mouse speaker",
            hint: "scans nearby",
            bluetoothPair: true
        });
    }
    for (const e of vpnToggles(s.vpn))
        out.push(e);
    const mute = (key, what, title, d, extra) => {
        if (!d?.present)
            return;
        out.push({
            kind: "action",
            key: key,
            glyph: d.muted ? "♪" : "⊘",
            label: (d.muted ? "Unmute " : "Mute ") + title,
            extra: extra,
            hint: title + (d.muted ? " muted" : " on"),
            toggle: { what: what, muted: !d.muted }
        });
    };
    mute("toggle:output", "output", "output", s.output, "sound audio volume speaker silence mute unmute");
    mute("toggle:mic", "mic", "mic", s.mic, "microphone input audio mute unmute");
    return out;
}

// The `vpn` part's saved connections (#354), each as "Connect VPN <name>"
// while it is off or "Disconnect VPN <name>" while it is up, the way the
// shade's VPN list (SystemTiles.qml) reads them. None without the part (no
// strata-core) or without NetworkManager; a connection on its way up or
// down (`pending`, or activating / deactivating) is left out until it
// settles. Up first, then the one used last, then by name; search ranks
// the rest. Keyed by uuid, so a renamed connection keeps its frecency.
function vpnToggles(part) {
    if (!part || part.networkManager !== true)
        return [];
    const settled = (part.connections ?? []).filter(c => typeof c.uuid === "string" && (c.pending ?? "") === "" && (c.state === "activated" || c.state === "off"));
    const up = c => c.state === "activated" ? 1 : 0;
    settled.sort((a, b) => (up(b) - up(a)) || ((b.lastUsed ?? 0) - (a.lastUsed ?? 0)) || String(a.name).localeCompare(String(b.name)));
    return settled.map(c => {
        const on = c.state === "activated";
        const kind = c.kind || "VPN";
        const error = c.error ?? "";
        return {
            kind: "action",
            key: "toggle:vpn:" + c.uuid,
            glyph: on ? "○" : "●",
            label: (on ? "Disconnect" : "Connect") + " VPN " + c.name,
            extra: [kind, "vpn wireguard openvpn connect disconnect tunnel network"].join(" "),
            hint: kind + " · " + (on ? "connected" : error !== "" ? error : "off"),
            toggle: { what: "vpn", uuid: c.uuid, on: !on }
        };
    });
}

// Power (#244), from strata-core's `power` part (or null without it): one
// entry per power profile other than the one in use, and the charge limit's
// actions that apply now. `powerCall` is the call Palette.qml makes.
function power(part) {
    const out = [];
    const p = part?.profiles ?? null;
    const names = {
        "power-saver": "Power saver",
        "balanced": "Balanced",
        "performance": "Performance"
    };
    const name = x => names[x] ?? x;
    if (p) {
        for (const x of p.available ?? []) {
            if (x === p.active)
                continue;
            out.push({
                kind: "action",
                key: "power:" + x,
                glyph: x === "power-saver" ? "◔" : x === "performance" ? "◕" : "◑",
                label: name(x),
                extra: "power mode profile battery " + (x === "power-saver" ? "saver eco low power" : x === "performance" ? "performance fast turbo" : "balanced normal default"),
                hint: "power mode · now " + name(p.active).toLowerCase(),
                powerCall: { method: "power.setProfile", params: { profile: x } }
            });
        }
    }
    const c = part?.charge ?? null;
    if (c) {
        const extra = "charge limit battery health threshold full travel";
        const limit = (key, label, hint, mode) => out.push({
                kind: "action",
                key: key,
                glyph: "▮",
                label: label,
                extra: extra,
                hint: hint,
                powerCall: { method: "power.setChargeLimit", params: { mode: mode } }
            });
        if (c.once) {
            limit("charge:keep", "Keep the charge limit", "stop charging at " + c.end + "%", "on");
        } else if (c.enabled) {
            limit("charge:once", "Charge to 100% once", "limit back on unplug", "once");
            limit("charge:off", "Turn off charge limit", "now " + c.end + "%", "off");
        } else {
            limit("charge:on", "Limit charge to " + c.end + "%", "charge limit off", "on");
        }
    }
    return out;
}

// Night light (#252), from strata-core's `nightLight` part (or null
// without it): "Turn night light on" or "… off", while hyprsunset is
// there. `after` is when the schedule takes over again once it is turned
// ("off tomorrow at 06:48", nightlight.js afterToggle), "" without a
// schedule.
function nightLight(part, after) {
    if (!part || !part.available)
        return [];
    return [{
            kind: "action",
            key: "toggle:night-light",
            glyph: "◒",
            label: "Turn night light " + (part.on ? "off" : "on"),
            extra: "night light blue light filter warm colour color temperature hyprsunset sunset redshift",
            hint: after || ("night light " + (part.on ? "on" : "off")),
            powerCall: { method: "nightLight.set", params: { on: !part.on } }
        }];
}

// Location (#431), from strata-core's `location` part (or null without
// it): "Turn location off" or "… on", while GeoClue has strata's agent.
function location(part) {
    if (!part || !part.available)
        return [];
    return [{
            kind: "action",
            key: "toggle:location",
            glyph: "⌖",
            label: "Turn location " + (part.enabled ? "off" : "on"),
            extra: "location geolocation gps where am i geoclue privacy maps",
            hint: part.enabled ? (part.inUse ? "location on · in use" : "location on") : "location off",
            powerCall: { method: "location.set", params: { enabled: !part.enabled } }
        }];
}

// A monitor's name for people: its model, else its connector.
function monitorName(m) {
    return (m.model || "").trim() || m.name;
}

// Temporary display changes (#439), from strata-core's `display` part (or
// null without it). For each monitor that is on: mirror the focused one,
// left or right of the others, a scale, off; for any strata changed, back
// as it was; and the Nix line to keep it. Mirror and off only for a
// monitor other than the focused one, so the screen you work on stays.
// A monitor strata turned off only turns back on. Each lasts until the
// monitor is unplugged.
function display(part) {
    if (!part || !part.available)
        return [];
    const monitors = part.monitors ?? [];
    const on = monitors.filter(m => !m.disabled);
    const focused = on.find(m => m.focused) ?? null;
    const scales = [1, 1.25, 1.5, 2];
    const out = [];
    const extra = "display monitor screen projector tv output";
    const add = (m, key, glyph, label, hint, call, more) => out.push({
            kind: "action",
            key: "display:" + key + ":" + m.name,
            glyph: glyph,
            label: label,
            extra: extra + " " + m.name + " " + (more ?? ""),
            hint: hint,
            powerCall: call
        });
    for (const m of monitors) {
        const name = monitorName(m);
        const changed = m.changed ?? null;
        const set = params => ({ method: "display.set", params: Object.assign({ monitor: m.name }, params) });
        const reset = { method: "display.reset", params: { monitor: m.name } };
        if (m.disabled) {
            if (changed)
                add(m, "reset", "▭", "Turn " + name + " back on", "turned off until unplugged", reset, "on enable");
            continue;
        }
        const others = on.filter(o => o.name !== m.name && !o.mirrorOf);
        if (others.length > 0 && !m.focused) {
            const of = focused && focused.name !== m.name ? focused : others[0];
            if (m.mirrorOf !== of.name)
                add(m, "mirror", "⧉", "Mirror " + monitorName(of) + " on " + name, "until unplugged", set({ placement: "mirror" }), "mirror duplicate clone same present");
            add(m, "off", "◌", "Turn off " + name, "until unplugged", set({ placement: "off" }), "off disable blank");
        }
        if (others.length > 0) {
            const placement = changed?.placement ?? null;
            if (placement !== "left")
                add(m, "left", "▭", "Extend " + name + " to the left", "until unplugged", set({ placement: "left" }), "extend left arrange position");
            if (placement !== "right")
                add(m, "right", "▭", "Extend " + name + " to the right", "until unplugged", set({ placement: "right" }), "extend right arrange position");
        }
        for (const x of scales) {
            if (Math.abs((m.scale ?? 0) - x) < 0.001)
                continue;
            add(m, "scale-" + x, "⤢", "Scale " + name + " to " + x + "×", "now " + (Math.round((m.scale ?? 1) * 100) / 100) + "× · until unplugged", set({ scale: x }), "scale size zoom bigger smaller hidpi");
        }
        if (changed)
            add(m, "reset", "↺", "Set " + name + " back", "as it was before", reset, "reset undo back config");
        add(m, "copy-rule", "⎘", "Copy " + name + "'s Nix line", "to keep it in your Hyprland config", { method: "display.copyRule", params: { monitor: m.name } }, "nix config rule copy keep");
    }
    return out;
}

// The keyboard layouts (#439), from strata-core's `keyboard` part (or null
// without it): one entry per layout but the active one, with more than one
// configured.
function keyboard(part) {
    const layouts = part?.layouts ?? [];
    if (layouts.length < 2)
        return [];
    const label = l => l.name || (l.code + (l.variant ? " (" + l.variant + ")" : ""));
    const now = layouts[part.active] ? label(layouts[part.active]) : "";
    const out = [];
    layouts.forEach((l, i) => {
        if (i === part.active)
            return;
        out.push({
            kind: "action",
            key: "keyboard:layout:" + i,
            glyph: "⌨",
            label: "Keyboard layout: " + label(l),
            extra: "keyboard layout language xkb input switch " + l.code + " " + (l.variant ?? ""),
            hint: now ? "now " + now : "keyboard layout",
            powerCall: { method: "keyboard.setLayout", params: { index: i } }
        });
    });
    return out;
}

// A clock for how long something ran: "0:42", "12:05", "1:02:03".
function elapsedText(ms) {
    const secs = Math.max(0, Math.floor(ms / 1000));
    const h = Math.floor(secs / 3600), m = Math.floor(secs / 60) % 60, s = secs % 60;
    const two = n => (n < 10 ? "0" : "") + n;
    return h > 0 ? h + ":" + two(m) + ":" + two(s) : m + ":" + two(s);
}

// What a running recording hears, for its hint (none says nothing).
const soundWords = { mic: "mic", system: "system sound", both: "mic and system sound" };

// Screen recording (#434), from strata-core's `recording` part (null
// without it): "Record the screen…" (the sound to record comes first, then
// the share picker asks what), "Cancel the recording" while that picker is
// up, "Stop recording" while one runs. One key whichever way it goes, as
// the toggles have. `now` is Date.now().
function recording(part, now) {
    if (!part || part.state === "stopping")
        return [];
    const entry = {
        kind: "action",
        key: "toggle:recording",
        glyph: "●",
        extra: "record recording video screencast capture screen clip mp4 audio sound mic microphone"
    };
    const stop = { method: "recording.stop", params: {} };
    if (part.state === "recording") {
        entry.label = "Stop recording";
        const heard = soundWords[part.audio];
        entry.hint = "recording · " + elapsedText(now - (part.started ?? now)) + (heard ? " · " + heard : "");
        entry.powerCall = stop;
    } else if (part.state === "picking") {
        entry.label = "Cancel the recording";
        entry.hint = "choosing what to record";
        entry.powerCall = stop;
    } else {
        entry.label = "Record the screen…";
        entry.hint = "a screen, window, project or region";
        // The sound to record first (#494): recordSounds.
        entry.recordSound = true;
    }
    return [entry];
}

// The sound step of "Record the screen…" (#494): the four, in this order,
// whatever `recordings.audio` is (the `recording` part's `audio` while
// idle), which is marked "default" and selected first
// (recordSoundDefault). Enter starts the recording with it; the share
// picker follows. Typed text filters them by label.
const recordSoundRows = [
    { audio: "none", glyph: "○", label: "No sound", hint: "video only" },
    { audio: "mic", glyph: "🎙", label: "Microphone", hint: "your default input" },
    { audio: "system", glyph: "🔊", label: "System sound", hint: "what plays through your default output" },
    { audio: "both", glyph: "◐", label: "Microphone and system sound", hint: "mixed into one track" }
];

function recordSounds(part, query) {
    const fallback = recordSoundDefault(part);
    const q = String(query ?? "").trim().toLowerCase();
    return recordSoundRows.filter(r => q === "" || r.label.toLowerCase().includes(q)).map(r => ({
                entry: {
                    kind: "action",
                    key: "record-sound:" + r.audio,
                    glyph: r.glyph,
                    label: r.label,
                    hint: r.audio === fallback ? "default · " + r.hint : r.hint,
                    powerCall: { method: "recording.start", params: { audio: r.audio } }
                },
                positions: []
            }));
}

// `recordings.audio`, as the idle `recording` part says it ("none" when it
// does not).
function recordSoundDefault(part) {
    const audio = part?.audio;
    return recordSoundRows.some(r => r.audio === audio) ? audio : "none";
}

// What approving a design asks for in each project (#386,
// project.approve): for each follow-up (a pull request, code review), the
// two settings it does not have of on, off and the default
// (programs.strata.agents.design.approve, else on with a GitHub origin).
// Both are set at once, so each row carries the other's as it is. Home has
// no agents: leave it out of `projects`.
function approveActions(projects) {
    const out = [];
    const said = v => v === true ? "on" : v === false ? "off" : "the default";
    const follow = [
        { field: "approvePullRequest", param: "pullRequest", slug: "pr", what: "a pull request", words: "pr pull request github" },
        { field: "approveCodeReview", param: "codeReview", slug: "review", what: "code review", words: "code review" }
    ];
    for (const p of projects ?? []) {
        if (p.home)
            continue;
        for (const f of follow) {
            const now = p[f.field] ?? null;
            for (const [to, label] of [[true, "ask for " + f.what], [false, "don't ask for " + f.what], [null, "use the default for " + f.what]]) {
                if (to === now)
                    continue;
                const params = {
                    project: p.id,
                    pullRequest: p.approvePullRequest ?? null,
                    codeReview: p.approveCodeReview ?? null
                };
                params[f.param] = to;
                out.push({
                    kind: "action",
                    key: "approve:" + f.slug + ":" + String(to) + ":" + p.path,
                    glyph: "◧",
                    label: "Approving a design in " + p.name + ": " + label,
                    extra: "approve design follow up " + f.words + " " + p.path,
                    hint: "now " + said(now),
                    powerCall: { method: "project.approve", params: params }
                });
            }
        }
    }
    return out;
}

// "<project> opens with…" for each project (project.firstOpen, #365:
// Palette.qml's `opensFor` mode, firstopen.js), "Rename <project>…" for
// each project (project.rename: Palette.qml then
// takes the new name in the input), "Close <project>" for an open one
// (project.close, at once: it only hides the windows, and opening the
// project brings them back; agents keep running), and "Forget <project>"
// for a closed one with no windows left (project.forget, on a second Enter,
// whose row says what goes with it): one whose repository moved or is
// gone. Home is none of these: it is skipped here.
// strata-core refuses to forget a project that still has agents, and says so.
function projectActions(projects) {
    const out = [];
    for (const p of projects ?? []) {
        if (p.home)
            continue;
        out.push({
            kind: "action",
            key: "first-open:" + p.path,
            glyph: "⇱",
            label: p.name + " opens with…",
            extra: "opens with first open empty project start agent window terminal app " + p.path,
            hint: "project.firstOpen",
            opensFor: p
        });
        out.push({
            kind: "action",
            key: "rename:" + p.path,
            glyph: "✎",
            label: "Rename " + p.name + "…",
            extra: "rename project name " + p.path,
            hint: "project.rename",
            rename: p
        });
        if (p.open)
            out.push({
                kind: "action",
                key: "close:" + p.path,
                glyph: "⇲",
                label: "Close " + p.name,
                extra: "close hide project windows park " + p.path,
                hint: "project.close",
                close: p
            });
        if (!p.open && p.windows === 0)
            out.push({
                kind: "action",
                key: "forget:" + p.path,
                glyph: "×",
                label: "Forget " + p.name,
                extra: "forget remove delete project moved gone " + p.path,
                hint: "project.forget",
                confirm: true,
                // What a second Enter deletes, for good.
                confirmHint: "Enter again: delete its terminals, intake, ideas and transcripts",
                forget: p
            });
    }
    return out;
}

// A project row's hint: "active", "on DP-2", "home", "open", or "closed".
// Closing hides windows and leaves agents running, so a closed project
// that still holds any says how many: "closed · 4 hidden · 2 agents".
// `agents` is the `agents` part; intake conversations are not counted.
function projectHint(p, agents) {
    if (p.active)
        return "active";
    if (p.monitor)
        return "on " + p.monitor;
    if (p.home)
        return "home";
    if (p.open)
        return "open";
    const parts = ["closed"];
    if (p.windows > 0)
        parts.push(p.windows + " hidden");
    // `project` is the id as a string, set for agents in a terminal too.
    const live = (agents ?? []).filter(a => a.intake !== true && a.project !== null && a.project !== undefined && String(a.project) === String(p.id)).length;
    if (live > 0)
        parts.push(live + (live === 1 ? " agent" : " agents"));
    return parts.join(" · ");
}

// The desktop apps (#514): each entry the palette lists, then its desktop
// actions ("[Desktop Action <id>]", the spec's "Additional application
// actions"), each a row of its own: "<App>: <Action>". A hidden entry
// (NoDisplay=true) has no row of its own, but its actions are listed (an
// update daemon's "Check for updates"). `hideActions`
// (programs.strata.palette.hideActions) lists desktop ids whose actions are
// left out; the entry's own row stays. `list` holds Quickshell's
// DesktopEntry objects or plain objects with the same properties
// (id, name, genericName, comment, keywords, icon, noDisplay,
// workingDirectory, runInTerminal, actions: [{id, name, icon,
// execString}]). `icon(name)` turns an icon name into an image source
// (Palette.qml's iconFor). The order is the entry, then its actions in the
// file's order: entries() order decides ties.
function apps(list, hideActions, icon) {
    const iconOf = icon ?? (n => n ?? "");
    const strip = id => String(id ?? "").replace(/\.desktop$/, "");
    const hidden = new Set((hideActions ?? []).map(strip));
    const out = [];
    for (const a of list ?? []) {
        if (!a.noDisplay) {
            out.push({
                kind: "app",
                icon: iconOf(a.icon),
                key: a.id,
                label: a.name,
                extra: [a.genericName, a.comment, (a.keywords ?? []).join(" ")].join(" "),
                hint: a.genericName,
                app: a
            });
        }
        if (hidden.has(strip(a.id)))
            continue;
        const acts = a.actions ?? [];
        for (let i = 0; i < acts.length; i++) {
            const act = acts[i];
            // An action may have no Exec (a DBusActivatable app): strata
            // cannot launch that, so no row rather than one that fails.
            if (!act || !act.id || !act.name || !String(act.execString ?? "").trim())
                continue;
            const label = a.name + ": " + act.name;
            // No `app` here: activate() would launch the entry's own Exec.
            out.push({
                kind: "app",
                icon: iconOf(act.icon || a.icon),
                key: a.id + "/" + act.id,
                label: label,
                extra: [a.genericName, (a.keywords ?? []).join(" ")].join(" "),
                hint: a.genericName,
                desktopAction: {
                    exec: act.execString,
                    name: a.id,
                    cwd: a.workingDirectory || undefined,
                    terminal: a.runInTerminal === true,
                    label: label
                }
            });
        }
    }
    return out;
}

// --- timed focus mode (#248) ---------------------------------------------

// The durations "for…" offers, in minutes.
const focusPresets = [15, 30, 60, 120, 240, 480];
// The longest a timed focus may run: a week (strata-core's limit).
const focusMaxMinutes = 7 * 24 * 60;

// Minutes as "45 min", "1 hour", "2 hours", "1 h 30 min".
function minutesWords(m) {
    const h = Math.floor(m / 60), r = m % 60;
    if (h === 0)
        return m + " min";
    if (r === 0)
        return h === 1 ? "1 hour" : h + " hours";
    return h + " h " + r + " min";
}

// A duration as `strata notifications focus --for` reads it (the CLI's
// parse_minutes, crates/strata/src/main.rs): "90" (minutes), or numbers each
// followed by `h` or `m`, in any order and any case: "90m", "2H", "1h30m",
// "30m1h". Minutes, or null for anything else (and for nothing, or more
// than a week).
function parseMinutes(text) {
    const t = String(text ?? "").trim().toLowerCase();
    let total = 0;
    if (/^[0-9]+$/.test(t)) {
        total = parseInt(t, 10);
    } else {
        let number = "";
        for (const c of t) {
            if (c >= "0" && c <= "9") {
                number += c;
            } else if (c === "h" || c === "m") {
                if (number === "")
                    return null;
                total += parseInt(number, 10) * (c === "h" ? 60 : 1);
                number = "";
            } else {
                return null;
            }
        }
        if (number !== "")
            return null;
    }
    return total > 0 && total <= focusMaxMinutes ? total : null;
}

// The timed entries beside the focus toggle while focus mode is off: for an
// hour, and "for…", which opens the duration list. `f` is toggles()'s
// `focus`; `clock(ms)` says a time of day.
function focusTimed(f, now, clock) {
    if (!f || typeof f.project !== "number" || f.on)
        return [];
    const extra = "focus mode do not disturb dnd notifications quiet silence timer";
    return [{
            kind: "action",
            key: "focus-hour",
            glyph: "◑",
            label: "Turn focus mode on for " + f.name + " for 1 hour",
            extra: extra,
            hint: "until " + clock(now + 3600000),
            focusCall: { project: f.project, minutes: 60 }
        }, {
            kind: "action",
            key: "focus-for",
            glyph: "◑",
            label: "Turn focus mode on for " + f.name + " for…",
            extra: extra,
            hint: "pick a duration",
            focusFor: { project: f.project, name: f.name }
        }];
}

// The duration list after "for…", as rows ({entry, positions}). A typed
// duration ("45m") comes first, above every preset; other text filters
// the presets by their label.
function focusDurations(focusFor, query, now, clock) {
    const row = m => ({
            entry: {
                kind: "action",
                key: "focus-min:" + m,
                glyph: "◑",
                label: "For " + minutesWords(m),
                hint: "until " + clock(now + m * 60000),
                focusCall: { project: focusFor.project, minutes: m }
            },
            positions: []
        });
    const typed = parseMinutes(query);
    const q = String(query ?? "").trim().toLowerCase();
    const presets = focusPresets.filter(m => typed !== null || q === "" || ("for " + minutesWords(m)).toLowerCase().includes(q));
    const out = presets.filter(m => m !== typed).map(row);
    return typed === null ? out : [row(typed)].concat(out);
}
