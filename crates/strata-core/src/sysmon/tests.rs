use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use super::parse::{self, CpuTimes, Guard};
use super::*;

const STAT_A: &str = "cpu  100 0 50 800 50 0 0 0 0 0\n\
cpu0 50 0 25 400 25 0 0 0 0 0\n\
cpu1 50 0 25 400 25 0 0 0 0 0\n\
intr 1 2 3\n";
const STAT_B: &str = "cpu  200 0 100 1100 100 0 0 0 0 0\n\
cpu0 150 0 75 425 50 0 0 0 0 0\n\
cpu1 50 0 25 675 50 0 0 0 0 0\n";

#[test]
fn stat_shares() {
    let (a, cores_a) = parse::stat(STAT_A);
    let (b, cores_b) = parse::stat(STAT_B);
    assert_eq!(
        a,
        CpuTimes {
            busy: 150,
            total: 1000
        }
    );
    assert_eq!(cores_a.len(), 2);
    // 150 busy of 500.
    assert_eq!(b.share_since(&a), Some(0.3));
    assert_eq!(cores_b[0].share_since(&cores_a[0]), Some(0.75));
    assert_eq!(cores_b[1].share_since(&cores_a[1]), Some(0.0));
    // No time passed, or counters reset.
    assert_eq!(a.share_since(&a), None);
    assert_eq!(a.share_since(&b), None);
}

#[test]
fn meminfo_adds_up() {
    let m = parse::meminfo(
        "MemTotal:       1000 kB\nMemFree:         100 kB\nMemAvailable:    600 kB\n\
         Cached:          400 kB\nShmem:            50 kB\nSReclaimable:     30 kB\n\
         SwapTotal:       200 kB\nSwapFree:        150 kB\n",
    );
    assert_eq!(m.total, 1000 * 1024);
    assert_eq!(m.used, 400 * 1024);
    assert_eq!(m.cached, 380 * 1024);
    assert_eq!(m.free, 220 * 1024);
    assert_eq!(m.used + m.cached + m.free, m.total);
    assert_eq!(m.swap_used, 50 * 1024);
    // Missing file: all zero, nothing underflows.
    assert_eq!(parse::meminfo(""), parse::Memory::default());
}

#[test]
fn loadavg_and_net_dev() {
    assert_eq!(
        parse::loadavg("1.84 1.52 1.10 2/1234 5678\n"),
        [1.84, 1.52, 1.10]
    );
    let dev = "Inter-|   Receive                                                |  Transmit\n \
face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    \
lo:  100 1 0 0 0 0 0 0  100 1 0 0 0 0 0 0\n\
wlp0s20f3: 5000 10 0 0 0 0 0 0 2000 5 0 0 0 0 0 0\n";
    assert_eq!(
        parse::net_dev(dev),
        vec![("lo".into(), 100, 100), ("wlp0s20f3".into(), 5000, 2000)]
    );
}

fn stat_line(pid: u32, comm: &str, flags: u64, utime: u64, stime: u64, start: u64) -> String {
    stat_line_in(pid, comm, "S", flags, utime, stime, start)
}

fn stat_line_in(
    pid: u32,
    comm: &str,
    state: &str,
    flags: u64,
    utime: u64,
    stime: u64,
    start: u64,
) -> String {
    // pid (comm) state ppid pgrp session tty tpgid flags minflt cminflt
    // majflt cmajflt utime stime cutime cstime priority nice threads
    // itrealvalue starttime ...
    format!("{pid} ({comm}) {state} 1 1 1 0 -1 {flags} 0 0 0 0 {utime} {stime} 0 0 20 0 1 0 {start} 1000 10 0\n")
}

#[test]
fn pid_stat_with_awkward_names() {
    let s = parse::pid_stat(&stat_line(42, "a) (b", 0, 7, 3, 999)).unwrap();
    assert_eq!(s.comm, "a) (b");
    assert_eq!(s.ticks, 10);
    assert_eq!(s.start, 999);
    assert!(!s.kernel_thread);
    assert!(!s.exited);
    assert!(
        parse::pid_stat(&stat_line_in(43, "z", "Z", 0, 0, 0, 1))
            .unwrap()
            .exited
    );
    assert!(
        parse::pid_stat(&stat_line(2, "kthreadd", 0x0020_8040, 0, 0, 1))
            .unwrap()
            .kernel_thread
    );
    assert_eq!(parse::pid_stat("garbage"), None);
}

