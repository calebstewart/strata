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
        property string view: "live"
        property var about: null
        property string aboutError: ""

        function select(i) {
            current = i;
        }

        function setView(v) {
            monitor.view = v;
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
            process: ({ pid: 1482, start: 1, name: "Hyprland", args: "--flag", user: "caleb", uid: 1000, own: true, guard: "compositor", cpu: 0.021, rss: 286 * 1048576 })
        }
        ProcessRow {
            id: theirs
            monitor: monitor
            index: 1
            width: 900
            process: ({ pid: 612, start: 1, name: "systemd-journald", args: "", user: "root", uid: 0, own: false, guard: null, cpu: null, rss: 64 * 1048576 })
        }
        KillBar {
            id: bar
            monitor: monitor
            width: 900
        }
        ViewTabs {
            id: tabs
            monitor: monitor
        }
    }

    AboutView {
        id: aboutView
        monitor: monitor
        x: 0
        y: 0
        width: 940
        height: 480
        visible: false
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
            const hypr = mine.process;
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
    
        function test_tabs() {
            const t = view.texts(tabs);
            verify(t.indexOf("Live") >= 0 && t.indexOf("About") >= 0, t);
            verify(t.indexOf("Ctrl+Tab") >= 0, t);
            const about = findChild(tabs, "tab-about");
            verify(about);
            mouseClick(about);
            compare(monitor.view, "about");
            verify(about.on);
            mouseClick(findChild(tabs, "tab-live"));
            compare(monitor.view, "live");
        }

        function test_about_view() {
            aboutView.visible = true;
            monitor.about = null;
            verify(view.texts(aboutView).indexOf("Reading…") >= 0);
            monitor.aboutError = "no strata-core";
            verify(view.texts(aboutView).indexOf("Could not read this machine: no strata-core") >= 0);
            monitor.aboutError = "";
            monitor.about = {
                os: "NixOS 26.05 (Yarara)",
                kernel: "7.3.9",
                cpu: { model: "AMD Ryzen 7 7840U", cores: 8, threads: 16 },
                disks: [{ mount: "/", fs: "btrfs", size: 1000, free: 600 }],
                displays: [{ name: "DP-3", width: 3840, height: 2160, hz: 60, scale: 1.5 }]
            };
            const t = view.texts(aboutView);
            verify(t.indexOf("Reading…") < 0, t);
            for (const want of ["Software", "Hardware", "Displays", "Storage", "OS", "NixOS 26.05 (Yarara)", "CPU", "AMD Ryzen 7 7840U", "· 8 cores, 16 threads", "3840×2160", "400 B of 1000 B", "switch view"])
                verify(t.indexOf(want) >= 0, want + " in " + JSON.stringify(t));
            // No battery, no model: no lines for them.
            verify(t.indexOf("Battery") < 0 && t.indexOf("Model") < 0, t);
            aboutView.visible = false;
        }
}
}
