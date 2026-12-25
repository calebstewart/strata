// The held-key overlay: state, IPC, and a pull-down shade on the focused
// screen (OverlayWindow).
//
// Held-key behaviour (see the `overlay` bind in nix/hm/services.nix): the
// overlay's key (programs.strata.overlay.key, Super by default) is bound to
// the `strata:overlay` global shortcut, so Hyprland reports its key-down and
// key-up here, in order and in-process. The `press`/`release` IPC calls do
// the same for scripts and other compositor setups. The overlay appears once
// the key has been held for `holdDelay` (ShellConfig.overlayHoldDelay, 0 by
// default: on the press), and it hides again if the focused window or
// workspace changes (something was triggered with the held key). `open`, `close` and `toggle`
// exist for manual use and as a fallback bind.
//
// The tiles work with the pointer while the key is held. Releasing it in the
// middle of a drag keeps the shade until the button comes up, and using a
// tile restarts the safety timeout. A tile's list pins the shade: it then
// stays after the key is released, takes the keyboard so Escape reaches it,
// and closes on Escape, on losing focus (a click outside it) or on a focus or
// workspace change. Unpinned, its windows take no keyboard focus, so chords
// always reach the focused application. OverlayState holds these rules.
//
// For tiles (through OverlayWindow's `host`): `pin()` when a list opens,
// `pointerPressed()` and `pointerReleased()` around a press on a tile, and
// `interact()` for any other use (a drag step, the wheel).
//
// The shade opens on the screen that has focus when it opens, and stays
// there until it has closed, so it never jumps screens while it moves.
// It only sums up the notifications (NotificationsSection), so it marks none
// of them read: the notification centre, which shows them, does (#105).
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io
import QtQuick
import ".."

Scope {
    id: root

    readonly property alias shown: machine.shown
    readonly property alias pinned: machine.pinned
    // The screen the shade is (or was last) open on.
    property var screen: null
    property var now: new Date()

    readonly property alias system: system

    function press() {
        machine.press();
    }

    function release() {
        machine.release();
    }

    function show() {
        machine.show();
    }

    function hide() {
        machine.hide();
    }

    function close() {
        machine.close();
    }

    function pin() {
        machine.pin();
    }

    function interact() {
        machine.interact();
    }

    function pointerPressed() {
        machine.pointerPressed();
    }

    function pointerReleased() {
        machine.pointerReleased();
    }

    OverlayState {
        id: machine

        holdDelay: ShellConfig.overlayHoldDelay

        onShowing: {
            root.now = new Date();
            root.screen = FocusedScreen.screen;
        }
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
            root.close();
        }
        function toggle(): void {
            machine.toggle();
        }
    }

    // Bound to programs.strata.overlay.key by `programs.strata.binds.overlay`.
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

    // Keep the clock current while visible.
    Timer {
        interval: 1000
        repeat: true
        running: root.shown
        onTriggered: root.now = new Date()
    }

    // Anything that moves focus while the key is held was a chord. Pinned,
    // the shade's own keyboard focus does not count: Hyprland gives a layer
    // surface the keyboard without changing its active window (no
    // activewindowv2 event), so this still only fires for a real change.
    readonly property string focusKey: JSON.stringify([StrataState.hyprland?.activeWorkspace, StrataState.hyprland?.activeWindow?.address])
    onFocusKeyChanged: machine.close()

    Variants {
        model: Quickshell.screens

        OverlayWindow {
            host: root
        }
    }
}
