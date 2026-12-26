// The scratch terminal as a panel (`programs.strata.scratch.backend =
// "panel"`): a prototype beside the Alacritty window of #258, which stays
// the default.
//
// A layer-shell panel like the palette's: the same dim, a GlassPanel in
// the palette's place and radius, exclusive keyboard focus while it is up,
// and a click outside the box hides it. Inside is a QMLTermWidget
// (nix/qmltermwidget.nix), a terminal as a Qt Quick item, painting only its
// text: the glass is the panel's.
//
// The terminal is a view, not where the shell lives. Each scratch is a
// session of strata's own tmux server (its own socket and config,
// nix/hm/scratch.nix), which strata-core starts in a scope of its own
// before it says the scratch is shown, and the item here runs a tmux
// client attached to it. So a scratch keeps its shell, history and running
// programs while hidden, and through a restart of the shell or of
// strata-core.
//
// strata-core decides which scratch is shown and when it must hide
// (crates/strata-core/src/project/scratch.rs): the `scratch` part has
// `panel: true`, the tmux `session` and where it is shown. `strata scratch
// toggle` and `scratch.hide` are what they are for the Alacritty scratch.
//
// One terminal item per session, made the first time its scratch is shown
// and kept, attached, while the session lives: showing it again is
// immediate. A shell that exits ends its session; the client exits, the
// item goes, and the panel hides.
//
// Every key goes to the terminal, Escape too. Ctrl+Shift+C and Ctrl+Shift+V
// copy the terminal's own selection (Shift+drag, since tmux has the mouse)
// and paste.
//
// Loaded only with the panel backend (shell.qml), so a shell without it
// never imports QMLTermWidget.
import Quickshell
import Quickshell.Wayland
import QtQuick
import QMLTermWidget
import ".."

PanelWindow {
    id: root

    readonly property var part: StrataState.parts.scratch ?? null
    readonly property bool wanted: StrataState.connected && part?.shown === true && part.panel === true
    // Follows `wanted`, after the screen is chosen: the surface maps on the
    // screen it has when it becomes visible.
    property bool open: false
    // The tmux session shown, or the last one shown: it stays drawn while
    // the panel fades out.
    property string current: ""
    property var targetScreen: null

    // 0 closed .. 1 open, as the palette's.
    property real reveal: open ? 1 : 0

    Behavior on reveal {
        NumberAnimation {
            duration: Theme.motionNormal
            easing.type: Theme.motionEasing
        }
    }

    onWantedChanged: follow()
    // One scratch shown straight after another (an agent revealed in
    // another project's), perhaps on another monitor.
    onPartChanged: follow()
    Component.onCompleted: follow()

    function follow() {
        const session = part?.session ?? "";
        // Read as it opens, not as a binding (FocusedScreen.qml), and
        // again for another scratch: its project may be on another screen.
        if (wanted && (!open || session !== current))
            targetScreen = FocusedScreen.screen;
        open = wanted;
        sync();
    }

    function indexOf(name) {
        for (let i = 0; i < sessions.count; i++) {
            if (sessions.get(i).name === name)
                return i;
        }
        return -1;
    }

    function sync() {
        // `part` may change before `open` follows it.
        const name = part?.session;
        if (!open || !name)
            return;
        if (indexOf(name) < 0)
            sessions.append({
                name: name
            });
        current = name;
        Qt.callLater(focusCurrent);
    }

    function focusCurrent() {
        const item = terminals.itemAt(indexOf(current));
        if (item)
            item.forceActiveFocus();
    }

    // The session `name` ended (its shell exited, or tmux went away).
    function ended(name) {
        const i = indexOf(name);
        if (i >= 0)
            sessions.remove(i);
        if (open && name === current)
            StrataState.call("scratch.hide", {});
    }

    screen: targetScreen
    visible: open || reveal > 0
    // Click-through while fading out, as the palette is.
    mask: open ? null : closedMask
    color: "transparent"

    Region {
        id: closedMask
    }
    exclusionMode: ExclusionMode.Ignore
    // On the Top layer, as the window scratch's click-outside layer is
    // (ScratchCatcher.qml): the toasts, the palette, the inbox and the
    // cards are Overlay surfaces and stay above it, so a click on one
    // reaches it instead of hiding the scratch. Those that take the
    // keyboard hide the scratch as they open.
    WlrLayershell.layer: WlrLayer.Top
    WlrLayershell.namespace: "strata-scratch"
    WlrLayershell.keyboardFocus: open ? WlrKeyboardFocus.Exclusive : WlrKeyboardFocus.None

    anchors {
        top: true
        bottom: true
        left: true
        right: true
    }

    ListModel {
        id: sessions
    }

    // Hiding is a press outside the box.
    MouseArea {
        anchors.fill: parent
        acceptedButtons: Qt.AllButtons
        onPressed: StrataState.call("scratch.hide", {})
    }

    Rectangle {
        anchors.fill: parent
        color: Qt.alpha(Theme.background, 0.45)
        opacity: root.reveal
        z: -1
    }

    // The Alacritty scratch's box (nix/hm/scratch.nix): 70% x 55% of the
    // screen, centred, its top at the palette's.
    GlassPanel {
        id: box

        width: parent.width * 0.7
        height: parent.height * 0.55
        x: (parent.width - width) / 2
        y: parent.height * 0.09
        opacity: root.reveal
        radius: Theme.radiusPalette
        scale: 0.97 + 0.03 * Theme.moved(root.reveal)

        // Swallow presses in the padding, so the area behind does not see
        // them.
        MouseArea {
            anchors.fill: parent
            acceptedButtons: Qt.AllButtons
        }

        TerminalArea {
            id: area

            anchors.fill: parent
            anchors.leftMargin: Theme.spaceL
            anchors.rightMargin: Theme.spaceL
            anchors.topMargin: Theme.spaceM
            anchors.bottomMargin: Theme.spaceM
            focus: true

            Repeater {
                id: terminals

                model: sessions

                QMLTermWidget {
                    id: terminal

                    required property string name
                    readonly property bool isCurrent: name === root.current

                    // Not anchors.fill: the area's last real size, kept
                    // while the window is 0×0 on showing (TerminalArea.qml).
                    width: area.keptWidth
                    height: area.keptHeight
                    visible: isCurrent
                    focus: isCurrent
                    font: Theme.terminal
                    colorScheme: "Strata"

                    session: QMLTermSession {
                        shellProgram: ShellConfig.scratchTmux[0]
                        shellProgramArgs: ShellConfig.scratchTmux.slice(1).concat(["attach-session", "-t", "=" + terminal.name])
                        // Not from inside the signal: it destroys this item.
                        onFinished: Qt.callLater(root.ended, terminal.name)
                    }

                    Keys.onPressed: event => {
                        const chord = Qt.ControlModifier | Qt.ShiftModifier;
                        if ((event.modifiers & chord) !== chord)
                            return;
                        if (event.key === Qt.Key_C) {
                            terminal.copyClipboard();
                            event.accepted = true;
                        } else if (event.key === Qt.Key_V) {
                            terminal.pasteClipboard();
                            event.accepted = true;
                        }
                    }

                    Component.onCompleted: {
                        // Only the text: the glass behind is the panel's.
                        setBackgroundOpacity(0);
                        session.startShellProgram();
                    }
                }
            }
        }
    }
}
