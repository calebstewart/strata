.pragma library
// The brightness tile's label (SystemInfo.qml reads sysfs; this names what
// it read), as a pure function, so nix/tests/system-tiles.nix can check it
// without Quickshell.

// The display a backlight drives, from its sysfs name ("intel_backlight"),
// its `type` ("raw", "platform", "firmware") and the name of the device its
// `device` link points at ("card1-eDP-1" for a DRM connector, a PCI address
// or "" otherwise). "Built-in display · eDP-1" when the link names a
// connector; "Built-in display" for a known laptop backlight without one;
// the raw name for anything else, which is still better than nothing.
function labelFor(name, type, device) {
    const m = /^card\d+-(.+)$/.exec(device ?? "");
    if (m) {
        const connector = m[1];
        const builtIn = /^(eDP|LVDS|DSI)(-|$)/.test(connector);
        return (builtIn ? "Built-in display" : "Display") + " · " + connector;
    }
    if (type === "firmware" || /^(intel_backlight$|amdgpu_bl|nvidia_|acpi_video)/.test(name ?? ""))
        return "Built-in display";
    return name ?? "";
}
