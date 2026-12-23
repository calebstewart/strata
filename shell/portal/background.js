.pragma library
// The Background portal's card and list (#297), as pure functions, so
// nix/tests/portal-dialogs.nix can check them without Quickshell.
//
// The card (AccessCard.qml, kind `background`) asks about an app the
// frontend found running with no window. It answers `result`: 0 stops it
// and forbids it from now on, 1 always allows it, 2 allows this time. It
// came without the user doing anything, and one answer kills the app, so
// everything but a deliberate choice is "this time": the focus starts there,
// and Esc picks it.
//
// The list (overlay/BackgroundSection.qml) is the `background` part's apps.

var forbid = 0;
var allow = 1;
var once = 2;

// The card's buttons, left to right.
var buttons = [
    { result: allow, label: "Always allow", primary: true, danger: false },
    { result: once, label: "This time", primary: false, danger: false },
    { result: forbid, label: "Stop it", primary: false, danger: true }
];

// The button with the keyboard when the card appears.
var firstFocus = 1;

function title(name) {
    return name + " is running in the background";
}

var subtitle = "It has no open windows. Let it keep running?";

function answer(id, result) {
    return { id: id, response: 0, results: { result: result } };
}

// A key on the card: `key` is "enter", "escape", "tab", "backtab" or
// "space"; `focus` the focused button's index. Enter and Space press the
// focused button, Enter only once the card is armed and not on auto-repeat.
// Returns {focus, result}, `result` null when nothing is answered.
function key(name, focus, armed, autoRepeat) {
    const n = buttons.length;
    const at = focus >= 0 && focus < n ? focus : firstFocus;
    switch (name) {
    case "escape":
        return { focus: at, result: once };
    case "tab":
        return { focus: (at + 1) % n, result: null };
    case "backtab":
        return { focus: (at - 1 + n) % n, result: null };
    case "enter":
        return { focus: at, result: armed && !autoRepeat ? buttons[at].result : null };
    case "space":
        return { focus: at, result: autoRepeat ? null : buttons[at].result };
    }
    return { focus: at, result: null };
}

// The apps in the list, from the part (none while strata-core is away).
function apps(part, connected) {
    return connected ? (part?.apps ?? []) : [];
}

// A row's text: the app's name, and its status message when it set one.
function line(name, message) {
    return message ? name + " · " + message : name;
}
