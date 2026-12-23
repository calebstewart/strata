pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// The notification centre's state (#105): whether the drawer is open, on
// which screen, and which app it should scroll to. Drawer.qml draws it;
// this is what everything else talks to.
//
//   NotificationCentre.show("app:Signal")   // open, scrolled to a group ("": the top)
//   NotificationCentre.toggle()         // the bind (Mod+N)
//   NotificationCentre.live             // transient toasts up (from Toasts)
//
// From outside the shell: `quickshell ipc call notifications toggle`
// (`open`, `close`), which is what the `notifications` bind runs (see
// nix/hm/notifications.nix).
//
// While the drawer is open, toasts do not show: Toasts hides its window and
// the drawer shows the notifications instead. Every notification but a
// transient one is in the history, which the drawer lists, so it shows there
// live; transient ones (never stored) are handed over in `live` and shown
// at the top of the drawer under "Now". Nothing is held back or replayed:
// the daemon routes and times toasts as always, and a toast still up when
// the drawer closes (a critical one, an agent's request) shows again.
import Quickshell
import Quickshell.Io
import QtQuick
import ".."

Singleton {
    id: root

    property bool open: false
    // The screen the drawer is on: the focused one, chosen when it opens.
    property var screen: null
    // The group to scroll to when it opens (`group` on a history row: an
    // app's, or an agent project's; "": the top), and a counter that changes
    // on every request, so asking for the same group again scrolls.
    property string focusGroup: ""
    property int focusRequest: 0
    // The drawer's Focus chip turned focus mode on or off for this project
    // (an id as text) at `chipFocusAt` (ms): the OSD's focus pill skips that
    // one change, since the chip already shows it (#248).
    property string chipFocusProject: ""
    property real chipFocusAt: 0

    function markChipFocus(project) {
        chipFocusProject = project;
        chipFocusAt = Date.now();
    }

    // Transient toasts up right now, as their `notifications.toast` params.
    // Toasts keeps it, the drawer shows it.
    property var live: []

    readonly property bool locked: StrataState.parts.notifications?.locked === true
    // Nothing from the drawer shows on the lock screen.
    onLockedChanged: if (locked)
        close()

    function show(group) {
        if (locked || !StrataState.connected)
            return;
        if (!open)
            screen = FocusedScreen.screen;
        focusGroup = group ?? "";
        focusRequest++;
        // The scratch terminal holds the keyboard while it is up
        // (`stay_focused`): hide it first.
        if (StrataState.parts.scratch?.shown)
            StrataState.call("scratch.hide", {});
        open = true;
    }

    function close() {
        open = false;
    }

    function toggle() {
        open ? close() : show("");
    }

    // Opens a notification, as clicking its toast does: its default action
    // while the sender still listens; otherwise its project; otherwise the
    // sending app's window, found by its desktop entry or name. Opened
    // either way, it has been dealt with and leaves the history (the
    // daemon does that itself for the default action), unless it is
    // resident and still open (a player's controls).
    // `done(error message | "")`.
    function activate(n, done) {
        const finish = err => {
            if (done)
                done(err ? err.message : "");
        };
        const opened = err => {
            if (!err && !(n.open && n.resident))
                StrataState.call("notifications.dismiss", { id: n.id }, () => {});
            finish(err);
        };
        if (n.open && (n.actions ?? []).some(a => a.key === "default")) {
            StrataState.call("notifications.invoke", { id: n.id, action: "default" }, finish);
        } else if (n.project !== null && n.project !== undefined) {
            StrataState.call("project.open", { project: String(n.project) }, opened);
        } else if (n.source === "agent") {
            // Sent as "Agents", which names no window.
            finish({ message: "This agent is in no project." });
        } else {
            focusWindow(n, opened);
        }
    }

    // The first window whose class is the notification's desktop entry or
    // app name (case aside, and without a reverse-DNS prefix).
    function focusWindow(n, finish) {
        const short = s => String(s ?? "").toLowerCase().replace(/\.desktop$/, "").split(".").pop();
        const names = [n.desktopEntry, n.app].map(short).filter(s => s.length > 0);
        if (names.length === 0) {
            finish({ message: "No window to go to." });
            return;
        }
        StrataState.call("window.list", {}, (err, windows) => {
            if (err) {
                finish(err);
                return;
            }
            const w = (windows ?? []).find(w => names.indexOf(short(w.class)) >= 0);
            if (!w)
                finish({ message: "No " + (n.app || "app") + " window is open." });
            else
                StrataState.call("window.focus", { address: w.address }, finish);
        });
    }

    IpcHandler {
        target: "notifications"

        function toggle(): void {
            root.toggle();
        }

        function open(): void {
            root.show("");
        }

        function close(): void {
            root.close();
        }
    }
}
