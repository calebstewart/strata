// The palette's Permissions mode (shell/palette/permissions.js); run by
// nix/tests/palette-permissions.nix. The grants are synthetic, shaped as
// strata-core's permissions.list sends them.
import QtQuick
import QtTest
import "../palette/permissions.js" as Permissions

TestCase {
    name: "PalettePermissions"

    function grant(table, id, app, values, extra) {
        const tri = !["location", "inhibit"].includes(table);
        const ask = ["devices", "screenshot", "background", "wallpaper"].includes(table);
        return Object.assign({ table: table, id: id, app: app, values: values, settable: tri, ask: ask }, extra ?? {});
    }

    readonly property var camera: grant("devices", "camera", "org.mozilla.firefox", ["yes"])
    readonly property var hostCamera: grant("devices", "camera", "", ["ask"])
    readonly property var notifications: grant("notifications", "notification", "org.signal.Signal", ["no"])
    readonly property var location: grant("location", "location", "org.gnome.Maps", ["EXACT", "1700000000"])
    readonly property var odd: grant("devices", "speakers", "com.example.Odd", ["yes"])
    readonly property var names: ({ "org.mozilla.firefox": "Firefox", "org.signal.Signal": "Signal", "org.gnome.Maps": "" })

    // One row per app and permission, by app name; unsandboxed apps last.
    function test_rows() {
        const list = Permissions.entries([hostCamera, location, notifications, camera, odd], names, { "org.mozilla.firefox": "file:///ff.png" });
        compare(list.map(e => e.label), ["com.example.Odd · devices/speakers", "Firefox · Camera", "org.gnome.Maps · Location", "Signal · Notifications", "Unsandboxed apps · Camera"]);
        compare(list.map(e => e.kind), ["allowed", "allowed", "allowed", "denied", "ask"]);
        compare(list[1].key, "permission:devices/camera/org.mozilla.firefox");
        compare(list[1].icon, "file:///ff.png");
        compare(list[1].grant, camera);
        compare(list[1].appName, "Firefox");
        // A location's accuracy is its detail.
        compare(list[2].hint, "exact");
        compare(list[1].hint, "");
        // The empty id says, when selected, that it is every unsandboxed app.
        compare(list[4].glyph, "◇");
        compare(list[4].selectedHint, "every app not in a sandbox");
        compare(list[1].selectedHint, "");
        compare(Permissions.entries(null, names, {}), []);
    }

    // "ask" where the portal asks nobody again is allowed.
    function test_ask_where_ignored_reads_as_allowed() {
        const g = grant("notifications", "notification", "a", ["ask"]);
        compare(Permissions.state(g), "allowed");
        compare(Permissions.state(grant("location", "location", "a", ["NONE", "0"])), "denied");
        compare(Permissions.state(grant("inhibit", "inhibit", "a", ["logout", "idle"])), "allowed");
        compare(Permissions.detail(grant("inhibit", "inhibit", "a", ["logout", "idle"])), "logout, idle");
    }

    // Tab: allowed or ask to denied, denied to ask where the portal asks.
    function test_tab_never_allows() {
        compare(Permissions.next(camera), "no");
        compare(Permissions.next(hostCamera), "no");
        compare(Permissions.next(grant("devices", "camera", "a", ["no"])), "ask");
        compare(Permissions.next(notifications), null);
        compare(Permissions.next(grant("notifications", "notification", "a", ["yes"])), "no");
        compare(Permissions.next(location), null);
    }

    function test_footer() {
        compare(Permissions.footer(camera), "↑↓ choose  -  Tab deny  -  Shift+Del revoke  -  Esc back");
        compare(Permissions.footer(grant("devices", "camera", "a", ["no"])), "↑↓ choose  -  Tab ask every time  -  Shift+Del revoke  -  Esc back");
        compare(Permissions.footer(hostCamera), "↑↓ choose  -  Tab deny  -  Shift+Del revoke for every unsandboxed app  -  Esc back");
        compare(Permissions.footer(location), "↑↓ choose  -  Shift+Del revoke  -  Esc back");
        compare(Permissions.footer(null), "↑↓ choose  -  Esc back");
    }

    // Said only when something was taken from an app that may be using it.
    function test_notes() {
        compare(Permissions.note(camera, "no", names), "Denied. Firefox keeps what it already has open until it asks again.");
        compare(Permissions.note(camera, "remove", names), "Revoked. Firefox keeps what it already has open until it asks again.");
        compare(Permissions.note(grant("devices", "camera", "", ["yes"]), "remove", names), "Revoked. An unsandboxed app keeps what it already has open until it asks again.");
        compare(Permissions.note(hostCamera, "no", names), "");
        compare(Permissions.note(notifications, "remove", names), "");
    }

    function test_empty_text() {
        compare(Permissions.emptyText({ error: true }), "The permission store isn't answering");
        compare(Permissions.emptyText({ loading: true }), "");
        compare(Permissions.emptyText({ query: "x" }), "No matches");
        compare(Permissions.emptyText({}), "No app has been given or refused anything yet");
    }
}
