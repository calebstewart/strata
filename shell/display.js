.pragma library
// Monitors and keyboard layouts in words (#439), from strata-core's
// `display` and `keyboard` parts: the OSD pills and the shade's keyboard
// tile. Pure, for the tests.

// A monitor's name for people: its model, else its connector.
function monitorName(m) {
    return (m?.model || "").trim() || (m?.name ?? "");
}

// How a monitor sits among `monitors` (the `display` part's): "mirroring
// Panel", "off", "extended right · 1920×1080 · scale 1", or just its mode
// and scale when it is alone.
function placement(m, monitors) {
    if (!m)
        return "";
    if (m.disabled)
        return "off";
    const all = monitors ?? [];
    if (m.mirrorOf) {
        const of = all.find(o => o.name === m.mirrorOf);
        return "mirroring " + (of ? monitorName(of) : m.mirrorOf);
    }
    const scale = m.scale > 0 ? m.scale : 1;
    const mode = m.width + "×" + m.height + " · scale " + (Math.round(scale * 100) / 100);
    const others = all.filter(o => o.name !== m.name && !o.disabled && !o.mirrorOf);
    if (others.length === 0)
        return mode;
    const right = o => o.x + o.width / (o.scale > 0 ? o.scale : 1);
    const mine = right(m);
    if (others.every(o => m.x >= right(o)))
        return "extended right · " + mode;
    if (others.every(o => mine <= o.x))
        return "extended left · " + mode;
    return "extended · " + mode;
}

// A layout's name: Hyprland's (once seen), else its code and variant.
function layoutName(l) {
    if (!l)
        return "";
    return l.name || (l.code + (l.variant ? " (" + l.variant + ")" : ""));
}

// The active layout's name in the `keyboard` part, or "".
function activeLayout(part) {
    const layouts = part?.layouts ?? [];
    const l = layouts[part?.active ?? -1];
    if (!l)
        return "";
    return part.name || layoutName(l);
}
