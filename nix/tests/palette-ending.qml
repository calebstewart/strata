// The palette's power actions asking apps first (shell/palette/ending.js);
// run by nix/tests/palette-ending.nix. The holders are synthetic.
import QtQuick
import QtTest
import "../palette/ending.js" as Ending

TestCase {
    name: "PaletteEnding"

    function holder(app, reason, what, held) {
        return { id: "h-" + app, app: app, reason: reason, what: what, held: held, since: 0 };
    }

    // Ending the session asks apps; suspend and lock do not.
    function test_which_actions_ask() {
        verify(Ending.queries("logout"));
        verify(Ending.queries("reboot"));
        verify(Ending.queries("poweroff"));
        verify(!Ending.queries("suspend"));
        verify(!Ending.queries("lock"));
        compare(Ending.action("poweroff"), "poweroff");
        compare(Ending.action("suspend"), "suspend");
        compare(Ending.action("lock"), "");
    }

    // Only a held sleep inhibitor holds off suspend.
    function test_who_holds_off_suspend() {
        const awake = {
            holders: [
                holder("Files", "Copying 3 files", ["sleep", "shutdown"], true),
                holder("Celluloid", "Playing video", ["idle"], true),
                holder("Backup", "", ["sleep"], false)
            ]
        };
        compare(Ending.sleepHolders(awake).map(h => h.app), ["Files"]);
        compare(Ending.sleepHolders({}), []);
        compare(Ending.sleepHolders(null), []);
    }

    // Keeping awake is holding off the lock or suspend, not only logging out.
    function test_who_keeps_the_machine_awake() {
        const awake = {
            holders: [
                holder("Files", "Copying", ["sleep"], true),
                holder("Celluloid", "Playing video", ["idle", "shutdown"], true),
                holder("Chromium", "2 downloads", ["shutdown"], true),
                holder("Backup", "", ["idle"], false)
            ]
        };
        compare(Ending.awakeHolders(awake).map(h => h.app), ["Files", "Celluloid"]);
        compare(Ending.awakeHolders(null), []);
    }

    function test_the_row_names_who_asked() {
        compare(Ending.label([holder("Chromium", "2 downloads", ["shutdown"], true)]), "Chromium asked to finish first: 2 downloads");
        compare(Ending.label([holder("Chromium", "", ["shutdown"], true)]), "Chromium asked to finish first");
        compare(Ending.label([holder("Chromium", "", [], true), holder("Files", "", [], true)]), "2 apps asked to finish first");
    }

    function test_the_hint_says_what_enter_does() {
        compare(Ending.hint("logout", true, []), "asking apps…");
        compare(Ending.hint("logout", false, [holder("Chromium", "", [], true)]), "Enter again: log out anyway");
        compare(Ending.hint("poweroff", false, [holder("Chromium", "", [], true)]), "Enter again: power off anyway");
        compare(Ending.hint("suspend", false, [holder("Files", "", [], true)]), "Enter again: suspend anyway");
        compare(Ending.hint("reboot", false, []), "Enter again to confirm");
        compare(Ending.hint("", false, []), "Enter again to confirm");
    }
}
