.pragma library
// What the palette lists while it pairs a Bluetooth device (#438;
// Palette.qml, `listingDevices`), as pure functions, so
// nix/tests/palette-bluetooth.nix can check them without Quickshell.
//
// `devices` are the adapter's devices that are not paired, as
// BluetoothInfo's `nearbyDevices` gives them: [{ address, name, icon }],
// `name` "" when the device has not said one. `pairing` is the `bluetooth`
// part's `pairing` ({ address, name, … } or null), `errors` an object of
// what the last try for an address failed with.

// The eyebrow for BlueZ's icon name ("audio-headset", "input-keyboard").
function kindLabel(icon) {
    const i = icon ?? "";
    if (/headset|headphone/.test(i))
        return "Headset";
    if (/audio-card|speaker/.test(i))
        return "Speaker";
    if (/keyboard/.test(i))
        return "Keyboard";
    if (/mouse|tablet/.test(i))
        return "Mouse";
    if (/gaming|joystick/.test(i))
        return "Gamepad";
    if (/phone/.test(i))
        return "Phone";
    if (/computer/.test(i))
        return "Computer";
    if (/camera/.test(i))
        return "Camera";
    if (/printer/.test(i))
        return "Printer";
    return "Device";
}

// A glyph for a row whose icon does not resolve.
function glyph(icon) {
    switch (kindLabel(icon)) {
    case "Headset":
        return "♫";
    case "Speaker":
        return "♪";
    case "Keyboard":
        return "⌨";
    case "Phone":
        return "▯";
    default:
        return "ᛒ";
    }
}

// The row's hint.
function hint(device, pairing, errors) {
    if (pairing && pairing.address === device.address)
        return "Pairing…";
    const error = (errors ?? {})[device.address] ?? "";
    if (error)
        return "Failed: " + error;
    if (pairing)
        return "";
    return device.name ? "Enter to pair" : "No name";
}

// The rows: named devices first, by name, then the unnamed ones by
// address; the one being paired first of all. `icons` maps a BlueZ icon
// name to an image the palette can draw ("" for none). Each row carries
// `pairDevice` (the address) and `failed` (its error, for the colour).
function entries(devices, pairing, errors, icons) {
    const list = (devices ?? []).filter(d => d && d.address);
    const order = (a, b) => {
        const pa = pairing && pairing.address === a.address ? 0 : 1;
        const pb = pairing && pairing.address === b.address ? 0 : 1;
        if (pa !== pb)
            return pa - pb;
        if (!!a.name !== !!b.name)
            return a.name ? -1 : 1;
        const x = (a.name || a.address).toLowerCase();
        const y = (b.name || b.address).toLowerCase();
        return x < y ? -1 : x > y ? 1 : 0;
    };
    return list.slice().sort(order).map(d => ({
        kind: kindLabel(d.icon),
        key: "bt:" + d.address,
        label: d.name || d.address,
        extra: [d.address, d.icon ?? "", kindLabel(d.icon)].join(" "),
        hint: hint(d, pairing, errors),
        glyph: glyph(d.icon),
        icon: (icons ?? {})[d.icon ?? ""] ?? "",
        pairDevice: d.address,
        failed: ((errors ?? {})[d.address] ?? "") !== ""
    }));
}

// The line under the input while the list is empty.
function emptyText(s) {
    if (!s.enabled)
        return "Bluetooth is off";
    if (s.agent !== "registered")
        return "strata cannot pair: its Bluetooth agent is not registered";
    if (s.query !== "")
        return "No matches";
    return "Scanning… Put the device in pairing mode";
}

// The keys line under the list.
function keys(s) {
    if (s.pairing)
        return "Esc cancel pairing";
    return (s.rows > 0 ? "↑↓ choose  -  Enter pair  -  " : "") + "Esc " + (s.from === "palette" ? "back" : "close");
}

// What an error from `bluetooth.pair` puts on the row: strata-core's
// message, or nothing when the user called it off.
function failure(err, cancelled) {
    if (cancelled)
        return "";
    return err?.message || "Pairing failed";
}
