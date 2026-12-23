// The overlay's now-playing card, the last row of the system block
// (SystemTiles): album art, the player, the track's title and its artist and
// album, then previous, play/pause and next. It is laid out like a Tile, with
// the art in place of the round icon. While its player plays it carries a
// connected tile's accent tint; paused, the plain tile surface.
//
// The card shows the players MediaInfo puts on it (playing, or paused and
// not dismissed), one at a time. With two or more, dots after the eyebrow
// say how many and which is shown; a dot or a horizontal scroll (a touchpad
// swipe) switches, and the content slides. While the shade is open the card
// holds the player shown: a pause, another player starting or the order
// changing never moves it. Only that player leaving the card does, to its
// neighbour. `reset()`, once the shade has slid away, returns it to the
// first player.
//
// A paused player has a × to dismiss it. A click on the art or the title
// raises the player (when it can be raised) and closes the shade. A button
// the player does not support is drawn disabled and takes no clicks, but
// keeps its place.
//
// The card is its own slot in the block's Column: with no players it is
// not there at all, and its height grows from minus the Column's spacing,
// so the gap above it grows with it. While the shade is open (`animate`)
// it grows and shrinks; closed, it snaps, so it drops already full size.
//
// The card takes plain values (MediaInfo.players) and calls plain
// functions (on `media`, and `host`), so the test drives it with stand-ins.
import QtQuick
import QtQuick.Effects
import ".."
import "MediaSelection.js" as Selection

