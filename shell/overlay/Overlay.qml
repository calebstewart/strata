// The hold-Alt overlay: state, IPC, and a pull-down shade on the focused
// screen (OverlayWindow).
//
// Held-modifier behaviour (see the `overlay` bind in nix/hm/services.nix):
// the modifier key is bound to the `strata:overlay` global shortcut, so
// Hyprland reports its key-down and key-up here, in order and in-process.
// The `press`/`release` IPC calls do the same for scripts and other
// compositor setups. The overlay appears only once the
// key has been held for `holdDelay`, so a quick Alt+key chord never flashes
// it, and it hides again if the focused window or workspace changes
// (something was triggered with the held key). Its windows take no keyboard
// focus, so chords always reach the focused application. `open`, `close` and
// `toggle` exist for manual use and as a fallback bind.
//
// The shade opens on the screen that has focus when it opens, and stays
// there until it has closed, so it never jumps screens while it moves.
// Notifications are marked read as it closes, not as it opens, so the unread
// tab still says how many there were while you look. Only those that were in
// the history while it showed, unlocked: anything that arrives (or is
// replaced) after, or during a lock with the shade still up, stays unread.
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import QtQuick
import ".."

Scope {
    id: root

    property bool shown: false
    // The screen the shade is (or was last) open on.
    property var screen: null
    property var now: new Date()
    // Unread notification ids at the moment the overlay opened.
    property var unreadIds: []
    // The newest history `time` shown while open and unlocked (0: none):
    // closing marks read what is at most this old.
    property real seenUntil: 0

    readonly property var notifications: StrataState.parts.notifications ?? null
    onNotificationsChanged: noteSeen()

    function noteSeen() {
        if (!shown || !notifications || notifications.locked)
            return;
        for (const n of notifications.history ?? [])
            seenUntil = Math.max(seenUntil, n.time ?? 0);
    }

    readonly property alias system: system

    // Long enough that a chord does not flash the overlay, short enough to
    // feel immediate when you mean it.
    readonly property int holdDelay: 300
    // A release that never arrives (for instance a missed key-up during a
    // lock) must not leave the overlay stuck on screen.
    readonly property int maxVisible: 20000

    function press() {
        if (!shown)
            holdTimer.restart();
    }

    function release() {
        holdTimer.stop();
        hide();
    }

    function show() {
        holdTimer.stop();
        if (shown)
            return;
        now = new Date();
        screen = FocusedScreen.screen;
        const notes = StrataState.parts.notifications;
        unreadIds = (notes?.history ?? []).filter(n => !n.read).map(n => n.id);
        seenUntil = 0;
        shown = true;
        noteSeen();
    }

    function hide() {
        if (!shown)
            return;
        shown = false;
        // The history has been on screen. Tolerates the method or the whole
        // notifications service being absent.
        if (seenUntil > 0 && (notifications?.unread ?? 0) > 0)
            StrataState.call("notifications.markRead", { until: seenUntil }, () => {});
    }

    IpcHandler {
        target: "overlay"

        function press(): void {
            root.press();
        }
        function release(): void {
            root.release();
        }
        function open(): void {
            root.show();
        }
        function close(): void {
            root.release();
        }
        function toggle(): void {
            if (root.shown)
                root.hide();
            else
                root.show();
        }
    }

    // Bound to the held modifier by `programs.strata.binds.overlay`.
    GlobalShortcut {
        appid: "strata"
        name: "overlay"
        description: "Show the strata overlay while held"

        onPressed: root.press()
        onReleased: root.release()
    }

    SystemInfo {
        id: system

        active: root.shown
    }

    Timer {
        id: holdTimer

        interval: root.holdDelay
        onTriggered: root.show()
    }

    Timer {
        interval: root.maxVisible
        running: root.shown
        onTriggered: root.hide()
    }

    // Keep the clock current while visible.
    Timer {
        interval: 1000
        repeat: true
        running: root.shown
        onTriggered: root.now = new Date()
    }

    // Anything that moves focus while the key is held was a chord.
    readonly property string focusKey: JSON.stringify([StrataState.hyprland?.activeWorkspace, StrataState.hyprland?.activeWindow?.address])
    onFocusKeyChanged: {
        holdTimer.stop();
        hide();
    }

    Variants {
        model: Quickshell.screens

        OverlayWindow {
            host: root
        }
    }
}
