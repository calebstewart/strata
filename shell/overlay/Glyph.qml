// A line icon for the overlay's system tiles, drawn from SVG path data on a
// 24-unit grid in one colour.
// Sized like Theme.iconSize unless set.
import QtQuick
import ".."

Canvas {
    id: glyph

    // wifi, wifi-off, wired, bt, bt-off, volume, mute, mic, mic-off, webcam,
    // headphones, mouse, sun, coin, chevron, check, lock, cup, moon,
    // moon-off, clock, window, display, keyboard,
    // play, pause, prev, next, note, close, bolt, leaf, gauge, battery,
    // battery-full, battery-limit, plug, shield, shield-off, sunset, pin,
    // and the weather's (#406): cloud, partly, partly-night, fog, rain,
    // snow, storm, drop, cloud-off.
    // Anything else draws `path` instead, if set: SVG path data on the same
    // grid, stroked as the others are (an external tile's own icon, #367).
    property string name
    property string path
    property color color: Theme.text2
    // Scales every line's width: under 1 for a glyph drawn large (the
    // weather card's), so its lines are not heavy.
    property real weight: 1

    // Each icon is a list of strokes: SVG path data, whether it is also
    // filled, and its opacity. Lines are 2.2 units wide, with round ends.
    readonly property var icons: {
        const wifiArcs = "M2 8.5a15 15 0 0 1 20 0M5 12.5a10 10 0 0 1 14 0M8.5 16.3a5 5 0 0 1 7 0";
        const dot = "M10.7 19.6a1.3 1.3 0 1 0 2.6 0a1.3 1.3 0 1 0 -2.6 0z";
        const rune = "M7 7l10 10-5 4.5V2.5L17 7 7 17";
        const speaker = "M4 9.5h3.5L12 5v14l-4.5-4.5H4z";
        const capsule = "M12 2.5a3 3 0 0 1 3 3v5.5a3 3 0 0 1 -6 0v-5.5a3 3 0 0 1 3 -3z";
        const stand = "M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5v3.5";
        // A bell and its clapper below (strata's own sounds, #425).
        const bell = "M12 3a5.5 5.5 0 0 1 5.5 5.5v4l2 3.5h-15l2-3.5v-4A5.5 5.5 0 0 1 12 3z";
        const clapper = "M10 19.5a2 2 0 0 0 4 0";
        // A rounded 4x7 cup at x, from y 14 (the headphones).
        // A battery on its side, its terminal on the right.
        const battery = "M5 7.5h12a1.5 1.5 0 0 1 1.5 1.5v6a1.5 1.5 0 0 1 -1.5 1.5h-12a1.5 1.5 0 0 1 -1.5 -1.5v-6a1.5 1.5 0 0 1 1.5 -1.5zM21 10.5v3";
        // Weather (#406): a cloud, and a smaller one low on the right for
        // under a sun or moon; one higher up, with room below for rain.
        const cloud = "M7 19h10a4.5 4.5 0 0 0 .6 -9a6 6 0 0 0 -11.5 1.6A3.8 3.8 0 0 0 7 19z";
        const lowCloud = "M9 20h8.5a3.8 3.8 0 0 0 .5 -7.6a5 5 0 0 0 -9.6 1.4A3.1 3.1 0 0 0 9 20z";
        const highCloud = "M7 15h10a4 4 0 0 0 .5 -8a5.5 5.5 0 0 0 -10.5 1.5A3.3 3.3 0 0 0 7 15z";
        const earcup = x => "M" + (x + 1.5) + " 14h1a1.5 1.5 0 0 1 1.5 1.5v4a1.5 1.5 0 0 1 -1.5 1.5h-1a1.5 1.5 0 0 1 -1.5 -1.5v-4a1.5 1.5 0 0 1 1.5 -1.5z";
        return {
            "wifi": [{ d: wifiArcs }, { d: dot, fill: true }],
            "wifi-off": [{ d: wifiArcs, opacity: 0.5 }, { d: "M3 3l18 18" }],
            "wired": [{ d: "M5.5 9h13a1.5 1.5 0 0 1 1.5 1.5v7a1.5 1.5 0 0 1 -1.5 1.5h-13a1.5 1.5 0 0 1 -1.5 -1.5v-7a1.5 1.5 0 0 1 1.5 -1.5zM8 9V5h8v4M8 19v-4M12 19v-4M16 19v-4" }],
            "bt": [{ d: rune }],
            "bt-off": [{ d: rune, opacity: 0.5 }, { d: "M3 3l18 18" }],
            "volume": [{ d: speaker, fill: true }, { d: "M16 9a4.5 4.5 0 0 1 0 6M18.8 6.3a8.5 8.5 0 0 1 0 11.4" }],
            "mute": [{ d: speaker, fill: true }, { d: "M16.5 9.5l5 5M21.5 9.5l-5 5" }],
            "bell": [{ d: bell, fill: true }, { d: clapper }],
            "bell-off": [{ d: bell, fill: true, opacity: 0.5 }, { d: clapper, opacity: 0.5 }, { d: "M3 3l18 18" }],
            "mic": [{ d: capsule, fill: true }, { d: stand }],
            "mic-off": [{ d: capsule, fill: true, opacity: 0.5 }, { d: stand, opacity: 0.5 }, { d: "M3 3l18 18" }],
            "webcam": [{ d: "M5 6.5h9a2 2 0 0 1 2 2v7a2 2 0 0 1 -2 2h-9a2 2 0 0 1 -2 -2v-7a2 2 0 0 1 2 -2zM16 10.5l5-3v9l-5-3z" }],
            "sun": [{ d: "M8 12a4 4 0 1 0 8 0a4 4 0 1 0 -8 0z", fill: true }, { d: "M12 2.5v2M12 19.5v2M2.5 12h2M19.5 12h2M5.3 5.3l1.4 1.4M17.3 17.3l1.4 1.4M5.3 18.7l1.4-1.4M17.3 6.7l1.4-1.4" }],
            "coin": [{ d: "M15.5 8.5c-.6-1.2-1.9-2-3.5-2-2 0-3.5 1.1-3.5 2.7 0 3.6 7 1.9 7 5.6 0 1.6-1.5 2.7-3.5 2.7-1.7 0-3.1-.8-3.6-2.1M12 4.5v2M12 17.5v2" }],
            "headphones": [{ d: "M4 15v-3a8 8 0 0 1 16 0v3" }, { d: earcup(3), fill: true }, { d: earcup(17), fill: true }],
            "mouse": [{ d: "M12 3a6 6 0 0 1 6 6v6a6 6 0 0 1 -12 0v-6a6 6 0 0 1 6 -6zM12 7v3" }],
            "chevron": [{ d: "M6 9l6 6 6-6", width: 3.6 }],
            "check": [{ d: "M5 12.5l4.5 4.5L19 7.5", width: 2.6 }],
            "plus": [{ d: "M12 5v14M5 12h14" }],
            "lock": [{ d: "M7 11h10a2 2 0 0 1 2 2v6a2 2 0 0 1 -2 2h-10a2 2 0 0 1 -2 -2v-6a2 2 0 0 1 2 -2zM8 11V8a4 4 0 0 1 8 0v3" }],
            // Keep awake: a cup with steam; and idling again.
            "cup": [{ d: "M4.5 9.5h11v4.5a5 5 0 0 1 -5 5h-1a5 5 0 0 1 -5 -5zM15.5 11h1.5a2.5 2.5 0 0 1 0 5h-1.5M8 3.5v2.5M12 3.5v2.5" }],
            "moon": [{ d: "M20 14.5A8.5 8.5 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z" }],
            // Focus mode turning off (the OSD's focus pill, #248).
            "moon-off": [{ d: "M20 14.5A8.5 8.5 0 1 1 9.5 4a6.5 6.5 0 0 0 10.5 10.5z", opacity: 0.5 }, { d: "M3 3l18 18" }],
            // Night light (#252): the sun half under the horizon, its rays
            // above. Not the moon, which is focus mode's.
            "sunset": [{ d: "M6 17a6 6 0 0 1 12 0M2.5 20.5h19M12 3.5v3M4.2 8.7l2 1.6M19.8 8.7l-2 1.6" }],
            // Location (#431): a map pin.
            "pin": [{ d: "M12 21s-6.5-6.2-6.5-11.5a6.5 6.5 0 0 1 13 0C18.5 14.8 12 21 12 21z" }, { d: "M10 9.5a2 2 0 1 0 4 0a2 2 0 1 0 -4 0z", fill: true }],
            "clock": [{ d: "M12 3.5a8.5 8.5 0 1 0 0 17a8.5 8.5 0 1 0 0 -17zM12 7.5V12l3 2" }],
            // A window holding idle off (keep awake's "Held by", #433).
            "window": [{ d: "M5 4.5h14a2 2 0 0 1 2 2v11a2 2 0 0 1 -2 2h-14a2 2 0 0 1 -2 -2v-11a2 2 0 0 1 2 -2zM3 9h18" }],
            // A monitor on its stand, and a keyboard with a row of keys and a
            // space bar (#439).
            "display": [{ d: "M4.5 4h15a1.5 1.5 0 0 1 1.5 1.5v9a1.5 1.5 0 0 1 -1.5 1.5h-15a1.5 1.5 0 0 1 -1.5 -1.5v-9a1.5 1.5 0 0 1 1.5 -1.5zM12 16v4M8 20h8" }],
            "keyboard": [{ d: "M4 6.5h16a1.5 1.5 0 0 1 1.5 1.5v8a1.5 1.5 0 0 1 -1.5 1.5h-16a1.5 1.5 0 0 1 -1.5 -1.5v-8a1.5 1.5 0 0 1 1.5 -1.5zM8.5 14h7" }, { d: "M6.5 10h.01M9.5 10h.01M12.5 10h.01M15.5 10h.01M18 10h.01", width: 2.6 }],
            // The now-playing card: its controls, art placeholder and dismiss.
            "play": [{ d: "M8.5 5.5v13l10-6.5z", fill: true }],
            "pause": [{ d: "M7.5 6h2.5v12h-2.5zM14 6h2.5v12h-2.5z", fill: true }],
            "prev": [{ d: "M18 6.5v11l-8-5.5z", fill: true }, { d: "M6.5 6v12" }],
            "next": [{ d: "M6 6.5v11l8-5.5z", fill: true }, { d: "M17.5 6v12" }],
            "note": [{ d: "M9 17.5V5.5l11-2v12" }, { d: "M9 17.5a3 3 0 1 1 -6 0a3 3 0 1 1 6 0zM20 15.5a3 3 0 1 1 -6 0a3 3 0 1 1 6 0z", fill: true }],
            // Power profiles (#244): performance, power saver, balanced.
            "bolt": [{ d: "M13.5 2.5L5 13.5h6l-1 8 8.5-11h-6z", fill: true }],
            "leaf": [{ d: "M19.5 4.5c-9 0-14.5 4-14.5 10a5 5 0 0 0 5 5c6 0 9.5-6 9.5-15zM4 20.5c3-5 6.5-8 10.5-10" }],
            "gauge": [{ d: "M3.5 16.5a8.5 8.5 0 1 1 17 0M12 16.5l4-5.5" }, { d: "M10.6 16.5a1.4 1.4 0 1 0 2.8 0a1.4 1.4 0 1 0 -2.8 0z", fill: true }],
            // The battery and its charge limit: an outline, nearly full,
            // with a line at the limit, and the charger's plug.
            "battery": [{ d: battery }],
            "battery-full": [{ d: battery }, { d: "M5.5 9.5h11v5h-11z", fill: true }],
            "battery-limit": [{ d: battery }, { d: "M5.5 9.5h7.5v5h-7.5z", fill: true }, { d: "M15.5 6v12", width: 1.6 }],
            "plug": [{ d: "M9 3.5v4M15 3.5v4M6.5 7.5h11v3a5.5 5.5 0 0 1 -11 0zM12 16v4.5" }],
            // VPN: a shield, ticked while one is up.
            "shield": [{ d: "M12 3l7.5 3v5.5c0 4.6-3.2 8.3-7.5 9.9c-4.3-1.6-7.5-5.3-7.5-9.9V6z" }, { d: "M8.8 12.2l2.2 2.2l4.2-4.4", width: 2 }],
            "shield-off": [{ d: "M12 3l7.5 3v5.5c0 4.6-3.2 8.3-7.5 9.9c-4.3-1.6-7.5-5.3-7.5-9.9V6z" }],
            "close": [{ d: "M6 6l12 12M18 6L6 18", width: 3 }],
            // Weather (#406), by WMO code (shell/desktop/weather.js).
            "cloud": [{ d: cloud }],
            "partly": [{ d: "M9 3.5v1.3M3.5 9h1.3M5.1 5.1l.9.9M12.9 5.1l-.9.9M5.6 11.6A3.8 3.8 0 0 1 12.4 7.6" }, { d: lowCloud }],
            "partly-night": [{ d: "M11.5 9.5A4.5 4.5 0 0 1 5 5a4.5 4.5 0 1 0 6.5 4.5z" }, { d: lowCloud }],
            "fog": [{ d: "M4 9h16M6 13h12M4 17h16" }],
            "rain": [{ d: highCloud }, { d: "M8.5 18l-1 2.5M12.5 18l-1 2.5M16.5 18l-1 2.5" }],
            "snow": [{ d: highCloud }, { d: "M8 19h.01M12 18.5h.01M16 19h.01M10 21.5h.01M14 21.5h.01", width: 2.8 }],
            "storm": [{ d: highCloud }, { d: "M12.5 15l-2 3.5h3l-2 3.5" }],
            "drop": [{ d: "M12 3.5s-5.5 6-5.5 10a5.5 5.5 0 0 0 11 0c0-4-5.5-10-5.5-10z" }],
            "cloud-off": [{ d: cloud, opacity: 0.5 }, { d: "M3 3l18 18" }]
        };
    }

    implicitWidth: Theme.iconSize
    implicitHeight: Theme.iconSize

    onPaint: {
        const ctx = getContext("2d");
        ctx.reset();
        const strokes = icons[name] ?? (path !== "" ? [{ d: path }] : []);
        ctx.scale(width / 24, height / 24);
        ctx.lineCap = "round";
        ctx.lineJoin = "round";
        ctx.strokeStyle = color;
        ctx.fillStyle = color;
        for (const s of strokes) {
            ctx.globalAlpha = s.opacity ?? 1;
            ctx.lineWidth = (s.width ?? 2.2) * weight;
            ctx.path = s.d;
            if (s.fill)
                ctx.fill();
            ctx.stroke();
        }
    }

    // Whether `name` is one of the icons above.
    readonly property bool known: name in icons

    onNameChanged: requestPaint()
    onPathChanged: requestPaint()
    onWeightChanged: requestPaint()
    onColorChanged: requestPaint()
    onWidthChanged: requestPaint()
    onHeightChanged: requestPaint()
}
