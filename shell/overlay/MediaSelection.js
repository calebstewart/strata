// Which media players the overlay's now-playing card (MediaCard) shows, and
// in what order, as plain functions over plain values so the test can drive
// them. MediaInfo feeds it the MPRIS players; nothing here reads D-Bus.
//
// A player is { name, identity, playing, stopped, title, artist, album,
// artUrl, canPrevious, canNext, canToggle, canRaise }, `name` being its
// D-Bus name (org.mpris.MediaPlayer2.spotify), unique while it runs.
.pragma library

// playerctld re-exports whichever player is active under its own name: shown,
// it would put the same track on the card twice.
function isProxy(name) {
    return name === "org.mpris.MediaPlayer2.playerctld" || name.startsWith("org.mpris.MediaPlayer2.playerctld.");
}

// The names of the players on the card, in order. On it: a player that is
// playing, or paused and not dismissed. Off it: a stopped one (nothing to
// resume) and playerctld. Playing ones come first, then paused ones; each
// group most recently played first (`lastPlayed`: name -> ms, stamped when
// a player starts or stops playing; a player never stamped is oldest).
function order(players, lastPlayed, dismissed) {
    const onCard = players.filter(p => !isProxy(p.name) && !p.stopped && (p.playing || !dismissed[p.name]));
    const recent = (a, b) => (lastPlayed[b.name] ?? 0) - (lastPlayed[a.name] ?? 0);
    const playing = onCard.filter(p => p.playing).sort(recent);
    const paused = onCard.filter(p => !p.playing).sort(recent);
    return playing.concat(paused).map(p => p.name);
}

// The player to show once `name` has left the card: the nearest one after
// it in the old order that is still there, else the nearest before it, else
// the first; "" with none left.
function neighbour(oldNames, newNames, name) {
    const i = oldNames.indexOf(name);
    if (i >= 0) {
        for (let j = i + 1; j < oldNames.length; j++) {
            if (newNames.includes(oldNames[j]))
                return oldNames[j];
        }
        for (let j = i - 1; j >= 0; j--) {
            if (newNames.includes(oldNames[j]))
                return oldNames[j];
        }
    }
    return newNames[0] ?? "";
}

// The card's title: the track, else the player's name (a browser tab with no
// metadata yet).
function title(p) {
    return p.title || p.identity || "Unknown";
}

// The line under it: artist and album, each left out when empty.
function detail(p) {
    return [p.artist, p.album].filter(x => x).join(" · ");
}

// Art the card loads: a local file or a web URL. Anything else (empty, or a
// scheme Image may not load) gets the placeholder.
function loadableArt(url) {
    return /^(file|https?):\/\//.test(url ?? "");
}
