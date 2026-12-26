// strata's Quickshell entry point: the 3px status line on every screen,
// the held-key overlay, the palette, notification toasts and the
// notification centre, the volume and brightness pill, the agent windows,
// the agent inbox, the system monitor, the scratch terminal's click-outside layer
// (or the scratch terminal itself, as a panel),
// and the widgets on an empty desktop.
import Quickshell
import QtQuick
import "palette"
import "overlay"
import "notifications"
import "osd"
import "agents"
import "inbox"
import "scratch"
import "polkit"
import "bluetooth"
import "portal"
import "sysmon"
import "desktop"
import "layout"

ShellRoot {
    // QML singletons are created on first use. Touch StrataState here so the
    // daemon connection and state subscription start with the shell, not
    // whenever some feature first reads it; and AgentWindows, whose IPC
    // handler and event listener must be up before anyone asks for a window.
    Component.onCompleted: {
        StrataState.connected;
        AgentWindows.projects;
    }

    // The palette (#8): one hidden panel, opened over IPC.
    Palette {}

    // The agent inbox (#64): another hidden panel, opened over IPC, and by
    // the agent window bind where there is no agent window to open (Home).
    Inbox {
        id: inbox
    }

    Connections {
        target: AgentWindows

        function onInboxWanted() {
            inbox.show();
        }
    }

    // The system monitor (#397): a hidden panel, opened over IPC (Mod+M).
    SystemMonitor {}

    // Click-outside for the scratch terminal (#258), mapped while one is
    // shown.
    ScratchCatcher {}

    // The scratch terminal drawn by the shell, with the panel backend
    // only. By path, and no path without it: a LazyLoader compiles its
    // source at once, and the file imports the terminal plugin.
    LazyLoader {
        active: ShellConfig.scratchPanel
        source: ShellConfig.scratchPanel ? "scratch/ScratchPanel.qml" : ""
    }

    // Remote access's setup dialog (#260): opened by a session's Remote
    // chip or the palette.
    RemoteSetup {}

    // The calendars under the overlay's clock (#261): opened by the
    // palette.
    CalendarSetup {}

    // Dialogs strata's portal backend asks (#286).
    PortalDialogs {}
    // The polkit agent's "Authentication required" card (#359).
    PolkitCard {}
    // The Bluetooth pairing card (#438): a code to confirm or a PIN.
    PairCard {}

    // The widgets on an empty desktop (#403): under every window, on each
    // screen whose workspace has none. Now playing shares the overlay's
    // players, so a dismissal holds in both.
    // Which monitors show the weather card, for strata-core (the weather
    // is fetched only while one does).
    DesktopShown {
        id: desktopShown
    }

    Variants {
        model: Quickshell.screens

        DesktopWindow {
            media: overlay.system.media
            reporter: desktopShown
        }
    }

    Variants {
        model: Quickshell.screens

        StatusLine {
            overlayOpen: overlay.shown
        }
    }

    // The slot badge (#442): "+n" in the corner of a screen whose project
    // keeps side windows waiting off-screen (shell/layout).
    Variants {
        model: Quickshell.screens

        SlotBadge {}
    }

    // The Alt overlay. The status lines hide their hover peek while it is up.
    Overlay {
        id: overlay
    }
    Toasts {}

    // The volume and brightness pill (#251), shown by the hardware key
    // binds over IPC, and the charging pill (#244); not while the overlay,
    // which shows the levels, is up.
    Osd {
        suppressed: overlay.shown
    }

    // The keys just pressed (#495), while a recording or share asked for
    // them: in a corner of what it captures.
    KeysOsd {}

    // The notification centre (#105): a drawer, opened over IPC (Mod+N).
    Drawer {}

    // One agent window per project that has one open (#63): normal windows,
    // tiled on their project's workspace.
    Variants {
        model: AgentWindows.projects

        AgentWindow {}
    }
}