#[test]
fn status_cmdline_passwd() {
    assert_eq!(
        parse::pid_status("Name:\tx\nUid:\t1000\t1000\t1000\t1000\nVmRSS:\t   2048 kB\n"),
        (Some(1000), 2048 * 1024)
    );
    assert_eq!(parse::pid_status("Uid:\t0\t0\t0\t0\n"), (Some(0), 0));
    assert_eq!(
        parse::cmdline(b"/nix/store/x/bin/cargo\0build\0--release\0"),
        ("cargo".into(), "build --release".into())
    );
    let long = format!("prog\0{}\0", "a".repeat(500));
    let (_, args) = parse::cmdline(long.as_bytes());
    assert_eq!(args.chars().count(), parse::MAX_ARGS + 1);
    assert!(args.ends_with('…'));
    let users =
        parse::passwd("root:x:0:0::/root:/bin/sh\ncaleb:x:1000:100::/home/caleb:/bin/zsh\nbad\n");
    assert_eq!(users.get(&1000).map(String::as_str), Some("caleb"));
    assert_eq!(users.len(), 2);
}

#[test]
fn guards() {
    assert_eq!(
        parse::guard(10, 10, "strata-core", "strata-core"),
        Some(Guard::Core)
    );
    assert_eq!(
        parse::guard(11, 10, ".quickshell-wra", ".quickshell-wrapped"),
        Some(Guard::Shell)
    );
    assert_eq!(
        parse::guard(11, 10, "quickshell", "quickshell"),
        Some(Guard::Shell)
    );
    assert_eq!(
        parse::guard(12, 10, "Hyprland", "Hyprland"),
        Some(Guard::Compositor)
    );
    assert_eq!(
        parse::guard(12, 10, ".Hyprland-wrapp", ".Hyprland-wrapped"),
        Some(Guard::Compositor)
    );
    assert_eq!(
        parse::guard(13, 10, "systemd", "systemd"),
        Some(Guard::Manager)
    );
    assert_eq!(
        parse::guard(14, 10, "strata-lock", "strata-lock"),
        Some(Guard::Strata)
    );
    assert_eq!(parse::guard(15, 10, "cargo", "cargo"), None);
    assert_eq!(parse::guard(16, 10, "hyprpaper", "hyprpaper"), None);
}

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn process(root: &Path, pid: u32, comm: &str, uid: u32, ticks: u64, start: u64) {
    write(
        root,
        &format!("proc/{pid}/stat"),
        &stat_line(pid, comm, 0, ticks, 0, start),
    );
    write(
        root,
        &format!("proc/{pid}/status"),
        &format!("Uid:\t{uid}\t{uid}\t{uid}\t{uid}\nVmRSS:\t100 kB\n"),
    );
    write(
        root,
        &format!("proc/{pid}/cmdline"),
        &format!("/bin/{comm}\0--flag\0"),
    );
}

fn net(root: &Path, rx: u64, tx: u64) {
    write(
        root,
        "proc/net/dev",
        &format!("h\nh\n lo: 1 0 0 0 0 0 0 0 1 0 0 0 0 0 0 0\n eth0: {rx} 0 0 0 0 0 0 0 {tx} 0 0 0 0 0 0 0\n wg0: 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0\n down0: 9 0 0 0 0 0 0 0 9 0 0 0 0 0 0 0\n"),
    );
}

