// The palette's Permissions mode (shell/palette/permissions.js); run by
// nix/tests/palette-permissions.nix. The grants are synthetic, shaped as
// strata-core's permissions.list sends them.
import QtQuick
import QtTest
import "../palette/permissions.js" as Permissions

TestCase {
    name: "PalettePermissions"

    function grant(table, id, app, values, extra) {
        const tri = !["location", "inhibit", "screencast", "remote-desktop", "input-capture"].includes(table);
        const ask = ["devices", "screenshot", "background", "wallpaper"].includes(table);
        return Object.assign({ table: table, id: id, app: app, values: values, settable: tri, ask: ask }, extra ?? {});
    }

    readonly property var camera: grant("devices", "camera", "org.mozilla.firefox", ["yes"])
    readonly property var hostCamera: grant("devices", "camera", "", ["ask"])
    readonly property var notifications: grant("notifications", "notification", "org.signal.Signal", ["no"])
    readonly property var location: grant("location", "location", "org.gnome.Maps", ["EXACT", "1700000000"])
    readonly property var odd: grant("devices", "speakers", "com.example.Odd", ["yes"])
    readonly property var names: ({ "org.mozilla.firefox": "Firefox", "org.signal.Signal": "Signal", "org.gnome.Maps": "" })

    // One row per app and permission, by app name; unidentified apps last.
    function test_rows() {
        const list = Permissions.entries([hostCamera, location, notifications, camera, odd], names, { "org.mozilla.firefox": "file:///ff.png" });
        compare(list.map(e => e.label), ["com.example.Odd · devices/speakers", "Firefox · Camera", "org.gnome.Maps · Location", "Signal · Notifications", "Unidentified apps · Camera"]);
        compare(list.map(e => e.kind), ["allowed", "allowed", "allowed", "denied", "ask"]);
        compare(list[1].key, "permission:devices/camera/org.mozilla.firefox");
        compare(list[1].icon, "file:///ff.png");
        compare(list[1].grant, camera);
        compare(list[1].appName, "Firefox");
        // A location's accuracy is its detail.
        compare(list[2].hint, "exact");
        compare(list[1].hint, "");
        // The empty id says, when selected, that it is shared.
        compare(list[4].glyph, "◇");
        compare(list[4].selectedHint, "shared by apps with no id");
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
        compare(Permissions.footer(hostCamera), "↑↓ choose  -  Tab deny  -  Shift+Del revoke for every unidentified app  -  Esc back");
        compare(Permissions.footer(location), "↑↓ choose  -  Shift+Del revoke  -  Esc back");
        compare(Permissions.footer(null), "↑↓ choose  -  Esc back");
    }

    // Said only when something was taken from an app that may be using it.
    function test_notes() {
        compare(Permissions.note(camera, "no", names), "Denied. Firefox keeps what it already has open until it asks again.");
        compare(Permissions.note(camera, "remove", names), "Revoked. Firefox keeps what it already has open until it asks again.");
        compare(Permissions.note(grant("devices", "camera", "", ["yes"]), "remove", names), "Revoked. An unidentified app keeps what it already has open until it asks again.");
        compare(Permissions.note(hostCamera, "no", names), "");
        compare(Permissions.note(notifications, "remove", names), "");
    }

    // External overlay tiles (#367): named by their label, Tab denies,
    // Shift+Del forgets; one named in Nix is fixed.
    function test_overlay_tiles() {
        const sync = grant("strata-tiles", "org.syncthing.Syncthing/sync", "org.syncthing.Syncthing", ["yes"], { label: "Sync" });
        const fan = grant("strata-tiles", "org.example.Fan/speed", "org.example.Fan", ["no"]);
        const nix = grant("strata-tiles", "org.example.Nix/a", "org.example.Nix", ["yes"], { settable: false, nix: true, label: "Nixed" });
        const off = grant("strata-tiles", "org.example.Off/a", "org.example.Off", ["no"], { settable: false, nix: true });
        const list = Permissions.entries([sync, fan, nix, off], { "org.syncthing.Syncthing": "Syncthing" }, {});
        compare(list.map(e => e.label), ["org.example.Fan · Overlay tile “speed”", "org.example.Nix · Overlay tile “Nixed”", "org.example.Off · Overlay tile “a”", "Syncthing · Overlay tile “Sync”"]);
        compare(list.map(e => e.kind), ["denied", "allowed", "denied", "allowed"]);
        compare(list.map(e => e.hint), ["", "set in Nix", "set in Nix", ""]);
        verify(list[3].extra.includes("overlay tile"));
        compare(Permissions.next(off), null);
        compare(Permissions.footer(off), "↑↓ choose  -  Esc back");
        compare(Permissions.next(sync), "no");
        compare(Permissions.next(fan), null);
        compare(Permissions.next(nix), null);
        compare(Permissions.footer(sync), "↑↓ choose  -  Tab deny  -  Shift+Del forget  -  Esc back");
        compare(Permissions.footer(nix), "↑↓ choose  -  Esc back");
        compare(Permissions.note(sync, "no", {}), "Denied. The tile leaves the overlay.");
        compare(Permissions.note(sync, "remove", {}), "Forgotten. The tile asks again when its app next offers it.");
    }

    // An app's palette commands (#524): named by the app, Tab denies,
    // Shift+Del forgets; one named in Nix is fixed.
    // An app's urgent badge pulse (#561): one id, an entry per app.
    function test_badge_attention() {
        const app = "org.telegram.desktop";
        // The id's label is whichever app was answered last: never used.
        const g = grant("strata-attention", "urgent", app, ["yes"], { label: "Signal" });
        const names = { "org.telegram.desktop": "Telegram" };
        const e = Permissions.entries([g], names, {})[0];
        compare(e.label, "Telegram · Asking for your attention");
        compare(Permissions.entries([g], {}, {})[0].label, "org.telegram.desktop · Asking for your attention");
        compare(e.kind, "allowed");
        compare(Permissions.next(g), "no");
        compare(Permissions.next(grant("strata-attention", "urgent", app, ["no"], { label: "Telegram" })), null);
        compare(Permissions.footer(g), "↑↓ choose  -  Tab deny  -  Shift+Del forget  -  Esc back");
        compare(Permissions.note(g, "no", names), "Denied. Telegram’s badge stops pulsing.");
    }

    // An app's Projects1 grant (#554): one id, an entry per app.
    function test_projects_grant() {
        const app = "dev.zed.Zed";
        const g = grant("strata-projects", "projects", app, ["yes"]);
        const names = { "dev.zed.Zed": "Zed" };
        const e = Permissions.entries([g], names, {})[0];
        compare(e.label, "Zed · Projects");
        compare(e.kind, "allowed");
        compare(Permissions.next(g), "no");
        compare(Permissions.next(grant("strata-projects", "projects", app, ["no"])), null);
        compare(Permissions.footer(g), "↑↓ choose  -  Tab deny  -  Shift+Del forget  -  Esc back");
        compare(Permissions.note(g, "no", names), "Denied. Zed no longer sees your projects.");
        compare(Permissions.note(g, "remove", names), "Forgotten. Zed asks again the next time it looks.");
    }

    // An app's Share1 grant (#574): one id, an entry per app.
    function test_share_grant() {
        const app = "org.signal.Signal";
        const g = grant("strata-share", "share", app, ["yes"]);
        const names = { "org.signal.Signal": "Signal" };
        const e = Permissions.entries([g], names, {})[0];
        compare(e.label, "Signal · Share targets");
        compare(e.kind, "allowed");
        compare(Permissions.next(g), "no");
        compare(Permissions.footer(g), "↑↓ choose  -  Tab deny  -  Shift+Del forget  -  Esc back");
        compare(Permissions.note(g, "no", names), "Denied. Signal leaves Send to….");
        compare(Permissions.note(g, "remove", names), "Forgotten. Signal asks again the next time it offers targets.");
    }

    function test_palette_commands() {
        const app = "org.example.Backup";
        const c = grant("strata-commands", app, app, ["yes"], { label: "Backup" });
        const no = grant("strata-commands", app, app, ["no"], { label: "Backup" });
        const nix = grant("strata-commands", app, app, ["no"], { settable: false, nix: true });
        const e = Permissions.entries([c], {}, {})[0];
        compare(e.label, "Backup · Palette commands");
        compare(Permissions.entries([c], { "org.example.Backup": "Pika Backup" }, {})[0].label, "Pika Backup · Palette commands");
        compare(Permissions.entries([grant("strata-commands", app, app, ["yes"])], {}, {})[0].label, "org.example.Backup · Palette commands");
        compare(e.kind, "allowed");
        compare(e.hint, "");
        verify(e.extra.includes("palette commands"));
        compare(Permissions.next(c), "no");
        compare(Permissions.next(no), null);
        compare(Permissions.footer(c), "↑↓ choose  -  Tab deny  -  Shift+Del forget  -  Esc back");
        compare(Permissions.footer(no), "↑↓ choose  -  Shift+Del forget  -  Esc back");
        const n = Permissions.entries([nix], {}, {})[0];
        compare(n.kind, "denied");
        compare(n.hint, "set in Nix");
        compare(Permissions.footer(nix), "↑↓ choose  -  Esc back");
        compare(Permissions.next(nix), null);
        compare(Permissions.note(c, "remove", {}), "Forgotten. Backup asks again the next time it adds commands.");
        compare(Permissions.note(c, "no", {}), "Denied. Backup’s commands leave the palette.");
        compare(Permissions.note(no, "remove", {}), "");
        // A tile's label is the tile's, not the app's.
        const tile = grant("strata-tiles", "org.example.Fan/speed", "org.example.Fan", ["yes"], { label: "Speed" });
        compare(Permissions.entries([tile], {}, {})[0].label, "org.example.Fan · Overlay tile “Speed”");
    }

    // Set in Nix (#521): a portal's grant is fixed, and a `no` is denied.
    function test_nix_portal_grants() {
        const no = grant("devices", "camera", "com.example.App", ["no"], { settable: false, nix: true });
        const yes = grant("devices", "camera", "com.example.App", ["yes"], { settable: false, nix: true });
        const notes = grant("notifications", "notification", "com.example.App", ["yes"], { settable: false, nix: true });
        for (const g of [no, yes, notes]) {
            const e = Permissions.entries([g], names, {})[0];
            compare(e.kind, g.values[0] === "no" ? "denied" : "allowed");
            compare(e.hint, "set in Nix");
        }
        compare(Permissions.next(no), null);
        compare(Permissions.next(yes), null);
        compare(Permissions.footer(no), "↑↓ choose  -  Esc back");
        compare(Permissions.footer(yes), "↑↓ choose  -  Esc back");
    }

    // A share made with "don't ask again" (#340): what it shares when the
    // backend's data said, the table otherwise; revoke only.
    function test_restore_tokens() {
        const window = grant("screencast", "a1b2", "org.mozilla.firefox", ["yes"], { detail: { kind: "window", name: "firefox" } });
        const plain = grant("screencast", "c3d4", "org.mozilla.firefox", ["yes"]);
        const remote = grant("remote-desktop", "e5f6", "com.example.Remote", ["yes"]);
        const capture = grant("input-capture", "g7h8", "com.example.Barrier", ["yes"]);
        const list = Permissions.entries([window, plain, remote, capture], names, {});
        compare(list.map(e => e.label), ["com.example.Barrier · Input capture, without asking", "com.example.Remote · Remote desktop, without asking", "Firefox · Screen share, without asking", "Firefox · Window share, without asking"]);
        compare(list.map(e => e.kind), ["allowed", "allowed", "allowed", "allowed"]);
        compare(list.map(e => e.hint), ["", "", "", "firefox"]);
        compare(list[3].key, "permission:screencast/a1b2/org.mozilla.firefox");
        verify(list[2].extra.includes("screencast restore token"));
        compare(Permissions.what(grant("screencast", "x", "a", ["yes"], { detail: { kind: "screen", name: "DP-1" } })), "Screen share, without asking");
        compare(Permissions.what(grant("screencast", "x", "a", ["yes"], { detail: { kind: "region", name: "DP-1" } })), "Region share, without asking");
        compare(Permissions.what(grant("screencast", "x", "a", ["yes"], { detail: { kind: "unknown", name: "?" } })), "Screen share, without asking");
        compare(Permissions.next(window), null);
        compare(Permissions.footer(window), "↑↓ choose  -  Shift+Del revoke  -  Esc back");
        compare(Permissions.note(window, "remove", names), "Revoked. Firefox keeps what it already has open until it asks again.");
        // An unidentified app's token is that one app's, not every one's.
        const host = grant("screencast", "i9j0", "", ["yes"], { detail: { kind: "screen", name: "DP-1" } });
        const row = Permissions.entries([host], names, {})[0];
        compare(row.label, "Unidentified app · Screen share, without asking");
        compare(row.selectedHint, "");
        compare(row.glyph, "◇");
        compare(Permissions.footer(host), "↑↓ choose  -  Shift+Del revoke  -  Esc back");
        compare(Permissions.note(host, "remove", names), "Revoked. An unidentified app keeps what it already has open until it asks again.");
        // A window with no class: no name beside it.
        compare(Permissions.detail(grant("screencast", "k1", "a", ["yes"], { detail: { kind: "window", name: "" } })), "");
    }

    // A denial binds a sandboxed app. A host app can go round it, so its row
    // says so, but not on what is strata's own to withhold.
    function test_denied_host_apps_are_not_enforced() {
        const hint = g => Permissions.entries([g], { "discord": "Discord" }, {})[0].hint;
        const of = (table, id, values, sandbox, extra) => grant(table, id, "discord", values, Object.assign({ sandbox: sandbox }, extra ?? {}));
        compare(hint(of("devices", "camera", ["no"], "no")), "not enforced");
        compare(hint(of("devices", "camera", ["no"], "unknown")), "not enforced");
        compare(hint(of("devices", "camera", ["no"], "yes")), "");
        compare(hint(of("devices", "camera", ["yes"], "no")), "");
        compare(hint(of("devices", "camera", ["ask"], "no")), "");
        compare(hint(of("strata-projects", "projects", ["no"], "no")), "not enforced");
        for (const [table, id] of [["strata-tiles", "discord/a"], ["strata-commands", "discord"], ["strata-attention", "urgent"], ["strata-share", "share"]])
            compare(hint(of(table, id, ["no"], "no")), "");
        const nix = { settable: false, nix: true };
        compare(hint(of("devices", "camera", ["no"], "no", nix)), "set in Nix · not enforced");
        compare(hint(of("devices", "camera", ["yes"], "no", nix)), "set in Nix");
        const all = grant("devices", "camera", "", ["no"], { sandbox: "no" });
        compare(Permissions.entries([all], {}, {})[0].selectedHint, "not enforced · shared by apps with no id");
    }

    // Denying a host app says what the denial is worth.
    function test_notes_for_host_apps() {
        const n = (table, id, app, sandbox, change) => Permissions.note(grant(table, id, app, ["yes"], { sandbox: sandbox }), change, { "discord": "Discord" });
        compare(n("devices", "camera", "discord", "no", "no"), "Denied when it asks. Discord isn’t sandboxed, so it could still use the camera directly.");
        compare(n("strata-projects", "projects", "discord", "no", "no"), "Denied when it asks. Discord isn’t sandboxed, so it could still find your projects itself.");
        compare(n("gamemode", "gamemode", "discord", "no", "no"), "Denied when it asks. Discord isn’t sandboxed, so it could still go around this.");
        compare(n("devices", "camera", "", "no", "no"), "Denied when it asks. Unidentified apps aren’t sandboxed, so they could still use the camera directly.");
        // Not known to be a host app: nothing is claimed of it.
        compare(n("devices", "camera", "discord", "unknown", "no"), "Denied. Discord keeps what it already has open until it asks again.");
        compare(n("devices", "camera", "discord", "yes", "no"), "Denied. Discord keeps what it already has open until it asks again.");
        compare(n("devices", "camera", "discord", "no", "remove"), "Revoked. Discord keeps what it already has open until it asks again.");
        compare(n("strata-share", "share", "discord", "no", "no"), "Denied. Discord leaves Send to….");
    }

    // The portal records a host app's use of the location as an answer.
    function test_host_location_was_never_asked() {
        const g = (values, sandbox) => grant("location", "location", "firefox", values, { sandbox: sandbox });
        const row = v => Permissions.entries([v], { "firefox": "Firefox" }, {})[0];
        const host = row(g(["EXACT", "1700000000"], "no"));
        compare([host.kind, host.hint], ["used", "never asked"]);
        const flatpak = row(g(["EXACT", "1700000000"], "yes"));
        compare([flatpak.kind, flatpak.hint], ["allowed", "exact"]);
        const gone = row(g(["EXACT", "1700000000"], "unknown"));
        compare([gone.kind, gone.hint], ["allowed", "exact"]);
        const none = row(g(["NONE", "0"], "no"));
        compare([none.kind, none.hint], ["denied", "not enforced"]);
        verify(Permissions.note(g(["EXACT", "1"], "no"), "remove", {}).startsWith("Forgotten. Apps outside a sandbox aren’t asked"));
    }

    function test_empty_text() {
        compare(Permissions.emptyText({ error: true }), "The permission store isn't answering");
        compare(Permissions.emptyText({ loading: true }), "");
        compare(Permissions.emptyText({ query: "x" }), "No matches");
        compare(Permissions.emptyText({}), "No app has been given or refused anything yet");
    }
}
