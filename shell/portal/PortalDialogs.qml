// Portal dialogs (#286): what strata's portal backend asks the user,
// through the `portalDialogs` part. Each kind of dialog is a component of
// its own, added with the interface that asks it, and listed in `kinds`:
// `access` (AccessCard, #291), and `shortcuts` (#293), `background` (#297)
// and Hyprland's own dialogs, `hyprland` (#456), on the same card;
// `appChooser` (#294) and `fileChooser` (#299), which the palette shows
// (Palette.qml). Each of those takes its own dialogs (dialogs.js, `acks`).
// A dialog of any other kind is answered 2 ("other") here, so an app is
// never left waiting on a dialog nobody shows.
// The dialog says which monitor to centre on (`monitor`).
import QtQuick
import ".."
import "dialogs.js" as Dialogs

QtObject {
    id: root

    // The kinds this shell shows (AccessCard's queue, the palette's).
    readonly property var kinds: ["access", "shortcuts", "background", "hyprland", "permissions", "appChooser", "fileChooser"]

    readonly property var dialogs: StrataState.parts.portalDialogs ?? []
    property var handled: ({})

    property AccessCard access: AccessCard {
        dialogs: root.dialogs
    }

    function update() {
        const result = Dialogs.step(dialogs, kinds, handled);
        handled = result.handled;
        for (const c of result.calls)
            StrataState.call(c.method, c.params, (err, _) => {
                if (err)
                    console.warn("strata: " + c.method + " failed:", JSON.stringify(err));
            });
    }

    onDialogsChanged: update()

    // strata-core restarted, or this client fell behind: its ids may be
    // new ones under old numbers, so everything listed is acted on again
    // (a second answer changes nothing).
    property Connections resync: Connections {
        target: StrataState
        function onResynced() {
            root.handled = {};
            root.update();
        }
    }
}
