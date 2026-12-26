.pragma library
// The pairing card's logic (#438; PairCard.qml), as pure functions, so
// nix/tests/pair-card.nix can check it without Quickshell.
//
// A request is the `bluetooth` part's `request` (docs/protocol.md): id,
// kind, address, name, icon, code, entered, since. `kind` is "confirm"
// (does the code match?), "authorize" (pair with no code?), "pin" or
// "passkey" (typed here), "displayPasskey" or "displayPin" (typed on the
// device). Never anything the user typed.

// The request the card shows, or null.
function request(part) {
    return part?.request ?? null;
}

// Whether the card answers it (Pair), rather than only showing a code.
function answers(kind) {
    return kind === "confirm" || kind === "authorize" || kind === "pin" || kind === "passkey";
}

// Whether it has a field.
function typed(kind) {
    return kind === "pin" || kind === "passkey";
}

// The device as the card names it.
function deviceName(request) {
    return request?.name || request?.address || "the device";
}

function title(request) {
    return "Pair with " + deviceName(request);
}

// BlueZ's icon name, in words, for the line under the title.
function kindWords(icon) {
    const i = icon ?? "";
    if (/headset|headphone/.test(i))
        return "headset";
    if (/audio-card|speaker/.test(i))
        return "speaker";
    if (/keyboard/.test(i))
        return "keyboard";
    if (/mouse|tablet/.test(i))
        return "mouse";
    if (/phone/.test(i))
        return "phone";
    if (/computer/.test(i))
        return "computer";
    return "";
}

function subtitle(request) {
    const k = kindWords(request?.icon);
    return k ? "Bluetooth · " + k : "Bluetooth";
}

// What the card asks or says.
function message(request) {
    const name = deviceName(request);
    switch (request?.kind) {
    case "confirm":
        return "Does this code match the one on " + name + "?";
    case "authorize":
        return name + " wants to pair without a code.";
    case "pin":
        return "Type the PIN for " + name + ". Older devices often use 0000 or 1234.";
    case "passkey":
        return "Type the 6-digit code shown on " + name + ".";
    case "displayPasskey":
        return "Type this code on " + name + ", then press Enter on it.";
    case "displayPin":
        return "Type this PIN on " + name + ", then press Enter on it.";
    default:
        return "";
    }
}

// The code, split where the device has typed up to: { done, rest }. A
// passkey is shown in two groups of three ("482 913").
function codeParts(request) {
    const code = request?.code ?? "";
    if (code === "")
        return { done: "", rest: "" };
    const entered = request.kind === "displayPasskey" ? Math.max(0, Math.min(request.entered ?? 0, code.length)) : 0;
    const spaced = s => s.length === 6 && /^\d+$/.test(s) ? s.slice(0, 3) + " " + s.slice(3) : s;
    const whole = spaced(code);
    // Where `entered` digits end in the spaced text.
    const cut = whole !== code && entered > 3 ? entered + 1 : entered;
    return { done: whole.slice(0, cut), rest: whole.slice(cut) };
}

// What the field takes, as strata-core checks it.
function valid(kind, text) {
    const t = text ?? "";
    if (kind === "passkey")
        return /^\s*\d{1,6}\s*$/.test(t);
    if (kind === "pin")
        return t.length >= 1 && t.length <= 16 && !/[\u0000-\u001f\u007f]/.test(t);
    return false;
}

// The field's placeholder.
function placeholder(kind) {
    return kind === "passkey" ? "6-digit code" : "PIN";
}

// One exclusive card at a time: this one gives way to a polkit request or
// a portal dialog (each a card of its own), whichever came first; a
// pairing waits a moment more and is the user's own doing.
function waits(request, polkitRequests, portalQueue) {
    return !!request && ((polkitRequests ?? []).length > 0 || (portalQueue ?? []).length > 0);
}

// Where the keyboard ring is: 0 the field (typed kinds only), 1 Pair
// (kinds it answers), 2 Cancel. Tab and Shift+Tab move it.
function ring(kind) {
    const out = [];
    if (typed(kind))
        out.push(0);
    if (answers(kind))
        out.push(1);
    out.push(2);
    return out;
}

function nextFocus(focus, step, kind) {
    const r = ring(kind);
    const i = r.indexOf(focus);
    if (i < 0)
        return r[0];
    const n = r.length;
    return r[((i + step) % n + n) % n];
}

// The hint beside the buttons.
function hint(request, focus) {
    if (!request)
        return "";
    if (!answers(request.kind))
        return "Esc cancels";
    if (focus === 2)
        return "Enter cancels · Esc cancels";
    return "Enter pairs · Esc cancels";
}