Item {
    id: card

    // The players on the card, in order: MediaInfo.players.
    property var players: []
    // MediaInfo, or anything with previous, next, toggle, raise and
    // dismiss(name); or null.
    property var media: null
    // The overlay (Overlay.qml: interact, close, pointerPressed,
    // pointerReleased), or null.
    property var host: null
    // The shade is on screen: the card animates and holds the player shown.
    property bool animate: false
    // The block's Column spacing: the gap above the card.
    property real gap: Theme.spaceS

    readonly property var names: players.map(p => p.name)

    // The player held while the shade is open; "" follows the first.
    property string shownName: ""
    // The player whose content is on the card. A switch slides it over to
    // `pendingName`.
    property string viewName: ""
    property string pendingName: ""
    // -1 when sliding to an earlier player, 1 to a later one.
    property int slideDir: 1
    // The order last seen, to find a neighbour once a player leaves.
    property var lastNames: []

    readonly property var current: players.find(p => p.name === viewName) ?? null
    // The last player shown, kept while the card shrinks away.
    property var lastShown: null
    readonly property var shown: current ?? lastShown
    readonly property bool playing: shown?.playing ?? false
    // The dot that is lit: where the card is going, during a slide.
    readonly property int index: Math.max(0, names.indexOf(slide.running ? pendingName : viewName))

    onCurrentChanged: {
        if (current)
            lastShown = current;
    }

    // The card follows the players: the first while it is not holding one,
    // else the one it holds, or that one's neighbour once it has left.
    function sync() {
        if (shownName === "" && !animate) {
            go(names[0] ?? "");
        } else {
            if (!names.includes(shownName))
                shownName = shownName === "" ? (names[0] ?? "") : Selection.neighbour(lastNames, names, shownName);
            go(shownName);
        }
        lastNames = names;
    }

    // Back to following the first player: the shade has slid away.
    function reset() {
        shownName = "";
        sync();
    }

    // Show the player at `i` (clamped to the ends).
    function switchTo(i) {
        const name = names[Math.max(0, Math.min(names.length - 1, i))];
        if (!name)
            return;
        shownName = name;
        go(name);
    }

    // Put `name` on the card: sliding, while the shade is open and there
    // is a player on it already; else at once.
    function go(name) {
        const target = slide.running ? pendingName : viewName;
        if (name === target)
            return;
        if (!animate || viewName === "" || name === "") {
            slide.stop();
            page.x = 0;
            page.opacity = 1;
            viewName = name;
            return;
        }
        const ref = names.includes(viewName) ? names : lastNames;
        slideDir = ref.indexOf(name) > ref.indexOf(viewName) ? 1 : -1;
        pendingName = name;
        slide.restart();
    }

    onNamesChanged: sync()
    onAnimateChanged: sync()
    Component.onCompleted: sync()

    // 0 absent .. 1 full size.
    readonly property bool wanted: players.length > 0
    property real reveal: wanted ? 1 : 0

    Behavior on reveal {
        enabled: card.animate

        NumberAnimation {
            duration: Theme.motionSlow
            easing.type: Theme.motionEasing
        }
    }

    visible: reveal > 0
    implicitHeight: Theme.moved(reveal) * (Theme.tileHeight + gap) - gap
    clip: true

    SequentialAnimation {
        id: slide

        ParallelAnimation {
            NumberAnimation {
                target: page
                property: "x"
                // Reduced motion: the page only fades.
                to: Theme.reducedMotion ? 0 : -card.slideDir * Theme.spaceXxl
                duration: Theme.motionFast
                easing.type: Easing.InCubic
            }
            NumberAnimation {
                target: page
                property: "opacity"
                to: 0
                duration: Theme.motionFast
            }
        }
        ScriptAction {
            script: card.viewName = card.pendingName
        }
        PropertyAction {
            target: page
            property: "x"
            value: Theme.reducedMotion ? 0 : card.slideDir * Theme.spaceXxl
        }
        ParallelAnimation {
            NumberAnimation {
                target: page
                property: "x"
                to: 0
                duration: Theme.motionNormal
                easing.type: Theme.motionEasing
            }
            NumberAnimation {
                target: page
                property: "opacity"
                to: 1
                duration: Theme.motionNormal
            }
        }
    }

    // A round button on the card: `ghost` is bare until hovered (previous,
    // next, dismiss), `on` an accent fill (pause), `neutral` a muted fill
    // (play). Disabled, it keeps its place: a ghost greyed out, a filled
    // one as an outline.
    component Control: Rectangle {
        id: control

        property string glyph
        property string kind: "ghost"
        property real glyphSize: Theme.iconSize
        property var host: null
        readonly property alias hovered: controlArea.containsMouse
        readonly property alias pressed: controlArea.pressed

        signal clicked

        implicitWidth: Theme.tileIconSize
        implicitHeight: Theme.tileIconSize
        radius: Theme.radiusPill
        color: {
            if (!enabled)
                return "transparent";
            const base = kind === "on" ? Theme.accent : kind === "neutral" ? Theme.muted : hovered || pressed ? Qt.alpha(Theme.muted, 0.75) : "transparent";
            return pressed && kind !== "ghost" ? Qt.darker(base, 1.18) : base;
        }
        border.width: !enabled && kind !== "ghost" ? Theme.hairline : 0
        border.color: Theme.muted
        scale: pressed ? 0.88 : 1

        Behavior on scale {
            NumberAnimation {
                duration: Theme.motionMove(Theme.motionFast)
                easing.type: Theme.motionEasing
            }
        }

        Glyph {
            anchors.centerIn: parent
            width: control.glyphSize
            height: control.glyphSize
            name: control.glyph
            color: {
                if (!control.enabled)
                    return control.kind === "ghost" ? Theme.muted : Theme.subtle;
                if (control.kind === "on")
                    return Theme.background;
                if (control.kind === "neutral" || control.hovered)
                    return Theme.foreground;
                return Theme.text2;
            }
        }

        MouseArea {
            id: controlArea

            anchors.fill: parent
            enabled: control.enabled
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onPressed: control.host?.pointerPressed()
            onReleased: control.host?.pointerReleased()
            onCanceled: control.host?.pointerReleased()
            onClicked: {
                control.host?.interact();
                control.clicked();
            }
        }
    }

    // The tile's surface, plain or tinted as the player plays.
    Item {
        id: surface

        width: card.width
        height: Theme.tileHeight

        // 0 paused .. 1 playing.
        property real tint: card.playing ? 1 : 0

        Behavior on tint {
            NumberAnimation {
                duration: Theme.motionFast
            }
        }

        // Fades in after the card has started to grow, and out before it
        // has shrunk, so nothing shows squashed.
        opacity: card.wanted ? 1 : 0

        // Timed by where it is going (`targetValue`), which is set before
        // the animation starts, whatever order the bindings update in.
        Behavior on opacity {
            id: fade

            enabled: card.animate

            SequentialAnimation {
                PauseAnimation {
                    duration: fade.targetValue > 0 ? Theme.motionSlow - Theme.motionNormal : 0
                }
                NumberAnimation {
                    duration: fade.targetValue > 0 ? Theme.motionNormal : Theme.motionFast
                }
            }
        }

        Rectangle {
            anchors.fill: parent
            radius: Theme.radiusCard
            color: Qt.alpha(Theme.surfaceHigh, 0.6)
            opacity: 1 - surface.tint
        }

        Rectangle {
            anchors.fill: parent
            radius: Theme.radiusCard
            opacity: surface.tint
            border.width: Theme.hairline
            border.color: Qt.alpha(Theme.accent, 0.32)
            gradient: Gradient {
                GradientStop {
                    position: 0
                    color: Qt.alpha(Theme.accent, 0.2)
                }
                GradientStop {
                    position: 1
                    color: Qt.alpha(Theme.accent, 0.1)
                }
            }
        }

        // A horizontal scroll or swipe switches players, one per notch (120
        // units, added up from a touchpad's small deltas), as a scroll view
        // would move: toward the next player for a negative delta. Under
        // the buttons, which take no wheel.
        MouseArea {
            id: wheelArea

            property real remainder: 0

            anchors.fill: parent
            acceptedButtons: Qt.NoButton
            onWheel: wheel => {
                const d = wheel.angleDelta.x;
                if (d === 0 || card.players.length < 2) {
                    wheel.accepted = false;
                    return;
                }
                card.host?.interact();
                if (remainder * d < 0)
                    remainder = 0;
                remainder += d;
                const steps = Math.trunc(remainder / 120);
                if (steps === 0)
                    return;
                remainder -= steps * 120;
                card.switchTo(card.index - steps);
            }
        }

        // The player's content: slides as the card switches.
        Item {
            id: page

            width: parent.width
            height: parent.height

            // Art and text raise the player.
            MouseArea {
                id: raiseArea

                objectName: "raise"
                anchors {
                    left: art.left
                    right: textColumn.right
                    top: parent.top
                    bottom: parent.bottom
                }
                enabled: card.shown?.canRaise ?? false
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onPressed: card.host?.pointerPressed()
                onReleased: card.host?.pointerReleased()
                onCanceled: card.host?.pointerReleased()
                onClicked: {
                    card.media?.raise(card.shown.name);
                    card.host?.close();
                }
            }

            // The art, rounded, over a placeholder for none. Two images take
            // turns: a new track's art loads into the hidden one and fades
            // in once ready, so the old art stays meanwhile and the
            // placeholder shows only for no art or a failed load. That is
            // for a new track of the same player: another player's art
            // starts from the placeholder, never beside its title. It loads
            // again for each track, not only a new URL: some players write
            // every track's cover to the same file, so local files are not
            // cached either.
            Item {
                id: art

                objectName: "art"
                readonly property string url: card.shown?.artUrl ?? ""
                readonly property string track: card.shown ? [card.shown.name, card.shown.title, card.shown.artist, card.shown.album, url].join("\n") : ""
                // The art is up (else the placeholder), in image 0 or 1.
                property bool showArt: false
                property int front: 0

                function load() {
                    const owner = card.shown?.name ?? "";
                    if (!Selection.loadableArt(url) || (front === 0 ? imageA : imageB).owner !== owner)
                        showArt = false;
                    if (!Selection.loadableArt(url))
                        return;
                    const back = front === 0 ? imageB : imageA;
                    // Through "", so the same URL loads afresh.
                    back.owner = owner;
                    back.wanted = url;
                    back.source = "";
                    back.source = url;
                    loaded(back);
                }

                // `wanted`, not `source`: Image normalises its URL
                // (percent-escapes decoded), so it may not read back as set.
                function loaded(image) {
                    if (image.wanted !== url)
                        return;
                    if (image.status === Image.Ready) {
                        front = image === imageA ? 0 : 1;
                        showArt = true;
                    } else if (image.status === Image.Error) {
                        showArt = false;
                    }
                }

                onTrackChanged: load()
                Component.onCompleted: load()

                width: Theme.tileHeight - 2 * Theme.spaceM
                height: width
                anchors {
                    left: parent.left
                    leftMargin: Theme.spaceM
                    verticalCenter: parent.verticalCenter
                }

                Rectangle {
                    objectName: "placeholder"
                    anchors.fill: parent
                    radius: Theme.radiusRow
                    color: Theme.surfaceHigh
                    border.width: Theme.hairline
                    border.color: Qt.alpha(Theme.subtle, 0.5)
                    opacity: art.showArt ? 0 : 1

                    Behavior on opacity {
                        NumberAnimation {
                            duration: Theme.motionFast
                        }
                    }

                    Glyph {
                        anchors.centerIn: parent
                        width: Math.round(parent.width * 0.4)
                        height: width
                        name: "note"
                        color: Theme.subtle
                    }
                }

                Item {
                    id: images

                    anchors.fill: parent
                    visible: false
                    layer.enabled: true

                    Image {
                        id: imageA

                        // The URL asked for, as the player sent it, and the
                        // player it is for.
                        property string wanted
                        property string owner

                        anchors.fill: parent
                        asynchronous: true
                        cache: !wanted.startsWith("file:")
                        fillMode: Image.PreserveAspectCrop
                        sourceSize.width: 2 * art.width
                        sourceSize.height: 2 * art.height
                        opacity: art.showArt && art.front === 0 ? 1 : 0
                        onStatusChanged: art.loaded(imageA)

                        Behavior on opacity {
                            NumberAnimation {
                                duration: Theme.motionFast
                            }
                        }
                    }
                    Image {
                        id: imageB

                        // The URL asked for, as the player sent it, and the
                        // player it is for.
                        property string wanted
                        property string owner

                        anchors.fill: parent
                        asynchronous: true
                        cache: !wanted.startsWith("file:")
                        fillMode: Image.PreserveAspectCrop
                        sourceSize.width: 2 * art.width
                        sourceSize.height: 2 * art.height
                        opacity: art.showArt && art.front === 1 ? 1 : 0
                        onStatusChanged: art.loaded(imageB)

                        Behavior on opacity {
                            NumberAnimation {
                                duration: Theme.motionFast
                            }
                        }
                    }
                }

                Rectangle {
                    id: mask

                    anchors.fill: parent
                    radius: Theme.radiusRow
                    visible: false
                    layer.enabled: true
                }

                MultiEffect {
                    anchors.fill: parent
                    source: images
                    maskEnabled: true
                    maskSource: mask
                    maskThresholdMin: 0.5
                    maskSpreadAtMin: 1
                }
            }

            Column {
                id: textColumn

                anchors {
                    left: art.right
                    leftMargin: Theme.spaceM
                    right: controls.left
                    rightMargin: Theme.spaceM
                    verticalCenter: parent.verticalCenter
                }
                spacing: Theme.hairline

                Row {
                    width: parent.width
                    spacing: Theme.spaceS

                    Text {
                        id: eyebrowText

                        objectName: "eyebrow"
                        width: Math.min(implicitWidth, parent.width - (dots.visible ? dots.width + parent.spacing : 0))
                        anchors.verticalCenter: parent.verticalCenter
                        textFormat: Text.PlainText
                        text: (card.shown?.identity || "Media") + (card.shown && !card.playing ? " · Paused" : "")
                        font: Theme.eyebrow
                        color: card.playing ? Qt.tint(Theme.text3, Qt.alpha(Theme.accent, 0.6)) : Theme.text3
                        elide: Text.ElideRight
                    }

                    // A dot per player, the shown one a pill.
                    Row {
                        id: dots

                        visible: card.players.length > 1
                        anchors.verticalCenter: parent.verticalCenter

                        Repeater {
                            model: dots.visible ? card.players.length : 0

                            Item {
                                id: dot

                                required property int index
                                readonly property bool current: index === card.index

                                objectName: "dot"
                                width: pill.width + Theme.spaceS
                                height: Theme.spaceL

                                Rectangle {
                                    id: pill

                                    anchors.centerIn: parent
                                    width: dot.current ? Theme.spaceM + 2 * Theme.hairline : Theme.spaceXs + Theme.hairline
                                    height: Theme.spaceXs + Theme.hairline
                                    radius: height / 2
                                    color: !dot.current ? Qt.alpha(Theme.foreground, 0.25) : card.playing ? Theme.accent : Theme.text2

                                    Behavior on width {
                                        NumberAnimation {
                                            duration: Theme.motionMove(Theme.motionFast)
                                        }
                                    }
                                }

                                MouseArea {
                                    anchors.fill: parent
                                    cursorShape: Qt.PointingHandCursor
                                    onPressed: card.host?.pointerPressed()
                                    onReleased: card.host?.pointerReleased()
                                    onCanceled: card.host?.pointerReleased()
                                    onClicked: {
                                        card.host?.interact();
                                        card.switchTo(dot.index);
                                    }
                                }
                            }
                        }
                    }
                }

                Text {
                    objectName: "title"
                    width: parent.width
                    textFormat: Text.PlainText
                    text: card.shown ? Selection.title(card.shown) : ""
                    font: Theme.withFont(Theme.title, { weight: Font.Medium })
                    color: raiseArea.containsMouse ? Theme.accent : Theme.foreground
                    elide: Text.ElideRight
                }

                Text {
                    objectName: "detail"
                    visible: text !== ""
                    width: parent.width
                    textFormat: Text.PlainText
                    text: card.shown ? Selection.detail(card.shown) : ""
                    font: Theme.hint
                    color: Theme.text3
                    elide: Text.ElideRight
                }
            }

            Row {
                id: controls

                anchors {
                    right: parent.right
                    rightMargin: Theme.spaceM
                    verticalCenter: parent.verticalCenter
                }
                spacing: Theme.spaceS

                Control {
                    objectName: "previous"
                    anchors.verticalCenter: parent.verticalCenter
                    glyph: "prev"
                    host: card.host
                    enabled: card.shown?.canPrevious ?? false
                    onClicked: card.media?.previous(card.shown.name)
                }
                Control {
                    objectName: "playPause"
                    anchors.verticalCenter: parent.verticalCenter
                    implicitWidth: Theme.tileIconSize + Theme.spaceS
                    implicitHeight: implicitWidth
                    glyphSize: Theme.iconSize + Theme.hairline * 2
                    glyph: card.playing ? "pause" : "play"
                    kind: card.playing ? "on" : "neutral"
                    host: card.host
                    enabled: card.shown?.canToggle ?? false
                    onClicked: card.media?.toggle(card.shown.name)
                }
                Control {
                    objectName: "next"
                    anchors.verticalCenter: parent.verticalCenter
                    glyph: "next"
                    host: card.host
                    enabled: card.shown?.canNext ?? false
                    onClicked: card.media?.next(card.shown.name)
                }
            }

            // Dismiss, on a paused player: in the corner above the
            // controls, so they never move.
            Control {
                objectName: "dismiss"
                visible: card.shown !== null && !card.playing
                anchors {
                    top: parent.top
                    topMargin: Theme.spaceXs + Theme.hairline
                    right: parent.right
                    rightMargin: Theme.spaceXs + Theme.hairline
                }
                implicitWidth: Theme.spaceL + Theme.hairline * 2
                implicitHeight: implicitWidth
                glyphSize: Theme.spaceS + Theme.hairline * 2
                glyph: "close"
                host: card.host
                onClicked: card.media?.dismiss(card.shown.name)
            }
        }
    }
}
