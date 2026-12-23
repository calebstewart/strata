pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// The palette's system actions: what each one runs, and whether it needs a
// second Enter first.
//
// These run from the shell, not the daemon: they are single logind/systemd
// commands with nothing to coordinate, and they must keep working when
// strata-core is down (a power menu that dies with the daemon is a trap).
//
// `confirm` marks the actions that cannot be taken back, or that destroy
// unsaved work: the palette makes the user press Enter a second time, and
// with strata-core up it first asks apps through the portal (#290), naming
// those that asked to finish first. Locking and suspending are harmless to
// repeat, so they run at once; but suspend takes a confirm too while an app
// holds it off (`confirmWhileHeld`), since logind would refuse it until
// "anyway" lets the app's inhibitor go.
//
// Suspend runs programs.strata.idle.suspendCommand (ShellConfig), the same
// command the idle timeout uses.

import Quickshell
import ".."

Singleton {
    readonly property var power: [
        {
            key: "lock",
            label: "Lock",
            extra: "lock screen session",
            hint: "loginctl lock-session auto",
            confirm: false,
            // "auto": see log out below.
            command: ["loginctl", "lock-session", "auto"]
        },
        {
            key: "suspend",
            label: "Suspend",
            extra: "sleep",
            hint: ShellConfig.suspendCommand,
            confirm: false,
            confirmWhileHeld: true,
            // A command line from the module option, so it goes through sh.
            command: ["sh", "-c", ShellConfig.suspendCommand]
        },
        {
            key: "reboot",
            label: "Reboot",
            extra: "restart",
            hint: "systemctl reboot",
            confirm: true,
            command: ["systemctl", "reboot"]
        },
        {
            key: "poweroff",
            label: "Power off",
            extra: "shut down shutdown",
            hint: "systemctl poweroff",
            confirm: true,
            command: ["systemctl", "poweroff"]
        },
        {
            key: "logout",
            label: "Log out",
            extra: "sign out exit session",
            hint: "loginctl terminate-session auto",
            confirm: true,
            // Ends the whole login session, and so Hyprland and everything
            // in it. The shell runs as a systemd user service, outside the
            // login session and without XDG_SESSION_ID, so "self" (the
            // caller's own session) does not exist for it; "auto" falls back
            // to the user's graphical session, as strata-lockd does.
            command: ["loginctl", "terminate-session", "auto"]
        }
    ]
}
