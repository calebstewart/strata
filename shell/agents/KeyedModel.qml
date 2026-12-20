// A list model of keys (role `key`) that follows `keys`, in order, while
// keeping the row of every key that stays. A Repeater on it keeps its
// delegates (and their spinners turning) when the list they come from is
// rebuilt with fresh objects, as every part update rebuilds it; given the
// fresh array itself, a Repeater makes every delegate again whenever any
// value in it changes. Delegates look their item up by `key`, and should
// cope with it gone for a moment: the row goes after the item does.
//
//   KeyedModel { id: rows; keys: win.sessions.map(a => a.id) }
//   Repeater { model: rows; Tab { required property string key ... } }
import QtQuick

ListModel {
    id: model

    // The keys, in the order the rows should take.
    property var keys: []

    onKeysChanged: sync()
    Component.onCompleted: sync()

    function sync() {
        const want = (keys ?? []).map(String).filter((k, i, all) => all.indexOf(k) === i);
        // The rows whose key left.
        for (let i = count - 1; i >= 0; i--)
            if (want.indexOf(get(i).key) < 0)
                remove(i);
        // Then each key in its place: moved from later on, or new.
        for (let i = 0; i < want.length; i++) {
            if (i < count && get(i).key === want[i])
                continue;
            let from = -1;
            for (let j = i + 1; j < count; j++)
                if (get(j).key === want[i]) {
                    from = j;
                    break;
                }
            if (from >= 0)
                move(from, i, 1);
            else
                insert(i, { key: want[i] });
        }
    }
}
