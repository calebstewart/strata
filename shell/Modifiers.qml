pragma Singleton
// pragma must come before any blank line: Quickshell stops scanning for it there.

// Whether Ctrl is held, for the views that change while it is: in an agent
// window, Ctrl+click opens a web address and holding Ctrl marks them
// (SelectableText.qml).
//
// One keyboard, so one flag for every window. Whichever has the keyboard sets
// it from its key events (AgentWindow.qml), and the text under the pointer
// from each move's modifiers, so it is right even when the key went to
// another window. A window that loses the keyboard clears it: the release
// might go elsewhere.
import Quickshell
import QtQuick

Singleton {
    property bool ctrl: false
}
