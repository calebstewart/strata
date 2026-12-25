// The desktop's system card (#403): the CPU over the last minute and the
// memory in use, from strata-core's sampler (`sysmon.watch`, as the system
// monitor reads it). It watches only while it exists: the desktop unloads
// it whenever a window, a special workspace or the lock screen covers it.
import QtQuick
import ".."
import "../sysmon"
import "../sysmon/sysmon.js" as Sysmon

DesktopCard {
    id: card

    // This card's watch, -1 while none answered.
    property int watch: -1
    property bool stopped: false
    property var hist: ({
            total: [],
            net: {}
        })
    property var cpu: null
    property var memory: null

    contentHeight: column.implicitHeight

    function start() {
        if (!StrataState.connected)
            return;
        StrataState.call("sysmon.watch", {}, (err, result) => {
            if (err || !result)
                return;
            if (card.stopped)
                StrataState.call("sysmon.unwatch", {
                    watch: result.watch
                });
            else
                card.watch = result.watch;
        });
    }

    Component.onCompleted: start()
    Component.onDestruction: {
        stopped = true;
        if (watch >= 0)
            StrataState.call("sysmon.unwatch", {
                watch: watch
            });
    }

    Connections {
        target: StrataState

        // A new connection has no watches: start again.
        function onConnectedChanged() {
            card.watch = -1;
            if (StrataState.connected)
                card.start();
        }

        // Samples for the system monitor's own watch come on the same
        // connection; only this card's count. One sent before the answer
        // to sysmon.watch is dropped: the next comes a moment later.
        function onEvent(method, params) {
            if (method !== "sysmon.sample" || card.watch < 0 || params?.watch !== card.watch)
                return;
            card.hist = Sysmon.history(card.hist, params);
            card.cpu = params.cpu ?? null;
            card.memory = params.memory ?? null;
        }
    }

    Column {
        id: column

        width: parent.width
        spacing: Theme.spaceS

        Text {
            textFormat: Text.PlainText
            color: Theme.text3
            font: Theme.eyebrow
            text: "System"
        }

        Item {
            width: parent.width
            height: cpuLabel.implicitHeight

            Text {
                id: cpuLabel

                textFormat: Text.PlainText
                color: Theme.text2
                font: Theme.hint
                text: "CPU " + Sysmon.percent(card.cpu?.total)
            }
        }

        Spark {
            width: parent.width
            height: Theme.controlHeight
            values: card.hist.total
            color: Theme.accent
        }

        Text {
            textFormat: Text.PlainText
            color: Theme.text2
            font: Theme.hint
            text: "Memory " + (card.memory ? Sysmon.gib(card.memory.used) + " / " + Sysmon.gib(card.memory.total) + " GiB" : "--")
        }

        Rectangle {
            width: parent.width
            height: Theme.trackHeight
            radius: height / 2
            color: Theme.surfaceHigh

            Rectangle {
                width: card.memory?.total > 0 ? parent.width * Math.min(1, card.memory.used / card.memory.total) : 0
                height: parent.height
                radius: parent.radius
                color: Theme.accent
            }
        }
    }
}
