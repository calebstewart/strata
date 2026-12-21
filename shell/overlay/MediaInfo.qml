// Media players for the overlay's now-playing card (MediaCard), as plain
// values: the MPRIS players from Quickshell's Mpris service, in the card's
// order (MediaSelection.order), and what the card can ask of them.
// SystemInfo has one as `media`.
//
// A player is on the card while it is playing, or paused and not dismissed;
// a dismissed one comes back when it plays again. Dismissals and when each
// player last started or stopped playing are kept here, in memory, by D-Bus
// name, which is unique while a player runs: a restarted player starts
// afresh. MPRIS reports changes as they happen, overlay up or not, so this
// is always live.
import Quickshell
import Quickshell.Services.Mpris
import QtQml
import QtQuick
import "MediaSelection.js" as Selection

Scope {
    id: root

    readonly property var mprisPlayers: Mpris.players.values

    // name -> ms of the last start or stop; name -> true while dismissed.
    // Replaced, never changed in place, so the bindings see each change.
    property var lastPlayed: ({})
    property var dismissed: ({})

    // Every player, as plain values.
    readonly property var allPlayers: mprisPlayers.map(p => ({
                name: p.dbusName,
                identity: p.identity ?? "",
                playing: p.isPlaying,
                stopped: p.playbackState === MprisPlaybackState.Stopped,
                title: p.trackTitle ?? "",
                artist: p.trackArtist ?? "",
                album: p.trackAlbum ?? "",
                artUrl: p.trackArtUrl ?? "",
                canPrevious: p.canGoPrevious,
                canNext: p.canGoNext,
                canToggle: p.canTogglePlaying,
                canRaise: p.canRaise
            }))

    // The players on the card, in its order.
    readonly property var players: {
        const order = Selection.order(allPlayers, lastPlayed, dismissed);
        return order.map(name => allPlayers.find(p => p.name === name));
    }

    function player(name) {
        return mprisPlayers.find(p => p.dbusName === name) ?? null;
    }

    function previous(name) {
        const p = player(name);
        if (p?.canGoPrevious)
            p.previous();
    }

    function next(name) {
        const p = player(name);
        if (p?.canGoNext)
            p.next();
    }

    function toggle(name) {
        const p = player(name);
        if (p?.canTogglePlaying)
            p.togglePlaying();
    }

    function raise(name) {
        const p = player(name);
        if (p?.canRaise)
            p.raise();
    }

    // Off the card until it plays again. Not while it plays: the × is only
    // on a paused player, but it may have resumed as the click landed, and
    // would then vanish at its next pause.
    function dismiss(name) {
        if (player(name)?.isPlaying)
            return;
        dismissed = Object.assign({}, dismissed, {
            [name]: true
        });
    }

    // A player started or stopped playing (or was first seen playing).
    function stamp(name, playing) {
        lastPlayed = Object.assign({}, lastPlayed, {
            [name]: Date.now()
        });
        if (playing && dismissed[name]) {
            const d = Object.assign({}, dismissed);
            delete d[name];
            dismissed = d;
        }
    }

    // Players that have quit are forgotten.
    onMprisPlayersChanged: {
        const names = mprisPlayers.map(p => p.dbusName);
        const keep = map => Object.fromEntries(Object.entries(map).filter(([name]) => names.includes(name)));
        if (Object.keys(lastPlayed).some(n => !names.includes(n)))
            lastPlayed = keep(lastPlayed);
        if (Object.keys(dismissed).some(n => !names.includes(n)))
            dismissed = keep(dismissed);
    }

    Instantiator {
        model: Mpris.players

        delegate: Connections {
            required property var modelData

            target: modelData

            function onIsPlayingChanged() {
                root.stamp(modelData.dbusName, modelData.isPlaying);
            }

            Component.onCompleted: {
                if (modelData.isPlaying)
                    root.stamp(modelData.dbusName, true);
            }
        }
    }
}
