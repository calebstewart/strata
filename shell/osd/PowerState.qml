// When the charging pill shows, and what it says (#244): plugged in,
// unplugged, and once per plug-in when charging is done (full, or held at
// the charge limit). Held at the limit, the battery's firmware may flip
// between charging and discharging every few seconds; that is no new
// charge, and only plugging in again shows "Charged" again. Osd.qml feeds it the battery (Battery.qml) and
// strata-core's `power` part, and shows the pill on `changed`; it is plain
// QtQuick so the tests can drive it offscreen (nix/tests/osd.qml).
//
// The battery is watched rather than asked for over IPC, as the volume pill
// is: nothing in strata causes these, and each is one event. The first
// reading after the shell starts shows nothing, so a restart pops no pill.
// The words follow the battery while the pill is up, so a plug-in's usual
// pending charge, then charging, a moment later updates it in place.
import QtQuick
import "../power.js" as Power

QtObject {
    id: state

    // The battery: { present, known, percent, full, charging, chargingNow,
    // pluggedIn }. A reading that is not `known` (UPower's Unknown state,
    // which the display device passes through while it recomputes) says
    // nothing about the cable and is skipped.
    property var battery: ({ present: false })
    // strata-core's `power` part, or null.
    property var power: null

    // The last thing that happened: "plugged", "unplugged" or "charged";
    // "" before the first.
    property string event: ""

    // Something to show.
    signal changed

    readonly property bool held: Power.held(battery, power)
    readonly property bool aboveLimit: Power.aboveLimit(battery, power)

    // The pill's word and figure: "Charging" 64, "Plugged in · held at" 80,
    // "Plugged in · not charging" 97 (above the limit), "On battery" 64,
    // "Charged" 100, "Charged to" 80.
    readonly property string word: {
        if (event === "unplugged")
            return "On battery";
        if (battery.full)
            return "Charged";
        if (aboveLimit)
            return "Plugged in · not charging";
        if (held)
            return event === "charged" ? "Charged to" : "Plugged in · held at";
        return "Charging";
    }
    readonly property int percent: held && !aboveLimit ? (power?.charge?.end ?? battery.percent) : battery.percent
    readonly property bool plugged: event !== "unplugged"

    // Where the battery was at the last reading: null before the first.
    property var wasPlugged: null
    // Charging was seen since the plug-in, and its end not yet shown.
    property bool charging: false
    // Its end was shown since the plug-in: charging seen again (at the
    // limit, the firmware's flips) does not show it twice.
    property bool charged: false

    function update() {
        const b = battery;
        if (!b || !b.present || b.known === false)
            return;
        const plugged = !!b.pluggedIn;
        if (wasPlugged === null) {
            wasPlugged = plugged;
            charging = plugged && b.chargingNow;
            charged = false;
            return;
        }
        if (plugged !== wasPlugged) {
            wasPlugged = plugged;
            charging = plugged && b.chargingNow;
            charged = false;
            event = plugged ? "plugged" : "unplugged";
            changed();
            return;
        }
        if (!plugged)
            return;
        if (b.chargingNow && !b.full) {
            charging = !charged;
            return;
        }
        // Read here, not from `held`: its binding may not have caught up
        // with this change yet.
        if (charging && (b.full || Power.held(b, power))) {
            charging = false;
            charged = true;
            event = "charged";
            changed();
        }
    }

    onBatteryChanged: update()
    onPowerChanged: update()
}
