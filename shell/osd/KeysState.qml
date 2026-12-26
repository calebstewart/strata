// The keys pill's rows (#495): the chords just pressed, newest last. A
// chord stays `hold` ms after it was last pressed. The same chord again
// within that merges into the newest row's count ("Focus left ×3") rather
// than adding a row, and at most `maxRows` show: the oldest goes first.
//
// Plain calls with the time passed in, so nix/tests/keys-osd.qml can drive
// it; KeysOsd.qml feeds it the `keys` part and a timer.
import QtQuick

QtObject {
    id: state

    property int hold: 2000
    property int maxRows: 3
    readonly property ListModel rows: ListModel {}
    property int nextId: 0

    function press(combo, name, now) {
        expire(now);
        const last = rows.count > 0 ? rows.get(rows.count - 1) : null;
        if (last && last.combo === combo && last.name === name) {
            rows.setProperty(rows.count - 1, "count", last.count + 1);
            rows.setProperty(rows.count - 1, "at", now);
            return;
        }
        nextId += 1;
        rows.append({
            uid: nextId,
            combo: combo,
            name: name,
            count: 1,
            at: now
        });
        while (rows.count > maxRows)
            rows.remove(0);
    }

    // Drops the rows held long enough.
    function expire(now) {
        for (let i = rows.count - 1; i >= 0; i--) {
            if (now - rows.get(i).at >= hold)
                rows.remove(i);
        }
    }

    function clear() {
        rows.clear();
    }

    // Milliseconds from `now` until the next row goes; -1 with none.
    function nextExpiry(now) {
        let soonest = -1;
        for (let i = 0; i < rows.count; i++) {
            const left = Math.max(0, rows.get(i).at + hold - now);
            if (soonest < 0 || left < soonest)
                soonest = left;
        }
        return soonest;
    }
}