#[test]
fn a_sample_then_the_next() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "proc/stat", STAT_A);
    write(
        root,
        "proc/meminfo",
        "MemTotal: 1000 kB\nMemAvailable: 500 kB\n",
    );
    write(root, "proc/loadavg", "0.5 0.4 0.3 1/2 3\n");
    write(root, "proc/uptime", "3600.5 100\n");
    write(root, "proc/sys/kernel/hostname", "stewos\n");
    write(root, "etc/passwd", "caleb:x:1000:100::/:/bin/sh\n");
    write(root, "sys/class/net/eth0/operstate", "up\n");
    write(root, "sys/class/net/eth0/device", "");
    write(root, "sys/class/net/wg0/operstate", "unknown\n");
    write(root, "sys/class/net/down0/operstate", "down\n");
    write(
        root,
        "sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq",
        "2000000\n",
    );
    write(
        root,
        "sys/devices/system/cpu/cpu1/cpufreq/scaling_cur_freq",
        "3000000\n",
    );
    write(root, "sys/class/hwmon/hwmon0/name", "acpitz\n");
    write(root, "sys/class/hwmon/hwmon0/temp1_input", "40000\n");
    write(root, "sys/class/hwmon/hwmon1/name", "coretemp\n");
    write(root, "sys/class/hwmon/hwmon1/temp1_input", "58000\n");
    write(root, "sys/class/hwmon/hwmon1/temp1_label", "Package id 0\n");
    net(root, 1000, 500);
    process(root, 100, "cargo", 1000, 10, 5);
    process(root, 200, "journald", 0, 0, 5);
    write(
        root,
        "proc/2/stat",
        &stat_line(2, "kthreadd", 0x0020_0000, 0, 0, 1),
    );
    write(root, "proc/2/status", "Uid:\t0\t0\t0\t0\n");

    let mut s = Sampler::new(root, 1, 1000);
    let t0 = Instant::now();
    let first = s.sample(t0);
    assert_eq!(first["host"], "stewos");
    assert_eq!(first["uptime"], 3600);
    assert_eq!(first["cpu"]["total"], Value::Null);
    assert_eq!(first["cpu"]["cores"], json!([null, null]));
    assert_eq!(first["cpu"]["mhz"], 2500);
    assert_eq!(first["cpu"]["celsius"], 58.0);
    assert_eq!(first["memory"]["used"], 500 * 1024);
    // No lo, no interface that is down; no rates yet.
    let names: Vec<&str> = first["net"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["eth0", "wg0"]);
    assert_eq!(first["net"][0]["kind"], "ethernet");
    assert_eq!(first["net"][0]["rx"], Value::Null);
    let procs = first["processes"].as_array().unwrap();
    assert_eq!(procs.len(), 2, "kernel threads are left out");
    let cargo = procs.iter().find(|p| p["pid"] == 100).unwrap();
    assert_eq!(cargo["cpu"], Value::Null);
    assert_eq!(cargo["user"], "caleb");
    assert_eq!(cargo["own"], true);
    assert_eq!(cargo["args"], "--flag");
    let journald = procs.iter().find(|p| p["pid"] == 200).unwrap();
    assert_eq!(journald["user"], "0");
    assert_eq!(journald["own"], false);

    // A second later: 500 ticks passed over both CPUs, cargo used 100.
    write(root, "proc/stat", STAT_B);
    net(root, 3000, 1500);
    process(root, 100, "cargo", 1000, 110, 5);
    // PID 200 was reused by a new process: no share yet.
    process(root, 200, "other", 0, 50, 77);
    // A process that exited and was not reaped yet is not listed.
    process(root, 300, "zombie", 1000, 0, 9);
    write(
        root,
        "proc/300/stat",
        &stat_line_in(300, "zombie", "Z", 0, 0, 0, 9),
    );
    let second = s.sample(t0 + Duration::from_secs(2));
    assert_eq!(second["cpu"]["total"], 0.3);
    assert_eq!(second["cpu"]["cores"], json!([0.75, 0.0]));
    assert_eq!(second["net"][0]["name"], "eth0");
    assert_eq!(second["net"][0]["rx"], 1000.0);
    assert_eq!(second["net"][0]["tx"], 500.0);
    let procs = second["processes"].as_array().unwrap();
    assert_eq!(procs.iter().find(|p| p["pid"] == 100).unwrap()["cpu"], 0.2);
    assert_eq!(
        procs.iter().find(|p| p["pid"] == 200).unwrap()["cpu"],
        Value::Null
    );
    assert!(procs.iter().all(|p| p["pid"] != 300));
}

