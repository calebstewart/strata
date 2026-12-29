// The palette's badges mode (shell/palette/badgelist.js, #563); run by
// nix/tests/palette-badges.nix. The part is shaped as strata-core's
// `badges` part is (docs/protocol.md).
import QtQuick
import QtTest
import "../palette/badgelist.js" as BadgeRows

TestCase {
    name: "PaletteBadges"

    function badge(app, name, extra) {
        return Object.assign({ app: app, name: name, count: null, progress: null, urgent: false, urgentApproval: null, pulse: false, since: 1, urgentSince: null }, extra ?? {});
    }

    readonly property var chat: badge("org.telegram.desktop", "Telegram", { count: 3, urgent: true, urgentApproval: "approved", pulse: true, urgentSince: 5 })
    readonly property var mail: badge("thunderbird", "Thunderbird", { count: 1200 })
    readonly property var fox: badge("firefox", "Firefox", { progress: 0.644 })
    readonly property var nameless: badge("im.riot.Riot", "", { urgent: true, urgentApproval: "pending" })
    readonly property var part: ({ server: "owned", badges: [chat, mail, fox, nameless] })

    // One row per badge, in the part's order (those that pulse first).
    function test_rows() {
        const rows = BadgeRows.entries(part, { firefox: "file:///fox.png" });
        compare(rows.map(r => r.label), ["Telegram", "Thunderbird", "Firefox", "im.riot.Riot"]);
        // Kind "app", the word the row shows; a key of their own, so no
        // app row's frecency reorders them.
        compare(rows.map(r => r.kind), ["app", "app", "app", "app"]);
        compare(rows.map(r => r.key), ["badge:org.telegram.desktop", "badge:thunderbird", "badge:firefox", "badge:im.riot.Riot"]);
        compare(rows.map(r => r.badgeApp), ["org.telegram.desktop", "thunderbird", "firefox", "im.riot.Riot"]);
        // The app id matches too, as `extra`.
        compare(rows[0].extra, "org.telegram.desktop");
        compare(rows[2].icon, "file:///fox.png");
        compare(rows[0].icon, "");
        // The progress is the hint; the badge itself is drawn as the pill.
        compare(rows[2].hint, "64%");
        compare(rows[0].hint, "");
        verify(rows[0].badge === chat);
    }

    function test_no_part() {
        compare(BadgeRows.entries(null, {}), []);
        compare(BadgeRows.entries({ server: "owned" }, null), []);
        // A badge with no app id is no row.
        compare(BadgeRows.entries({ badges: [badge("", "Ghost")] }, {}), []);
    }

    function test_keys_and_empty() {
        compare(BadgeRows.keys({ rows: 3, from: "overlay" }), "↑↓ choose  -  Enter focus or launch  -  Esc close");
        compare(BadgeRows.keys({ rows: 0, from: "overlay" }), "Esc close");
        compare(BadgeRows.keys({ rows: 2, from: "palette" }), "↑↓ choose  -  Enter focus or launch  -  Esc back");
        compare(BadgeRows.emptyText({ query: "" }), "No badges");
        compare(BadgeRows.emptyText({ query: "zoom" }), "No matches");
    }
}
