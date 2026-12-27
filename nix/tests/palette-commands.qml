// The palette's rows for apps' commands (shell/palette/commands.js); run by
// nix/tests/palette-commands.nix. The `commands` part is synthetic, shaped as
// strata-core sends it (crates/strata-core/src/commands).
import QtQuick
import QtTest
import "../palette/commands.js" as Commands

TestCase {
    name: "PaletteCommands"

    function command(app, appName, id, label, extra) {
        return Object.assign({ key: app + "/" + id, app: app, appName: appName, id: id, label: label, keywords: "", hint: "", glyph: "", glyphPath: "", icon: "", enabled: true, opens: false, nix: false }, extra ?? {});
    }

    readonly property var run: command("org.a.A", "Ay", "run", "Back up now", { keywords: "backup copy", hint: "Ctrl+B", glyph: "check", glyphPath: "M0 0L1 1", icon: "drive-harddisk" })
    readonly property var view: command("org.a.A", "Ay", "view", "Open view", { opens: true })
    readonly property var off: command("org.b.B", "Bee", "z", "Z", { enabled: false })
    readonly property var part: ({ server: "owned", commands: [run, view, off] })

    function test_rows() {
        const rows = Commands.rows(part, null, null);
        compare(rows.map(r => r.key), ["org.a.A/run", "org.a.A/view", "org.b.B/z"]);
        compare(rows[0].kind, "command");
        compare(rows[0].label, "Ay: Back up now");
        compare(rows[1].label, "Ay: Open view…");
        compare(rows[0].extra, "backup copy");
        compare(rows[0].hint, "Ctrl+B");
        compare(rows[0].glyphName, "check");
        compare(rows[0].glyphPath, "M0 0L1 1");
        // `glyph` is one character the row prints as text: never a name.
        compare(rows[0].glyph, undefined);
        compare(rows[0].command, run);
        compare(rows[2].glyphName, "");
        compare(Commands.rows(null, null, null), []);
        compare(Commands.rows(undefined, null, null), []);
        compare(Commands.rows({ server: "owned" }, null, null), []);
    }

    function test_icons() {
        const themeIcon = n => n === "drive-harddisk" ? "file:///d.png" : "";
        const appIcon = a => a === "org.b.B" ? "file:///b.png" : "";
        // The command's own icon wins.
        compare(Commands.rows(part, themeIcon, appIcon)[0].icon, "file:///d.png");
        // One the theme lacks falls back to the app's, as does none at all.
        const missing = command("org.b.B", "Bee", "m", "M", { icon: "nope" });
        compare(Commands.rows({ commands: [missing] }, themeIcon, appIcon)[0].icon, "file:///b.png");
        compare(Commands.rows(part, themeIcon, appIcon)[2].icon, "file:///b.png");
        // No app icon either: the row shows a glyph or a letter.
        compare(Commands.rows(part, themeIcon, appIcon)[1].icon, "");
        compare(Commands.rows(part, null, null)[0].icon, "");
    }

    function test_disabled() {
        const rows = Commands.rows(part, null, null);
        compare(rows.map(r => r.disabled), [false, false, true]);
        compare(rows.map(r => Commands.available(r)), [true, true, false]);
    }

    function test_plain_text() {
        const odd = command("org.a.A", "A&B", "x", "<b>x</b> & <img src=y>");
        compare(Commands.rows({ commands: [odd] }, null, null)[0].label, "A&B: <b>x</b> & <img src=y>");
        // An empty app name is the app id.
        compare(Commands.rows({ commands: [command("org.a.A", "", "x", "X")] }, null, null)[0].label, "org.a.A: X");
        compare(Commands.markup("<a&", [], "#fff"), "&lt;a&amp;");
        compare(Commands.markup("<a&", [0, 2], "#fff"), "<font color=\"#fff\"><b>&lt;</b></font>a<font color=\"#fff\"><b>&amp;</b></font>");
        compare(Commands.markup(undefined, [], "#fff"), "");
    }
}