#[test]
fn kill_refuses_what_it_must() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // PID 1 is never signalled.
    assert_eq!(kill(root, 10, 1000, 1, 0, false, true), Outcome::NotYours);

    // A real child, with its /proc entries mirrored under the root so the
    // checks can be steered.
    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .unwrap();
    let pid = child.id();
    let uid = rustix::process::getuid().as_raw();
    let real = parse::pid_stat(&fs::read_to_string(format!("/proc/{pid}/stat")).unwrap()).unwrap();
    process(root, pid, "sleep", uid, 0, real.start);

    // Started at another time: the PID names another process now.
    assert_eq!(
        kill(root, 10, uid, pid, real.start + 1, false, false),
        Outcome::Gone
    );
    // Another user's.
    assert_eq!(
        kill(root, 10, uid + 1, pid, real.start, false, false),
        Outcome::NotYours
    );
    // Exited but not reaped: gone, nothing sent.
    write(
        root,
        &format!("proc/{pid}/stat"),
        &stat_line_in(pid, "sleep", "Z", 0, 0, 0, real.start),
    );
    assert_eq!(
        kill(root, 10, uid, pid, real.start, true, false),
        Outcome::Gone
    );
    process(root, pid, "sleep", uid, 0, real.start);
    // Guarded (as strata-core itself) without the extra step.
    assert_eq!(
        kill(root, pid, uid, pid, real.start, false, false),
        Outcome::Guarded
    );
    // Still running after all of that.
    assert!(child.try_wait().unwrap().is_none());

    assert_eq!(
        kill(root, 10, uid, pid, real.start, false, false),
        Outcome::Sent
    );
    let status = child.wait().unwrap();
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(status.signal(), Some(15));
    // Reaped: gone.
    assert_eq!(
        kill(root, 10, uid, pid, real.start, true, false),
        Outcome::Gone
    );
}

