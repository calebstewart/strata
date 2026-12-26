// The palette's Wi-Fi join and NetworkManager's secret prompts
// (shell/palette/wifi.js); run by nix/tests/palette-wifi.nix. The networks
// are shaped as SystemInfo lists them, the requests as strata-core's
// `secrets` part sends them.
import QtQuick
import QtTest
import "../palette/wifi.js" as Wifi

TestCase {
    name: "PaletteWifi"

    function net(name, extra) {
        return Object.assign({ name: name, signal: 0.5, saved: false, connected: false, secure: true, security: "psk", connecting: false, error: "" }, extra ?? {});
    }

    readonly property var networks: [
        net("NETGEAR-71", { signal: 0.4 }),
        net("Office", { saved: true, signal: 0.3 }),
        net("Lumen-Guest", { secure: false, security: "open", signal: 0.9 }),
        net("Home", { saved: true, connected: true, security: "sae", signal: 0.7 }),
        net("eduroam", { security: "enterprise", signal: 0.6 }),
        net("Café Lumen", { signal: 0.8 }),
        net("", { signal: 1 })
    ]

    function request(extra) {
        return Object.assign({ id: 4, kind: "wifi", connection: "Café Lumen", ssid: "Café Lumen", setting: "802-11-wireless-security", fields: [{ key: "psk", label: "Password", secret: true }], message: "", retry: false, since: 10 }, extra ?? {});
    }

    readonly property var vpn: request({
        id: 7,
        kind: "vpn",
        ssid: "",
        connection: "work",
        setting: "vpn",
        fields: [{ key: "username", label: "Username", secret: false }, { key: "otp", label: "One-time code", secret: true }]
    })

    // As the shade lists them: in use, saved, the rest, each by signal; a
    // hidden one (no name) left out; "Other network…" last.
    function test_rows_in_the_shades_order() {
        const rows = Wifi.entries(networks, "", {});
        compare(rows.map(r => r.label), ["Home", "Office", "Lumen-Guest", "Café Lumen", "eduroam", "NETGEAR-71", "Other network…"]);
        compare(rows.map(r => r.hint), ["connected", "saved", "open · join", "WPA · join", "enterprise · set up with nmcli", "WPA · join", "hidden name"]);
        compare(rows.map(r => r.glyph), ["✓", "◆", "◇", "◆", "◆", "◆", "+"]);
        verify(rows[6].wifiOther);
        compare(rows[3].wifiNetwork.name, "Café Lumen");
        // Keys never collide with the other row's.
        compare(new Set(rows.map(r => r.key)).size, rows.length);
        compare(Wifi.entries(null, "", null).map(r => r.key), ["wifi-other"]);
    }

    // The join under way and the last failure show on their rows.
    function test_joining_and_failures() {
        const rows = Wifi.entries(networks, "Café Lumen", { "NETGEAR-71": "no password given" });
        compare(rows.find(r => r.label === "Café Lumen").hint, "joining…");
        compare(rows.find(r => r.label === "NETGEAR-71").hint, "no password given");
        const wpa3 = Wifi.entries([net("Attic", { security: "sae" })], "", {});
        compare(wpa3[0].hint, "WPA3 · join");
    }

    function test_what_enter_does() {
        const by = name => networks.find(n => n.name === name);
        compare(Wifi.action(by("Home")), "current");
        compare(Wifi.action(by("Office")), "saved");
        compare(Wifi.action(by("Lumen-Guest")), "open");
        compare(Wifi.action(net("x", { security: "owe" })), "open");
        compare(Wifi.action(by("Café Lumen")), "secret");
        compare(Wifi.action(net("x", { security: "wep" })), "secret");
        compare(Wifi.action(by("eduroam")), "enterprise");
    }

    // The oldest request not done, and the one a join waits for.
    function test_which_request() {
        const later = request({ id: 9, since: 20, ssid: "Attic" });
        compare(Wifi.pending([later, request()], {}).id, 4);
        compare(Wifi.pending([later, request()], { "4": true }).id, 9);
        compare(Wifi.pending([], {}), null);
        compare(Wifi.forJoin([vpn, later, request()], "Attic").id, 9);
        compare(Wifi.forJoin([vpn], "work"), null);
    }

    function test_prompt_words() {
        compare(Wifi.title(request()), "Password for Café Lumen");
        compare(Wifi.title(request({ retry: true })), "Wrong password for Café Lumen. Try again.");
        compare(Wifi.title(vpn), "VPN work needs a secret");
        compare(Wifi.title(request({ kind: "vpn", message: "Enter your code" })), "Enter your code");
        compare(Wifi.title(request({ kind: "8021x", ssid: "", connection: "Campus" })), "Sign in to Campus");
        compare(Wifi.placeholder(request(), 0), "Password");
        compare(Wifi.placeholder(vpn, 1), "One-time code (2 of 2)");
        compare(Wifi.placeholder(vpn, 5), "");
    }

    function test_keys() {
        compare(Wifi.keys(request(), 0, false), "Enter join  -  Tab show  -  Esc cancel");
        // While the screen is shared, nothing is shown.
        compare(Wifi.keys(request(), 0, true), "Enter join  -  Esc cancel");
        compare(Wifi.keys(vpn, 0, false), "Enter next  -  Esc cancel");
        compare(Wifi.keys(vpn, 1, false), "Enter send  -  Shift+Tab back  -  Tab show  -  Esc cancel");
    }

    function test_masking() {
        verify(Wifi.masked(request(), 0, false, false));
        verify(!Wifi.masked(request(), 0, true, false));
        verify(Wifi.masked(request(), 0, true, true), "shown, but the screen is shared");
        verify(!Wifi.masked(vpn, 0, false, false), "a username is not a secret");
        verify(!Wifi.masked(null, 0, false, false));
    }

    // Sent only with every field.
    function test_answer() {
        compare(Wifi.answer(request(), { psk: "hunter22" }), { id: 4, values: { psk: "hunter22" } });
        compare(Wifi.answer(request(), { psk: "" }), null);
        compare(Wifi.answer(vpn, { username: "caleb" }), null);
        compare(Wifi.answer(vpn, { username: "caleb", otp: "123456", extra: "x" }), { id: 7, values: { username: "caleb", otp: "123456" } });
    }
}
