// The keys just pressed (#495, shell/osd); run by nix/tests/keys-osd.nix.
// `state` gets the times KeysOsd.qml would pass it; `chord` the plain values
// it would set.
import QtQuick
import QtTest
import "../osd"
import "../osd/keys.js" as Keys
import ".."

Rectangle {
    width: 600
    height: 200
    color: Theme.background

    KeysState {
        id: state

        hold: 2000
        maxRows: 3
    }

    KeyChord {
        id: chord

        x: 20
        y: 20
    }

    TestCase {
        name: "KeysOsd"
        when: windowShown

        function init() {
            state.clear();
            chord.combo = "";
            chord.name = "";
            chord.count = 1;
        }

        // Every item under `item` called `name`.
        function named(item, name) {
            let out = item.objectName === name ? [item] : [];
            for (const c of item.children)
                out = out.concat(named(c, name));
            return out;
        }

        function rows() {
            const out = [];
            for (let i = 0; i < state.rows.count; i++) {
                const r = state.rows.get(i);
                out.push(r.name + "×" + r.count);
            }
            return out;
        }

        function test_keycaps() {
            compare(Keys.caps("ALT+SHIFT+H"), ["Alt", "Shift", "H"]);
            compare(Keys.caps("SUPER+Return"), ["Super", "Enter"]);
            compare(Keys.caps("CTRL+left"), ["Ctrl", "←"]);
            compare(Keys.caps("ALT+grave"), ["Alt", "`"]);
            compare(Keys.caps("ALT+Space"), ["Alt", "Space"]);
            compare(Keys.caps("ALT+q"), ["Alt", "Q"]);
            compare(Keys.caps("SUPER+XF86AudioMute"), ["Super", "AudioMute"]);
            compare(Keys.caps("ALT+F12"), ["Alt", "F12"]);
            compare(Keys.caps(""), []);
        }

        function test_titles() {
            compare(Keys.title("move-column-left"), "Move column left");
            compare(Keys.title("screenshot_region"), "Screenshot region");
            compare(Keys.title("palette"), "Palette");
            compare(Keys.title(""), "");
        }

        function test_a_repeat_merges_into_the_newest_row() {
            state.press("ALT+H", "focus-left", 0);
            state.press("ALT+H", "focus-left", 500);
            state.press("ALT+H", "focus-left", 900);
            compare(rows(), ["focus-left×3"]);
            // Another chord between makes the next one a row of its own.
            state.press("ALT+L", "focus-right", 1000);
            state.press("ALT+H", "focus-left", 1100);
            compare(rows(), ["focus-left×3", "focus-right×1", "focus-left×1"]);
        }

        function test_at_most_three_rows_the_oldest_goes() {
            state.press("ALT+A", "a", 0);
            state.press("ALT+B", "b", 10);
            state.press("ALT+C", "c", 20);
            state.press("ALT+D", "d", 30);
            compare(rows(), ["b×1", "c×1", "d×1"]);
        }

        function test_each_row_is_held_from_its_last_press() {
            state.press("ALT+H", "focus-left", 0);
            state.press("ALT+L", "focus-right", 1500);
            compare(state.nextExpiry(1500), 500);
            state.expire(1999);
            compare(rows(), ["focus-left×1", "focus-right×1"]);
            state.expire(2000);
            compare(rows(), ["focus-right×1"]);
            compare(state.nextExpiry(2000), 1500);
            state.expire(3500);
            compare(rows(), []);
            compare(state.nextExpiry(3500), -1);

            // A merged repeat starts its hold again.
            state.press("ALT+H", "focus-left", 0);
            state.press("ALT+H", "focus-left", 1900);
            state.expire(3000);
            compare(rows(), ["focus-left×2"]);
        }

        function test_a_held_out_repeat_is_a_new_row() {
            state.press("ALT+H", "focus-left", 0);
            state.press("ALT+H", "focus-left", 2500);
            compare(rows(), ["focus-left×1"]);
        }

        function test_the_pill() {
            chord.combo = "ALT+SHIFT+H";
            chord.name = "move-column-left";
            chord.count = 1;
            const caps = named(chord, "cap");
            compare(caps.length, 3);
            const name = findChild(chord, "name");
            compare(name.text, "Move column left");
            const count = findChild(chord, "count");
            compare(count.visible, false);
            chord.count = 4;
            compare(count.visible, true);
            compare(count.text, "×4");
            // The Row lays out at the next polish.
            tryVerify(() => chord.implicitWidth > name.implicitWidth + caps[0].width + caps[2].width);
            verify(chord.implicitHeight > 0);
        }
    }
}
