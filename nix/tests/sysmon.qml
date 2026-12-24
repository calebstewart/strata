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
        compare(h.cores, [[], []]);
        compare(h.net.eth0, { rx: [], tx: [] });
        h = Sysmon.history(h, sample(0.5, [0.25, 0.75], [{ name: "eth0", rx: 100, tx: 10 }]));
        compare(h.total, [0.5]);
        compare(h.cores, [[0.25], [0.75]]);
        compare(h.net.eth0, { rx: [100], tx: [10] });
        for (let i = 0; i < 100; i++)
            h = Sysmon.history(h, sample(i / 100, [0, 0], []));
        compare(h.total.length, Sysmon.HISTORY);
        compare(h.total[h.total.length - 1], 0.99);
        compare(h.cores[0].length, Sysmon.CORE_HISTORY);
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
}
