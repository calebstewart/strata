// The system monitor's cards, process row and kill bar (shell/sysmon),
// drawn from a stand-in for SystemMonitor.qml; run by
// nix/tests/sysmon-view.nix. The sample is synthetic.
import QtQuick
import QtTest
import ".."
import "../sysmon"
import "../sysmon/sysmon.js" as Sysmon

Item {
    id: view

    width: 1000
    height: 900

    QtObject {
        id: monitor

        property var sample: ({
                host: "stewos",
                uptime: 3600,
                cpu: { total: 0.23, cores: [0.1, 0.5, 0.9, 0.0], load: [1.84, 1.52, 1.1], mhz: 2900, celsius: 58 },
                memory: { total: 32 * 1073741824, used: 11 * 1073741824, cached: 8 * 1073741824, free: 13 * 1073741824, swapTotal: 0, swapUsed: 0 },
                net: [{ name: "wlp0s20f3", kind: "wifi", rx: 4810000, tx: 212000 }],
                processes: []
            })
        property var hist: ({ total: [0.1, 0.2, 0.23], cores: [[0.1], [0.5], [0.9], [0]], net: { wlp0s20f3: { rx: [1, 4810000], tx: [1, 212000] } } })
        property int current: 0
        property var confirm: null

        function select(i) {
            current = i;
        }
    }

    Column {
        width: 940
        spacing: 8

        CpuCard {
            id: cpu
            monitor: monitor
            width: 540
        }
        MemoryCard {
            id: mem
            monitor: monitor
            width: 400
        }
        NetCard {
            id: net
            monitor: monitor
            width: 400
        }
        ProcessRow {
            id: mine
            monitor: monitor
            index: 0
            width: 900
            modelData: ({ pid: 1482, start: 1, name: "Hyprland", args: "--flag", user: "caleb", uid: 1000, own: true, guard: "compositor", cpu: 0.021, rss: 286 * 1048576 })
        }
        ProcessRow {
            id: theirs
            monitor: monitor
            index: 1
            width: 900
            modelData: ({ pid: 612, start: 1, name: "systemd-journald", args: "", user: "root", uid: 0, own: false, guard: null, cpu: null, rss: 64 * 1048576 })
        }
        KillBar {
            id: bar
            monitor: monitor
            width: 900
        }
    }

    function texts(item) {
        let out = [];
        if (item.text !== undefined && typeof item.text === "string" && item.visible !== false)
            out.push(item.text);
        for (let i = 0; i < item.children.length; i++)
            out = out.concat(texts(item.children[i]));
        return out;
    }

    TestCase {
        name: "SysmonView"
        when: windowShown

        function test_cpu_card() {
            const t = view.texts(cpu);
            verify(t.indexOf("23%") >= 0, t);
            verify(t.indexOf("load 1.84 1.52 1.10") >= 0, t);
            verify(t.indexOf("2.9 GHz · 58 °C") >= 0, t);
            // A cell per core.
            verify(t.indexOf("90%") >= 0, t);
            verify(t.indexOf("3") >= 0, t);
        }

        function test_memory_and_net() {
            const m = view.texts(mem);
            verify(m.indexOf("11.0") >= 0, m);
            verify(m.indexOf("none") >= 0, m);
            const n = view.texts(net);
            verify(n.indexOf("↓ 4.81 MB/s") >= 0, n);
            verify(n.indexOf("wifi") >= 0, n);
        }

        function test_rows() {
            const a = view.texts(mine);
            verify(a.indexOf("Hyprland") >= 0, a);
            verify(a.indexOf("session") >= 0, a);
            verify(a.indexOf("2.1%") >= 0, a);
            verify(a.indexOf("286 MiB") >= 0, a);
            verify(mine.selected);
            const b = view.texts(theirs);
            verify(b.indexOf("--") >= 0, b);
            verify(!theirs.selected);
            verify(Qt.colorEqual(theirs.ink, Theme.text3));
        }

        function test_kill_bar() {
            const hypr = mine.modelData;
            monitor.confirm = Object.assign({ key: Sysmon.key(hypr), process: hypr, force: true }, Sysmon.confirmation(hypr, true));
            let t = view.texts(bar);
            verify(t.indexOf("Force kill Hyprland 1482? This ends your session.") >= 0, t);
            verify(t.indexOf("Shift+Enter") >= 0, t);
            const plain = { pid: 5, start: 1, name: "cargo", own: true, guard: null };
            monitor.confirm = Object.assign({ key: "5:1", process: plain, force: false }, Sysmon.confirmation(plain, false));
            t = view.texts(bar);
            verify(t.indexOf("Enter") >= 0, t);
            verify(t.indexOf("Shift+Enter") < 0, t);
        }
    }
}
