// The "In the background" box: apps you cannot see on screen. Tray items
// (#343, the `tray` part: Discord, Steam, nm-applet…) and the apps the
// portal frontend lists as running with no window (#297, the `background`
// part), one chip per app, three to a line (tray.js joins an item and a
// background app with the same app id). The shade shows it only while
// there is one.
//
// On a chip: a click activates the item (`tray.activate`), or opens its
// menu when it is only a menu or has no Activate; a right-click, or the ⋯
// that shows on hover, opens its menu in the palette (TrayMenus), with Stop
// last for an app in the background (`background.stop`, which leaves the
// app's permission alone); a middle click is `tray.secondaryActivate`, the
// wheel `tray.scroll`. An app only in the background has only that menu.
// An item asking for attention has a mauve dot, and comes first.
// programs.strata.tray.hidden (ShellConfig.trayHidden) leaves items out.
import Quickshell
import QtQuick
import ".."
import "../tray"
import "../tray/tray.js" as Tray

Box {
    id: root

    // The overlay (OverlayWindow's `host`): a press keeps the shade.
    property var host: null

    readonly property int perLine: 3
    readonly property var chips: Tray.chips(StrataState.parts.tray, StrataState.parts.background, StrataState.connected, ShellConfig.trayHidden, names(StrataState.parts.tray, StrataState.parts.background))

    // App id → desktop entry name, for every app id listed.
    function names(tray, background) {
        const out = {};
        const ids = (tray?.items ?? []).map(i => i.appId).concat((background?.apps ?? []).map(a => a.appId));
        for (const id of ids)
            if (id && !(id in out))
                out[id] = (DesktopEntries.byId(id) ?? DesktopEntries.heuristicLookup(id))?.name ?? "";
        return out;
    }

    function themed(name) {
        return Quickshell.iconPath(name, true);
    }

    function entryIcon(chip) {
        const id = chip.tray?.appId || chip.background?.appId || chip.tray?.itemId || "";
        const entry = id ? (DesktopEntries.byId(id) ?? DesktopEntries.heuristicLookup(id)) : null;
        return entry?.icon ? Quickshell.iconPath(entry.icon, true) : "";
    }

    function menu(chip) {
        root.host?.close();
        TrayMenus.show({
            id: chip.tray?.id ?? "",
            name: chip.name,
            stop: chip.background ? { instance: chip.background.instance, stopping: !!chip.background.stopping } : null
        });
    }

    function warn(what) {
        return err => {
            if (err)
                console.warn("strata: " + what + " failed:", JSON.stringify(err));
        };
    }

    title: "In the background"
    emptyText: "Nothing in the background"
    rows: Tray.lines(chips, perLine)

    delegate: Row {
        id: line

        required property var modelData

        width: root.listWidth
        height: root.rowHeight
        spacing: Theme.spaceXs

        Repeater {
            model: line.modelData.chips

            Rectangle {
                id: chip

                required property var modelData

                readonly property var item: modelData.tray
                // The ⋯ takes the pointer from the chip under it.
                readonly property bool hovered: area.containsMouse || moreArea.containsMouse
                // The item's icon, its pixels, the desktop entry's, then a dot.
                readonly property var sources: [Tray.iconUrl(item?.icon, root.themed), Tray.iconUrl(item?.iconFallback, root.themed), root.entryIcon(modelData)].filter(s => s)
                property int sourceAt: 0

                onSourcesChanged: sourceAt = 0

                width: (line.width - (root.perLine - 1) * line.spacing) / root.perLine
                height: line.height
                radius: Theme.radiusRow
                color: chip.hovered ? Qt.alpha(Theme.accent, 0.12) : "transparent"

                Image {
                    id: icon

                    x: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    width: Theme.iconSize
                    height: width
                    sourceSize.width: width
                    sourceSize.height: height
                    source: chip.sources[chip.sourceAt] ?? ""
                    fillMode: Image.PreserveAspectFit
                    asynchronous: true
                    visible: status === Image.Ready
                    onStatusChanged: {
                        if (status === Image.Error && chip.sourceAt < chip.sources.length - 1)
                            chip.sourceAt++;
                    }
                }
                // No icon: a dot holds its place.
                Rectangle {
                    visible: icon.status !== Image.Ready
                    anchors.centerIn: icon
                    width: Theme.dotSize
                    height: width
                    radius: Theme.radiusPill
                    color: Theme.muted
                }

                Text {
                    anchors {
                        left: icon.right
                        leftMargin: Theme.spaceS
                        right: marks.left
                        rightMargin: Theme.spaceXs
                        verticalCenter: parent.verticalCenter
                    }
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    maximumLineCount: 1
                    color: Theme.foreground
                    font: Theme.hint
                    text: chip.modelData.name + (chip.modelData.text ? " · " + chip.modelData.text : "")
                }

                Row {
                    id: marks

                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spaceS
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.spaceXs

                    Rectangle {
                        visible: chip.modelData.attention
                        anchors.verticalCenter: parent.verticalCenter
                        width: Theme.dotSize
                        height: width
                        radius: Theme.radiusPill
                        color: Theme.attention
                    }

                    Text {
                        id: more

                        visible: chip.hovered
                        anchors.verticalCenter: parent.verticalCenter
                        color: moreArea.containsMouse ? Theme.foreground : Theme.text3
                        font: Theme.body
                        text: "⋯"

                        MouseArea {
                            id: moreArea

                            anchors.fill: parent
                            hoverEnabled: true
                            onPressed: root.host?.interact()
                            onClicked: root.menu(chip.modelData)
                        }
                    }
                }

                MouseArea {
                    id: area

                    // Under the ⋯, which takes its own clicks.
                    z: -1
                    anchors.fill: parent
                    hoverEnabled: true
                    acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
                    onPressed: root.host?.interact()
                    onClicked: mouse => {
                        const item = chip.item;
                        if (mouse.button === Qt.RightButton || !item) {
                            root.menu(chip.modelData);
                        } else if (mouse.button === Qt.MiddleButton) {
                            StrataState.call("tray.secondaryActivate", { id: item.id }, root.warn("tray.secondaryActivate"));
                        } else {
                            StrataState.call("tray.activate", { id: item.id }, (err, result) => {
                                if (err)
                                    console.warn("strata: tray.activate failed:", JSON.stringify(err));
                                else if (result?.menu)
                                    root.menu(chip.modelData);
                            });
                        }
                    }
                    onWheel: wheel => {
                        const item = chip.item;
                        if (!item)
                            return;
                        root.host?.interact();
                        const horizontal = Math.abs(wheel.angleDelta.x) > Math.abs(wheel.angleDelta.y);
                        const delta = horizontal ? wheel.angleDelta.x : wheel.angleDelta.y;
                        if (delta !== 0)
                            StrataState.call("tray.scroll", { id: item.id, delta: delta, horizontal: horizontal }, root.warn("tray.scroll"));
                    }
                }
            }
        }
    }
}
