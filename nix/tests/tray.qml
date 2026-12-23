// The system tray (shell/tray/tray.js); run by nix/tests/tray.nix. The
// parts are synthetic, shaped as strata-core's `tray` and `background`
// parts are (docs/protocol.md).
import QtQuick
import QtTest
import "../tray/tray.js" as Tray

TestCase {
    name: "Tray"

    function item(id, extra) {
        return Object.assign({ id: id, appId: "", itemId: "", title: "", tooltip: "", status: "active", icon: "", iconFallback: "", hasMenu: true, itemIsMenu: false, menuRevision: 0 }, extra ?? {});
    }

    readonly property var discord: item(":1.5/StatusNotifierItem", { appId: "com.discordapp.Discord", itemId: "discord", title: "Discord", tooltip: "Discord · 2 mentions", status: "needsAttention", icon: "data:image/png;base64,AA" })
    readonly property var nm: item(":1.9/org/ayatana/NotificationItem/nm", { itemId: "nm-applet", title: "Network", tooltip: "Network", icon: "theme:nm-signal-75" })
    readonly property var steam: item(":1.7/StatusNotifierItem", { appId: "steam", itemId: "steam", title: "Steam", hasMenu: false })
    readonly property var quiet: item(":1.8/StatusNotifierItem", { itemId: "quiet", title: "Quiet", status: "passive" })
    readonly property var tray: ({ server: "owned", items: [nm, steam, discord, quiet] })
    readonly property var background: ({ apps: [
            { appId: "org.gnome.Fractal", instance: "11", message: "Syncing 3 rooms", stopping: false },
            { appId: "com.discordapp.Discord", instance: "12", message: "", stopping: false }
        ] })
    readonly property var names: ({ "com.discordapp.Discord": "Discord", "org.gnome.Fractal": "Fractal", "steam": "" })

    // One chip per app: attention first, the tray's order, then apps only
    // in the background; passive items left out.
    function test_chips() {
        const chips = Tray.chips(tray, background, true, [], names);
        compare(chips.map(c => c.name), ["Discord", "Network", "Steam", "Fractal"]);
        compare(chips[0].attention, true);
        compare(chips[0].background.instance, "12");
        compare(chips[0].text, "2 mentions");
        compare(chips[1].text, "");
        compare(chips[3].tray, null);
        compare(chips[3].text, "in the background · Syncing 3 rooms");
        compare(Tray.chips(tray, background, false, [], names), []);
        compare(Tray.chips(undefined, undefined, true, [], {}), []);
    }

    function test_hidden_items_stay_out_of_the_box() {
        const chips = Tray.chips(tray, background, true, ["NM-APPLET", "com.discordapp.discord"], names);
        // Discord's tray item is hidden; its background app is not.
        compare(chips.map(c => c.name), ["Steam", "Fractal", "Discord"]);
        compare(chips[2].tray, null);
        compare(chips[2].text, "in the background");
    }

    function test_a_background_message_and_stopping() {
        const bg = { apps: [{ appId: "com.discordapp.Discord", instance: "12", message: "Voice connected", stopping: false }] };
        compare(Tray.chips(tray, bg, true, [], names)[0].text, "Voice connected");
        bg.apps[0].stopping = true;
        compare(Tray.chips(tray, bg, true, [], names)[0].text, "Stopping…");
    }

    function test_lines() {
        const chips = Tray.chips(tray, background, true, [], names);
        const lines = Tray.lines(chips, 3);
        compare(lines.length, 2);
        compare(lines[0].chips.length, 3);
        compare(lines[1].chips.map(c => c.name), ["Fractal"]);
        compare(lines[0].key, chips[0].key);
        compare(Tray.lines([], 3), []);
    }

    function test_icons() {
        const themed = n => "file:///icons/" + n + ".svg";
        compare(Tray.iconUrl("theme:nm-signal-75", themed), "file:///icons/nm-signal-75.svg");
        compare(Tray.iconUrl("data:image/png;base64,AA", themed), "data:image/png;base64,AA");
        compare(Tray.iconUrl("", themed), "");
        compare(Tray.iconUrl(undefined, themed), "");
    }

    // Every item, passive ones too, and a menu entry for those with one.
    function test_palette_entries() {
        const list = Tray.paletteEntries(tray, true, names, i => "icon:" + i.itemId);
        compare(list.map(e => e.label), ["Network", "Network menu…", "Steam", "Discord", "Discord menu…", "Quiet", "Quiet menu…"]);
        compare(list[0].kind, "tray");
        compare(list[0].icon, "icon:nm-applet");
        compare(list[0].key, "tray:nm-applet");
        compare(list[1].trayMenu, { id: nm.id, name: "Network" });
        compare(list[3].hint, "needs attention");
        compare(list[3].trayItem.id, discord.id);
        verify(list[3].extra.includes("com.discordapp.Discord"));
        compare(Tray.paletteEntries(tray, false, names, i => ""), []);
    }

    readonly property var menu: [
        { id: 1, label: "Open Discord", enabled: true, toggle: "", checked: false, separator: false, icon: "", children: [] },
        { id: 2, label: "Mute", enabled: true, toggle: "checkmark", checked: true, separator: false, icon: "", children: [] },
        { id: 3, label: "", enabled: true, toggle: "", checked: false, separator: true, icon: "", children: [] },
        { id: 5, label: "Status", enabled: true, toggle: "", checked: false, separator: false, icon: "", children: [
                { id: 6, label: "Online", enabled: true, toggle: "radio", checked: true, separator: false, icon: "", children: [] },
                { id: 7, label: "Invisible", enabled: false, toggle: "radio", checked: false, separator: false, icon: "", children: [] }
            ] },
        { id: 8, label: "Quit Discord", enabled: true, toggle: "", checked: false, separator: false, icon: "", children: [] }
    ]

    function test_menu_rows() {
        const rows = Tray.menuRows(menu, "", null);
        compare(rows.map(r => r.entry.label), ["Open Discord", "Mute", "Status", "Quit Discord"]);
        compare(rows[1].entry.glyph, "✓");
        compare(rows[2].entry.hint, "›");
        compare(Tray.menuRows(menu, "qui", null).map(r => r.entry.label), ["Quit Discord"]);
        const withStop = Tray.menuRows(menu, "", { instance: "12", stopping: false });
        compare(withStop[withStop.length - 1].entry.label, "Stop");
        compare(withStop[withStop.length - 1].entry.stopInstance, "12");
        compare(Tray.menuRows([], "", { instance: "11", stopping: true })[0].entry.hint, "stopping…");
        compare(Tray.menuRows(menu, "mute", { instance: "12" }).map(r => r.entry.label), ["Mute"]);
    }

    function test_submenus() {
        // strata-core reads a submenu as its own level.
        const rows = Tray.menuRows(menu[3].children, "", null);
        compare(rows.map(r => r.entry.glyph), ["●", "○"]);
        compare(rows[1].entry.hint, "unavailable");
        compare(Tray.crumbs("Discord", [{ id: 5, label: "Status" }]), "Discord › Status");
        compare(Tray.crumbs("Discord", []), "Discord");
        // One the app fills in when shown: a submenu before it has children.
        const lazy = { id: 9, label: "Later", enabled: true, toggle: "", checked: false, separator: false, icon: "", submenu: true, children: [] };
        const row = Tray.menuRows([lazy], "", null)[0].entry;
        compare(row.hint, "›");
        compare(Tray.choice(row), "open");
    }

    // Two items with the same Id (Electron's) get keys of their own.
    function test_palette_keys_are_unique() {
        const a = item(":1.20/StatusNotifierItem", { itemId: "chrome_status_icon_1", title: "Slack" });
        const b = item(":1.21/StatusNotifierItem", { itemId: "chrome_status_icon_1", title: "Discord" });
        const keys = Tray.paletteEntries({ items: [a, b, steam] }, true, {}, i => "").map(e => e.key);
        compare(keys, ["tray:chrome_status_icon_1@:1.20/StatusNotifierItem", "tray-menu:chrome_status_icon_1@:1.20/StatusNotifierItem", "tray:chrome_status_icon_1@:1.21/StatusNotifierItem", "tray-menu:chrome_status_icon_1@:1.21/StatusNotifierItem", "tray:steam"]);
    }

    function test_choice() {
        const rows = Tray.menuRows(menu, "", { instance: "12" });
        compare(Tray.choice(rows[0].entry), "choose");
        compare(Tray.choice(rows[2].entry), "open");
        compare(Tray.choice(rows[rows.length - 1].entry), "stop");
        const disabled = Tray.menuRows(menu[3].children, "", null)[1].entry;
        compare(Tray.choice(disabled), "");
    }
}
