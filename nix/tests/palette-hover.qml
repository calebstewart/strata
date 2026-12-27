// Hover in the palette's results (shell/palette/PointerGate.qml, which
// Palette.qml's rows ask before hover selects one); run by
// nix/tests/palette-hover.nix. The rows are synthetic, laid out like the
// palette's: a ListView of 20 px rows whose model changes as you type.
import QtQuick
import QtTest
import "../palette"

TestCase {
    id: tc

    name: "PaletteHover"
    visible: true
    when: windowShown
    width: 200
    height: 200

    property int current: 0
    property int naiveCurrent: 0

    PointerGate {
        id: gate
    }

    // As Palette.qml's rows: hover selects only on real movement.
    ListView {
        id: list

        width: 100
        height: 200
        interactive: false
        model: ["a", "b", "c", "d", "e", "f"]

        delegate: Item {
            id: row

            required property int index

            width: 100
            height: 20

            MouseArea {
                anchors.fill: parent
                hoverEnabled: true
                onPositionChanged: mouse => {
                    if (gate.moved(this, mouse.x, mouse.y))
                        tc.current = row.index;
                }
                onClicked: tc.current = 100 + row.index
            }
        }
    }

    // What the rows did before: select on every hover enter. It shows
    // that a re-layout here does send hover under a still pointer, so the
    // tests above it test something.
    ListView {
        id: naive

        x: 100
        width: 100
        height: 200
        interactive: false
        model: ["a", "b", "c", "d", "e", "f"]

        delegate: Item {
            id: nrow

            required property int index

            width: 100
            height: 20

            MouseArea {
                anchors.fill: parent
                hoverEnabled: true
                onEntered: tc.naiveCurrent = nrow.index
            }
        }
    }

    function init() {
        list.model = ["a", "b", "c", "d", "e", "f"];
        naive.model = ["a", "b", "c", "d", "e", "f"];
        gate.reset();
        current = 0;
        naiveCurrent = 0;
        mouseMove(tc, 190, 190);
        wait(20);
    }

    // Typing: the best match is first again, and the rows re-lay out under
    // the pointer, which has not moved.
    function type(view, rows) {
        view.model = rows;
        tc.current = 0;
        tc.naiveCurrent = 0;
        // Hover under a still pointer comes with the next frames.
        wait(100);
    }

    // The pointer comes to (x, y) from just above it.
    function point(x, y) {
        mouseMove(tc, x, y - 1);
        mouseMove(tc, x, y);
    }

    function test_1_moving_selects() {
        mouseMove(tc, 50, 30);
        mouseMove(tc, 50, 31);
        compare(current, 1);
        mouseMove(tc, 50, 70);
        compare(current, 3);
    }

    // The pointer sat where the list appeared: no row is picked by it.
    function test_2_first_position_only_noted() {
        gate.reset();
        mouseMove(tc, 50, 50);
        compare(current, 0);
        mouseMove(tc, 51, 50);
        compare(current, 2);
    }

    function test_3_relayout_under_still_pointer_keeps_current() {
        point(50, 50);
        compare(current, 2);
        type(list, ["d", "a", "f", "b"]);
        compare(current, 0);
        type(list, ["f", "e", "d", "c", "b", "a"]);
        compare(current, 0);
        type(list, ["x"]);
        type(list, ["a", "b", "c"]);
        compare(current, 0);
    }

    function test_4_without_the_gate_relayout_steals() {
        point(150, 50);
        compare(naiveCurrent, 2);
        type(naive, ["x"]);
        type(naive, ["a", "b", "c"]);
        compare(naiveCurrent, 2);
    }

    // After typing, moving onto a row (or within the one under the
    // pointer) selects it.
    function test_5_moving_after_typing_selects() {
        point(50, 50);
        compare(current, 2);
        type(list, ["d", "a", "f", "b"]);
        compare(current, 0);
        mouseMove(tc, 50, 51);
        compare(current, 2);
        type(list, ["d", "a", "f", "b", "c"]);
        mouseMove(tc, 50, 75);
        compare(current, 3);
    }

    function test_6_click_activates() {
        mouseClick(tc, 50, 30);
        compare(current, 101);
    }
}
