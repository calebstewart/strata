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
        // Agent sessions working, which hold suspend off.
        const session = (app) => Object.assign(holder(app, "", ["sleep"], true), { source: "agent" });
        compare(Ending.label([session("fix-lid-switch")]), "fix-lid-switch is working");
        compare(Ending.label([session("a"), session("b")]), "2 sessions are working");
        compare(Ending.label([session("a"), holder("Files", "", ["sleep"], true)]), "2 holders asked to finish first");
    }

    function test_the_hint_says_what_enter_does() {
        compare(Ending.hint("logout", true, []), "asking apps…");
        compare(Ending.hint("logout", false, [holder("Chromium", "", [], true)]), "Enter again: log out anyway");
        compare(Ending.hint("poweroff", false, [holder("Chromium", "", [], true)]), "Enter again: power off anyway");
        compare(Ending.hint("suspend", false, [holder("Files", "", [], true)]), "Enter again: suspend anyway");
        compare(Ending.hint("reboot", false, []), "Enter again to confirm");
        compare(Ending.hint("", false, []), "Enter again to confirm");
    }

    function from(source, app, what) {
        return Object.assign(holder(app, "", what, true), { source: source });
    }

    // Shutting down is held off by logind holders strata-core does not own
    // too (#491): a script under systemd-inhibit, a ScreenSaver caller.
    // The portal's own come through query-end and are left out here.
    function test_logind_holders_hold_off_shutting_down() {
        const awake = {
            holders: [
                from("logind", "restic", ["sleep", "shutdown"]),
                from("logind", "updatedb", ["idle"]),
                from("screensaver", "Chromium", ["idle"]),
                holder("Files", "Copying 3 files", ["shutdown"], true),
                Object.assign(from("logind", "Old", ["shutdown"]), { held: false })
            ]
        };
        compare(Ending.shutdownHolders(awake).map(h => h.app), ["restic"]);
        compare(Ending.shutdownHolders(null), []);
        // A logind sleep holder holds off suspend as a portal one does.
        compare(Ending.sleepHolders(awake).map(h => h.app), ["restic"]);
    }

    // The query-end askers first; a logind holder of the same app shows once.
    function test_askers_merge_by_app() {
        const askers = [holder("Chromium", "2 downloads", ["shutdown"], true)];
        const merged = Ending.mergeAskers(askers, [from("logind", "chromium", ["shutdown"]), from("logind", "restic", ["shutdown"])]);
        compare(merged.map(h => h.app), ["Chromium", "restic"]);
        compare(merged[0].reason, "2 downloads");
        compare(Ending.mergeAskers(null, []), []);
    }

    // Anyway past a holder strata-core cannot let go asks logind to ignore
    // inhibitors; with only its own, the command is as it was.
    function test_anyway_ignores_foreign_inhibitors() {
        const own = [holder("Files", "", ["sleep"], true)];
        const foreign = [from("logind", "restic", ["sleep"])];
        compare(Ending.anywayCommand(["systemctl", "reboot"], own), ["systemctl", "reboot"]);
        compare(Ending.anywayCommand(["systemctl", "reboot"], []), ["systemctl", "reboot"]);
        compare(Ending.anywayCommand(["systemctl", "reboot"], foreign), ["systemctl", "reboot", "--check-inhibitors=no"]);
        compare(Ending.anywayCommand(["systemctl", "poweroff"], own.concat(foreign)), ["systemctl", "poweroff", "--check-inhibitors=no"]);
        compare(Ending.anywayCommand(["sh", "-c", "systemctl suspend"], foreign), ["sh", "-c", "systemctl suspend --check-inhibitors=no"]);
        compare(Ending.anywayCommand(["sh", "-c", " systemctl suspend-then-hibernate "], foreign), ["sh", "-c", "systemctl suspend-then-hibernate --check-inhibitors=no"]);
        // Anything else is not ours to rewrite.
        compare(Ending.anywayCommand(["sh", "-c", "my-suspend && systemctl suspend"], foreign), ["sh", "-c", "my-suspend && systemctl suspend"]);
        compare(Ending.anywayCommand(["loginctl", "terminate-session", "auto"], foreign), ["loginctl", "terminate-session", "auto"]);
    }

    // A rewritten "anyway" reports a refusal; an unchanged one runs as is.
    function test_reporting_refusal() {
        const foreign = [from("logind", "restic", ["shutdown"])];
        const plain = ["systemctl", "reboot"];
        compare(Ending.reportingRefusal(plain, plain, "reboot", []), plain);
        const wrapped = Ending.reportingRefusal(plain, Ending.anywayCommand(plain, foreign), "reboot", foreign);
        compare(wrapped.slice(0, 4), ["env", "STRATA_TITLE=Reboot refused", "STRATA_BODY=logind refused: held by restic", "sh"]);
        compare(wrapped.slice(-3), ["systemctl", "reboot", "--check-inhibitors=no"]);
        verify(wrapped[5].includes("busctl --user call org.freedesktop.Notifications"));
    }
}