#[test]
fn the_real_proc_reads() {
    let own = std::process::id();
    let mut s = Sampler::new("/", own, rustix::process::getuid().as_raw());
    let t0 = Instant::now();
    s.sample(t0);
    let v = s.sample(t0 + Duration::from_millis(250));
    let me = v["processes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["pid"] == own)
        .cloned()
        .unwrap();
    assert_eq!(me["guard"], "core");
    assert!(v["memory"]["total"].as_u64().unwrap() > 0);
}

// --- About -------------------------------------------------------------------

fn inputs(root: &Path) -> about::Inputs {
    about::Inputs {
        root: root.to_path_buf(),
        uid: 1000,
        terminal: Some("/nix/store/abc-alacritty-0.15/bin/alacritty".into()),
        rev: Some("ad303d7".into()),
        pci_ids: None,
        locale: Some("en_US.UTF-8".into()),
        shell_env: Some("/bin/bash".into()),
    }
}

const PCI_IDS: &str = "# pci.ids\n\
1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\
\t15bf  Phoenix1\n\
\t73bf  Navi 21 [Radeon RX 6800/6800 XT / 6900 XT]\n\
\t\t1002 0e3a  Radeon RX 6900 XT\n\
8086  Intel Corporation\n\
\t46a6  Alder Lake-P GT2 [Iris Xe Graphics]\n\
C 00  Unclassified device\n";

#[test]
fn about_reads_every_fact() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "etc/os-release",
        "NAME=NixOS\nPRETTY_NAME=\"NixOS 26.05 (Yarara)\"\nVERSION=\"26.05\"\n",
    );
    write(root, "proc/sys/kernel/osrelease", "7.3.9\n");
    write(
        root,
        "etc/passwd",
        "root:x:0:0::/root:/bin/sh\ncaleb:x:1000:100::/home/caleb:/run/current-system/sw/bin/zsh\n",
    );
    write(root, "sys/class/dmi/id/sys_vendor", "Framework\n");
    write(
        root,
        "sys/class/dmi/id/product_name",
        "Laptop 13 (AMD Ryzen 7040Series)\n",
    );
    write(root, "sys/class/dmi/id/product_version", "A7\n");
    let mut cpuinfo = String::new();
    for i in 0..4 {
        cpuinfo += &format!(
            "processor\t: {i}\nmodel name\t: AMD Ryzen 7 7840U w/ Radeon  780M Graphics\nphysical id\t: 0\ncore id\t\t: {}\n\n",
            i / 2
        );
        write(
            root,
            &format!("sys/devices/system/cpu/cpu{i}/cpufreq/cpuinfo_max_freq"),
            if i == 3 { "5132000\n" } else { "4000000\n" },
        );
    }
    write(root, "proc/cpuinfo", &cpuinfo);
    write(root, "sys/class/drm/card1/device/vendor", "0x1002\n");
    write(root, "sys/class/drm/card1/device/device", "0x15bf\n");
    write(
        root,
        "sys/class/drm/card1/device/uevent",
        "DRIVER=amdgpu\nPCI_ID=1002:15BF\n",
    );
    write(root, "usr/share/hwdata/pci.ids", PCI_IDS);
    write(
        root,
        "proc/meminfo",
        "MemTotal: 1000 kB\nSwapTotal: 500 kB\n",
    );
    write(
        root,
        "proc/swaps",
        "Filename Type Size Used Priority\n/dev/zram0 partition 500 0 5\n",
    );
    let bat = "sys/class/power_supply/BAT1";
    write(root, &format!("{bat}/type"), "Battery\n");
    write(root, &format!("{bat}/energy_full"), "57000000\n");
    write(root, &format!("{bat}/energy_full_design"), "61000000\n");
    write(root, &format!("{bat}/cycle_count"), "212\n");
    write(root, "sys/class/power_supply/AC/type", "Mains\n");
    fs::create_dir_all(root.join("home")).unwrap();
    write(
        root,
        "proc/self/mounts",
        "/dev/nvme0n1p2 / btrfs rw 0 0\nproc /proc proc rw 0 0\n/dev/nvme0n1p2 /home btrfs rw 0 0\n\
         /dev/nvme0n1p2 /nix/store btrfs ro 0 0\n",
    );

    let a = about::read(&inputs(root));
    assert_eq!(a["os"], "NixOS 26.05 (Yarara)");
    assert_eq!(a["kernel"], "7.3.9");
    assert_eq!(a["strata"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(a["strata"]["rev"], "ad303d7");
    assert_eq!(a["shell"], "zsh");
    assert_eq!(a["terminal"], "alacritty");
    assert_eq!(a["locale"], "en_US.UTF-8");
    assert_eq!(a["model"], "Framework Laptop 13 (AMD Ryzen 7040Series)");
    assert_eq!(a["cpu"]["model"], "AMD Ryzen 7 7840U");
    assert_eq!(a["cpu"]["cores"], 2);
    assert_eq!(a["cpu"]["threads"], 4);
    assert_eq!(a["cpu"]["maxMhz"], 5132);
    assert_eq!(a["gpus"][0]["name"], "AMD Phoenix1");
    assert_eq!(a["gpus"][0]["driver"], "amdgpu");
    assert_eq!(a["memory"]["total"], 1000 * 1024);
    assert_eq!(a["memory"]["swapTotal"], 500 * 1024);
    assert_eq!(a["memory"]["zram"], true);
    let health = a["battery"]["health"].as_f64().unwrap();
    assert!((health - 57.0 / 61.0).abs() < 1e-9);
    assert_eq!(a["battery"]["cycles"], 212);
    assert_eq!(a["battery"]["designWh"], 61.0);
    // One btrfs volume, three mounts: one line, at /.
    let disks = a["disks"].as_array().unwrap();
    assert_eq!(disks.len(), 1);
    assert_eq!(disks[0]["mount"], "/");
    assert_eq!(disks[0]["fs"], "btrfs");
    assert!(disks[0]["size"].as_u64().unwrap() > 0);
}

#[test]
fn about_leaves_out_what_it_cannot_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    // Only a kernel: everything else is missing.
    write(root, "proc/sys/kernel/osrelease", "7.3.9\n");
    let mut i = inputs(root);
    i.terminal = None;
    i.rev = None;
    i.locale = None;
    i.shell_env = None;
    let a = about::read(&i);
    assert_eq!(a["kernel"], "7.3.9");
    assert_eq!(a["strata"]["rev"], serde_json::Value::Null);
    let mut keys: Vec<&str> = a.keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(keys, ["kernel", "strata"]);
}

