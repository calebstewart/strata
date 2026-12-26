.pragma library
// The palette's Wi-Fi join (#432) and NetworkManager's secret prompts, as
// pure functions, so nix/tests/palette-wifi.nix can check them without
// Quickshell. Palette.qml lists the rows, ranks them with the rest, and
// makes the calls.
//
// A network is SystemInfo's plain value: { name, signal, saved, connected,
// secure, security, connecting, error }, `security` one of "open", "owe",
// "wep", "psk", "sae" or "enterprise".
//
// A request is one of the `secrets` part's: { id, kind ("wifi", "8021x",
// "vpn" or "other"), connection, ssid, setting, fields: [{ key, label,
// secret }], message, retry, since }. It never holds a value.

const securityWords = {
    open: "open",
    owe: "open",
    wep: "WEP",
    psk: "WPA",
    sae: "WPA3",
    enterprise: "enterprise"
};

// What Enter on a network does: "current" (nothing), "saved" (join it as
// the shade does), "open" (join, no password), "secret" (join, and the
// password is asked when NetworkManager asks), or "enterprise" (refused:
// strata does not set those up).
function action(n) {
    if (n.connected)
        return "current";
    if (n.saved)
        return "saved";
    if (n.security === "enterprise")
        return "enterprise";
    if (n.security === "open" || n.security === "owe")
        return "open";
    return "secret";
}

// A network's row hint.
function hint(n, joining, error) {
    if (n.connected)
        return "connected";
    if (n.connecting || n.name === joining)
        return "joining…";
    if (error)
        return error;
    if (n.saved)
        return "saved";
    if (n.security === "enterprise")
        return "enterprise · set up with nmcli";
    const word = securityWords[n.security] ?? "WPA";
    return word === "open" ? "open · join" : word + " · join";
}

// The rows: the one in use, the saved ones, the rest, each by signal, as
// the shade lists them; "Other network…" (a hidden one) last. `joining`
// is the name being joined ("" for none), `errors` why the last try on
// each failed, by name.
function entries(networks, joining, errors) {
    const group = n => n.connected ? 0 : n.saved ? 1 : 2;
    const nets = (networks ?? []).filter(n => n.name).slice().sort((a, b) => group(a) - group(b) || b.signal - a.signal || a.name.localeCompare(b.name));
    const out = nets.map(n => ({
                kind: "wifi",
                key: "wifi:" + n.name,
                glyph: n.connected ? "✓" : n.security === "open" || n.security === "owe" ? "◇" : "◆",
                label: n.name,
                extra: "wifi network " + (securityWords[n.security] ?? ""),
                hint: hint(n, joining, (errors ?? {})[n.name] || n.error || ""),
                wifiNetwork: n
            }));
    out.push({
        kind: "wifi",
        key: "wifi-other",
        glyph: "+",
        label: "Other network…",
        extra: "hidden network name ssid",
        hint: "hidden name",
        wifiOther: true
    });
    return out;
}

// The oldest request not answered yet (`done`: ids answered), or null.
function pending(requests, done) {
    const list = (requests ?? []).filter(r => !(done ?? {})[String(r.id)]);
    list.sort((a, b) => (a.since ?? 0) - (b.since ?? 0) || a.id - b.id);
    return list[0] ?? null;
}

// The request a join of `ssid` is waiting for: NetworkManager's Wi-Fi
// request for that network.
function forJoin(requests, ssid) {
    return (requests ?? []).find(r => r.kind === "wifi" && r.ssid === ssid) ?? null;
}

// What the request is for: the network's name, or the connection's.
function subject(r) {
    return r.ssid || r.connection || "a network";
}

// The line above the keys: what is asked, and why.
function title(r) {
    if (r.retry && r.kind === "wifi")
        return "Wrong password for " + subject(r) + ". Try again.";
    if (r.message)
        return r.message;
    switch (r.kind) {
    case "wifi":
        return "Password for " + subject(r);
    case "8021x":
        return "Sign in to " + subject(r);
    case "vpn":
        return "VPN " + subject(r) + " needs a secret";
    default:
        return subject(r) + " needs a secret";
    }
}

// The input's placeholder for field `step`: its label, and "n of m" when
// there are several.
function placeholder(r, step) {
    const fields = r.fields ?? [];
    const f = fields[step];
    if (!f)
        return "";
    return fields.length > 1 ? f.label + " (" + (step + 1) + " of " + fields.length + ")" : f.label;
}

// The keys under the prompt. `sharing`: the screen is shared, so what is
// typed cannot be shown.
function keys(r, step, sharing) {
    const fields = r.fields ?? [];
    const last = step >= fields.length - 1;
    const lastKey = r.kind === "wifi" ? "Enter join" : r.kind === "drive" ? "Enter unlock" : "Enter send";
    const parts = [last ? lastKey : "Enter next"];
    if (step > 0)
        parts.push("Shift+Tab back");
    if (fields[step]?.secret && !sharing)
        parts.push("Tab show");
    parts.push("Esc cancel");
    return parts.join("  -  ");
}

// Whether field `step` is shown as typed.
function masked(r, step, shown, sharing) {
    const f = (r?.fields ?? [])[step];
    return !!f && f.secret && (!shown || sharing);
}

// `secrets.respond`'s params, once every field has a value; null while
// one is missing.
function answer(r, values) {
    const out = {};
    for (const f of r.fields ?? []) {
        const v = values[f.key];
        if (typeof v !== "string" || v === "")
            return null;
        out[f.key] = v;
    }
    return { id: r.id, values: out };
}
