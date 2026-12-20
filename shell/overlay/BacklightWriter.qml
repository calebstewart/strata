// The brightness tile's write path, as plain logic (SystemInfo runs the
// actual logind call): the percent-to-raw mapping, the floor, and the rate
// limit. A drag asks for many levels a second; at most one write is in
// flight, and while it is, only the latest request is kept (the last value
// wins). `write(device, raw)` goes out for each call to make, and the owner
// calls `finished()` when it returns.
import QtQuick

QtObject {
    id: writer

    // The sysfs device name and its max_brightness.
    property string device: ""
    property int max: 0
    // The lowest raw value ever written: 0 can mean the panel is off.
    readonly property int floorRaw: 1

    property bool busy: false
    // The raw value waiting for the call in flight, or -1.
    property int pending: -1
    readonly property bool active: busy || pending >= 0

    signal write(string device, int raw)

    // A level of 0..1 as the raw value, never below the floor and never
    // above max.
    function rawFor(level) {
        return Math.min(max, Math.max(floorRaw, Math.round(level * max)));
    }

    function request(level) {
        if (device === "" || max <= 0)
            return;
        pending = rawFor(level);
        flush();
    }

    // The call in flight has returned.
    function finished() {
        busy = false;
        flush();
    }

    function flush() {
        if (busy || pending < 0)
            return;
        const raw = pending;
        pending = -1;
        busy = true;
        write(device, raw);
    }
}