#[test]
fn about_shell_falls_back_to_the_environment() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "etc/passwd",
        "other:x:1001:100::/home/o:/bin/fish\n",
    );
    assert_eq!(about::read(&inputs(dir.path()))["shell"], "bash");
}

#[test]
fn os_release_fields() {
    assert_eq!(
        about::os_release("NAME='Arch Linux'\nPRETTY_NAME=\"Arch Linux\"\n").as_deref(),
        Some("Arch Linux")
    );
    assert_eq!(
        about::os_release("NAME=Debian\nVERSION=\"12 (bookworm)\"\n").as_deref(),
        Some("Debian 12 (bookworm)")
    );
    assert_eq!(about::os_release("PRETTY_NAME=\"\"\n"), None);
    assert_eq!(about::os_release(""), None);
}

#[test]
fn dmi_model_names() {
    assert_eq!(
        about::model("LENOVO\n", "21CB0028GE\n", "ThinkPad X1 Carbon Gen 10\n").as_deref(),
        Some("Lenovo ThinkPad X1 Carbon Gen 10")
    );
    assert_eq!(
        about::model("Dell Inc.", "XPS 13 9310", "1.0").as_deref(),
        Some("Dell XPS 13 9310")
    );
    // The maker's name already in the product's.
    assert_eq!(
        about::model("ASUSTeK COMPUTER INC.", "ASUS TUF Gaming A15", "1.0").as_deref(),
        Some("ASUS TUF Gaming A15")
    );
    // Placeholders.
    assert_eq!(
        about::model("To Be Filled By O.E.M.", "To Be Filled By O.E.M.", "").as_deref(),
        None
    );
    assert_eq!(
        about::model("System manufacturer", "MyBoard", "").as_deref(),
        Some("MyBoard")
    );
    assert_eq!(about::model("", "", ""), None);
}

#[test]
fn cpu_model_names() {
    assert_eq!(
        about::cpu_model("Intel(R) Core(TM) i7-1165G7 @ 2.80GHz"),
        "Intel Core i7-1165G7"
    );
    assert_eq!(
        about::cpu_model("AMD Ryzen 9 5900X 12-Core Processor"),
        "AMD Ryzen 9 5900X"
    );
    assert_eq!(
        about::cpu_model("AMD Ryzen 7 7840U w/ Radeon 780M Graphics"),
        "AMD Ryzen 7 7840U"
    );
    assert_eq!(
        about::cpu_model("13th Gen Intel(R) Core(TM) i7-1360P"),
        "13th Gen Intel Core i7-1360P"
    );
}

#[test]
fn cpuinfo_without_core_ids() {
    // ARM: no physical or core ids, every processor a core.
    let c = about::parse_cpuinfo("processor\t: 0\nBogoMIPS\t: 48\n\nprocessor\t: 1\n\n");
    assert_eq!(c.threads, 2);
    assert_eq!(c.cores, 2);
    assert_eq!(c.model, None);
}

#[test]
fn pci_ids_lookup() {
    assert_eq!(
        about::pci_lookup(PCI_IDS, "8086", "46a6"),
        (
            Some("Intel Corporation".into()),
            Some("Alder Lake-P GT2 [Iris Xe Graphics]".into())
        )
    );
    // A subdevice line is not a device.
    assert_eq!(about::pci_lookup(PCI_IDS, "1002", "0e3a").1, None);
    assert_eq!(about::pci_lookup(PCI_IDS, "dead", "beef"), (None, None));
    assert_eq!(
        about::gpu_name(
            "8086",
            Some("Intel Corporation"),
            Some("Alder Lake-P GT2 [Iris Xe Graphics]")
        )
        .as_deref(),
        Some("Intel Iris Xe Graphics")
    );
    assert_eq!(
        about::gpu_name(
            "1002",
            None,
            Some("Navi 21 [Radeon RX 6800/6800 XT / 6900 XT]")
        )
        .as_deref(),
        Some("AMD Radeon RX 6800/6800 XT / 6900 XT")
    );
    // Not in pci.ids: the maker alone; an unknown maker by pci.ids' name.
    assert_eq!(
        about::gpu_name("10de", None, None).as_deref(),
        Some("NVIDIA")
    );
    assert_eq!(
        about::gpu_name(
            "1a03",
            Some("ASPEED Technology, Inc."),
            Some("ASPEED Graphics Family")
        )
        .as_deref(),
        Some("ASPEED Technology, Inc. ASPEED Graphics Family")
    );
}

