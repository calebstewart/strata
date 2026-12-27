// Whether the pointer really moved, for hover that selects a row.
//
// A list that re-lays out under a still pointer (the palette's results as
// you type) gets hover events all the same: Qt sends one for the item now
// under the pointer, at the position it already had. Selecting on those
// takes the selection off the best match while the pointer sits there.
// One gate is shared by every row: it keeps the last position in scene
// coordinates, so a row that moved under the pointer sees no movement.
//
// The first position after reset() is only noted: the pointer was
// wherever it was when the list appeared, which says nothing about the
// rows.
import QtQuick

QtObject {
    property real x: NaN
    property real y: NaN

    function reset(): void {
        x = NaN;
        y = NaN;
    }

    // True when (px, py), in item's coordinates, is somewhere else in the
    // scene than the last position seen.
    function moved(item: Item, px: real, py: real): bool {
        const p = item.mapToItem(null, px, py);
        const seen = !isNaN(x) && Math.abs(p.x - x) < 0.5 && Math.abs(p.y - y) < 0.5;
        const first = isNaN(x);
        x = p.x;
        y = p.y;
        return !first && !seen;
    }
}
