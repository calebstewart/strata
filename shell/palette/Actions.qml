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
// unsaved work: the palette makes the user press Enter a second time.
// Locking and suspending are harmless to repeat, so they run at once.

import Quickshell

Singleton {
    readonly property var power: [
        {
            key: "lock",
            label: "Lock",
            extra: "lock screen session",
            hint: "loginctl lock-session",
            confirm: false,
            command: ["loginctl", "lock-session"]
        },
        {
            key: "suspend",
            label: "Suspend",
            extra: "sleep",
            hint: "systemctl suspend",
            confirm: false,
            command: ["systemctl", "suspend"]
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
            hint: "loginctl terminate-session",
            confirm: true,
            // Ends the whole login session, and so Hyprland and everything
            // in it. "self" is logind's alias for the caller's own session.
            command: ["loginctl", "terminate-session", Quickshell.env("XDG_SESSION_ID") || "self"]
        }
    ]
}