#[test]
fn gpu_without_pci_ids_is_named_by_maker_and_driver() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(root, "sys/class/drm/card0/device/vendor", "0x8086\n");
    write(root, "sys/class/drm/card0/device/device", "0x46a6\n");
    write(root, "sys/class/drm/card0/device/uevent", "DRIVER=i915\n");
    // A connector is not a card.
    write(root, "sys/class/drm/card0-eDP-1/status", "connected\n");
    let a = about::read(&inputs(root));
    let gpus = a["gpus"].as_array().unwrap();
    assert_eq!(gpus.len(), 1);
    assert_eq!(gpus[0]["name"], "Intel");
    assert_eq!(gpus[0]["driver"], "i915");
}

#[test]
fn disks_fold_by_device() {
    let mounts = "/dev/mapper/root / ext4 rw 0 0\n\
        /dev/nvme0n1p1 /boot vfat rw 0 0\n\
        /dev/sda1 /mnt/My\\040Disk ext4 rw 0 0\n\
        /dev/loop0 /snap/core squashfs ro 0 0\n\
        /dev/mapper/root /nix/store ext4 ro 0 0\n\
        tmpfs /tmp tmpfs rw 0 0\n\
        /dev/sdb1 /mnt/empty ext4 rw 0 0\n";
    let d = about::disks(mounts, |m| match m {
        "/mnt/empty" => Some((0, 0)),
        "/boot" => None,
        _ => Some((100, 40)),
    });
    let mounts: Vec<&str> = d.iter().map(|v| v["mount"].as_str().unwrap()).collect();
    // Root first; /boot unreadable and the empty one dropped.
    assert_eq!(mounts, ["/", "/mnt/My Disk"]);
    assert_eq!(d[0]["size"], 100);
    assert_eq!(d[0]["free"], 40);
}

#[test]
fn hyprland_version_and_displays() {
    assert_eq!(
        about::hyprland_version(&serde_json::json!({"tag": "v0.57.2", "version": "0.57.2"}))
            .as_deref(),
        Some("0.57.2")
    );
    assert_eq!(
        about::hyprland_version(&serde_json::json!({"tag": "v0.41.0-56-g1234"})).as_deref(),
        Some("0.41.0-56-g1234")
    );
    assert_eq!(about::hyprland_version(&serde_json::json!({})), None);

    let monitors: Vec<crate::hypr::Monitor> = serde_json::from_str(
        r#"[{"id": 0, "name": "eDP-1", "make": "BOE", "model": "0x0BCA", "width": 2880, "height": 1800,
             "refreshRate": 120.00000, "scale": 1.75, "disabled": false},
            {"id": 1, "name": "DP-3", "make": "Dell Inc.", "model": "DELL U2723QE", "width": 3840,
             "height": 2160, "refreshRate": 59.99700, "scale": 1.5},
            {"id": 2, "name": "HDMI-A-1", "width": 1920, "height": 1080, "disabled": true}]"#,
    )
    .unwrap();
    let d = about::displays(&monitors);
    assert_eq!(d.len(), 2);
    assert_eq!(d[0]["name"], "eDP-1");
    assert_eq!(d[0]["hz"], 120.0);
    assert_eq!(d[0]["scale"], 1.75);
    assert_eq!(d[0]["model"], "BOE 0x0BCA");
    assert_eq!(d[1]["model"], "DELL U2723QE");
    assert_eq!(d[1]["hz"], 60.0);
}
