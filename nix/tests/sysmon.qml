// The system monitor's logic (shell/sysmon/sysmon.js); run by
// nix/tests/sysmon.nix. The samples are synthetic.
import QtQuick
import QtTest
import "../sysmon/sysmon.js" as Sysmon

TestCase {
    name: "Sysmon"

    function proc(pid, name, cpu, rss, extra) {
        return Object.assign({ pid: pid, start: pid * 10, name: name, args: "", user: "caleb", uid: 1000, own: true, guard: null, cpu: cpu, rss: rss }, extra ?? {});
    }

    function sample(total, cores, net) {
        return { cpu: { total: total, cores: cores, load: [0, 0, 0] }, net: net ?? [], processes: [] };
    }

    // The baseline adds nothing; later samples append, at most a minute.
    function test_history() {
        let h = Sysmon.history(null, sample(null, [null, null], [{ name: "eth0", rx: null, tx: null }]));
        compare(h.total, []);
        compare(h.net.eth0, { rx: [], tx: [] });
        h = Sysmon.history(h, sample(0.5, [0.25, 0.75], [{ name: "eth0", rx: 100, tx: 10 }]));
        compare(h.total, [0.5]);
        compare(h.net.eth0, { rx: [100], tx: [10] });
        for (let i = 0; i < 100; i++)
            h = Sysmon.history(h, sample(i / 100, [0, 0], []));
        compare(h.total.length, Sysmon.HISTORY);
        compare(h.total[h.total.length - 1], 0.99);
        // An interface that went away is dropped.
        compare(h.net.eth0, undefined);
    }

    function test_sorting_and_filtering() {
        const ps = [
            proc(30, "cargo", 0.10, 400, { args: "build --release" }),
            proc(10, "chromium", 0.05, 1300),
            proc(20, "new", null, 5000),
            proc(40, "journald", 0.05, 64, { user: "root", own: false })
        ];
        // 10 % first; 5 % twice, by memory with no order before; unknown
        // last.
        compare(Sysmon.rows(ps, "cpu", "").map(p => p.pid), [30, 10, 40, 20]);
        compare(Sysmon.rows(ps, "memory", "").map(p => p.pid), [20, 10, 30, 40]);
        compare(Sysmon.rows(ps, "cpu", "release").map(p => p.pid), [30]);
        compare(Sysmon.rows(ps, "cpu", "ROOT").map(p => p.pid), [40]);
        compare(Sysmon.rows(ps, "cpu", "4").map(p => p.pid), [40]);
        compare(Sysmon.rows(ps, "cpu", "cargo build").map(p => p.pid), [30]);
        compare(Sysmon.rows(ps, "cpu", "cargo chromium"), []);
        compare(Sysmon.rows(null, "cpu", ""), []);
        compare(Sysmon.key(ps[0]), "30:300");
    }

    // At idle every share is in the lowest step: the order does not move
    // however they flicker, and a new process goes after the rest.
    function test_idle_order_stays() {
        let order = { cpu: {}, rank: {} };
        let list = [];
        const shares = [[0.001, 0.002, 0.0005], [0.002, 0.0005, 0.001], [0.0005, 0.001, 0.002]];
        for (const s of shares) {
            const ps = [proc(1, "a", s[0], 100), proc(2, "b", s[1], 300), proc(3, "c", s[2], 200)];
            order = { cpu: Sysmon.smoothed(order.cpu, ps), rank: Sysmon.ranks(list) };
            list = Sysmon.rows(ps, "cpu", "", order);
            // By memory the first time, then as it was.
            compare(list.map(p => p.pid), [2, 3, 1]);
        }
        const more = [proc(1, "a", 0, 100), proc(2, "b", 0, 300), proc(3, "c", 0, 200), proc(4, "d", 0, 9000)];
        order = { cpu: Sysmon.smoothed(order.cpu, more), rank: Sysmon.ranks(list) };
        compare(Sysmon.rows(more, "cpu", "", order).map(p => p.pid), [2, 3, 1, 4]);
    }

    // A real difference still moves a row, smoothed: one busy sample is
    // not enough to jump far, a busy process stays busy.
    function test_busy_rises() {
        const idle = [proc(1, "a", 0, 100), proc(2, "b", 0, 300)];
        let order = { cpu: Sysmon.smoothed({}, idle), rank: {} };
        let list = Sysmon.rows(idle, "cpu", "", order);
        compare(list.map(p => p.pid), [2, 1]);
        const busy = [proc(1, "a", 0.5, 100), proc(2, "b", 0, 300)];
        order = { cpu: Sysmon.smoothed(order.cpu, busy), rank: Sysmon.ranks(list) };
        compare(order.cpu["1:10"], 0.2);
        compare(Sysmon.rows(busy, "cpu", "", order).map(p => p.pid), [1, 2]);
        // Memory within 10 % ties too, keeping its place.
        const mem = [proc(1, "a", 0, 1000), proc(2, "b", 0, 1050)];
        compare(Sysmon.rows(mem, "memory", "", { cpu: {}, rank: { "1:10": 0, "2:20": 1 } }).map(p => p.pid), [1, 2]);
        compare(Sysmon.rows(mem, "memory", "", null).map(p => p.pid), [2, 1]);
    }

    function test_numbers() {
        compare(Sysmon.percent(null), "--");
        compare(Sysmon.percent(0.044), "4.4%");
        compare(Sysmon.percent(0.234), "23%");
        compare(Sysmon.bytes(512), "512 B");
        compare(Sysmon.bytes(412 * 1048576), "412 MiB");
        compare(Sysmon.bytes(1.3 * 1073741824), "1.3 GiB");
        compare(Sysmon.rate(0), "0 B/s");
        compare(Sysmon.rate(212000), "212 kB/s");
        compare(Sysmon.rate(4810000), "4.81 MB/s");
        compare(Sysmon.gib(11.2 * 1073741824), "11.2");
        compare(Sysmon.uptime(3 * 86400 + 4 * 3600 + 5), "up 3 d 4 h");
        compare(Sysmon.uptime(4 * 3600 + 12 * 60), "up 4 h 12 min");
        compare(Sysmon.uptime(720), "up 12 min");
    }

    function test_confirmation() {
        const plain = Sysmon.confirmation(proc(3120, "chromium", 0, 0), false);
        compare(plain.title, "Terminate chromium 3120?");
        compare(plain.guarded, false);
        compare(plain.action, "Terminate");
        verify(plain.detail.indexOf("SIGTERM") >= 0);
        const hypr = Sysmon.confirmation(proc(1482, "Hyprland", 0, 0, { guard: "compositor" }), true);
        compare(hypr.title, "Force kill Hyprland 1482?");
        compare(hypr.warning, "This ends your session.");
        compare(hypr.guarded, true);
        verify(hypr.detail.indexOf("SIGKILL") >= 0);
        for (const g of ["core", "shell", "strata", "compositor", "manager"]) {
            verify(Sysmon.consequence(g) !== null, g);
            verify(Sysmon.tag(g) !== "", g);
        }
        compare(Sysmon.tag(null), "");
        compare(Sysmon.consequence(null), null);
    }

    function test_outcomes() {
        const p = proc(3120, "chromium", 0, 0);
        compare(Sysmon.outcome("sent", p, false), { text: "Sent SIGTERM to chromium 3120.", error: false });
        compare(Sysmon.outcome("sent", p, true).text, "Sent SIGKILL to chromium 3120.");
        compare(Sysmon.outcome("gone", p, false), { text: "chromium 3120 had already exited.", error: true });
        compare(Sysmon.outcome("notYours", p, false).text, Sysmon.notYours());
        verify(Sysmon.outcome("notPermitted", p, false).text.startsWith("Not permitted"));
        verify(Sysmon.outcome("guarded", p, false).error);
        verify(Sysmon.outcome("odd", p, false).error);
    }

    // 1 and 2 pick a view, Ctrl+Tab and Ctrl+Shift+Tab cycle; plain Tab
    // (the sort), Shift+1 and other modifiers are not a switch.
    function test_view_keys() {
        const k = (key, mods) => ({ key: key, modifiers: mods ?? Qt.NoModifier });
        compare(Sysmon.viewForKey(k(Qt.Key_1), "about"), "live");
        compare(Sysmon.viewForKey(k(Qt.Key_2), "live"), "about");
        compare(Sysmon.viewForKey(k(Qt.Key_3), "live"), "");
        compare(Sysmon.viewForKey(k(Qt.Key_Tab, Qt.ControlModifier), "live"), "about");
        compare(Sysmon.viewForKey(k(Qt.Key_Tab, Qt.ControlModifier), "about"), "live");
        compare(Sysmon.viewForKey(k(Qt.Key_Backtab, Qt.ControlModifier | Qt.ShiftModifier), "live"), "about");
        compare(Sysmon.viewForKey(k(Qt.Key_Tab), "live"), "");
        compare(Sysmon.viewForKey(k(Qt.Key_Backtab, Qt.ShiftModifier), "live"), "");
        compare(Sysmon.viewForKey(k(Qt.Key_1, Qt.ControlModifier), "about"), "");
        compare(Sysmon.viewForKey(k(Qt.Key_2, Qt.AltModifier), "live"), "");
        compare(Sysmon.viewForKey(k(Qt.Key_J), "live"), "");
        compare(Sysmon.nextView("live", -1), "about");
    }

    function lines(groups, id) {
        const g = groups.find(x => x.id === id);
        return g ? g.lines.map(l => [l.label, l.value, l.detail].join("|")) : null;
    }

    // A full answer, as the design shows it.
    function test_about_groups() {
        const about = {
            os: "NixOS 26.05 (Yarara)",
            kernel: "7.3.9",
            strata: { version: "0.1.0", rev: "ad303d7" },
            hyprland: "0.57.2",
            shell: "zsh",
            terminal: "alacritty",
            locale: "en_US.UTF-8",
            model: "Framework Laptop 13",
            cpu: { model: "AMD Ryzen 7 7840U", cores: 8, threads: 16, maxMhz: 5132 },
            gpus: [{ name: "AMD Phoenix1", driver: "amdgpu" }, { name: null, driver: "i915" }],
            memory: { total: 32 * 1073741824, swapTotal: 16 * 1073741824, zram: true },
            battery: { health: 0.94, cycles: 212, designWh: 61 },
            disks: [{ mount: "/", fs: "btrfs", size: 1000, free: 600 }],
            displays: [{ name: "DP-3", width: 3840, height: 2160, hz: 59.99, scale: 1.5, model: "DELL U2723QE" }]
        };
        const g = Sysmon.aboutGroups(about, { sans: "Inter", mono: "JetBrains Mono" });
        compare(g.map(x => x.id), ["software", "hardware", "displays", "storage"]);
        compare(lines(g, "software"), ["OS|NixOS 26.05 (Yarara)|", "Kernel|7.3.9|", "strata|0.1.0|ad303d7", "Hyprland|0.57.2|", "Shell|zsh|", "Terminal|alacritty|", "Fonts|Inter|· JetBrains Mono", "Locale|en_US.UTF-8|"]);
        compare(lines(g, "hardware"), ["Model|Framework Laptop 13|", "CPU|AMD Ryzen 7 7840U|· 8 cores, 16 threads · 5.1 GHz", "GPU|AMD Phoenix1|· amdgpu", "GPU|i915|", "Memory|32.0 GiB|· swap 16.0 GiB (zram)", "Battery|94% health|· 212 cycles · 61 Wh"]);
        compare(lines(g, "displays"), ["DP-3|3840×2160|at 60 Hz · scale 1.5 · DELL U2723QE"]);
        compare(lines(g, "storage"), ["/|400 B of 1000 B|· btrfs"]);
        compare(g[3].lines[0].bar, 0.4);
        compare(g[0].lines[0].bar, -1);
    }

    // Only what is there: missing lines and empty groups are left out.
    function test_about_leaves_out_the_missing() {
        let g = Sysmon.aboutGroups({ kernel: "7.3.9", strata: { version: "0.1.0", rev: null }, cpu: { cores: 4, threads: 4 }, battery: { cycles: 3 } }, {});
        compare(g.map(x => x.id), ["software", "hardware"]);
        compare(lines(g, "software"), ["Kernel|7.3.9|", "strata|0.1.0|"]);
        // No model: the counts are the value; equal threads are not repeated.
        compare(lines(g, "hardware"), ["CPU|4 cores|", "Battery|3 cycles|"]);
        compare(Sysmon.aboutGroups(null, null), []);
        g = Sysmon.aboutGroups({ disks: [{ mount: "/x", fs: "ext4", size: 0, free: 0 }] }, { sans: "Inter", mono: "" });
        compare(lines(g, "software"), ["Fonts|Inter|"]);
        compare(lines(g, "storage"), null);
    }
}
